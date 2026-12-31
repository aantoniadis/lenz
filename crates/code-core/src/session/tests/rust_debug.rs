//! Rust's programs and tests under LLDB: Cargo builds and starts the program in its tab, where it waits for the debugger. In
//! the first tests a stand-in plays Cargo and another the adapter; the others, with `LENZ_RUST_TESTS=1`, run the installed Cargo
//! and the LLDBs that `LENZ_LLDB` names.

use super::*;
use super::{java_debug::{console, evaluate, go, mark, slow, stopped, tab_text, test_marks, value}, js_debug::{all_gone, programs}, js_tests::open, python_debug::{Debugpy, all_go, holds, over, stands_in}, run_debug::{at, lines, run_tabs, said, wait}, rust_tests::rust_project};
use crate::{run_config::rust::debug::runners, session::{DebugCommand, On, RunScope}};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

const RUN: &str = "[[configuration]]
name = \"web\"
kind = \"cargo\"
cwd = \"shop\"
package = \"web\"
args = [\"a b\", \"it's\", \"$HOME\", \"\"]
env = { TOKEN = \"secret\" }

[[configuration]]
name = \"all\"
kind = \"cargo-test\"
cwd = \"shop\"
package = \"store\"
";

pub(super) fn tool(root: &Path, name: &str, script: &str) {
    std::fs::write(root.join("tools").join(name), format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(root.join("tools").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A Cargo that builds until the file `built` says how that ended, and then starts the programs that the file `starts` names,
/// each under its runner.
pub(super) fn stands_for_cargo(root: &Path) {
    let at = root.display();
    tool(root, "cargo", &format!("echo '   Compiling web v0.1.0'
until [ -s '{at}/built' ]; do sleep 0.02; done
code=$(cat '{at}/built'); [ \"$code\" = 0 ] || exit \"$code\"
while [ $# -gt 0 ] && [ \"$1\" != -- ]; do shift; done
[ $# = 0 ] || shift
for program in $(cat '{at}/starts'); do ${} \"{at}/tools/$program\" \"$@\" || code=101; done
exit \"$code\"", runners()[0]));
}

/// The Rust project, whose Cargo builds until the file `built` says how that ended, and then starts the programs that the
/// file `starts` names, each under its runner. The adapter and its launcher are as [`stands_in`] says; the program `next`
/// notes its arguments and variables.
pub(super) fn debug_project(root: &Path) -> Session {
    let s = rust_project(root, &[(crate::run_config::FILE, RUN)]);
    let at = root.display();
    stands_in(root, &root.join("tools/lldb-dap"), "''", "--comm-file");
    stands_for_cargo(root);
    tool(root, "next", &format!("for a in \"$@\"; do echo \"$a\" >> '{at}/next'; done; env > '{at}/next-env'"));
    std::fs::write(root.join("starts"), "web").unwrap();
    s
}

/// Whether a line of `env` is one of the variables that give Cargo its runner.
fn names_a_runner(line: &str) -> bool { line.starts_with("CARGO_TARGET_") && line.split('=').next().is_some_and(|name| name.ends_with("_RUNNER")) }

pub(super) fn built(root: &Path, code: &str) { std::fs::write(root.join("built"), code).unwrap() }

/// Debugs `web` and waits until Cargo builds.
pub(super) fn debug(s: &mut Session, root: &Path) {
    let _ = ["built", "tab", "adapters"].map(|f| std::fs::remove_file(root.join(f)));
    s.dispatch(Command::Launch { name: "web".into(), debug: true });
    wait(s, "the build", |s| tab_text(s).contains("Compiling web"));
}

fn running(s: &mut Session) {
    wait(s, "the program", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
}

#[test]
fn a_held_program_starts_under_its_debugger() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    let lldb = Debugpy::serve(&root);
    debug(&mut s, &root);
    // The tab is there from the start, and shows the build.
    assert_eq!(run_tabs(&s).iter().map(|(_, label, running)| (label.as_str(), *running)).collect::<Vec<_>>(), [("Debug web", true)]);
    assert_eq!(s.state().debug_headline().unwrap().0, "Waiting for the build");
    assert_eq!(console(&s), ["Waiting for the build of web…"]);
    assert!(s.disabled(CommandId::StopLaunch).is_none() && s.disabled(CommandId::StepOver).is_some());
    assert!(lines(&root.join("adapters")).is_empty(), "no debugger before there is a program");
    let folder = std::fs::read_dir(&s.launches.dir.as_ref().unwrap().0).unwrap().next().unwrap().unwrap().path();
    assert_eq!(std::fs::metadata(&folder).unwrap().permissions().mode() & 0o777, 0o700);
    built(&root, "0");
    running(&mut s);
    let launch = lldb.asked("launch").remove(0);
    assert_eq!((&launch["program"], &launch["cwd"]), (&json!(root.join("tools/web")), &json!(root.join("shop"))));
    assert_eq!((&launch["runInTerminal"], &launch["console"], launch.to_string().contains("secret")), (&json!(true), &json!("integratedTerminal"), false));
    assert_eq!(launch["initCommands"][1], "lenz_rust");
    assert!(launch["initCommands"][0].as_str().unwrap().starts_with("command script import \"") && launch["initCommands"][0].as_str().unwrap().ends_with("/lenz_lldb.py\""));
    // The program became the launcher's, with its arguments whole and without what was for the script.
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 8);
    let program = root.join("tools/web").to_string_lossy().into_owned();
    assert_eq!(lines(&root.join("tab")), ["--comm-file", "/a b/it's", "--launch-target", &program, "a b", "it's", "$HOME", ""].map(str::to_owned));
    wait(&mut s, "its variables", |_| holds(&root, "tab-env", "TOKEN=secret"));
    assert!(!lines(&root.join("tab-env")).iter().any(|l| names_a_runner(l) || l.starts_with("TERM=xterm")));
    lldb.exits(3);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug web ended: Exited with status 101");
    all_gone(&mut s, &root);
}

#[test]
fn a_failed_build_ends_the_session() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    debug(&mut s, &root);
    built(&root, "101");
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug web ended: Exited with status 101");
    all_gone(&mut s, &root);
    // One for another computer runs none here.
    std::fs::write(root.join("starts"), "").unwrap();
    debug(&mut s, &root);
    built(&root, "0");
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug web ended: Exited with status 0 · Cargo started no program of this computer's own: is the project built for another target?");
    all_gone(&mut s, &root);
    assert!(lines(&root.join("adapters")).is_empty());
    std::fs::write(root.join("starts"), "web").unwrap();
    let lldb = Debugpy::serve(&root);
    debug(&mut s, &root);
    built(&root, "0");
    running(&mut s);
    lldb.exits(0);
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug web ended: Exited with status 0");
}

#[test]
fn stop_during_the_build_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    // While Cargo builds; while the program waits for a debugger that says nothing; and at once when it is the debugger's.
    for (at, adapters) in [("build", 0), ("wait", 1), ("start", 1)] {
        let lldb = (at == "start").then(|| Debugpy::serve(&root));
        debug(&mut s, &root);
        if at != "build" {
            built(&root, "0");
            wait(&mut s, "the adapter", |s| lines(&root.join("adapters")).len() == 1 && s.state().debug().unwrap().connection.is_some());
        }
        if let Some(lldb) = &lldb { wait(&mut s, "the program", |_| !lldb.asked("launch").is_empty() && !lines(&root.join("tab")).is_empty()) }
        s.dispatch(Command::StopLaunch(On::Focus));
        wait(&mut s, at, over);
        assert!(said(&s).starts_with("Debug web ended"), "{at}: {}", said(&s));
        built(&root, "0");
        all_gone(&mut s, &root);
        assert_eq!(lines(&root.join("adapters")).len(), adapters, "{at}");
        all_go(&mut s, &root);
    }
    // So does the end of Lenz's window.
    debug(&mut s, &root);
    built(&root, "0");
    wait(&mut s, "the adapter", |_| lines(&root.join("adapters")).len() == 1);
    let folder = s.launches.dir.as_ref().unwrap().0.clone();
    drop(s);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while folder.exists() || !programs(&root).is_empty() {
        assert!(std::time::Instant::now() < until, "{:?}", programs(&root));
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_second_program_runs_on() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    std::fs::write(root.join("starts"), "web next").unwrap();
    let lldb = Debugpy::serve(&root);
    debug(&mut s, &root);
    built(&root, "0");
    running(&mut s);
    lldb.exits(0);
    wait(&mut s, "its end", over);
    assert_eq!(lines(&root.join("next")), ["a b", "it's", "$HOME", ""]);
    let own: Vec<String> = lines(&root.join("next-env")).into_iter().filter(|l| names_a_runner(l)).collect();
    assert!(own.is_empty(), "{own:?}");
    assert_eq!(lines(&root.join("adapters")).len(), 1);
    assert_eq!(said(&s), "Debug web ended: Exited with status 0");
}

/// Cargo would go on with the next, as with a package's documentation tests.
#[test]
fn stop_starts_no_other_program() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    std::fs::write(root.join("starts"), "web next").unwrap();
    let _lldb = Debugpy::serve(&root);
    debug(&mut s, &root);
    built(&root, "0");
    running(&mut s);
    let folder = s.folder_of(s.state().debug().unwrap().id).unwrap();
    s.dispatch(Command::StopLaunch(On::Focus));
    // Cargo, whose program LLDB ends, may be faster than the end of its tab.
    assert!(!std::process::Command::new("/bin/sh").arg(folder.join("run")).arg(root.join("tools/next")).status().unwrap().success());
    wait(&mut s, "its end", over);
    all_gone(&mut s, &root);
    assert!(!root.join("next").exists(), "{:?}", lines(&root.join("next")));
}

#[test]
fn an_adapter_that_fails_ends_its_tab() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    // Gone before a word, refusing the program, and not there any more.
    for (at, why) in [("broken", "LLDB did not start: a library is missing"), ("refuses", "LLDB did not start: launch failed (LLDB): a library is missing"), ("gone", "LLDB did not start: No such file or directory (os error 2)")] {
        let _lldb = (at == "refuses").then(|| Debugpy::serve(&root));
        debug(&mut s, &root);
        if at == "gone" { std::fs::remove_file(root.join("tools/lldb-dap")).unwrap() } else { std::fs::write(root.join(at), "a library is missing").unwrap() }
        built(&root, "0");
        wait(&mut s, at, over);
        assert_eq!(said(&s), why);
        all_gone(&mut s, &root);
        let _ = std::fs::remove_file(root.join(at));
    }
    // Now it is said before a tab opens.
    let tabs = run_tabs(&s);
    s.dispatch(Command::Launch { name: "web".into(), debug: true });
    assert!(said(&s).contains("Debugging Rust needs LLDB 18 or newer: install the package lldb"), "{}", said(&s));
    assert_eq!(run_tabs(&s), tabs);
    all_gone(&mut s, &root);
}

#[test]
fn lldb_says_how() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    std::fs::remove_file(root.join("tools/lldb-dap")).unwrap();
    s.dispatch(Command::Launch { name: "web".into(), debug: true });
    assert_eq!(s.language_server_control().label, "How to install LLDB…", "{}", said(&s));
    let crate::actions::CatalogAction::Command(open) = s.action(CommandId::InstallMissing) else { panic!() };
    s.dispatch(open);
    settle(&mut s, |s| s.state().tools().is_some_and(|page| !page.looking));
    let page = s.state().tools().unwrap();
    assert_eq!((page.rows[page.at].tool.id, page.rows[page.at].group.name), ("lldb", "Rust"));
    assert!(page.detail.contains("install the package lldb"), "{}", page.detail);
}

#[test]
fn tests_are_held_too_one_program_at_a_time() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = debug_project(&root);
    let lldb = Debugpy::serve(&root);
    let at = s.state().current_source().unwrap().line_range(5).unwrap().start;
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
    s.dispatch(Command::DebugTests(RunScope::Caret));
    built(&root, "0");
    running(&mut s);
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 6);
    assert_eq!(lines(&root.join("tab"))[4..], ["--exact", "cart::tests::adds"]);
    lldb.exits(0);
    wait(&mut s, "its end", over);
    s.dispatch(Command::Launch { name: "all".into(), debug: true });
    assert!(said(&s).ends_with("Several test programs would run: choose one as Target to debug it"), "{}", said(&s));
    all_gone(&mut s, &root);
}

const CART: &str = "#[derive(Debug, Clone)]
pub enum Kind { Plain, Sized { width: u32, height: u32 } }
#[derive(Debug, Clone)]
pub struct Item { pub name: String, pub price: f64, pub kind: Kind }
#[derive(Debug, Default)]
pub struct Cart { items: Vec<Item> }
impl Cart {
    pub fn add(&mut self, item: Item) { self.items.push(item) }
    pub fn total(&self) -> f64 { self.items.iter().map(|i| i.price).sum() }
}
pub fn price(count: u64, each: u64) -> f64 {
    let sum = count * each;
    sum as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices() {
        let six = price(2, 3);
        assert_eq!(six, 6.0);
    }

    #[test]
    fn wrong() { assert_eq!(price(1, 1), 2.0) }
}
";
const MAIN: &str = "use shop_core::{Cart, Item, Kind, price};
use std::{collections::HashMap, sync::Arc};

fn main() {
    let name = String::from(\"tea\");
    let none: Option<String> = None;
    let stock = HashMap::from([(\"tea\".to_string(), 3u32)]);
    let shared = Arc::new(5); let (_byte, _less, _letter, _some) = (200u8, -3i8, 'x', Some(&none));
    let mut cart = Cart::default();
    cart.add(Item { name: name.clone(), price: 3.5, kind: Kind::Sized { width: 2, height: 3 } });
    let mut total = cart.total();
    println!(\"total {total} {none:?} {stock:?} {shared} {:?} {}\", std::env::args().nth(1), std::env::var(\"TOKEN\").unwrap_or_default());
    for i in 1..=5 {
        total += price(i, 2);
    }
    let upper = name.to_uppercase();
    println!(\"{upper} {total}\");
    let workers: Vec<_> = (1..=2).map(|n| std::thread::spawn(move || work(n))).collect();
    for w in workers { w.join().unwrap(); }
    match std::env::args().nth(2).as_deref() {
        Some(\"serve\") => { println!(\"serving\"); loop {
            std::thread::sleep(std::time::Duration::from_millis(20));
        } }
        #[cfg(target_arch = \"x86_64\")] Some(\"trap\") => unsafe { std::arch::asm!(\"int3\") },
        Some(\"ask\") => { let mut line = String::new(); std::io::stdin().read_line(&mut line).unwrap(); println!(\"read {}\", line.trim()); }
        Some(room) => panic!(\"no {room}\"),
        None => {}
    }
}

fn work(me: u64) {
    let twice = me * 2;
    println!(\"worker {me} {twice}\");
}
";

/// The project `shop` on the installed Cargo and the LLDB in the folder that `LENZ_LLDB` names (its `bin/lldb-dap`; with none
/// the one on `PATH`); `None` without `LENZ_RUST_TESTS=1`. Its folder's name has blanks and a quote, and it is opened by a link.
fn installed(dir: &Path, more: &[(&str, &str)]) -> Option<(Session, PathBuf)> {
    std::env::var_os("LENZ_RUST_TESTS")?;
    let (real, root) = (dir.canonicalize().unwrap().join("it's a shop"), dir.canonicalize().unwrap().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    let run = ["room", "serve", "ask", "trap"].map(|how| format!("[[configuration]]\nname = \"{how}\"\nkind = \"cargo\"\npackage = \"shop-app\"\nbin = \"shop-app\"\nargs = [\"a b\", \"{how}\"]\nenv = {{ TOKEN = \"secret\" }}\n")).join("\n")
        + "\n[[configuration]]\nname = \"demo\"\nkind = \"cargo\"\nexample = \"demo\"\n";
    let mut files = vec![(crate::run_config::FILE, run.as_str()), (".gitignore", "target\n"), ("Cargo.toml", "[workspace]\nmembers = [\"app\", \"core\"]\nresolver = \"3\"\n"),
        ("app/Cargo.toml", "[package]\nname = \"shop-app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[dependencies]\nshop-core = { path = \"../core\" }\n"), ("app/src/main.rs", MAIN), ("app/examples/demo.rs", "fn main() {\n    let n = 1;\n    println!(\"demo {n}\");\n}\n"),
        ("core/Cargo.toml", "[package]\nname = \"shop-core\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"), ("core/src/lib.rs", CART), ("core/tests/api.rs", "#[test]\nfn api() {\n    let none = shop_core::Cart::default().total();\n    assert_eq!(none, 0.0);\n}\n")];
    files.extend(more);
    let mut s = project_with(&root, &files, "app/src/main.rs");
    lldb(&mut s, &root, "rust-analyzer");
    Some((s, root))
}

/// Has the programs of `server`'s language debugged by the LLDB that `LENZ_LLDB` names.
pub(super) fn lldb(s: &mut Session, root: &Path, server: &str) {
    if let Some(lldb) = std::env::var_os("LENZ_LLDB").map(PathBuf::from) {
        // One that is unpacked and not installed finds neither its libraries nor its Python.
        let lib = lldb.join("lib");
        let python = std::fs::read_dir(&lib).unwrap().flatten().map(|e| e.path()).find(|p| p.join("site-packages").is_dir() || p.join("encodings").is_dir()).expect("its Python");
        let own = if python.join("encodings").is_dir() { ("PYTHONHOME", lldb.clone()) } else { ("PYTHONPATH", python.join("site-packages")) };
        super::test_runs::provider(s, root, server, "debugger", json!(lldb.join("bin/lldb-dap")));
        super::test_runs::provider_env(s, root, server, json!({"LD_LIBRARY_PATH": lib, (own.0): own.1}));
    }
}

fn step(s: &mut Session, step: debug_core::Step) { go(s, DebugCommand::Step(step)) }
fn title(s: &Session) -> String { s.state().debug_headline().map(|(title, _)| title).unwrap_or_default() }

/// Opens the local variables and evaluates each row's own expression: it gives the row's value. The expressions, and the rows
/// that have none.
fn rows_by_expression(s: &mut Session) -> (Vec<String>, Vec<String>) {
    let rows = |s: &Session| {
        let all = s.state().debug_pane();
        (0..all.len()).filter_map(|at| match &all[at] {
            PaneRow::Variable { depth, name, value, fold, key, source: VarSource::Scope, .. } if *depth > 0 && key.first().is_some_and(|scope| scope == "Locals") => Some((name.clone(), value.clone(), *fold, key.clone(), (s.state().debug().unwrap().with.expression)(&all, at))),
            _ => None,
        }).collect::<Vec<_>>()
    };
    while let Some(closed) = rows(s).into_iter().find(|r| r.2 == debug_core::Fold::Closed && r.3.len() < 6).map(|r| r.3) {
        go(s, DebugCommand::Toggle(closed.clone()));
        slow(s, "its rows", |s| !rows(s).iter().any(|r| r.2 == debug_core::Fold::Loading || r.3 == closed && r.2 == debug_core::Fold::Closed));
    }
    let (mut read, mut none, all) = (Vec::new(), Vec::new(), rows(s));
    let count = all.len();
    for (name, value, _, key, expression) in all {
        let Some(e) = expression else { none.push(key[1..].join(".")); continue };
        let answer = evaluate(s, &e);
        assert_eq!(answer, value, "{name}: {e}");
        read.push(e);
    }
    // Each evaluation has them read again.
    slow(s, "the rows again", |s| rows(s).len() == count);
    (read, none)
}

#[test]
fn the_installed_lldb_debugs_a_program() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path(), &[]) else { return };
    let (cart, main) = (root.join("core/src/lib.rs"), root.join("app/src/main.rs"));
    mark(&mut s, &cart, 12, |b| b.condition = Some("count == 4".into()));
    mark(&mut s, &cart, 13, |b| b.log_message = Some("sum {sum}".into()));
    mark(&mut s, &cart, 8, |_| {});
    mark(&mut s, &main, 12, |_| {});
    mark(&mut s, &main, 14, |b| b.hit_condition = Some("5".into()));
    mark(&mut s, &main, 16, |_| {});
    mark(&mut s, &main, 33, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: "room".into(), debug: true });
    stopped(&mut s, &cart, 8);
    let (read, _) = rows_by_expression(&mut s);
    assert!(s.state().debug_pane().iter().any(|r| matches!(r, PaneRow::Variable { name, value, kind: Some(kind), .. } if name == "self" && kind == "&Cart" && value == "{items:size=0}")));
    assert!(["self.items", "item.kind"].iter().all(|e| read.iter().any(|r| r == e)), "{read:?}");
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &main, 12);
    let shown = ["name", "none", "stock", "shared", "cart", "total"].map(|name| value(&s, name).unwrap_or_default());
    assert_eq!(shown, ["\"tea\"", "None", "size=1", "strong=1, weak=0", "{items:size=1}", "3.5"]);
    assert_eq!(["cart.items[0].price", "cart.items[0].kind", "total * 2.0", "name"].map(|e| evaluate(&mut s, e)), ["3.5", "Sized{width:2, height:3}", "7", "\"tea\""]);
    for more in ["cart.items.len()", "cart.items[0].price * 2.0"] { assert_eq!(evaluate(&mut s, more), "No calls, and no items in a calculation: in Rust LLDB reads cart.items[0].price and total * 2.0", "{more}") }
    evaluate(&mut s, "total = 10.5");
    slow(&mut s, "the changed number", |s| value(s, "total").as_deref() == Some("10.5"));
    let (read, none) = rows_by_expression(&mut s);
    let row = |name: &str| s.state().debug_pane().iter().find_map(|r| match r { PaneRow::Variable { name: n, value, kind, .. } if n == name => Some((crate::session::debug_text::shown_type(kind.as_deref(), value).unwrap_or_default().into_owned(), value.clone())), _ => None }).unwrap();
    for (name, kind, value) in [("_byte", "", "200"), ("_less", "", "-3"), ("_letter", "", "'x'"), ("name", "", "\"tea\""), ("total", "", "10.5"), ("none", "Option<String>", "None"), ("stock", "HashMap<String, u32>", "size=1"), ("shared", "Arc<i32>", "strong=1, weak=0"),
        ("cart", "Cart", "{items:size=1}"), ("items", "Vec<Item>", "size=1"), ("kind", "Kind", "Sized{width:2, height:3}"), ("_some", "Option<&Option<String>>", "Some(None)")] { assert_eq!(row(name), (kind.to_owned(), value.to_owned()), "{name}") }
    assert!(["cart.items[0].name[2]", "cart.items[0].price", "stock[0]", "total"].iter().all(|e| read.iter().any(|r| r == e)), "{read:?}");
    assert!(["stock.[0].1", "shared.data", "cart.items.[0].kind.width"].iter().all(|e| none.iter().any(|n| n == e)), "{none:?}");
    // The line has several places, and stops once.
    step(&mut s, debug_core::Step::Over);
    stopped(&mut s, &main, 13);
    assert_eq!(value(&s, "total").as_deref(), Some("10.5"));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &cart, 12);
    assert_eq!((value(&s, "count").as_deref(), value(&s, "each").as_deref()), (Some("4"), Some("2")));
    step(&mut s, debug_core::Step::Over);
    stopped(&mut s, &cart, 13);
    assert_eq!(value(&s, "sum").as_deref(), Some("8"));
    step(&mut s, debug_core::Step::Out);
    stopped(&mut s, &main, 14);
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "the fifth time", |s| at(s, &main, 14) && value(s, "i").as_deref() == Some("5"));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &main, 16);
    // The standard library is gone past.
    step(&mut s, debug_core::Step::Into);
    stopped(&mut s, &main, 17);
    assert_eq!(value(&s, "upper").as_deref(), Some("\"TEA\""));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &main, 33);
    assert_eq!((value(&s, "me").is_some(), title(&s)), (true, "Paused at a breakpoint".into()));
    s.clear_breakpoints();
    // Both threads may stop in one moment: the other is shown first.
    if !s.state().debug().unwrap().debugger.waiting().is_empty() { go(&mut s, DebugCommand::Resume) }
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "the panic", |s| title(s) == "Paused on an exception: panic");
    stopped(&mut s, &main, 26);
    assert_eq!(value(&s, "room").as_deref(), Some("\"room\""));
    let logged = console(&s);
    assert!(["sum 2", "sum 4", "sum 6", "sum 10"].iter().all(|l| logged.iter().any(|c| c.trim() == *l)) && !logged.iter().any(|l| ["lldb", "Attached", "-- Thread"].iter().any(|own| l.contains(own))), "{logged:?}");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    let text = tab_text(&s);
    assert!(text.contains(r#"total 10.5 None {"tea": 3} 5 Some("a b") secret"#) && text.contains("TEA 40.5") && text.contains("no room"), "{text}");
    assert_eq!(said(&s), "Debug room ended: Exited with status 101");
    all_gone(&mut s, d.path());
    // A panic that nothing waits for ends the program.
    s.set_stop_on_exceptions(false);
    s.dispatch(Command::Launch { name: "room".into(), debug: true });
    slow(&mut s, "its end", |s| over(s) && said(s) == "Debug room ended: Exited with status 101");
    all_gone(&mut s, d.path());
}

#[test]
fn the_installed_lldb_stops_at_any_time() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path(), &[]) else { return };
    let main = root.join("app/src/main.rs");
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    // The first pause is in the standard library: the project's own line is shown.
    go(&mut s, DebugCommand::Pause);
    stopped(&mut s, &main, 22);
    assert_eq!((title(&s), value(&s, "upper").as_deref()), ("Paused".into(), Some("\"TEA\"")));
    go(&mut s, DebugCommand::Resume);
    // A breakpoint of a program that runs.
    mark(&mut s, &main, 22, |_| {});
    slow(&mut s, "the breakpoint", |s| title(s) == "Paused at a breakpoint" && at(s, &main, 22));
    s.dispatch(Command::StopLaunch(On::Focus));
    slow(&mut s, "its end, stopped while paused", over);
    all_gone(&mut s, d.path());
    s.clear_breakpoints();
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    s.dispatch(Command::StopLaunch(On::Focus));
    slow(&mut s, "its end, stopped while running", over);
    all_gone(&mut s, d.path());
    // What the system sends when Lenz itself is ended is the program's, and no stop: a server would live on with its port.
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    let served = std::fs::read_dir("/proc").unwrap().flatten().map(|e| e.path()).find(|p| std::fs::read_link(p.join("exe")).is_ok_and(|exe| exe.ends_with("target/debug/shop-app") && exe.starts_with(d.path().canonicalize().unwrap()))).unwrap();
    let send = |signal: &str| assert!(std::process::Command::new("kill").arg(signal).arg(served.file_name().unwrap()).status().unwrap().success());
    // A client that hangs up: Rust ignores it.
    send("-PIPE");
    let since = std::time::Instant::now();
    slow(&mut s, "a moment", |s| title(s) != "Running" || since.elapsed() > Duration::from_millis(300));
    assert_eq!(title(&s), "Running");
    send("-HUP");
    slow(&mut s, "its end by the signal", over);
    all_gone(&mut s, d.path());
    // What is typed in the tab is the program's.
    s.dispatch(Command::Launch { name: "ask".into(), debug: true });
    slow(&mut s, "joined", |s| tab_text(s).contains("worker 2 4") && tab_text(s).contains("worker 1 2"));
    s.dispatch(Command::Terminal(crate::terminal::Command::Text("four words of mine".into())));
    s.dispatch(Command::Terminal(crate::terminal::Command::Key(crate::keymap::KeyPress::new("enter", false, false, false).unwrap())));
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("read four words of mine"), "{}", tab_text(&s));
    let demo = root.join("app/examples/demo.rs");
    mark(&mut s, &demo, 3, |_| {});
    s.dispatch(Command::Launch { name: "demo".into(), debug: true });
    stopped(&mut s, &demo, 3);
    assert_eq!(value(&s, "n").as_deref(), Some("1"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    all_gone(&mut s, d.path());
}

#[test]
fn the_installed_lldb_debugs_tests() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path(), &[]) else { return };
    let (cart, api) = (root.join("core/src/lib.rs"), root.join("core/tests/api.rs"));
    mark(&mut s, &cart, 23, |_| {});
    s.dispatch(Command::DebugTests(RunScope::Line(20)));
    stopped(&mut s, &cart, 23);
    assert_eq!(value(&s, "six").as_deref(), Some("6"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug cargo test: tests::prices: 1 passed, 0 failed");
    // The whole file: a failed assertion is a panic.
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::DebugTests(RunScope::File));
    // Two threads, each at its own stop: the breakpoint, and the panic that the assertion is.
    let mut seen = Vec::new();
    for _ in 0..2 {
        let next = |s: &Session| [23, 27].into_iter().find(|&l| !seen.contains(&l) && at(s, &cart, l) && title(s).starts_with(if l == 23 { "Paused at a breakpoint" } else { "Paused on an exception" }));
        slow(&mut s, "a stop", |s| next(s).is_some());
        let line = next(&s).unwrap();
        seen.push(line);
        go(&mut s, DebugCommand::Resume);
    }
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!((said(&s), test_marks(&s).iter().map(|m| m.1).collect::<String>()), ("Debug cargo test: src/lib.rs: 1 passed, 1 failed", "✗✓✗".into()));
    mark(&mut s, &api, 4, |_| {});
    s.dispatch(Command::DebugTests(RunScope::File));
    stopped(&mut s, &api, 4);
    // What `sum` makes of nothing.
    assert_eq!(value(&s, "none").as_deref(), Some("-0"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    open(&mut s, &api);
    assert_eq!(test_marks(&s).iter().map(|m| m.1).collect::<String>(), "✓");
    all_gone(&mut s, d.path());
}

/// What only a race would show: a breakpoint set while the program passes its line, and two threads that stop in one moment.
#[test]
fn the_installed_lldb_loses_no_stop() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path(), &[]) else { return };
    let main = root.join("app/src/main.rs");
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    for i in 0..60 {
        std::thread::sleep(Duration::from_micros(i * 337 % 20_000));
        mark(&mut s, &main, 22, |_| {});
        slow(&mut s, "the stop", |s| title(s).starts_with("Paused"));
        assert_eq!(title(&s), "Paused at a breakpoint", "round {i}");
        s.clear_breakpoints();
        go(&mut s, DebugCommand::Resume);
    }
    s.dispatch(Command::StopLaunch(On::Focus));
    slow(&mut s, "its end", over);
    mark(&mut s, &main, 33, |_| {});
    for i in 0..10 {
        s.dispatch(Command::Launch { name: "ask".into(), debug: true });
        let mut seen: Vec<String> = Vec::new();
        for _ in 0..2 {
            slow(&mut s, "a thread's stop", |s| at(s, &main, 33) && value(s, "me").is_some_and(|me| !seen.contains(&me)));
            seen.push(value(&s, "me").unwrap());
            go(&mut s, DebugCommand::Resume);
        }
        slow(&mut s, "both threads", |s| tab_text(s).contains("worker 1 2") && tab_text(s).contains("worker 2 4"));
        assert_eq!(title(&s), "Running", "round {i}");
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(&mut s, "its end", over);
    }
    s.clear_breakpoints();
    if cfg!(not(target_arch = "x86_64")) { return }
    // A trap of the program's own is a stop.
    s.dispatch(Command::Launch { name: "trap".into(), debug: true });
    slow(&mut s, "the trap", |s| title(s) == "Paused on an exception: signal SIGTRAP" && at(s, &main, 24));
    // Lenz's window closes.
    let left = d.path();
    assert!(!programs(left).is_empty());
    drop(s);
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while !programs(left).is_empty() { assert!(std::time::Instant::now() < until, "{:?}", programs(left)); std::thread::sleep(Duration::from_millis(20)); }
}

const COPIED: &str = "use std::{sync::{Arc, Barrier, atomic::{AtomicU32, Ordering::SeqCst}}, thread};
#[inline(always)]
fn price(count: u64) -> u64 {
    std::hint::black_box(count) * 3
}
fn main() {
    let (a, b) = (price(1), price(2));
    println!(\"{a} {b}\");
    let (come, meet) = (Arc::new(AtomicU32::new(0)), Arc::new(Barrier::new(2)));
    let all: Vec<_> = (0..2).map(|n| { let (come, meet) = (come.clone(), meet.clone()); thread::spawn(move || work(n, &come, &meet)) }).collect();
    for one in all { one.join().unwrap() }
    println!(\"met\");
}
fn work(n: u32, come: &AtomicU32, meet: &Barrier) {
    come.fetch_add(1, SeqCst);
    while come.load(SeqCst) < 2 {}
    let twice = n * 2;
    meet.wait();
    println!(\"{twice}\");
}
";

/// A function that the compiler copied into its callers stops in each. Two threads stop at one line, and a step of the
/// first needs the second to go on: that one's stop is no more.
#[test]
fn the_installed_lldb_stops_once_for_each_reason() {
    let d = tempfile::tempdir().unwrap();
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n");
    let (copied, solo) = (package("copied"), package("solo"));
    let documented = "/// ```\n/// std::fs::write(std::env::var(\"SEEN\").unwrap(), \"x\").unwrap();\n/// ```\npub fn one() -> u32 {\n    1\n}\n#[test]\nfn is_one() {\n    let n = one();\n    assert_eq!(n, 1);\n}\n";
    let Some((mut s, root)) = installed(d.path(), &[("copied/Cargo.toml", &copied), ("copied/src/main.rs", COPIED), ("solo/Cargo.toml", &solo), ("solo/src/lib.rs", documented)]) else { return };
    let seen = d.path().join("seen");
    std::fs::write(root.join(crate::run_config::FILE), format!("[[configuration]]\nname = \"copied\"\nkind = \"cargo\"\ncwd = \"copied\"\n\n[[configuration]]\nname = \"solo\"\nkind = \"cargo-test\"\ncwd = \"solo\"\nenv = {{ SEEN = \"{}\" }}\n", seen.display())).unwrap();
    let main = root.join("copied/src/main.rs");
    for line in [4, 17] { mark(&mut s, &main, line, |_| {}) }
    let waiting = |s: &Session| s.state().debug().unwrap().debugger.waiting().len();
    // The threads nearly always come in one moment.
    let both = (0..5).any(|_| {
        s.dispatch(Command::Launch { name: "copied".into(), debug: true });
        for count in ["1", "2"] {
            slow(&mut s, "a copy's stop", |s| at(s, &main, 4) && value(s, "count").as_deref() == Some(count));
            go(&mut s, DebugCommand::Resume);
        }
        stopped(&mut s, &main, 17);
        let since = std::time::Instant::now();
        slow(&mut s, "the other thread", |s| waiting(s) == 1 || since.elapsed() > Duration::from_millis(200));
        if waiting(&s) == 1 { return true }
        s.dispatch(Command::StopLaunch(On::Focus));
        slow(&mut s, "its end", over);
        false
    });
    assert!(both);
    for line in [18, 19] {
        step(&mut s, debug_core::Step::Over);
        stopped(&mut s, &main, line);
    }
    // The other one went on, and nothing stopped it since.
    slow(&mut s, "the other's end of waiting", |s| waiting(s) == 0);
    assert_eq!(title(&s), "Paused after a step");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    assert!(tab_text(&s).contains("met"), "{}", tab_text(&s));
    all_gone(&mut s, d.path());
    // Stop ends Cargo too, before the documentation's tests.
    let lib = root.join("solo/src/lib.rs");
    mark(&mut s, &lib, 10, |_| {});
    s.dispatch(Command::Launch { name: "solo".into(), debug: true });
    stopped(&mut s, &lib, 10);
    s.dispatch(Command::StopLaunch(On::Focus));
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    all_gone(&mut s, d.path());
    assert!(!seen.exists());
}

/// Needs tokio, from Cargo's store or the internet.
#[test]
fn the_installed_lldb_debugs_an_async_test() {
    let d = tempfile::tempdir().unwrap();
    let text = "#[tokio::test]\nasync fn waits() {\n    let one = 1;\n    tokio::task::yield_now().await;\n    let two = one + 1;\n    assert_eq!(two, 2);\n}\n";
    let more = [("wait/Cargo.toml", "[package]\nname = \"wait\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n[dev-dependencies]\ntokio = { version = \"1\", features = [\"macros\", \"rt\"] }\n"), ("wait/src/lib.rs", ""), ("wait/tests/wait.rs", text)];
    let Some((mut s, root)) = installed(d.path(), &more) else { return };
    let file = root.join("wait/tests/wait.rs");
    // Not on the last line: tokio gives that one to its own start as well.
    mark(&mut s, &file, 5, |_| {});
    s.dispatch(Command::DebugTests(RunScope::Line(1)));
    stopped(&mut s, &file, 5);
    step(&mut s, debug_core::Step::Over);
    stopped(&mut s, &file, 6);
    assert_eq!((value(&s, "one").as_deref(), value(&s, "two").as_deref()), (Some("1"), Some("2")));
    let names: Vec<_> = s.state().debug_pane().iter().filter_map(|r| match r { PaneRow::Variable { name, .. } => Some(name.clone()), _ => None }).collect();
    assert!(!names.iter().any(|n| n.starts_with(['(', '_'])), "the compiler's own: {names:?}");
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug cargo test: waits: 1 passed, 0 failed");
    all_gone(&mut s, d.path());
}

#[cfg(target_os = "linux")]
#[test]
fn the_installed_gdb_debugs_a_program_and_tests() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path(), &[]) else { return };
    super::test_runs::provider(&mut s, &root, "rust-analyzer", "debugger", serde_json::Value::Null);
    super::cpp_debug::gdb(&mut s, &root, "rust-analyzer");
    let (cart, main) = (root.join("core/src/lib.rs"), root.join("app/src/main.rs"));
    mark(&mut s, &cart, 12, |b| b.condition = Some("count == 4".into()));
    mark(&mut s, &main, 12, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: "room".into(), debug: true });
    stopped(&mut s, &main, 12);
    let shown = ["name", "total", "cart", "none"].map(|name| value(&s, name).unwrap_or_default());
    assert_eq!(shown, ["\"tea\"", "3.5", "{…}", "{…}"]);
    let (read, _) = rows_by_expression(&mut s);
    assert!(["cart.items", "total"].iter().all(|e| read.iter().any(|r| r == e)), "{read:?}");
    assert_eq!(["total * 2.0", "cart.items[0]"].map(|e| evaluate(&mut s, e)), ["7", "In Rust GDB reads fields and variables, and no item of a list by its index"]);
    evaluate(&mut s, "total = 10.5");
    slow(&mut s, "the changed number", |s| value(s, "total").as_deref() == Some("10.5"));
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &cart, 12);
    step(&mut s, debug_core::Step::Over);
    stopped(&mut s, &cart, 13);
    slow(&mut s, "the sum", |s| value(s, "sum").as_deref() == Some("8"));
    s.clear_breakpoints();
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "the panic", |s| title(s) == "Paused on an exception: panic");
    stopped(&mut s, &main, 26);
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    let text = tab_text(&s);
    assert!(text.contains(r#"total 10.5 None {"tea": 3} 5 Some("a b") secret"#) && text.contains("no room"), "{text}");
    assert_eq!(said(&s), "Debug room ended: Exited with status 101");
    assert!(!console(&s).iter().any(|l| ["Breakpoint", "[New", "No symbol", "No source"].iter().any(|own| l.contains(own))), "{:?}", console(&s));
    all_gone(&mut s, d.path());
    s.dispatch(Command::Launch { name: "serve".into(), debug: true });
    slow(&mut s, "serving", |s| tab_text(s).contains("serving"));
    s.dispatch(Command::StopLaunch(On::Focus));
    slow(&mut s, "its end, stopped", over);
    all_gone(&mut s, d.path());
    mark(&mut s, &cart, 23, |_| {});
    s.dispatch(Command::DebugTests(RunScope::Line(20)));
    stopped(&mut s, &cart, 23);
    slow(&mut s, "six", |s| value(s, "six").as_deref() == Some("6"));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", |s| over(s) && !s.state().test_results().running());
    assert_eq!(said(&s), "Debug cargo test: tests::prices: 1 passed, 0 failed");
    all_gone(&mut s, d.path());
}
