use super::*;
use crate::terminal::Panel;
use crate::test_results::Mark;
use crate::test_results::Outcome;

/// A spec with a failing JSON comparison and a passing example.
const SPEC: &str = "require \"json\"\n\nRSpec.describe \"Api\" do\n  it \"matches\" do\n    expect(JSON.parse('{\"a\":1,\"b\":[1,2]}')).to eq({\"a\" => 1, \"b\" => [1, 3]})\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A stand-in `bin/rspec` that records its arguments and writes what Lenz's reporter would.
fn fake_rspec(root: &Path) {
    let report = [
        r#"{"event":"start","framework":"rspec"}"#.to_owned(),
        format!(r#"{{"event":"example","file":"{0}/spec/api_spec.rb","line":4,"name":"Api matches","status":"failed","message":"expected: ...\n     got: ...","kind":"json","expected":"{{\n  \"a\": 1,\n  \"b\": [\n    1,\n    3\n  ]\n}}","actual":"{{\n  \"a\": 1,\n  \"b\": [\n    1,\n    2\n  ]\n}}","backtrace":[{{"file":"spec/api_spec.rb","line":5,"label":"block (2 levels)"}}]}}"#, root.display()),
        format!(r#"{{"event":"example","file":"{0}/spec/api_spec.rb","line":8,"name":"Api passes","status":"passed"}}"#, root.display()),
        r#"{"event":"finish","examples":2,"failures":1}"#.to_owned(),
    ];
    crate::test_run::fake_rspec(root, &report, true, "2 examples, 1 failure");
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

fn caret_to(s: &mut Session, line: usize) {
    let at = s.state().current_source().unwrap().line_range(line).unwrap().start;
    s.dispatch(Command::Select(Selection { anchor: at, head: at }));
}

#[cfg(feature = "ai")]
#[test]
fn a_test_run_leaves_the_keys_with_the_agent() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    s.state.settings.ai_features = true;
    s.run_agent(crate::terminal::Program { program: "/bin/cat".into(), args: vec![], env: vec![], cwd: root, label: "Claude Code".into() }, "claude");
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    let terminal = s.state().terminal();
    assert!(terminal.view(Panel::Run).shown() && terminal.view(Panel::Agents).focused(), "the run shows in the Run panel");
    settle(&mut s, |s| !s.state().test_results().running());
}

#[test]
fn a_test_run_records_results_offers_the_difference_and_reruns_failures() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (7, '▶')]);
    assert_eq!(s.disabled(CommandId::RerunTests), Some("No test run yet"));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), Some("No failed comparison to show"));
    caret_to(&mut s, 0);
    assert_eq!(s.disabled(CommandId::RunTestAtCaret), Some("No test at the caret"));

    // The gutter control of the group holding every test runs the file, through the project's runner, from its root.
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    assert!(s.state().test_results().running());
    assert!(s.state().terminal().view(Panel::Run).shown() && !s.state().terminal().focused(), "the run shows in the Run panel; the keys stay in the editor");
    assert_eq!(marks(&s), [(2, '●'), (3, '●'), (7, '●')]);
    assert_eq!(s.disabled(CommandId::RunTestsInFile), Some("A test run is in progress"));
    settle(&mut s, |s| !s.state().test_results().running());
    let args = std::fs::read_to_string(root.join("args")).unwrap();
    assert_eq!(args, format!("spec/api_spec.rb\ncwd={}\n", root.display()));
    assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (7, '✓')]);
    assert!(s.state().messages.iter().any(|m| m.contains("RSpec: spec/api_spec.rb: 1 passed, 1 failed")), "{:?}", s.state().messages);
    let terminal = s.state().terminal().active().unwrap();
    assert_eq!(terminal.label(), "RSpec: spec/api_spec.rb");
    assert_eq!(terminal.exit().and_then(|e| e.code), Some(1));

    // Show Difference: the expected and actual values as two private files in Lenz Diff.
    let bin = d.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff"), b"").unwrap();
    assert!(s.disabled(CommandId::ShowTestDifference).is_none());
    let launch = s.test_difference_launch(&bin.join("lenz-code"), false).unwrap();
    let [_, expected, actual] = launch.args.as_slice() else { panic!("{:?}", launch.args) };
    assert!(expected.ends_with("expected.json") && actual.ends_with("actual.json"));
    assert_eq!(std::fs::read_to_string(expected).unwrap(), "{\n  \"a\": 1,\n  \"b\": [\n    1,\n    3\n  ]\n}\n");
    assert!(std::fs::read_to_string(actual).unwrap().contains("    2\n"));
    use std::os::unix::fs::PermissionsExt;
    let private = Path::new(expected).parent().unwrap().parent().unwrap();
    assert_eq!(std::fs::metadata(private).unwrap().permissions().mode() & 0o777, 0o700);

    // Next Failure opens the failing line; Test Results lists outcomes and frames.
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.state().active().map(|t| t.source.clone()), Some(root.join("spec/api_spec.rb")));
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(4), "the backtrace's line in the test file");
    s.dispatch(Command::ShowTestResults);
    let results = s.state().results().unwrap();
    assert_eq!(results.results_kind(), ResultsKind::Tests);
    let texts: Vec<&str> = results.hits().iter().map(|h| &*h.text).collect();
    assert!(texts[0].starts_with("✗ Api matches — expected:"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("  ↳ 5 in block (2 levels)")), "{texts:?}");
    assert!(texts.contains(&"✓ Api passes"), "{texts:?}");

    // Rerun Failed runs exactly the failed test; the passing one keeps its mark.
    std::fs::remove_file(root.join("args")).unwrap();
    s.dispatch(Command::RerunTests { failed: true });
    assert_eq!(marks(&s), [(2, '●'), (3, '●'), (7, '✓')]);
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(std::fs::read_to_string(root.join("args")).unwrap().starts_with("spec/api_spec.rb:4\n"));

    // A draft with unsaved edits is not run from its old saved text.
    caret_to(&mut s, 3);
    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    let at = s.state().current_source().unwrap().line_range(0).unwrap().start;
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: at..at, text: "\n".into() }], kind: crate::text::EditKind::Paste });
    assert_eq!(s.disabled(CommandId::RunTestAtCaret), Some("Save the file first"));
    assert_eq!(marks(&s), [(3, '✗'), (4, '✗'), (8, '✓')], "an edit keeps the marks on their tests");
}

#[test]
fn the_setting_opens_lenz_diff_once_for_a_runs_first_mismatch() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    assert_eq!(s.state().setting(CommandId::OpenDiffOnMismatch), Some(true), "on by default");
    s.dispatch(Command::SetOpenDiffOnMismatch(false));
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(!s.test_difference_pending(), "off: only Show Test Difference opens it");
    s.dispatch(Command::SetOpenDiffOnMismatch(true));
    s.dispatch(Command::RerunTests { failed: false });
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(s.test_difference_pending());
    let bin = d.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff-tui"), b"").unwrap();
    assert!(s.take_test_difference(&bin.join("lenz-code"), true).is_some_and(|l| l.is_ok()));
    assert!(!s.test_difference_pending(), "once per run");
}

#[test]
fn a_results_file_changed_after_its_run_is_stale_and_a_source_file_runs_its_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC), ("lib/api.rb", "class Api; end\n")], "lib/api.rb");
    assert!(s.disabled(CommandId::RunTestAtCaret).is_some());
    assert!(s.disabled(CommandId::RunTestsInFile).is_none(), "a source file runs its test");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(std::fs::read_to_string(root.join("args")).unwrap().starts_with("spec/api_spec.rb\n"));
    let spec = root.join("spec/api_spec.rb");
    assert_eq!(s.state().test_results().entries(&spec).len(), 2);
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    std::fs::File::options().write(true).open(&spec).unwrap().set_modified(later).unwrap();
    settle(&mut s, |s| s.state().test_results().stale(&spec));
    open_and_settle(&mut s, &spec);
    let tab = s.state().active().unwrap().id();
    assert!(s.state().test_controls(tab, 0..20).iter().all(|c| c.stale && c.mark != Mark::NotRun));
}

/// Real RSpec and Minitest runs, through the bundled reporter (skipped when the gems are not installed).
#[test]
fn real_runs_report_values_through_the_bundled_reporter() {
    let has = |gem: &str| std::process::Command::new("ruby").args(["-e", &format!("require '{gem}'")]).output().is_ok_and(|o| o.status.success());
    let d = tempfile::tempdir().unwrap();
    if has("rspec") && std::process::Command::new("rspec").arg("--version").output().is_ok() {
        let root = d.path().join("rspec");
        let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
        s.dispatch(Command::RunTests(RunScope::File));
        settle_long(&mut s, |s| !s.state().test_results().running());
        assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (7, '✓')], "{:?}", s.state().messages);
        let spec = root.join("spec/api_spec.rb");
        let failed = s.state().test_results().entries(&spec).iter().find(|e| e.outcome == Outcome::Failed).unwrap();
        let difference = failed.difference.as_ref().expect("values");
        assert!(difference.json && difference.expected.contains("\"b\": [\n    1,\n    3\n  ]"), "{difference:?}");
    } else {
        eprintln!("skipped: rspec is not installed");
    }
    if has("minitest/autorun") {
        let root = d.path().join("minitest");
        let test = "require \"minitest/autorun\"\n\nclass CalcTest < Minitest::Test\n  def test_adds\n    assert_equal({\"sum\" => 3}, {\"sum\" => 4})\n  end\n\n  def test_ok\n    assert true\n  end\nend\n";
        let mut s = project_with(&root, &[("test/calc_test.rb", test)], "test/calc_test.rb");
        caret_to(&mut s, 4);
        s.dispatch(Command::RunTests(RunScope::Caret));
        settle_long(&mut s, |s| !s.state().test_results().running());
        assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (7, '▶')], "only the test at the caret ran: {:?}", s.state().messages);
        let file = root.join("test/calc_test.rb");
        let entry = s.state().test_results().entries(&file).first().cloned().unwrap();
        assert_eq!(entry.name, "CalcTest#test_adds");
        assert!(entry.difference.is_some_and(|d| d.actual.contains("4")));
    } else {
        eprintln!("skipped: minitest is not installed");
    }
}

fn settle_long(s: &mut Session, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while !done(s) {
        assert!(std::time::Instant::now() < until, "timed out: {:?}", s.state().messages);
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

#[test]
fn local_changes_run_the_changed_tests_and_the_tests_of_changed_sources() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let other = "RSpec.describe \"Other\" do\n  it \"works\" do\n  end\nend\n";
    let files = [("spec/api_spec.rb", SPEC), ("spec/other_spec.rb", other), ("spec/café_spec.rb", other), ("spec/spec_helper.rb", "\n"), ("lib/api.rb", "class Api; end\n"), ("README.md", "x\n")];
    let mut s = project_with(&root, &files, "README.md");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&root).args(args).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base"]);
    std::fs::write(root.join("lib/api.rb"), "class Api; def x; end; end\n").unwrap();
    std::fs::write(root.join("README.md"), "changed\n").unwrap();
    // A helper is no test to run; a name git would quote still runs.
    std::fs::write(root.join("spec/spec_helper.rb"), "# changed\n").unwrap();
    std::fs::write(root.join("spec/café_spec.rb"), format!("{other}\n")).unwrap();
    s.dispatch(Command::RunChangedTests { branch: false });
    settle(&mut s, |s| s.state().test_results().running());
    settle(&mut s, |s| !s.state().test_results().running());
    let args = std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with("spec/api_spec.rb\nspec/café_spec.rb\ncwd="), "the changed source's test and the changed test: {args}");
}

#[test]
fn branch_changes_run_the_tests_of_what_the_branch_changed_since_its_base() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let files = [("spec/api_spec.rb", SPEC), ("lib/api.rb", "class Api; end\n"), ("README.md", "x\n")];
    let mut s = project_with(&root, &files, "README.md");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&root).args(args).output().unwrap().status.success(), "{args:?}");
    let commit = |m: &str| git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qam", m]);
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "."]);
    commit("base");
    // On the base branch there are no branch changes: the same refusal as Show Branch Changes.
    s.dispatch(Command::RunChangedTests { branch: true });
    settle(&mut s, |s| s.state().messages.iter().any(|m| m.contains("base branch")));
    assert!(s.state().messages.iter().any(|m| m == "Run Tests for Branch Changes: main is the base branch; choose another base"), "{:?}", s.state().messages);
    git(&["switch", "-qc", "topic"]);
    std::fs::write(root.join("lib/api.rb"), "class Api; def x; end; end\n").unwrap();
    commit("x");
    s.dispatch(Command::RunChangedTests { branch: true });
    settle(&mut s, |s| s.state().test_results().running());
    settle(&mut s, |s| !s.state().test_results().running());
    let args = std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with("spec/api_spec.rb\ncwd="), "the committed change's test: {args}");
    // A base chosen in Lenz Diff counts: from topic's own tip, nothing changed.
    let common = lenz_content::branch_bases::common_dir(&root.join(".git"));
    git(&["branch", "start"]);
    s.branch_bases.remember(&common, "refs/heads/topic", Some("refs/heads/start")).unwrap();
    s.dispatch(Command::RunChangedTests { branch: true });
    settle(&mut s, |s| s.state().messages.iter().any(|m| m.contains("no changed tests")));
    // One that is gone is forgotten, and the run says so and counts from main.
    s.branch_bases.remember(&common, "refs/heads/topic", Some("refs/heads/gone")).unwrap();
    std::fs::remove_file(root.join("args")).unwrap();
    s.dispatch(Command::RunChangedTests { branch: true });
    settle(&mut s, |s| s.state().test_results().running());
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m == "Run Tests for Branch Changes: gone no longer exists; using the default base"), "{:?}", s.state().messages);
    assert_eq!(s.branch_bases.base(&common, "refs/heads/topic"), None);
    assert!(std::fs::read_to_string(root.join("args")).unwrap().starts_with("spec/api_spec.rb\n"));
}

/// A runner that cannot start ends its run (with no results) without any more input to the terminal.
#[test]
fn a_runner_that_cannot_start_ends_the_run() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), "#!/no/such/interpreter\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::File));
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m.contains("no results reported")), "{:?}", s.state().messages);
}

#[test]
fn stopping_or_closing_the_tests_tab_ends_the_run() {
    use crate::terminal::Command as T;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\necho started\nexec sleep 1000\n").unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    for close in [false, true] {
        s.dispatch(Command::RunTests(RunScope::File));
        assert!(s.state().test_results().running());
        settle(&mut s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
        if close { s.dispatch(Command::Terminal(T::Close)); } else { s.dispatch(Command::StopTestRun); }
        let ticket = s.state().terminal().prompt().unwrap().ticket;
        s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        settle(&mut s, |s| !s.state().test_results().running());
        assert_eq!(marks(&s), [(2, '▶'), (3, '▶'), (7, '▶')], "nothing reported");
        assert!(s.disabled(CommandId::RunTestsInFile).is_none(), "a new run can start");
    }
}

#[test]
fn a_fixture_the_expected_value_came_from_opens_in_lenz_diff_itself() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    let line = r#"{"event":"example","file":"spec/api_spec.rb","line":4,"name":"Api matches","status":"failed","kind":"json","expected":"{\n  \"a\": 1\n}","actual":"{\n  \"a\": 2\n}","fixture":"spec/fixtures/api.json"}"#;
    std::fs::write(root.join("bin/rspec"), format!("#!/bin/sh\nprintf '%s\\n' '{line}' >> \"$LENZ_TEST_REPORT\"\nexit 1\n")).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let mut s = project_with(&root, &[("spec/api_spec.rb", SPEC), ("spec/fixtures/api.json", "{\"a\": 1}\n")], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    let bin = d.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff"), b"").unwrap();
    let launch = s.test_difference_launch(&bin.join("lenz-code"), false).unwrap();
    assert_eq!(launch.args.get(1).map(String::as_str), Some(root.join("spec/fixtures/api.json").to_str().unwrap()), "the real fixture, editable");
    assert!(launch.args.get(2).is_some_and(|a| a.ends_with("actual.json")));
    assert!(s.state().messages.iter().any(|m| m.contains("api.json (fixture)")), "{:?}", s.state().messages);
}

/// A Rails test class's control runs its tests. `bin/rails test file:LINE` selects only tests whose own body holds
/// LINE, so a class's line selected none: the class's tests' lines are passed, and a class holding every test in
/// the file runs the file. A real minimal Rails app (skipped without railties).
#[test]
fn a_rails_test_class_control_runs_the_tests_it_holds() {
    let rails = std::process::Command::new("ruby").args(["-e", "gem 'railties'; require 'rails'"]).output().is_ok_and(|o| o.status.success());
    if !rails { return eprintln!("skipped: railties is not installed"); }
    let two = "require \"test_helper\"\n\nclass PostTest < ActiveSupport::TestCase\n  test \"saves\" do\n    assert true\n  end\n\n  test \"names\" do\n    assert_equal 1, 1\n  end\nend\n\nclass OtherTest < ActiveSupport::TestCase\n  test \"other\" do\n    assert true\n  end\nend\n";
    let one = "require \"test_helper\"\n\nclass UserTest < ActiveSupport::TestCase\n  test \"saves\" do\n    assert true\n  end\n\n  test \"fails\" do\n    assert_equal 1, 2\n  end\nend\n";
    let files = [
        ("config/application.rb", "require \"rails\"\nrequire \"rails/test_unit/railtie\"\nmodule Mini\n  class Application < Rails::Application\n    config.eager_load = false\n    config.root = File.expand_path(\"..\", __dir__)\n    config.secret_key_base = \"x\" * 64\n    config.logger = Logger.new(nil)\n  end\nend\n"),
        ("config/environment.rb", "require_relative \"application\"\nRails.application.initialize!\n"),
        ("bin/rails", "#!/usr/bin/env ruby\nrequire \"pathname\"\ngem \"railties\"\nAPP_PATH = File.expand_path(\"../config/application\", __dir__)\nrequire \"rails/commands\"\n"),
        ("test/test_helper.rb", "ENV[\"RAILS_ENV\"] ||= \"test\"\nrequire_relative \"../config/environment\"\nrequire \"rails/test_help\"\n"),
        ("test/models/user_test.rb", one),
        ("test/models/post_test.rb", two),
    ];
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("app");
    let mut s = project_with(&root, &files, "test/models/post_test.rb");
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(root.join("bin/rails"), std::fs::Permissions::from_mode(0o755)).unwrap();
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    settle_long(&mut s, |s| !s.state().test_results().running());
    assert_eq!(marks(&s), [(2, '✓'), (3, '✓'), (7, '✓'), (12, '▶'), (13, '▶')], "PostTest's two tests ran, OtherTest's did not: {:?}", s.state().messages);
    let post = root.join("test/models/post_test.rb");
    assert_eq!(s.state().test_results().entries(&post).len(), 2);
    // A class that is the whole file runs the file: both tests, the failure included.
    s.dispatch(Command::OpenRetained(root.join("test/models/user_test.rb")));
    settle_long(&mut s, |s| s.state().active().is_some_and(|t| s.state().has_test_controls(t.id())));
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    settle_long(&mut s, |s| !s.state().test_results().running());
    assert_eq!(marks(&s), [(2, '✗'), (3, '✓'), (7, '✗')], "{:?}", s.state().messages);
}

/// Right-click menus run tests: the editor's (Run Test at Caret, for the test the click put the caret in, and Run
/// Tests in File), the tab's, and the explorer's Run Tests for the highlighted file (a test file whole; a source
/// file's test). Other files' menus have none.
#[test]
fn context_menus_run_the_clicked_test_the_file_and_the_explorer_file() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC), ("lib/api.rb", "class Api\nend\n"), ("notes.txt", "x\n")], "spec/api_spec.rb");
    let menu = s.context_menu();
    assert_eq!(menu[..4], [MenuEntry::Command(CommandId::RunTestAtCaret), MenuEntry::Command(CommandId::RunTestsInFile), MenuEntry::Command(CommandId::RunTestsInDirectory), MenuEntry::Separator]);
    assert_eq!(s.tab_menu()[..3], [MenuEntry::Command(CommandId::RunTestsInFile), MenuEntry::Command(CommandId::RunTestsInDirectory), MenuEntry::Separator]);
    caret_to(&mut s, 8);
    let crate::actions::CatalogAction::Command(command) = s.action(CommandId::RunTestAtCaret) else { panic!("disabled") };
    s.dispatch(command);
    settle(&mut s, |s| !s.state().test_results().running());
    let args = || std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args().starts_with("spec/api_spec.rb:8\n"), "{}", args());

    // The explorer's highlighted source file runs its test, whole.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("lib/api.rb".into()), top: None }));
    assert!(s.tree_menu().contains(&MenuEntry::Command(CommandId::RunExplorerTests)));
    assert_eq!(s.disabled(CommandId::RunExplorerTests), None);
    let crate::actions::CatalogAction::Command(command) = s.action(CommandId::RunExplorerTests) else { panic!("disabled") };
    s.dispatch(command);
    settle(&mut s, |s| !s.state().test_results().running());
    assert!(args().ends_with(&format!("spec/api_spec.rb\ncwd={}\n", root.display())), "{}", args());
    for (selected, why) in [("notes.txt", Some("Not a Ruby file")), ("spec", None), ("gone.rb", Some("Highlight a Ruby file or a folder in the explorer"))] {
        s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(selected.into()), top: None }));
        assert_eq!(s.disabled(CommandId::RunExplorerTests), why, "{selected}");
    }

    // A text file's menus offer no runs.
    s.dispatch(Command::OpenRetained(root.join("notes.txt")));
    settle(&mut s, |s| s.state().active().is_some_and(|t| t.title() == "notes.txt") && s.state().current_source().is_some());
    assert!(!s.context_menu().contains(&MenuEntry::Command(CommandId::RunTestsInFile)));
    assert!(!s.tab_menu().contains(&MenuEntry::Command(CommandId::RunTestsInFile)));
    assert!(!s.tab_menu().contains(&MenuEntry::Command(CommandId::RunTestsInDirectory)));
}

/// A stand-in program at `path`: it appends its own path, its arguments and the Ruby variables it was given to `log`.
fn stand_in(path: &Path, log: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let script = format!("#!/bin/sh\n{{ printf 'ran=%s\\n' \"$0\"; printf 'arg=%s\\n' \"$@\"; printf 'GEM_HOME=%s\\nGEM_PATH=%s\\nRUBYOPT=%s\\nPATH=%s\\n' \"$GEM_HOME\" \"$GEM_PATH\" \"$RUBYOPT\" \"$PATH\"; }} >> '{}'\n", log.display());
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// `providers.ruby-lsp` given `env` in the session's settings file, read again as after a restart.
fn ruby_provider_env(s: &mut Session, dir: &Path, env: serde_json::Value) {
    let providers = dir.join("config/lenz-code/providers.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&providers).unwrap()).unwrap();
    settings["providers"]["ruby-lsp"]["env"] = env;
    std::fs::write(providers, settings.to_string()).unwrap();
    s.state.semantics.reload_runtime("ruby-lsp");
}

const UNIT: &str = "require \"minitest/autorun\"\n\nclass CalcTest < Minitest::Test\n  def test_adds\n    assert_equal 2, 1 + 1\n  end\nend\n";

#[test]
fn test_runs_use_the_ruby_that_providers_ruby_lsp_selects() {
    let d = tempfile::tempdir().unwrap();
    // The provider's Ruby lives in a folder that only `providers.ruby-lsp.env.PATH` names (a version manager's, which
    // a Dock launch never has on its PATH).
    let (bin, log) = (d.path().join("rubies/3.3/bin"), d.path().join("ran"));
    for tool in ["ruby", "bundle"] { stand_in(&bin.join(tool), &log); }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let env = serde_json::json!({ "GEM_HOME": "/gems/3.3", "GEM_PATH": "/gems/3.3:/gems/3.3@global", "PATH": path, "RUBYOPT": "-W0" });
    let ran = |log: &Path| std::fs::read_to_string(log).unwrap_or_default();

    // Plain Minitest in a bundle: `bundle exec ruby …`, the provider's `bundle`, with its gem environment.
    let gem = d.path().join("gem");
    let mut s = project_with(&gem, &[("Gemfile", "\n"), ("test/calc_test.rb", UNIT)], "test/calc_test.rb");
    ruby_provider_env(&mut s, &gem, env.clone());
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    let seen = ran(&log);
    assert!(seen.starts_with(&format!("ran={}\narg=exec\narg=ruby\narg=-Itest\n", bin.join("bundle").display())), "{seen}");
    assert!(seen.contains("\nGEM_HOME=/gems/3.3\nGEM_PATH=/gems/3.3:/gems/3.3@global\n") && seen.contains(&format!("\nPATH={path}\n")), "{seen}");
    let rubyopt = seen.lines().find_map(|l| l.strip_prefix("RUBYOPT=")).unwrap();
    assert!(rubyopt.starts_with("-W0 -r") && rubyopt.contains("lenz-test-reporter"), "the reporter joins the provider's RUBYOPT: {rubyopt}");
    assert!(s.state().messages.iter().any(|m| m == &format!("Running Minitest: test/calc_test.rb (Ruby from providers.ruby-lsp: {})", bin.join("ruby").display())), "{:?}", s.state().messages);
    drop(s);

    // Rails: `bin/rails` starts with `#!/usr/bin/env ruby`, which finds the provider's Ruby on the PATH it is given.
    std::fs::remove_file(&log).unwrap();
    let app = d.path().join("app");
    let mut s = project_with(&app, &[("Gemfile", "\n"), ("bin/rails", "#!/usr/bin/env ruby\n"), ("test/models/calc_test.rb", UNIT)], "test/models/calc_test.rb");
    std::fs::set_permissions(app.join("bin/rails"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    ruby_provider_env(&mut s, &app, env);
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    let seen = ran(&log);
    assert!(seen.starts_with(&format!("ran={}\narg={}\narg=test\narg=test/models/calc_test.rb\n", bin.join("ruby").display(), app.join("bin/rails").display())), "{seen}");
    assert!(seen.contains("\nGEM_HOME=/gems/3.3\n") && seen.contains("lenz-test-reporter"), "{seen}");
}

#[test]
fn without_a_provider_environment_a_test_run_keeps_lenz_s_own() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    // The stand-in runner prints what it was given: nothing of a provider, and the reporter alone in RUBYOPT's tail.
    let script = "#!/bin/sh\nprintf 'GEM_HOME=%s\\nPATH=%s\\nRUBYOPT=%s\\n' \"$GEM_HOME\" \"$PATH\" \"$RUBYOPT\" > \"$(dirname \"$0\")/../seen\"\n";
    let mut s = project_with(&root, &[("bin/rspec", script), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    std::fs::set_permissions(root.join("bin/rspec"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    let seen = std::fs::read_to_string(root.join("seen")).unwrap();
    let of = |key: &str| seen.lines().find_map(|l| l.strip_prefix(key)).unwrap().to_owned();
    assert_eq!(of("PATH="), std::env::var("PATH").unwrap_or_default());
    assert_eq!(of("GEM_HOME="), std::env::var("GEM_HOME").unwrap_or_default());
    assert!(of("RUBYOPT=").contains("lenz-test-reporter"), "{seen}");
    assert!(s.state().messages.iter().any(|m| m == "Running RSpec: spec/api_spec.rb"), "no Ruby is named: {:?}", s.state().messages);
}

#[test]
fn a_folder_runs_every_test_in_it_and_in_the_folders_inside_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let files = [
        ("Gemfile", "\n"), ("spec/api_spec.rb", SPEC), ("spec/models/user_spec.rb", SPEC), ("spec/models/admin/role_spec.rb", SPEC),
        ("spec/spec_helper.rb", "\n"), ("spec/support/factories.rb", "\n"), ("lib/api.rb", "class Api; end\n"),
        // a Minitest file under the same folder runs separately; an engine with its own Gemfile is another project
        ("spec/models/legacy_test.rb", "\n"), ("engines/billing/Gemfile", "\n"), ("engines/billing/spec/invoice_spec.rb", SPEC),
    ];
    let mut s = project_with(&root, &files, "spec/models/user_spec.rb");
    let args = || std::fs::read_to_string(root.join("args")).unwrap();
    let run = |s: &mut Session, command: Command| {
        let _ = std::fs::remove_file(root.join("args"));
        s.dispatch(command);
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        settle(s, |s| !s.state().test_results().running());
    };

    // From the editor: the active file's folder, with the folders inside it (not its helpers or support files).
    assert_eq!(s.disabled(CommandId::RunTestsInDirectory), None);
    let crate::actions::CatalogAction::Command(command) = s.action(CommandId::RunTestsInDirectory) else { panic!("disabled") };
    run(&mut s, command);
    let listed = args();
    let mut ran: Vec<&str> = listed.lines().filter(|l| !l.starts_with("cwd=")).collect();
    ran.sort();
    assert_eq!(ran, ["spec/models/admin/role_spec.rb", "spec/models/user_spec.rb"]);
    assert!(s.state().messages.iter().any(|m| m == "Running RSpec: spec/models (2 files)"), "{:?}", s.state().messages);
    assert!(s.state().messages.iter().any(|m| m == "1 test file in spec/models not run with them (another runner or project); run it separately"), "{:?}", s.state().messages);
    assert_eq!(s.state().terminal().active().unwrap().label(), "RSpec: spec/models (2 files)");
    // Rerun runs the same files under the same name.
    run(&mut s, Command::RerunTests { failed: false });
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 2);
    assert_eq!(s.state().terminal().active().unwrap().label(), "RSpec: spec/models (2 files)");

    // From the explorer: a highlighted folder, and the open folder itself; the engine's own project is left out.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec".into()), top: None }));
    run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 3, "{}", args());
    assert!(args().ends_with(&format!("cwd={}\n", root.display())), "from the project's root");
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(String::new()), top: None }));
    run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 3, "the engine's spec is another project's: {}", args());
    assert!(s.state().messages.iter().any(|m| m == "2 test files in . not run with them (another runner or project); run them separately"), "{:?}", s.state().messages);
    // The engine's folder runs its tests with its own runner, from its own root.
    let engine = root.join("engines/billing");
    fake_rspec(&engine);
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("engines/billing".into()), top: None }));
    run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(std::fs::read_to_string(engine.join("args")).unwrap(), format!("spec/invoice_spec.rb\ncwd={}\n", engine.display()));

    // A folder without tests, and an unsaved test file in the folder, are refused without starting anything.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("lib".into()), top: None }));
    s.dispatch(Command::RunTests(RunScope::Explorer));
    assert!(!s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m == "Run Tests: No tests in lib"), "{:?}", s.state().messages);
    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: "\n".into() }], kind: crate::text::EditKind::Paste });
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec".into()), top: None }));
    s.dispatch(Command::RunTests(RunScope::Explorer));
    assert!(!s.state().test_results().running());
    assert!(s.state().messages.iter().any(|m| m == "Run Tests: Save user_spec.rb first"), "{:?}", s.state().messages);
}

#[test]
fn a_host_hiding_run_shows_no_test_controls_and_a_line_click_starts_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    let tab = s.state().active().unwrap().id();
    assert!(s.state().has_test_controls(tab), "Lenz Code's own shows them");
    let host = crate::host::Host { hidden_groups: vec![crate::actions::CommandGroup::Run, crate::actions::CommandGroup::Terminal], hidden: vec![], plain: true, panel: true };
    s.dispatch(Command::SetHost(Some(host)));
    assert!(!s.state().has_test_controls(tab) && s.state().test_controls(tab, 0..100).is_empty() && s.state().test_control_tooltip(tab, 2).is_none());
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    assert!(!s.state().test_results().running() && !s.state().terminal().view(Panel::Run).shown(), "no run starts");
    s.dispatch(Command::SetHost(None));
    assert!(s.state().has_test_controls(tab));
}
