//! Go's tests run from the editor: which command each button starts, and what of it the marks show.

use super::*;
use crate::terminal::Panel;
use crate::test_results::Outcome;

const CART_TEST: &str = "package store

func TestTotal(t *testing.T) {
	t.Run(\"two prices\", func(t *testing.T) {
	})
	t.Run(\"(a.b)\", func(t *testing.T) {
	})
}

func TestTax(t *testing.T) {}
";

/// A module in the folder `api`, with a stand-in `go` that notes its folder and arguments in `ran`, prints what the file
/// `out` holds and ends as a failed run does.
pub(super) fn go_project(root: &Path, more: &[(&str, &str)]) -> Session {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(root.join("tools")).unwrap();
    std::fs::write(root.join("tools/go"), format!("#!/bin/sh\necho \"${{PWD##*/}}\" >> '{0}/ran'\nfor a in \"$@\"; do echo \"$a\" >> '{0}/ran'; done\n[ ! -e '{0}/out' ] || cat '{0}/out'\nexit 1\n", root.display())).unwrap();
    std::fs::set_permissions(root.join("tools/go"), std::fs::Permissions::from_mode(0o755)).unwrap();
    // Opened first, and not one of the project's files.
    let mut files = vec![("tools/x.rs", "fn x() {}\n"), (".gitignore", "tools\n"), ("api/go.mod", "module example.com/api\n"), ("api/store/cart.go", "package store\n\nfunc TestNot(t *testing.T) {}\n"), ("api/store/cart_test.go", CART_TEST),
        ("api/internal/tax/more_test.go", "package tax\n\nfunc TestMore(t *testing.T) {}\n"), ("api/internal/tax/tax_test.go", "package tax\n\nfunc TestRate(t *testing.T) {}\n")];
    files.extend(more);
    let mut s = project_with(root, &files, "tools/x.rs");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    test_runs::provider_env(&mut s, root, "gopls", serde_json::json!({"PATH": path}));
    open_go(&mut s, &root.join("api/store/cart_test.go"));
    s
}

pub(super) fn open_go(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path) && s.state.active().is_some_and(|t| t.highlights.is_some()));
}

/// The folder and arguments of what `command` started.
fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, |s| !s.state().test_results().running());
    std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn go_test(args: &[&str]) -> Vec<String> {
    ["api", "test", "-v=test2json", "-count=1"].iter().chain(args).map(|a| (*a).to_owned()).collect()
}

fn explorer(s: &mut Session, path: &str) {
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(path.into()), top: None }));
}

fn labels(s: &Session) -> Vec<String> {
    s.state().terminal().view(Panel::Run).tabs().map(|t| t.label().to_owned()).collect()
}

#[test]
fn run_buttons_run_go_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[("api/store/helpers_test.go", "package store\n\nfunc newCart() {}\n")]);
    let run = |s: &mut Session, scope| ran(s, &root, Command::RunTests(scope));
    assert_eq!(run(&mut s, RunScope::Line(2)), go_test(&["-run", "^TestTotal$", "./store"]));
    assert_eq!(run(&mut s, RunScope::Line(3)), go_test(&["-run", "^TestTotal$/^two_prices$", "./store"]));
    assert_eq!(labels(&s), ["go test: TestTotal/two_prices"]);
    assert_eq!(run(&mut s, RunScope::Line(5)), go_test(&["-run", "^TestTotal$/^\\(a\\.b\\)$", "./store"]));
    assert_eq!(run(&mut s, RunScope::File), go_test(&["-run", "^(TestTotal|TestTax)$", "./store"]));
    assert_eq!(labels(&s), ["go test: store/cart_test.go"]);
    explorer(&mut s, "api");
    assert_eq!(run(&mut s, RunScope::Explorer), go_test(&["./internal/tax", "./store"]), "each package once");
    explorer(&mut s, "api/internal/tax/tax_test.go");
    assert_eq!(run(&mut s, RunScope::Explorer), go_test(&["-run", "^(TestRate)$", "./internal/tax"]));
    // Its name says it holds tests, its text has none.
    explorer(&mut s, "api/store/helpers_test.go");
    assert!(run(&mut s, RunScope::Explorer).is_empty());
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: No tests in this file"));
    open_go(&mut s, &root.join("api/store/helpers_test.go"));
    assert_eq!(s.disabled(CommandId::RunTestsInFile), Some("No tests in this file"));
}

#[test]
fn a_go_source_file_runs_its_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[]);
    open_go(&mut s, &root.join("api/store/cart.go"));
    assert!(s.state().tests().is_none(), "an ordinary Go file pays for no search of tests");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), go_test(&["-run", "^(TestTotal|TestTax)$", "./store"]));
}

#[test]
fn a_folder_with_ruby_and_go_tests_runs_both_in_turn() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\necho rspec >> \"$(dirname \"$0\")/../ran\"\n").unwrap();
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = go_project(&root, &[("Gemfile", "\n"), ("spec/a_spec.rb", "describe 'a' do\n  it 'b' do; end\nend\n")]);
    explorer(&mut s, "");
    let mut expected = go_test(&["./internal/tax", "./store"]);
    expected.push("rspec".into());
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)), expected);
    assert_eq!(labels(&s), ["go test: api (3 files)", "RSpec: . (1 file)"]);
}

#[test]
fn a_go_test_configuration_marks_what_it_covers() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let entry = |name: &str, package: &str| format!("[[configuration]]\nname = \"{name}\"\nkind = \"go-test\"\npackage = \"{package}\"\ncwd = \"api\"\n");
    let text = [("all", "./..."), ("store", "./store"), ("internal", "./internal"), ("inside", "./internal/..."), ("other", "example.com/x")].map(|(n, p)| entry(n, p)).concat();
    let mut s = go_project(&root, &[(crate::run_config::FILE, &text)]);
    let shown = |s: &Session| {
        let tab = s.state().active().unwrap().id();
        s.state().test_controls(tab, 0..100).iter().filter(|c| c.mark.glyph() == '●').count()
    };
    for (name, store, tax) in [("all", 4, 1), ("store", 4, 0), ("internal", 0, 0), ("inside", 0, 1), ("other", 0, 0)] {
        for (file, running) in [("api/store/cart_test.go", store), ("api/internal/tax/tax_test.go", tax)] {
            open_go(&mut s, &root.join(file));
            s.dispatch(Command::Launch { name: name.into(), debug: false });
            assert_eq!(shown(&s), running, "{name} {file} {:?}", s.state().messages);
            settle(&mut s, |s| !s.state().test_results().running());
        }
    }
}

#[test]
fn a_folder_runs_no_tests_that_go_leaves_out() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let test = "package a\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) {}\n";
    let mut s = go_project(&root, &[("api/internal/testdata/src/a/a_test.go", test), ("api/_old/a_test.go", test)]);
    explorer(&mut s, "");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)), go_test(&["./internal/tax", "./store"]));
    // One of them runs when it is asked for.
    open_go(&mut s, &root.join("api/internal/testdata/src/a/a_test.go"));
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(4))), go_test(&["-run", "^TestA$", "./internal/testdata/src/a"]));
}

#[test]
fn a_package_whose_dependency_does_not_compile_is_run_again_itself() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[("api/lib/lib.go", "package lib\n\nfunc One() int { return \"x\" }\n")]);
    go_says(&root, "# example.com/api/lib\nlib/lib.go:3:25: cannot use x\nFAIL\texample.com/api/store [build failed]\nFAIL\n");
    open_go(&mut s, &root.join("api/store/cart_test.go"));
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert!(listed(&mut s).iter().any(|l| l == "✗ store: does not compile — lib/lib.go:3:25: cannot use x"));
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), go_test(&["./store"]));
}

#[test]
fn a_folder_of_many_go_tests_is_one_short_command() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[]);
    // As text, more than a command line takes; as packages, one word.
    let folder = format!("api/{}", "deep-folder-name/".repeat(12));
    std::fs::create_dir_all(root.join(&folder)).unwrap();
    for i in 0..1300 { std::fs::write(root.join(format!("{folder}a{i}_test.go")), "package x\n").unwrap() }
    s.rescan();
    settle(&mut s, |s| s.state().project().is_some_and(|p| p.paths().len() > 1300) && scanned(s));
    explorer(&mut s, "api/deep-folder-name");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Explorer)), go_test(&[format!("./{}", "deep-folder-name/".repeat(12)).trim_end_matches('/')]));
}

/// What `go` says: `lines`, those with its mark written `>`.
pub(super) fn go_says(root: &Path, lines: &str) {
    std::fs::write(root.join("out"), lines.replace('>', "\u{16}")).unwrap();
}

pub(super) fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

/// The results of every file: a test with its own tests goes by them, a failure has its message and the places it came from.
fn listed(s: &mut Session) -> Vec<String> {
    let results = s.state().test_results();
    let mut files: Vec<&Path> = results.files().collect();
    files.sort();
    let mut all = Vec::new();
    for file in files {
        let mut entries: Vec<_> = results.entries(file).iter().filter(|e| e.extent != crate::test_results::Extent::Outer).collect();
        entries.sort_by_key(|e| e.line);
        for e in entries {
            let message = e.message.as_deref().and_then(|m| m.lines().find(|l| !l.trim().is_empty())).map(|m| format!(" — {}", m.trim())).unwrap_or_default();
            all.push(format!("{} {}{message}", crate::test_results::Mark::Ended(e.outcome).glyph(), e.name));
            all.extend(e.frames.iter().filter(|f| e.outcome.failed() && (f.file != file || f.line != e.line)).map(|f| format!("  ↳ {} in {}", f.line, f.label)));
        }
    }
    all
}

const STORE_FAILS: &str = ">=== RUN   TestTotal
>=== RUN   TestTotal/two_prices
    cart_test.go:5: got 1, want 3
>--- FAIL: TestTotal/two_prices (0.00s)
>=== RUN   TestTotal/(a.b)
>--- PASS: TestTotal/(a.b) (0.00s)
>=== RUN   TestTotal/in_a_loop
>--- PASS: TestTotal/in_a_loop (0.00s)
>--- FAIL: TestTotal (0.00s)
>=== RUN   TestTax
>--- PASS: TestTax (0.00s)
>FAIL
>FAIL\texample.com/api/store\t0.1s
FAIL
";

#[test]
fn go_results_mark_their_tests_and_lead_to_the_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[]);
    go_says(&root, &format!(">=== RUN   TestRate\n>--- PASS: TestRate (0.00s)\n>PASS\n>ok  \texample.com/api/internal/tax\t0.1s\n{STORE_FAILS}"));
    explorer(&mut s, "api");
    ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    assert!(s.state().messages.iter().any(|m| m == "go test: api (3 files): 4 passed, 1 failed"), "a test with its own tests counts as them: {:?}", s.state().messages);
    assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (5, '✓'), (9, '✓')]);
    assert_eq!(listed(&mut s), ["✓ TestRate", "✗ TestTotal/two_prices — got 1, want 3", "  ↳ 5 in TestTotal/two_prices", "✓ TestTotal/(a.b)", "✓ TestTotal/in_a_loop", "✓ TestTax"]);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(4));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Failure 1 of 1"));
    let kept: Vec<String> = std::fs::read_dir(&s.index_cache_dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains("reporter")).collect();
    assert_eq!(kept, [""; 0], "Ruby's reporter is not Go's");
    // Without a word of any test the run does not say it passed.
    go_says(&root, "go: cannot find main module\n");
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert!(s.state().messages.last().is_some_and(|m| m.starts_with("go test: store/cart_test.go: no results reported")), "{:?}", s.state().messages);
    assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (5, '▶'), (9, '▶')]);
}

#[test]
fn a_table_tests_case_keeps_its_own_name() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[]);
    go_says(&root, ">=== RUN   TestTax\n>=== RUN   TestTax/one\n>--- FAIL: TestTax/one (0.00s)\n>--- FAIL: TestTax (0.00s)\n>=== NAME  \n");
    ran(&mut s, &root, Command::RunTests(RunScope::Line(9)));
    assert_eq!(s.state().test_results().failures().map(|(_, e)| e.name.clone()).collect::<Vec<_>>(), ["TestTax/one"]);
    assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (5, '▶'), (9, '✗')]);
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), go_test(&["-run", "^TestTax$/^one$", "./store"]));
}

#[test]
fn a_package_that_does_not_compile_is_one_error_at_its_line() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    // Beside Ruby's tests, which run first here: they are more.
    std::fs::create_dir_all(root.join("a/bin")).unwrap();
    crate::test_run::fake_rspec(&root.join("a"), &[format!(r#"{{"event":"example","file":"{}/a/spec/a_spec.rb","line":2,"name":"a b","status":"passed"}}"#, root.display())], false, "");
    let spec = "describe 'a' do\n  it 'b' do; end\nend\n";
    let mut s = go_project(&root, &[("a/Gemfile", "\n"), ("a/spec/a_spec.rb", spec), ("a/spec/b_spec.rb", spec), ("a/spec/c_spec.rb", spec), ("a/spec/d_spec.rb", spec)]);
    go_says(&root, "# example.com/api/store [example.com/api/store.test]\nstore/cart.go:3:1: undefined: x\n>=== RUN   TestRate\n>--- PASS: TestRate (0.00s)\n>PASS\n>ok  \texample.com/api/internal/tax\t0.1s\nFAIL\texample.com/api/store [build failed]\nFAIL\n");
    explorer(&mut s, "");
    ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    assert_eq!(labels(&s), ["RSpec: a (4 files)", "go test: api (3 files)"]);
    assert!(s.state().messages.iter().any(|m| m == "go test: api (3 files): 1 passed, 1 failed"), "{:?}", s.state().messages);
    let error = "✗ store: does not compile — store/cart.go:3:1: undefined: x";
    assert!(listed(&mut s).iter().any(|l| l == error));
    s.dispatch(Command::StepTestFailure { forward: true });
    settle(&mut s, |s| s.state().current_source().is_some_and(|d| d.source() == root.join("api/store/cart.go")));
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(2));
    // Again: the whole package, by Go. Once it compiles nothing says that it does not.
    go_says(&root, &STORE_FAILS.replace("FAIL:", "PASS:"));
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), go_test(&["./store"]));
    assert!(!listed(&mut s).iter().any(|l| l == error));
}

/// Go itself says of a test it was killed in that it failed: after Stop it did not.
#[test]
fn stopping_go_tests_leaves_no_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = go_project(&root, &[]);
    go_says(&root, ">=== RUN   TestTotal\n>--- PASS: TestTotal (0.00s)\n>=== RUN   TestTax\n");
    let tool = std::fs::read_to_string(root.join("tools/go")).unwrap();
    std::fs::write(root.join("tools/go"), tool.replace("\nexit 1\n", "\nexec sleep 30\n")).unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    let file = root.join("api/store/cart_test.go");
    settle(&mut s, |s| s.state().test_results().last_entries(&file).count() == 1);
    s.dispatch(Command::StopTestRun);
    settle(&mut s, |s| !s.state().test_results().running());
    let results = s.state().test_results();
    // Whether Go's own words of the test it was in still came depends on who ends first.
    assert!(results.last_entries(&file).all(|e| (e.name.as_str(), e.outcome) == ("TestTotal", Outcome::Passed) || (e.name.as_str(), e.outcome) == ("TestTax", Outcome::Stopped)));
    assert_eq!(results.failures().count(), 0);
    assert_eq!(marks(&s), [(2, '✓'), (3, '▶'), (5, '▶'), (9, '▶')]);
}

#[test]
fn what_a_runner_says_of_a_run_that_was_stopped_is_no_failure() {
    use crate::{session::test_runs::interrupted, test_results::{Entry, Extent}};
    let entry = |outcome, extent, message: &str| Entry { name: "TestTax".into(), of: None, line: 10, outcome, message: Some(message.into()), difference: None, frames: vec![], duration: 0.0, run: 1, extent, package: None };
    let after = |e| interrupted(e).map(|e| (e.outcome, e.message));
    assert_eq!(after(entry(Outcome::Error, Extent::Test, "It did not finish: signal: killed")), Some((Outcome::Stopped, None)));
    assert_eq!(after(entry(Outcome::Error, Extent::Package, "store: signal: killed")), None);
    assert_eq!(after(entry(Outcome::Error, Extent::Test, "boom")), Some((Outcome::Error, Some("boom".into()))), "it raised before Stop");
    assert_eq!(after(entry(Outcome::Failed, Extent::Test, "no")), Some((Outcome::Failed, Some("no".into()))));
}
