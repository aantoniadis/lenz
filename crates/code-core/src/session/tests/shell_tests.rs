//! Shell scripts and their Bats tests, run from the editor.

use super::*;
use super::{java_debug::test_marks, js_tests::open, run_debug::{run_tabs, said}};
use crate::session::RunScope;

const CART: &str = "#!/usr/bin/env bats

@test \"adds two prices\" {
  run ./bin/cart.sh 40 2
  [ \"$output\" = 42 ]
}

@test \"costs nothing\" {
  run ./bin/cart.sh
  [ \"$output\" = 0 ]
}

@test 'has a price: (5) $' {
  run ./bin/cart.sh 5
  [ \"$output\" = 6 ]
}
";
const SCRIPT: &str = "#!/bin/sh -e\nsum=0\nfor price in \"$@\"; do sum=$((sum + price)); done\necho \"$sum\"\n";

fn write(root: &Path, file: &str, text: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
    std::fs::write(root.join(file), text).unwrap();
    std::fs::set_permissions(root.join(file), std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn shop(root: &Path) -> Session {
    write(root, "bin/cart.sh", SCRIPT);
    project_with(root, &[("x.md", "# Shop\n"), ("test/cart.bats", CART), ("test/tax.bats", "@test \"is paid\" {\n  true\n}\n")], "x.md")
}

/// The arguments that the stand-in for Bats got for `command`, from its `--filter` or `-r` on.
fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, |s| !s.state().test_results().running());
    std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().skip(4).map(str::to_owned).collect()
}

#[test]
fn a_script_runs_and_is_not_debugged() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = shop(&root);
    write(&root, "bin/deploy", "#!/usr/bin/env bash\necho \"to $BASH_VERSION\" > ran\n");
    for file in ["bin/cart.sh", "bin/deploy"] {
        open(&mut s, &root.join(file));
        assert_eq!(s.disabled(CommandId::RunCurrentFile), None, "{file}");
        s.dispatch(Command::LaunchFile { debug: false });
        settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
        assert_eq!(run_tabs(&s).last().unwrap().1, format!("Shell script: {file}"));
        let before = run_tabs(&s).len();
        s.dispatch(Command::LaunchFile { debug: true });
        assert!(said(&s).ends_with("Lenz runs shell scripts, and does not debug them"), "{}", said(&s));
        assert_eq!(run_tabs(&s).len(), before);
    }
    assert!(std::fs::read_to_string(root.join("ran")).unwrap().starts_with("to "));
    // A project's scripts are not listed.
    assert!(s.state().found.configurations.is_empty(), "{:?}", s.state().found.configurations);
    open(&mut s, &root.join("test/cart.bats"));
    assert_eq!(s.disabled(CommandId::RunCurrentFile), Some("This file holds tests: Run Tests in File runs them"));
}

#[test]
fn bats_tests_run_from_their_buttons_and_are_marked() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    // A stand-in, where Bats' guide has a project keep it, that notes its arguments and gives its formatter what `out` holds.
    write(&root, "test/bats/bin/bats", &format!("#!/bin/sh\nfor a in \"$@\"; do echo \"$a\" >> '{0}/ran'; done\n[ ! -e '{0}/out' ] || \"$2\" < '{0}/out'\n", root.display()));
    write(&root, "test/bats/test/own.bats", "@test \"of Bats\" {\n  true\n}\n");
    let mut s = shop(&root);
    let file = root.join("test/cart.bats");
    open(&mut s, &file);
    assert_eq!(test_marks(&s), [(2, '▶'), (7, '▶'), (12, '▶')]);
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(2))), ["--filter", "^adds two prices$", "-r", "test/cart.bats"], "{:?}", s.state().messages);
    assert_eq!(said(&s), "Bats: adds two prices: no results reported (Exited with status 0)");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(12))), ["--filter", "^has a price: \\(5\\) .*$", "-r", "test/cart.bats"]);
    let at = file.display();
    std::fs::write(root.join("out"), format!("1..3\nsuite {at}\nbegin 1 adds two prices\nok 1 adds two prices\nbegin 2 costs nothing\nok 2 costs nothing # skip\nbegin 3 has a price: (5) $\nnot ok 3 has a price: (5) $\n# (in test file test/cart.bats, line 15)\n#   `[ \"$output\" = 6 ]' failed\n")).unwrap();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), ["-r", "test/cart.bats"]);
    assert_eq!(said(&s), "Bats: test/cart.bats: 1 passed, 1 failed, 1 skipped");
    assert_eq!(test_marks(&s), [(2, '✓'), (7, '○'), (12, '✗')]);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(14));
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), ["--filter", "^has a price: \\(5\\) .*$", "-r", "test/cart.bats"]);
    // A folder leaves out the tests of Bats itself.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("test".into()), top: None }));
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)), ["-r", "test/cart.bats", "test/tax.bats"]);
    s.dispatch(Command::DebugTests(RunScope::Line(2)));
    assert!(said(&s).ends_with("Lenz runs shell scripts, and does not debug them"), "{}", said(&s));
}

#[test]
fn create_test_proposes_a_skipped_bats_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    for (more, path) in [(None, "test/ship.bats"), (Some("t/unit/a.bats"), "t/unit/ship.bats")] {
        let root = root.join(path.replace('/', "-"));
        let mut files = vec![("x.md", "#\n"), ("bin/ship.sh", SCRIPT), ("test/bats/test/own.bats", "")];
        files.extend(more.map(|f| (f, "")));
        let mut s = project_with(&root, &files, "x.md");
        s.enable_text_input_for_test();
        open(&mut s, &root.join("bin/ship.sh"));
        assert_eq!(s.disabled(CommandId::CreateTest), None);
        assert_eq!(s.create_test_proposal().unwrap().0, path);
    }
}

/// With the Bats that `LENZ_BATS` names (`…/bin/bats`): one test, a file, Rerun Failed Tests, a folder and a configuration.
#[test]
fn the_installed_bats_runs_tests_and_marks_them() {
    let Some(bats) = std::env::var_os("LENZ_BATS") else { return };
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("node_modules/.bin")).unwrap();
    std::os::unix::fs::symlink(bats, root.join("node_modules/.bin/bats")).unwrap();
    let mut s = shop(&root);
    let file = root.join("test/cart.bats");
    open(&mut s, &file);
    let run = |s: &mut Session, command| { s.dispatch(command); settle(s, |s| !s.state().test_results().running()); said(s).to_owned() };
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(2))), "Bats: adds two prices: 1 passed, 0 failed", "{:?}", s.state().messages);
    assert_eq!(test_marks(&s), [(2, '✓'), (7, '▶'), (12, '▶')]);
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), "Bats: test/cart.bats: 2 passed, 1 failed");
    assert_eq!(test_marks(&s), [(2, '✓'), (7, '✓'), (12, '✗')]);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(14));
    assert_eq!(run(&mut s, Command::RerunTests { failed: true }), "Bats: has a price: (5) $: 0 passed, 1 failed");
    std::fs::create_dir_all(root.join(crate::run_config::FILE).parent().unwrap()).unwrap();
    std::fs::write(root.join(crate::run_config::FILE), "[[configuration]]\nname = \"All\"\nkind = \"bats\"\npath = \"test\"\n").unwrap();
    assert_eq!(run(&mut s, Command::Launch { name: "All".into(), debug: false }), "All: 3 passed, 1 failed");
    // One that Bats cannot read has no results, or with older ones an error of the file's.
    write(&root, "test/broken.bats", "@test \"no\" {\n  if true\n}\n");
    open(&mut s, &root.join("test/broken.bats"));
    let broken = run(&mut s, Command::RunTests(RunScope::File));
    assert!(broken.contains("no results reported") || broken.ends_with("0 passed, 1 failed"), "{broken}");
}

#[test]
fn debugging_a_bats_test_is_greyed_with_its_reason() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = shop(&root);
    open(&mut s, &root.join("test/cart.bats"));
    let at = CART.find("@test \"adds two prices\"").unwrap();
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
    assert_eq!(s.disabled(CommandId::RunTestAtCaret), None);
    assert_eq!(s.disabled(CommandId::DebugTestAtCaret), Some("Lenz runs shell scripts, and does not debug them"));
    assert!(s.caret_test_tooltip().is_some_and(|t| t.starts_with("Run “") && !t.contains("right-click")), "{:?}", s.caret_test_tooltip());
}
