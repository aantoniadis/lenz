//! Rust's tests run from the editor: which command each button starts, and what of it the marks show.

use super::*;
use super::test_runs::tests_ended;
use crate::terminal::Panel;

const CART: &str = "pub fn total() {}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {}

    #[test]
    fn adds_two() {}

    #[rstest]
    #[case(1)]
    fn cases(#[case] n: u8) {}
}
";
const API: &str = "mod common;

#[test]
fn pays() {}

mod tests {
    #[test]
    fn adds() {}
}
";

/// A workspace of two packages in the folder `shop`, with a stand-in `cargo` that notes its folder and arguments in `ran`,
/// prints what the file `out` holds and ends as a failed run does.
pub(super) fn rust_project(root: &Path, more: &[(&str, &str)]) -> Session {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join("tools")).unwrap();
    std::fs::write(root.join("tools/cargo"), format!("#!/bin/sh\necho \"${{PWD##*/}}\" >> '{0}/ran'\nfor a in \"$@\"; do echo \"$a\" >> '{0}/ran'; done\n[ ! -e '{0}/out' ] || cat '{0}/out'\nexit 101\n", root.display())).unwrap();
    std::fs::set_permissions(root.join("tools/cargo"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut files = vec![("x.rs", "fn x() {}\n"), (".gitignore", "tools\n"), ("shop/Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
        ("shop/crates/store/Cargo.toml", "[package]\nname = \"store\"\n"), ("shop/crates/store/src/lib.rs", "pub mod cart;\nmod tax;\n"), ("shop/crates/store/src/cart.rs", CART), ("shop/crates/store/src/tax.rs", CART),
        ("shop/crates/store/tests/api.rs", API), ("shop/crates/store/tests/common/mod.rs", "#[test]\nfn shared() {}\n"),
        ("shop/crates/web/Cargo.toml", "[package]\nname = \"web\"\n"), ("shop/crates/web/src/main.rs", "fn main() {}\n\n#[test]\nfn serves() {}\n")];
    files.extend(more);
    let mut s = project_with(root, &files, "x.rs");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    test_runs::provider_env(&mut s, root, "rust-analyzer", serde_json::json!({"PATH": path}));
    super::js_tests::open(&mut s, &root.join("shop/crates/store/src/cart.rs"));
    s
}

/// The folder and arguments of what `command` started.
fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, tests_ended);
    std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

fn labels(s: &Session) -> Vec<String> {
    s.state().terminal().view(Panel::Run).tabs().map(|t| t.label().to_owned()).collect()
}

fn explorer(s: &mut Session, path: &str) {
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(path.into()), top: None }));
}

#[test]
fn the_buttons_run_rust_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rust_project(&root, &[]);
    let run = |s: &mut Session, scope| ran(s, &root, Command::RunTests(scope)).join(" ");
    assert_eq!(marks(&s), [(3, '▶'), (5, '▶'), (8, '▶'), (12, '▶')]);
    assert_eq!(run(&mut s, RunScope::Line(5)), "store test -p store --lib --no-fail-fast -- --exact cart::tests::adds");
    assert_eq!(labels(&s), ["cargo test: cart::tests::adds"]);
    assert_eq!(run(&mut s, RunScope::Line(12)), "store test -p store --lib --no-fail-fast -- cart::tests::cases::");
    // A module that holds all of a file's tests is the file.
    assert_eq!(run(&mut s, RunScope::Line(3)), "store test -p store --lib --no-fail-fast -- cart::");
    assert_eq!(run(&mut s, RunScope::File), "store test -p store --lib --no-fail-fast -- cart::");
    super::js_tests::open(&mut s, &root.join("shop/crates/store/tests/api.rs"));
    assert_eq!(run(&mut s, RunScope::Line(3)), "store test -p store --test api --no-fail-fast -- --exact pays");
    assert_eq!(run(&mut s, RunScope::Line(5)), "store test -p store --test api --no-fail-fast -- tests::");
    super::js_tests::open(&mut s, &root.join("shop/crates/web/src/main.rs"));
    assert_eq!(run(&mut s, RunScope::File), "web test -p web --bin web --no-fail-fast");
    super::js_tests::open(&mut s, &root.join("shop/crates/store/tests/common/mod.rs"));
    assert_eq!(run(&mut s, RunScope::File), "store test -p store --test api --no-fail-fast -- common::");
    std::fs::write(root.join("shop/crates/store/tests/pay.rs"), "mod common;\n").unwrap();
    assert_eq!(run(&mut s, RunScope::File), "");
    assert!(s.state().messages.last().unwrap().ends_with("This file is part of other test programs: run one of those"), "{:?}", s.state().messages);
    // A file without a test says so, and runs no other's.
    super::js_tests::open(&mut s, &root.join("shop/crates/store/src/lib.rs"));
    assert!(marks(&s).is_empty());
    assert_eq!(s.disabled(CommandId::RunTestsInFile), Some("No tests in this file"));
    // Any file may hold tests, so only one that does offers them in its menus.
    let offered = |s: &Session| [s.context_menu(), s.tab_menu()].map(|menu| menu.contains(&MenuEntry::Command(CommandId::RunTestsInFile)));
    assert_eq!(offered(&s), [false, false]);
    super::js_tests::open(&mut s, &root.join("shop/crates/store/src/cart.rs"));
    assert_eq!(offered(&s), [true, true]);
}

#[test]
fn a_folder_runs_its_packages_in_turn() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rust_project(&root, &[]);
    explorer(&mut s, "shop/crates");
    let lines = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    assert_eq!(lines.join(" "), "store test -p store --lib --test api --no-fail-fast web test -p web --bin web --no-fail-fast");
    assert_eq!(labels(&s), ["cargo test: shop/crates/store (5 files)", "cargo test: shop/crates/web (1 file)"]);
    explorer(&mut s, "shop/crates/store/src");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)).join(" "), "store test -p store --lib --no-fail-fast");
}

/// Each test's mark is its file's own, though Cargo runs both files' in one program.
#[test]
fn rust_marks_are_its_own() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rust_project(&root, &[]);
    let out = "     Running unittests src/lib.rs (target/debug/deps/store-1)\n\nrunning 5 tests\ntest cart::tests::adds ... ok\ntest cart::tests::adds_two ... ok\ntest cart::tests::cases::case_1 ... ok\ntest tax::tests::adds ... FAILED\ntest tax::tests::adds_two ... ignored\n\nfailures:\n\n---- tax::tests::adds stdout ----\n\nthread 'tax::tests::adds' (7) panicked at crates/store/src/tax.rs:6:18:\nassertion `left == right` failed\n  left: 1\n right: 2\n\n\nfailures:\n    tax::tests::adds\n\ntest result: FAILED. 3 passed; 1 failed; 1 ignored\n";
    std::fs::write(root.join("out"), out).unwrap();
    explorer(&mut s, "shop/crates/store/src");
    ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    assert_eq!(marks(&s), [(3, '✓'), (5, '✓'), (8, '✓'), (12, '✓')]);
    assert!(s.state().messages.iter().any(|m| m.contains("3 passed, 1 failed, 1 skipped")), "{:?}", s.state().messages);
    super::js_tests::open(&mut s, &root.join("shop/crates/store/src/tax.rs"));
    assert_eq!(marks(&s), [(3, '✗'), (5, '✗'), (8, '○'), (12, '▶')]);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(5));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    // What failed runs again by its name, from its file.
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }).join(" "), "store test -p store --lib --no-fail-fast -- --exact tax::tests::adds");
}

/// A test of the documentation and what kept a program from running have commands of their own.
#[test]
fn what_failed_runs_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = rust_project(&root, &[]);
    let doc = "   Doc-tests store\n\nrunning 1 test\ntest crates/store/src/cart.rs - cart::total (line 1) ... FAILED\n\nfailures:\n\nfailures:\n    crates/store/src/cart.rs - cart::total (line 1)\n\ntest result: FAILED. 0 passed\n";
    let dead = "     Running tests/api.rs (target/debug/deps/api-1)\n\nrunning 2 tests\nerror: test failed, to rerun pass `--test api`\n\nCaused by:\n  process didn't exit successfully: `x` (signal: 11, SIGSEGV: invalid memory reference)\n";
    let again = |s: &mut Session, out: &str| {
        std::fs::write(root.join("out"), out).unwrap();
        ran(s, &root, Command::RunTests(RunScope::File));
        ran(s, &root, Command::RerunTests { failed: true }).join(" ")
    };
    assert_eq!(again(&mut s, doc), "store test -p store --doc --no-fail-fast -- cart::total (line 1)");
    assert_eq!(again(&mut s, dead), "store test -p store --test api --no-fail-fast");
    assert_eq!(again(&mut s, &format!("{dead}{doc}")), "store test -p store --no-fail-fast");
}
