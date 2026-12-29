//! Blood's programs and tests: which command each button starts, what of it the marks show, and its programs under LLDB. In
//! the first tests stand-ins play Blood and the adapter; the others run the `blood` that `LENZ_BLOOD_TESTS` names and the
//! LLDB in the folder that `LENZ_LLDB` names.

use super::*;
use super::test_runs::tests_ended;
use super::{java_debug::{console, evaluate, go, mark, slow, stopped, tab_text, value}, js_debug::all_gone, js_tests::open, python_debug::{Debugpy, over, stands_in}, run_debug::{lines, said, wait}, rust_debug::tool, test_runs::{provider, provider_env}};
use crate::session::DebugCommand;
use serde_json::json;

const CART: &str = "namespace shop.cart

pub struct Item { name: str, price: i64 }

pub fn total(items: [Item]) -> i64 {
  let sum = 0i64
  for item in items {
    sum = sum + item.price
  }
  sum
}

test \"adds prices\" {
  assert total([Item { name: \"tea\", price: 3 }, Item { name: \"cup\", price: 4 }]) == 7
}

test \"is \\\"wrong\\\"\" {
  assert total([Item { name: \"tea\", price: 3 }]) == 4
}

@skip(\"later\")
test \"waits\" { assert false }
";

const MAIN: &str = "namespace shop

pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
  let items = [shop.cart.Item { name: \"tea\", price: 3 }, shop.cart.Item { name: \"milk\", price: 4 }]
  let small = 200u8
  let whole = shop.cart.total(items)
  std.sys.Stdio.write_out(\"total ${whole} ${small}\\n\")?
  let empty: [u64] = []
  if whole == 7 { std.sys.Stdio.write_out(\"${empty[3]}\\n\")? }
}
";

const RUN: &str = "[[configuration]]
name = \"shop\"
kind = \"blood\"
cwd = \"shop\"
entry = \"shop.main\"
args = [\"a b\", \"it's\", \"$HOME\", \"\"]
blood_args = [\"--release\"]
env = { TOKEN = \"secret\" }
";

/// The package `shop`, with a `blood` in `tools` that notes its folder and arguments in `ran`. A run of tests writes what the
/// file `out` holds; a build waits until the file `built` says how it ended, and writes a program that is `lldb-dap`'s stand-in.
pub(super) fn blood_project(root: &Path) -> Session {
    std::fs::create_dir_all(root.join("tools")).unwrap();
    let at = root.display();
    stands_in(root, &root.join("tools/lldb-dap"), "''", "--comm-file");
    tool(root, "blood", &format!("echo \"${{PWD##*/}}\" >> '{at}/ran'; for a in \"$@\"; do echo \"$a\" >> '{at}/ran'; done
case \"$*\" in
*--last) echo 'FAIL shop.cart.is \"wrong\"' ;;
*--json) [ ! -e '{at}/out' ] || cat '{at}/out'; exit 1 ;;
build*) echo 'Compiling shop'; until [ -s '{at}/built' ]; do sleep 0.02; done
  while [ \"$1\" != -o ]; do shift; done; printf '#!/bin/sh\\n' > \"$2\"; chmod +x \"$2\"; exit \"$(cat '{at}/built')\" ;;
esac"));
    let mut s = project_with(root, &[("x.rs", "fn x() {}\n"), (".gitignore", "tools\n"), (crate::run_config::FILE, RUN), ("shop/package.blood", "Package {\n  name: \"shop\"\n  version: \"0.1.0\"\n  entry: \"shop.main\"\n}\n"),
        ("shop/main.blood", MAIN), ("shop/src/cart.blood", CART), ("shop/src/torn.blood", "namespace shop.torn\n\ntest \"x {\n"), ("shop/README.md", "# Shop\n")], "x.rs");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    provider_env(&mut s, root, "blood", json!({"PATH": path}));
    open(&mut s, &root.join("shop/src/cart.blood"));
    s
}

pub(super) fn debug(s: &mut Session, root: &Path) {
    let _ = ["built", "tab", "adapters"].map(|f| std::fs::remove_file(root.join(f)));
    s.dispatch(Command::Launch { name: "shop".into(), debug: true });
    wait(s, "the build", |s| tab_text(s).contains("Compiling shop"));
}

fn ran(s: &mut Session, root: &Path, command: Command) -> String {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, tests_ended);
    lines(&root.join("ran")).join(" ")
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

fn failures(s: &Session) -> Vec<(String, Option<String>)> {
    s.state().test_results().failures().map(|(_, e)| (e.name.clone(), e.message.clone())).collect()
}

#[test]
fn the_buttons_run_blood_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = blood_project(&root);
    assert_eq!(marks(&s), [(12, '▶'), (16, '▶'), (21, '▶')]);
    let done = |stop: &str, detail: &str| json!({"stop": stop, "detail": detail});
    std::fs::write(root.join("out"), json!({"choices": [{"name": "shop.cart.adds prices", "refusal": "", "observation": done("Complete", "")},
        {"name": "shop.cart.is \"wrong\"", "refusal": "", "observation": done("Failed", "blood failure: assert failed in shop:shop.cart.is \"wrong\" (src/cart.blood:17)\n3 != 4\n")}],
        "exclusions": [{"name": "shop.cart.waits", "why": "later"}], "refusals": []}).to_string()).unwrap();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), "shop test src/cart.blood --json shop test --last");
    assert_eq!(marks(&s), [(12, '✓'), (16, '✗'), (21, '○')]);
    assert!(s.state().messages.iter().any(|m| m == "blood test: src/cart.blood: 1 passed, 1 failed, 1 skipped"), "{:?}", s.state().messages);
    assert_eq!(failures(&s), [("shop.cart.is \"wrong\"".to_owned(), Some("assert failed: 3 != 4".to_owned()))]);
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    assert!(tab_text(&s).contains("FAIL shop.cart.is"), "{}", tab_text(&s));
    // What failed runs again by its name.
    let one = "shop test src/cart.blood -k shop.cart.is \"wrong\" --exact --json shop test --last";
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), one);
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(16))), one);
    // Its debugger has nothing to hold.
    s.dispatch(Command::DebugTests(RunScope::Line(16)));
    assert!(said(&s).contains("Lenz does not debug Blood's tests"), "{:?}", s.state().messages);
    // A folder's run names the files that hold tests, and one that may: what Blood does not know as a test it calls a failure.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("shop".into()), top: None }));
    let all = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    // Files come as the project's listing found them.
    assert!(["shop test src/cart.blood src/torn.blood --json shop test --last", "shop test src/torn.blood src/cart.blood --json shop test --last"].contains(&&*all), "{all}");
    assert_eq!(s.state().messages.last().map(String::as_str), Some("blood test: shop (3 files): 1 passed, 1 failed, 1 skipped"));
    // A file without a test says so.
    open(&mut s, &root.join("shop/main.blood"));
    assert_eq!((marks(&s), s.disabled(CommandId::RunTestsInFile)), (vec![], Some("No tests in this file")));
}

#[test]
fn a_blood_test_goes_into_the_open_file() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = blood_project(&root);
    s.enable_text_input_for_test();
    let text = |s: &Session| { let doc = s.state().current_source().unwrap(); doc.range(0..doc.len_bytes()).unwrap().into_owned() };
    for (file, before) in [("shop/src/cart.blood", CART), ("shop/main.blood", MAIN)] {
        open(&mut s, &root.join(file));
        settle(&mut s, |s| s.state().active().unwrap().tests.is_some());
        s.dispatch(Command::CreateTest);
        assert_eq!(said(&s), format!("Added a test to {file}. Undo takes it back"));
        assert_eq!(text(&s), format!("{before}\ntest \"\" {{\n}}\n"));
    }
    open(&mut s, &root.join("shop/package.blood"));
    settle(&mut s, |s| s.state().active().unwrap().tests.is_some());
    s.dispatch(Command::CreateTest);
    assert_eq!(said(&s), "Create Test: Tests stand in the package's sources, not in this file");
}

#[test]
fn a_blood_program_is_built_and_debugged() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = blood_project(&root);
    let lldb = Debugpy::serve(&root);
    debug(&mut s, &root);
    assert_eq!(s.state().debug_headline().unwrap().0, "Waiting for the build");
    let asked = lines(&root.join("ran"));
    assert_eq!(asked[..asked.len() - 1], ["shop", "build", "--dev", "--symbols", "shop.main", "-o"]);
    let program = asked.last().unwrap().clone();
    std::fs::write(root.join("built"), "0").unwrap();
    wait(&mut s, "the program", |s| s.state().debug().is_some_and(|d| *d.debugger.status() == debug_core::Status::Running));
    let launch = lldb.asked("launch").remove(0);
    assert_eq!((&launch["program"], &launch["cwd"], launch.to_string().contains("secret")), (&json!(program), &json!(root.join("shop")), false));
    wait(&mut s, "its arguments", |_| lines(&root.join("tab")).len() == 8);
    assert_eq!(lines(&root.join("tab"))[3..], [&program, "a b", "it's", "$HOME", ""].map(str::to_owned));
    lldb.exits(3);
    wait(&mut s, "its end", over);
    all_gone(&mut s, &root);
    // A build that fails starts no debugger.
    debug(&mut s, &root);
    std::fs::write(root.join("built"), "1").unwrap();
    wait(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug shop ended: Exited with status 1");
    assert!(lines(&root.join("adapters")).is_empty());
    all_gone(&mut s, &root);
}

/// The package on the real Blood, with a home of its own, and a workspace around it. Its folder's name has blanks and a
/// quote.
fn installed(dir: &Path) -> Option<(Session, PathBuf)> {
    let blood = PathBuf::from(std::env::var_os("LENZ_BLOOD_TESTS")?);
    let root = dir.canonicalize().unwrap().join("it's a shop");
    std::fs::create_dir_all(dir.join("home")).unwrap();
    let mut s = project_with(&root, &[(crate::run_config::FILE, &RUN.replace("kind = \"blood\"\ncwd = \"shop\"", "kind = \"blood\"")), ("workspace.blood", "Workspace {\n  members: [\"shop\"]\n}\n"),
        ("shop/package.blood", "Package {\n  name: \"shop\"\n  version: \"0.1.0\"\n  entry: \"shop.main\"\n}\n"), ("shop/main.blood", MAIN), ("shop/src/cart.blood", CART), ("shop/broken.blood", "")], "shop/main.blood");
    let mut env = json!({"PATH": format!("{}:/usr/bin:/bin", blood.parent().unwrap().display()), "HOME": dir.join("home")});
    if let Some(lldb) = std::env::var_os("LENZ_LLDB").map(PathBuf::from) {
        env["LD_LIBRARY_PATH"] = json!(lldb.join("lib"));
        let python = std::fs::read_dir(lldb.join("lib")).unwrap().flatten().map(|e| e.path().join("site-packages")).find(|p| p.is_dir());
        if let Some(python) = python { env["PYTHONPATH"] = json!(python) }
        provider(&mut s, &root, "blood", "debugger", json!(lldb.join("bin/lldb-dap")));
    }
    provider(&mut s, &root, "blood", "executable", json!(blood));
    provider_env(&mut s, &root, "blood", env);
    Some((s, root))
}

#[test]
fn the_installed_blood_runs_and_tests() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    s.dispatch(Command::Launch { name: "shop".into(), debug: false });
    slow(&mut s, "its end", |s| tab_text(s).contains("backtrace"));
    assert!(tab_text(&s).contains("total 7 200") && tab_text(&s).contains("bounds_check"), "{}", tab_text(&s));
    let cart = root.join("shop/src/cart.blood");
    open(&mut s, &cart);
    let run = |s: &mut Session, command: Command| { s.dispatch(command); slow(s, "the results", |s| !s.state().test_results().running()); (marks(s), failures(s)) };
    let wrong = ("shop.cart.is \"wrong\"".to_owned(), Some("assert failed: 3 != 4".to_owned()));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(12))), (vec![(12, '✓'), (16, '▶'), (21, '▶')], vec![]));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), (vec![(12, '✓'), (16, '✗'), (21, '○')], vec![wrong.clone()]));
    assert!(tab_text(&s).contains("3 != 4"), "{}", tab_text(&s));
    assert_eq!(run(&mut s, Command::RerunTests { failed: true }).1, std::slice::from_ref(&wrong));
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("shop".into()), top: None }));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Explorer)).1, [wrong], "neither the package's file nor an empty one");
    // What is found in the project, and a file that Blood cannot read.
    std::fs::write(root.join("shop/broken.blood"), "namespace shop.broken\n\ntest \"x\" {\n  let = 1\n}\n").unwrap();
    s.dispatch(Command::Launch { name: "blood test".into(), debug: false });
    slow(&mut s, "the results", |s| !s.state().test_results().running());
    assert_eq!(failures(&s)[0].0, "shop/broken.blood: did not load");
}

#[test]
fn the_installed_blood_answers_the_editor() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()) else { return };
    let cart = root.join("shop/src/cart.blood");
    let line = MAIN.lines().position(|l| l.contains("cart.total")).unwrap();
    let at = MAIN.match_indices('\n').nth(line - 1).unwrap().0 + 1 + MAIN.lines().nth(line).unwrap().find("total").unwrap() + 2;
    s.set_folder_trust(root.clone(), true, false);
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
    s.dispatch(Command::Definition { peek: false });
    slow(&mut s, "the definition", |s| s.state().current_source().is_some_and(|d| d.source() == cart));
    // Quick documentation, the file's symbols, and what is wrong as it is typed.
    // (0.0.25 documents declarations, and says nothing of a local.)
    let total = CART.find("total").unwrap() + 1;
    s.dispatch(Command::Select(Selection { anchor: total, head: total }));
    slow(&mut s, "the server", |s| s.state().provider().is_some_and(|v| v.status == crate::semantics::Status::Ready));
    s.dispatch(Command::Documentation);
    slow(&mut s, "the documentation", |s| s.state().documentation().is_some());
    assert!(s.state().documentation().unwrap().preview.doc.text.contains("pub fn total(items: [Item]) -> i64"), "{}", s.state().documentation().unwrap().preview.doc.text);
    s.dispatch(Command::FileSymbols);
    slow(&mut s, "the symbols", |s| s.state().results().is_some_and(|r| r.done()));
    let names: Vec<String> = s.state().results().unwrap().hits().iter().map(|h| h.text.to_string()).collect();
    assert!(["Item", "total"].iter().all(|n| names.iter().any(|h| h == n)), "{names:?}");
    let tab = s.state().active().unwrap().id();
    let price = CART.find("item.price").unwrap();
    s.dispatch(Command::Select(Selection { anchor: price, head: price + 10 }));
    s.enable_text_input_for_test();
    s.dispatch(Command::InsertText { text: "\"x\"".into(), kind: crate::text::EditKind::Paste });
    slow(&mut s, "the problem", |s| s.state().diagnostics(tab).is_some_and(|d| !d.items.is_empty()));
    let found: Vec<_> = s.state().diagnostics(tab).unwrap().items.iter().map(|p| (p.range.clone(), p.message.clone())).collect();
    assert!(found.iter().any(|(range, _)| range.start >= CART.find("sum = sum").unwrap() && range.end <= price + 3), "{found:?}");
}

#[test]
fn the_installed_lldb_debugs_blood() {
    let d = tempfile::tempdir().unwrap();
    let Some((mut s, root)) = installed(d.path()).filter(|_| std::env::var_os("LENZ_LLDB").is_some()) else { return };
    let (cart, main) = (root.join("shop/src/cart.blood"), root.join("shop/main.blood"));
    mark(&mut s, &cart, 10, |_| {});
    mark(&mut s, &main, 7, |_| {});
    s.set_stop_on_exceptions(true);
    s.dispatch(Command::Launch { name: "shop".into(), debug: true });
    stopped(&mut s, &cart, 10);
    assert_eq!(value(&s, "sum").as_deref(), Some("7"));
    go(&mut s, DebugCommand::Step(debug_core::Step::Out));
    stopped(&mut s, &main, 6);
    go(&mut s, DebugCommand::Resume);
    stopped(&mut s, &main, 7);
    assert_eq!((value(&s, "whole").as_deref(), value(&s, "small").as_deref()), (Some("7"), Some("200")));
    for (e, value) in [("items[1].price", "4"), ("items[0].name", "(unknown to LLDB)"), ("whole * 2", "14"), ("total()", "No calls, and no items in a calculation: in Blood LLDB reads items[0].price and total * 2")] { assert_eq!(evaluate(&mut s, e), value, "{e}") }
    // Neither the standard library's own steps nor its files are shown.
    go(&mut s, DebugCommand::Step(debug_core::Step::Into));
    stopped(&mut s, &main, 8);
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "the trap", |s| s.state().debug_headline().is_some_and(|(title, _)| title == "Paused on an exception: trap"));
    stopped(&mut s, &main, 9);
    assert!(!console(&s).iter().any(|l| l.contains("lldb") || l.contains("stop reason")), "{:?}", console(&s));
    go(&mut s, DebugCommand::Resume);
    slow(&mut s, "its end", over);
    assert_eq!(said(&s), "Debug shop ended: Exited with status 101");
    assert!(tab_text(&s).contains("total 7 200"));
    all_gone(&mut s, d.path());
}

#[test]
fn debugging_a_blood_test_is_greyed_with_its_reason() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = blood_project(&root);
    let at = CART.find("test \"adds prices\"").unwrap();
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
    assert_eq!(s.disabled(CommandId::RunTestAtCaret), None);
    assert_eq!(s.disabled(CommandId::DebugTestAtCaret), Some("Lenz does not debug Blood's tests: Blood builds and starts their program itself"));
    assert!(s.caret_test_tooltip().is_some_and(|t| t.starts_with("Run “") && !t.contains("right-click")), "{:?}", s.caret_test_tooltip());
}
