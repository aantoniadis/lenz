//! Programs and tests in C and C++ under the installed debuggers, with `LENZ_CPP_TESTS=1`, CMake, a compiler and GoogleTest;
//! `LENZ_LLDB` names an LLDB that is unpacked and not installed.

use super::*;
use super::{java_debug::{console, evaluate, go, mark, tab_text, test_marks, value}, js_debug::all_gone, js_tests::open, python_debug::over, run_debug::{at, said}, rust_debug::lldb, test_runs::provider};
use crate::session::{DebugCommand, On, RunScope};

const MAIN: &str = "#include \"cart.hpp\"
#include <cstdio>
#include <iostream>
#include <map>
#include <memory>
#include <stdexcept>
#include <thread>

static void work(int me) {
    int twice = me * 2;
    std::printf(\"worker %d %d\\n\", me, twice);
}

int main(int argc, char **argv) {
    Cart cart;
    const char *how = argc > 1 ? argv[1] : \"\";
    std::string name = \"tea\";
    std::map<std::string, int> stock{{\"tea\", 3}};
    auto shared = std::make_shared<int>(5);
    cart.add({name, 3.5});
    double total = cart.total();
    for (int i = 1; i <= 5; i++) {
        total += price(i, 2);
    }
    std::string upper = name + \"!\";
    std::cout << upper << \" \" << total << std::endl;
    std::thread worker(work, 1);
    worker.join();
    if (std::string(how) == \"ask\") { std::string line; std::getline(std::cin, line); std::cout << \"read \" << line << std::endl; }
    if (std::string(how) == \"serve\") { std::cout << \"serving\" << std::endl; for (;;) std::this_thread::sleep_for(std::chrono::milliseconds(20)); }
    if (std::string(how) == \"throw\") {
        try { throw std::runtime_error(\"no room\"); } catch (const std::exception &e) { std::cout << e.what() << std::endl; }
    }
    return 7;
}
";
const CART: &str = "#pragma once
#include <string>
#include <vector>

struct Item { std::string name; double price; };

class Cart {
    std::vector<Item> items;
public:
    void add(Item item) { items.push_back(item); }
    double total() const {
        double sum = 0;
        for (const Item &item : items) sum += item.price;
        return sum;
    }
};
int price(int count, int each);
";

/// The project `shop`, opened by a link; its folder's name has blanks and a quote.
fn installed(dir: &Path) -> Option<(Session, PathBuf)> {
    std::env::var_os("LENZ_CPP_TESTS")?;
    let (real, root) = (dir.canonicalize().unwrap().join("it's a shop"), dir.canonicalize().unwrap().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    let run = ["throw", "serve", "ask"].map(|how| format!("[[configuration]]\nname = \"{how}\"\nkind = \"cmake\"\ntarget = \"shop\"\nargs = [\"{how}\"]\nenv = {{ TOKEN = \"secret\" }}\n")).join("\n")
        + "\n[[configuration]]\nname = \"crash\"\nkind = \"c-file\"\nfile = \"crash.c\"\n\n[[configuration]]\nname = \"hello\"\nkind = \"c-file\"\nfile = \"hello.c\"\nargs = [\"a b\"]\n\n[[configuration]]\nname = \"ctest\"\nkind = \"ctest\"\n";
    let files = [(crate::run_config::FILE, run.as_str()), ("README.md", "# Shop\n"), ("CMakeLists.txt", "cmake_minimum_required(VERSION 3.20)\nproject(shop CXX)\nset(CMAKE_CXX_STANDARD 20)\nfind_package(Threads REQUIRED)\nfind_package(GTest REQUIRED)\nenable_testing()\nadd_library(cart src/price.cpp)\nadd_executable(shop src/main.cpp)\ntarget_link_libraries(shop cart Threads::Threads)\nadd_executable(cart_test tests/cart_test.cpp)\ntarget_include_directories(cart_test PRIVATE src)\ntarget_link_libraries(cart_test cart GTest::gtest_main)\n"),
        ("src/main.cpp", MAIN), ("src/cart.hpp", CART), ("src/price.cpp", "#include \"cart.hpp\"\nint price(int count, int each) {\n    int sum = count * each;\n    return sum;\n}\n"),
        ("crash.c", "#include <unistd.h>\nint main(void) {\n    int *none = 0;\n    write(1, \"soon\\n\", 5);\n    usleep(300000);\n    return *none;\n}\n"),
        ("hello.c", "#include <stdio.h>\nstruct item { const char *name; int count; };\nint main(int argc, char **argv) {\n    struct item tea = { argv[1], argc };\n    int many[3] = { 1, 2, 3 };\n    printf(\"hello %s %d\\n\", tea.name, many[2]);\n    return 0;\n}\n"),
        ("tests/cart_test.cpp", "#include <gtest/gtest.h>\n#include \"cart.hpp\"\n\nTEST(Cart, Prices) {\n    int six = price(2, 3);\n    EXPECT_EQ(six, 6);\n}\n\nTEST(Cart, Wrong) { EXPECT_EQ(price(1, 1), 2); }\n")];
    Some((project_with(&root, &files, "README.md"), root))
}

/// [`java_debug::slow`](super::java_debug::slow), with what the tab and the console say when it takes too long.
fn slow(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    let since = std::time::Instant::now();
    super::java_debug::slow(s, what, |s| {
        if since.elapsed() > Duration::from_secs(40) && !done(s) { panic!("{what}: {:?}\n{:?} {:?}\n{}\n{:#?}\n{:?}", s.state().debug_headline(), s.state().debug().map(|d| (d.debugger.frames().to_vec(), d.debugger.variable_rows().len())), s.state().current_source().map(|d| d.source().to_owned()), if s.state().debug().is_some() { tab_text(s) } else { String::new() }, s.state().debug().map(|_| console(s)), s.state().messages) }
        done(s)
    });
}

fn stopped(s: &mut Session, file: &Path, line: usize) { slow(s, &format!("a stop at {}:{line}", file.display()), |s| at(s, file, line) && s.state().debug().is_some_and(|d| d.debugger.variable_rows().iter().any(|r| r.depth > 0))) }

/// The value of `name`, once its list is there.
fn shows(s: &mut Session, name: &str, wanted: &str) { slow(s, &format!("{name} = {wanted}"), |s| value(s, name).as_deref() == Some(wanted)) }

fn title(s: &Session) -> String { s.state().debug_headline().map(|(title, _)| title).unwrap_or_default() }

/// The values of the variables that a debugger shows at a line of `main`, each in its own words.
struct Words { name: &'static str, items: &'static str, thrown: &'static str }

fn debugs_a_program(mut s: Session, root: &Path, d: &Path, words: &Words) {
    let (main, price) = (root.join("src/main.cpp"), root.join("src/price.cpp"));
    mark(&mut s, &price, 3, |b| b.condition = Some("count == 4".into()));
    mark(&mut s, &main, 23, |b| b.log_message = Some("total {total}".into()));
    mark(&mut s, &main, 21, |_| {});
    mark(&mut s, &main, 10, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: "throw".into(), debug: true });
    stopped(&mut s, &main, 21);
    assert_eq!(title(&s), "Paused at a breakpoint");
    slow(&mut s, "both lists", |s| value(s, "name").is_some() && value(s, "argc").is_some());
    let shown = ["name", "argc"].map(|name| value(&s, name).unwrap_or_default());
    assert_eq!(shown, [words.name, "2"]);
    for (expression, answer) in [("cart.items.size()", "1"), ("name", words.name), ("argc * 2 + 1", "5"), ("cart.items[0].price", "3.5")] { assert_eq!(evaluate(&mut s, expression), answer, "{expression}") }
    // A row's own expression reads its value again.
    go(&mut s, DebugCommand::Step(debug_core::Step::Into));
    slow(&mut s, "in total", |s| at(s, &root.join("src/cart.hpp"), 12) || at(s, &root.join("src/cart.hpp"), 11));
    go(&mut s, DebugCommand::Step(debug_core::Step::Out));
    slow(&mut s, "out of total", |s| at(s, &main, 21) || at(s, &main, 22));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &price, 3);
    shows(&mut s, "count", "4");
    shows(&mut s, "each", "2");
    go(&mut s, DebugCommand::Step(debug_core::Step::Over));
    stopped(&mut s, &price, 4);
    shows(&mut s, "sum", "8");
    evaluate(&mut s, "sum = 10");
    slow(&mut s, "the changed number", |s| value(s, "sum").as_deref() == Some("10"));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &main, 10);
    shows(&mut s, "me", "1");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "the exception", |s| title(s).starts_with(words.thrown) && at(s, &main, 32));
    let logged = console(&s);
    assert_eq!(logged.iter().filter(|l| l.trim().starts_with("total ")).count(), 5, "{logged:#?}");
    assert!(!logged.iter().any(|l| ["lldb", "Attached", "-- Thread", "warning"].iter().any(|own| l.contains(own))), "{logged:#?}");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    let text = tab_text(&s);
    assert!(text.contains("tea! 35.5") && text.contains("worker 1 2") && text.contains("no room"), "{text}");
    assert_eq!(said(&s), "Debug throw ended: Exited with status 7");
    all_gone(&mut s, d);
    s.clear_breakpoints();
    s.set_stop_on_exceptions(false);
    // Input from the tab.
    s.dispatch(Command::Launch { name: "ask".into(), debug: true });
    slow(&mut s, "asking", |s| tab_text(s).contains("worker 1 2"));
    s.dispatch(Command::Terminal(crate::terminal::Command::Text("four words of mine".into())));
    s.dispatch(Command::Terminal(crate::terminal::Command::Key(crate::keymap::KeyPress::new("enter", false, false, false).unwrap())));
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("read four words of mine"), "{}", tab_text(&s));
    // Pause, a breakpoint while it runs, Stop while it stands and while it runs.
    for pause in [true, false] {
        s.dispatch(Command::Launch { name: "serve".into(), debug: true });
        slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
        if pause {
            go(&mut s, DebugCommand::Pause);
            slow(&mut s, "the pause", |s| title(s) == "Paused" && at(s, &main, 30));
        }
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(&mut s, "its end, stopped", over);
        all_gone(&mut s, d);
    }
    // One file in C.
    let hello = root.join("hello.c");
    mark(&mut s, &hello, 6, |_| {});
    s.dispatch(Command::Launch { name: "hello".into(), debug: true });
    stopped(&mut s, &hello, 6);
    assert_eq!([evaluate(&mut s, "tea.count"), evaluate(&mut s, "many[1]")], ["2", "2"]);
    assert!(evaluate(&mut s, "tea.name").ends_with(words.items));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("hello a b 3"));
    all_gone(&mut s, d);
}

fn debugs_tests(mut s: Session, root: &Path, d: &Path) {
    let (tests, price) = (root.join("tests/cart_test.cpp"), root.join("src/price.cpp"));
    mark(&mut s, &price, 4, |_| {});
    open(&mut s, &tests);
    s.dispatch(Command::DebugTests(RunScope::Line(3)));
    stopped(&mut s, &price, 4);
    shows(&mut s, "sum", "6");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug C++ Tests: Cart.Prices: 1 passed, 0 failed");
    s.clear_breakpoints();
    open(&mut s, &tests);
    s.dispatch(Command::DebugTests(RunScope::File));
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!((said(&s), test_marks(&s).iter().map(|m| m.1).collect::<String>()), ("Debug C++ Tests: tests/cart_test.cpp: 1 passed, 1 failed", "✓✗".into()));
    s.dispatch(Command::Launch { name: "ctest".into(), debug: true });
    assert_eq!(said(&s), "CTest starts the programs itself: debug a C++ Tests or CMake configuration");
    all_gone(&mut s, d);
}

#[test]
fn the_installed_lldb_debugs_c_and_cpp() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    lldb(&mut s, &root, "cpp");
    debugs_a_program(s, &root, d.path(), &Words { name: "\"tea\"", items: "\"a b\"", thrown: "Paused on an exception" });
}

#[test]
fn the_installed_lldb_debugs_cpp_tests() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    lldb(&mut s, &root, "cpp");
    debugs_tests(s, &root, d.path());
}

/// A program that crashes ends as it does without the debugger.
fn debugs_a_crash(s: &mut Session, root: &Path) {
    s.dispatch(Command::Launch { name: "crash".into(), debug: true });
    slow(s, "the crash", |s| s.state().debug_headline().is_some_and(|(t, _)| t.starts_with("Paused")) && at(s, &root.join("crash.c"), 6));
    go(s, DebugCommand::Resume);
    slow(s, "its end", over);
    assert!(["Exited with status 139", "SIGSEGV", "signal 11"].iter().any(|how| said(s).contains(how)), "{}", said(s));
}

/// Has the programs of `server`'s language debugged by GDB.
pub(super) fn gdb(s: &mut Session, root: &Path, server: &str) { provider(s, root, server, "debugger_name", "gdb".into()) }

#[cfg(target_os = "linux")]
#[test]
fn the_installed_gdb_debugs_c_and_cpp() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    gdb(&mut s, &root, "cpp");
    debugs_a_program(s, &root, d.path(), &Words { name: "\"tea\"", items: "\"a b\"", thrown: "Paused on an exception" });
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_ends_with_its_gdb() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    gdb(&mut s, &root, "cpp");
    debugs_a_crash(&mut s, &root);
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    // GDB is what started this project's program.
    let folder = d.path().canonicalize().unwrap().to_string_lossy().into_owned();
    let read = |pid: &str, what: &str| String::from_utf8_lossy(&std::fs::read(format!("/proc/{pid}/{what}")).unwrap_or_default()).into_owned();
    let gdb = std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|pid| read(pid, "cmdline").contains(&folder))
        .filter_map(|pid| read(&pid, "status").lines().find_map(|l| l.strip_prefix("PPid:")).map(|p| p.trim().to_owned()))
        .find(|parent| read(parent, "cmdline").contains("-i=dap")).expect("GDB's process").parse().unwrap();
    rustix::process::kill_process(rustix::process::Pid::from_raw(gdb).unwrap(), rustix::process::Signal::KILL).unwrap();
    slow(&mut s, "its end", over);
    all_gone(&mut s, d.path());
}

#[cfg(target_os = "linux")]
#[test]
fn the_installed_gdb_debugs_cpp_tests() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    gdb(&mut s, &root, "cpp");
    debugs_tests(s, &root, d.path());
}

#[test]
fn a_build_without_debug_information_is_said() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    lldb(&mut s, &root, "cpp");
    std::fs::write(root.join(crate::run_config::FILE), "[[configuration]]\nname = \"fast\"\nkind = \"cmake\"\ntarget = \"shop\"\ncmake_args = [\"-DCMAKE_BUILD_TYPE=Release\"]\nbuild_dir = \"fast\"\n").unwrap();
    s.dispatch(Command::Launch { name: "fast".into(), debug: true });
    slow(&mut s, "its end", over);
    let text = tab_text(&s);
    assert!(text.contains("has no debug information (CMAKE_BUILD_TYPE is Release)"), "{text}");
    s.dispatch(Command::Launch { name: "fast".into(), debug: false });
    slow(&mut s, "the program", |s| tab_text(s).contains("tea!") && !tab_text(s).contains("no debug information"));
}
