use super::*;
use crate::session::{On, RunWidget, Running};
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

pub(super) fn caret_to(s: &mut Session, line: usize) {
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
    s.run_agent(crate::terminal::Program { program: "/bin/cat".into(), args: vec![], env: vec![], cwd: root, label: "Claude Code".into(), tap: None }, "claude");
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    let terminal = s.state().terminal();
    assert!(terminal.view(Panel::Run).shown() && terminal.view(Panel::Agents).focused(), "the run shows in the Run panel");
    settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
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
    let rows: Vec<String> = s.state().test_rows().iter().map(|r| format!("{} {}", r.mark.unwrap().glyph(), r.name)).collect();
    assert_eq!(rows, ["✗ spec/api_spec.rb", "✗ Api", "✗ matches", "✓ passes"]);
    let details = s.state().test_details();
    assert!(details.iter().any(|d| matches!(d, crate::session::Detail::Message(m) if m.starts_with("expected:"))), "{details:?}");
    assert!(details.iter().any(|d| matches!(d, crate::session::Detail::Frame { line: 5, text, .. } if text.contains("block (2 levels)"))), "{details:?}");

    // Rerun Failed runs exactly the failed test; the passing one keeps its mark.
    std::fs::remove_file(root.join("args")).unwrap();
    s.dispatch(Command::RerunTests { failed: true });
    assert_eq!(marks(&s), [(2, '●'), (3, '●'), (7, '✓')]);
    settle(&mut s, tests_ended);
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
    assert_eq!(s.state().setting(CommandId::OpenDiffOnMismatch), Some(false), "off by default");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert!(!s.test_difference_pending(), "off: only Show Test Difference opens it");
    s.dispatch(Command::SetOpenDiffOnMismatch(true));
    s.dispatch(Command::RerunTests { failed: false });
    settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
    let args = std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args.starts_with("spec/api_spec.rb\nspec/café_spec.rb\ncwd="), "the changed source's test and the changed test: {args}");
}

/// A stand-in `bin/{name}` that notes each start (with its arguments) and end in `order`, waits for the file `go` when
/// `waits`, and reports `results`: file, line, test and whether it passed.
pub(super) fn stand_in_runner(root: &Path, name: &str, waits: bool, results: &[(&str, u32, &str, bool)]) {
    use std::os::unix::fs::PermissionsExt;
    let mut script = format!("#!/bin/sh\ncd \"$(dirname \"$0\")/..\"\necho \"start {name} $*\" >> order\necho \"{name} says hello\"\n");
    if waits { script.push_str("while [ ! -e go ]; do sleep 0.02; done\n") }
    for (file, line, test, passed) in results {
        let status = if *passed { "passed" } else { "failed" };
        script.push_str(&format!("echo '{{\"event\":\"example\",\"file\":\"{}\",\"line\":{line},\"name\":\"{test}\",\"status\":\"{status}\"}}' >> \"$LENZ_TEST_REPORT\"\n", root.join(file).display()));
    }
    script.push_str(&format!("echo \"end {name}\" >> order\nexit 1\n"));
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin").join(name), script).unwrap();
    std::fs::set_permissions(root.join("bin").join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// A `bin/rspec` that reports `events` (without their `file`, which is the spec) and then runs `end`.
fn reporting(root: &Path, events: &[&str], end: &str) {
    use std::os::unix::fs::PermissionsExt;
    let file = root.join("spec/api_spec.rb").display().to_string();
    let mut script = "#!/bin/sh\n".to_owned();
    for event in events { script.push_str(&format!("echo '{{\"file\":\"{file}\",{event}}}' >> \"$LENZ_TEST_REPORT\"\n")) }
    script.push_str(&format!("echo \"$*\" >> ran\necho reported\n{end}\n"));
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), script).unwrap();
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// The last run's results of the spec: each one's name, line and outcome.
fn last_results(s: &Session, root: &Path) -> Vec<(String, u32, Outcome)> {
    s.state().test_results().last_entries(&root.join("spec/api_spec.rb")).map(|e| (e.name.clone(), e.line, e.outcome)).collect()
}

/// A loop writes two tests on one line: the later one's pass does not hide the failure, for the mark and for Rerun Failed.
#[test]
fn examples_of_a_loop_keep_every_result() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let spec = "RSpec.describe \"Api\" do\n  [1, 2].each do |n|\n    # both\n    it \"adds #{n}\" do\n    end\n  end\nend\n";
    reporting(&root, &[r#""event":"example","line":4,"name":"Api adds 1","status":"failed","message":"no""#, r#""event":"example","line":4,"name":"Api adds 2","status":"passed""#], "exit 1");
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", spec)], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert_eq!(last_results(&s, &root), [("Api adds 1".into(), 4, Outcome::Failed), ("Api adds 2".into(), 4, Outcome::Passed)]);
    assert_eq!(marks(&s), [(0, '✗'), (3, '✗')]);
    assert_eq!(s.state().test_results().failures().map(|(_, e)| e.name.as_str()).collect::<Vec<_>>(), ["Api adds 1"]);
    // Both failed: their line runs both again, once.
    reporting(&root, &[1, 2].map(|n| format!(r#""event":"example","line":4,"name":"Api adds {n}","status":"failed","message":"no""#)).each_ref().map(|e| e.as_str()), "exit 1");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert_eq!(s.state().test_results().failures().count(), 2);
    // Neither old result is left, and while it runs the mark says so.
    reporting(&root, &[r#""event":"example","line":4,"name":"Api adds 1","status":"passed""#], "exit 0");
    std::fs::remove_file(root.join("ran")).unwrap();
    s.dispatch(Command::RerunTests { failed: true });
    assert_eq!(marks(&s), [(0, '●'), (3, '●')]);
    settle(&mut s, tests_ended);
    let ran = std::fs::read_to_string(root.join("ran")).unwrap();
    assert!(ran.trim().ends_with("spec/api_spec.rb:4") && ran.matches("api_spec.rb").count() == 1, "{ran}");
    assert_eq!(last_results(&s, &root), [("Api adds 1".into(), 4, Outcome::Passed)]);
    assert_eq!(marks(&s), [(0, '✓'), (3, '✓')]);
}

#[test]
fn two_examples_of_one_name_keep_both_results() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let spec = "RSpec.describe \"Api\" do\n\n\n  it \"works\" do\n  end\n\n\n  it \"works\" do\n  end\nend\n";
    reporting(&root, &[r#""event":"example","line":4,"name":"Api works","status":"failed","message":"no""#, r#""event":"example","line":8,"name":"Api works","status":"passed""#], "exit 1");
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", spec)], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert_eq!(last_results(&s, &root), [("Api works".into(), 4, Outcome::Failed), ("Api works".into(), 8, Outcome::Passed)]);
    assert_eq!(marks(&s), [(0, '✗'), (3, '✗'), (7, '✓')]);
    assert_eq!(s.state().test_results().failures().map(|(_, e)| e.line).collect::<Vec<_>>(), [4]);
}

/// What Stop interrupted did not fail; what a crash interrupted did.
#[test]
fn a_stopped_test_is_no_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let begins = [r#""event":"example","line":8,"name":"Api passes","status":"passed""#, r#""event":"begin","line":4,"name":"Api matches""#];
    reporting(&root, &begins, "exec sleep 30");
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    for stop in [Command::StopTestRun, Command::StopLaunch(On::Tab)] {
        let _ = std::fs::remove_file(root.join("ran"));
        s.dispatch(Command::RunTests(RunScope::File));
        settle(&mut s, |s| root.join("ran").exists() && s.state().test_results().begun().len() == 1);
        assert_eq!(s.state().test_results().begun()[0], (root.join("spec/api_spec.rb"), 4, "Api matches".into()));
        s.dispatch(stop);
        settle(&mut s, tests_ended);
        assert_eq!(last_results(&s, &root), [("Api passes".into(), 8, Outcome::Passed), ("Api matches".into(), 4, Outcome::Stopped)]);
        assert_eq!(s.state().test_results().failures().count(), 0);
        assert_eq!(s.disabled(CommandId::RerunFailedTests), Some("No failed tests in the last run"));
        assert_eq!(marks(&s), [(2, '✓'), (3, '▶'), (7, '✓')]);
        assert_eq!(s.state().test_results().last_summary(), crate::test_results::Summary { passed: 1, failed: 0, skipped: 0 });
    }
}

#[test]
fn a_crashed_test_is_still_an_error() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    reporting(&root, &[r#""event":"begin","line":4,"name":"Api matches""#], "exit 1");
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC)], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    assert_eq!(last_results(&s, &root), [("Api matches".into(), 4, Outcome::Error)]);
    let messages: Vec<_> = s.state().test_results().failures().map(|(_, e)| e.message.clone()).collect();
    assert_eq!(messages, [Some("It did not finish".to_owned())]);
    assert!(s.state().test_results().begun().is_empty());
}

/// The run's files stay known when it ends, also those that nothing was reported of.
#[test]
fn the_files_of_the_last_run_stay_when_it_ends() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    reporting(&root, &[r#""event":"example","line":4,"name":"Api matches","status":"passed""#], "while [ ! -e go ]; do sleep 0.02; done");
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC), ("spec/tax_spec.rb", SPEC)], "spec/api_spec.rb");
    s.dispatch(Command::RunTests(RunScope::Directory));
    let files = [root.join("spec/api_spec.rb"), root.join("spec/tax_spec.rb")];
    settle(&mut s, |s| !last_results(s, &root).is_empty());
    let results = s.state().test_results();
    assert!(results.last_files().iter().eq(&files) && files.iter().all(|f| results.still_runs(f)), "{:?}", results.last_files());
    std::fs::write(root.join("go"), "").unwrap();
    settle(&mut s, tests_ended);
    let results = s.state().test_results();
    assert!(results.last_files().iter().eq(&files) && !files.iter().any(|f| results.still_runs(f)), "{:?}", results.last_files());
}

/// The runners' starts and ends, without what they ran.
fn order(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join("order")).unwrap_or_default().lines().map(|l| l.split(' ').take(2).collect::<Vec<_>>().join(" ")).collect()
}

const C_TEST: &str = "class CTest < Minitest::Test\n  def test_x\n  end\n\n  def test_y\n  end\nend\n";
const RSPEC_RESULTS: [(&str, u32, &str, bool); 3] = [("spec/a_spec.rb", 4, "Api matches", false), ("spec/a_spec.rb", 8, "Api passes", true), ("spec/b_spec.rb", 8, "Api passes", true)];
const MINITEST_RESULTS: [(&str, u32, &str, bool); 2] = [("spec/c_test.rb", 2, "CTest#test_x", true), ("spec/c_test.rb", 5, "CTest#test_y", false)];

/// A project whose folder `spec` holds two RSpec files and a Minitest one, that one open.
pub(super) fn project_with_two_frameworks(root: &Path) -> Session {
    let mut s = project_with(root, &[("Gemfile", "\n"), ("spec/a_spec.rb", SPEC), ("spec/b_spec.rb", SPEC), ("spec/c_test.rb", C_TEST)], "spec/c_test.rb");
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec".into()), top: None }));
    s
}

pub(super) fn test_run_over(s: &mut Session) {
    settle(s, tests_ended);
}

/// The run is over: its results are read and its tab has ended. Until the tab has, the same tests are not run again.
pub(super) fn tests_ended(s: &Session) -> bool {
    !s.state().test_results().running() && !s.state().terminal().view(Panel::Run).tabs().any(|t| t.running())
}

pub(super) fn run_tabs(s: &Session) -> Vec<(crate::terminal::Id, String)> {
    s.state().terminal().view(Panel::Run).tabs().map(|t| (t.id(), t.label().to_owned())).collect()
}

pub(super) fn screen(s: &Session, id: crate::terminal::Id) -> String {
    let tab = s.state().terminal().view(Panel::Run).tabs().find(|t| t.id() == id).unwrap();
    tab.frame().map(|f| f.cells.iter().map(|c| c.text.as_str()).collect()).unwrap_or_default()
}

#[test]
fn a_folder_with_two_frameworks_runs_both_in_turn_as_one_list() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", true, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    assert_eq!(marks(&s), [(0, '●'), (1, '●'), (4, '●')], "the second group's tests show as running from the start");
    settle(&mut s, |_| order(&root) == ["start rspec"]);
    std::fs::write(root.join("go"), "").unwrap();
    test_run_over(&mut s);
    assert_eq!(order(&root), ["start rspec", "end rspec", "start rails", "end rails"], "the most files first, one at a time");
    let failures: Vec<&str> = s.state().test_results().failures().map(|(_, e)| e.name.as_str()).collect();
    assert_eq!(failures, ["Api matches", "CTest#test_y"]);
    assert_eq!(marks(&s), [(0, '✗'), (1, '✓'), (4, '✗')]);
    let said: Vec<&String> = s.state().messages.iter().collect();
    assert_eq!(said[said.len() - 5..], ["Running RSpec: spec (2 files)", "RSpec: spec (2 files): 2 passed, 1 failed", "Running Minitest: spec (1 file)", "Minitest: spec (1 file): 1 passed, 1 failed", "Tests: 3 passed, 2 failed in 2 groups"]);
    // Each in a tab of its own, which the next run takes again.
    let tabs = run_tabs(&s);
    assert_eq!(tabs.iter().map(|(_, l)| l.as_str()).collect::<Vec<_>>(), ["RSpec: spec (2 files)", "Minitest: spec (1 file)"]);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    test_run_over(&mut s);
    assert_eq!(run_tabs(&s), tabs);
    s.dispatch(Command::ShowTestResults);
    assert!(s.state().test_heading().1.starts_with("2 failed · 3 passed · "), "{:?}", s.state().test_heading());
}

#[test]
fn changed_tests_of_two_projects_run_in_turn() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root.join("a"), "rspec", false, &[("spec/x_spec.rb", 8, "Api passes", true), ("spec/y_spec.rb", 8, "Api passes", true)]);
    stand_in_runner(&root.join("b"), "rspec", false, &[("spec/z_spec.rb", 4, "Api matches", false)]);
    let files = [("a/Gemfile", "\n"), ("a/spec/x_spec.rb", SPEC), ("a/spec/y_spec.rb", SPEC), ("b/Gemfile", "\n"), ("b/spec/z_spec.rb", SPEC)];
    let mut s = project_with(&root, &files, "b/spec/z_spec.rb");
    let git = |args: &[&str]| assert!(std::process::Command::new("git").current_dir(&root).args(args).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q"]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "add", "."]);
    git(&["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base"]);
    for (file, text) in files.iter().filter(|(f, _)| f.ends_with(".rb")) { std::fs::write(root.join(file), format!("{text}\n")).unwrap(); }
    // Every group's files are looked at before the first starts: `b`, the second, holds the open one.
    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: "\n".into() }], kind: crate::text::EditKind::Paste });
    s.dispatch(Command::RunChangedTests { branch: false });
    settle(&mut s, |s| s.state().messages.iter().any(|m| m == "Run Tests: Save z_spec.rb first"));
    assert!(!s.state().test_results().running() && !root.join("a/order").exists());
    s.dispatch(Command::Undo { tab });
    s.dispatch(Command::RunChangedTests { branch: false });
    settle(&mut s, |s| s.state().test_results().running());
    test_run_over(&mut s);
    let ran = |p: &str| std::fs::read_to_string(root.join(p).join("order")).unwrap();
    assert_eq!((ran("a"), ran("b")), ("start rspec spec/x_spec.rb spec/y_spec.rb\nend rspec\n".into(), "start rspec spec/z_spec.rb\nend rspec\n".into()), "each with its own runner, in its own project");
    let said: Vec<&String> = s.state().messages.iter().collect();
    assert_eq!(said[said.len() - 4..], ["RSpec: a (2 files): 2 passed, 0 failed", "Running RSpec: b (1 file)", "RSpec: b (1 file): 0 passed, 1 failed", "Tests: 2 passed, 1 failed in 2 groups"]);
}

#[test]
fn the_groups_of_a_run_go_on_when_another_folder_opens() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let (first, other) = (root.join("first"), root.join("other"));
    std::fs::create_dir_all(&other).unwrap();
    stand_in_runner(&first, "rspec", true, &RSPEC_RESULTS);
    stand_in_runner(&first, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&first);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    settle(&mut s, |_| order(&first) == ["start rspec"]);
    s.dispatch(Command::OpenRoot(other.clone()));
    settle(&mut s, |s| s.state().project().is_some_and(|p| p.root() == other));
    std::fs::write(first.join("go"), "").unwrap();
    test_run_over(&mut s);
    assert_eq!(order(&first), ["start rspec", "end rspec", "start rails", "end rails"], "{:?}", s.state().messages);
    assert_eq!(s.state().messages.iter().last().unwrap(), "Tests: 3 passed, 2 failed in 2 groups");
}

#[test]
fn restarting_the_tab_of_tests_that_ended_runs_them_again_with_their_results() {
    use crate::terminal::Command as T;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", false, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    test_run_over(&mut s);
    let second = run_tabs(&s)[1].0;
    s.dispatch(Command::RunTests(RunScope::File));
    test_run_over(&mut s);
    std::fs::remove_file(root.join("order")).unwrap();
    s.dispatch(Command::Terminal(T::Restart));
    assert!(s.state().test_results().running() && s.disabled_on(CommandId::StopLaunch, &On::Tab).is_none(), "{:?}", s.state().messages);
    test_run_over(&mut s);
    assert_eq!(order(&root), ["start rails", "end rails"]);
    // The second group's tab is of an older run: nothing would read its results.
    s.dispatch(Command::Terminal(T::Activate(second)));
    s.dispatch(Command::Terminal(T::Restart));
    assert_eq!(s.state().messages.iter().last().unwrap(), "An older test run: run its tests from the editor again");
    assert!(!s.state().terminal().active().unwrap().starting());
}

#[test]
fn a_group_that_cannot_start_does_not_hold_the_others() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", false, &[]);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS[..1]);
    let mut s = project_with_two_frameworks(&root);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    test_run_over(&mut s);
    let said: Vec<&String> = s.state().messages.iter().collect();
    assert_eq!(said[said.len() - 4..], ["RSpec: spec (2 files): no results reported (Exited with status 1)", "Running Minitest: spec (1 file)", "Minitest: spec (1 file): 1 passed, 0 failed", "Tests: 1 passed, 0 failed in 2 groups; 1 group reported nothing"]);
    let first = run_tabs(&s)[0].0;
    assert!(screen(&s, first).contains("rspec says hello"), "{:?}", screen(&s, first));
}

#[test]
fn stop_ends_every_group() {
    use crate::terminal::Command as T;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", true, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    // Stop, then closing the first one's tab.
    for close in [false, true] {
        let _ = std::fs::remove_file(root.join("order"));
        s.dispatch(Command::RunTests(RunScope::Explorer));
        settle(&mut s, |_| order(&root) == ["start rspec"]);
        if close {
            s.dispatch(Command::Terminal(T::Close));
            let ticket = s.state().terminal().prompt().unwrap().ticket;
            s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        } else {
            s.dispatch(Command::StopLaunch(On::Tab));
        }
        test_run_over(&mut s);
        assert_eq!((order(&root), marks(&s)), (vec!["start rspec".to_owned()], vec![(0, '▶'), (1, '▶'), (4, '▶')]), "the second never starts");
        assert_eq!(s.state().messages.iter().last().unwrap(), "Stopped: Minitest: spec (1 file) not run");
    }
}

#[test]
fn rerun_runs_every_group_and_rerun_failed_only_the_failed_ones_by_group() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", true, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    // Rerun while the first group runs: both start again.
    s.dispatch(Command::RunTests(RunScope::Explorer));
    settle(&mut s, |_| order(&root) == ["start rspec"]);
    s.dispatch(Command::Relaunch(On::Tab));
    assert_eq!(s.state().messages.iter().last().unwrap(), "Restarting Tests (2 groups)…");
    settle(&mut s, |_| order(&root) == ["start rspec", "start rspec"]);
    std::fs::write(root.join("go"), "").unwrap();
    test_run_over(&mut s);
    assert_eq!(order(&root), ["start rspec", "start rspec", "end rspec", "start rails", "end rails"]);
    assert!(!s.state().messages.iter().any(|m| m.contains("not run")), "{:?}", s.state().messages);
    // Rerun once it is over, from either group's tab.
    for (i, _) in run_tabs(&s) {
        std::fs::remove_file(root.join("order")).unwrap();
        s.dispatch(Command::Terminal(crate::terminal::Command::Activate(i)));
        s.dispatch(Command::Relaunch(On::Tab));
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        test_run_over(&mut s);
        assert_eq!(order(&root).len(), 4);
    }
    std::fs::remove_file(root.join("order")).unwrap();
    s.dispatch(Command::RerunTests { failed: true });
    test_run_over(&mut s);
    let ran = std::fs::read_to_string(root.join("order")).unwrap();
    let starts: Vec<&str> = ran.lines().filter(|l| l.starts_with("start")).collect();
    assert_eq!(starts, ["start rspec spec/a_spec.rb:4", "start rails test spec/c_test.rb:5"], "{ran}");
}

#[test]
fn the_next_group_does_not_take_the_screen() {
    use crate::terminal::Command as T;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", true, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    let run = |s: &mut Session, meanwhile: &dyn Fn(&mut Session)| {
        for file in ["go", "order"] { let _ = std::fs::remove_file(root.join(file)); }
        s.dispatch(Command::RunTests(RunScope::Explorer));
        settle(s, |_| order(&root) == ["start rspec"]);
        meanwhile(s);
        std::fs::write(root.join("go"), "").unwrap();
        test_run_over(s);
        let view = s.state().terminal().view(Panel::Run);
        (view.shown(), view.focused(), view.active().map(|t| t.label().split(':').next().unwrap_or_default().to_owned()).unwrap_or_default())
    };
    assert_eq!(run(&mut s, &|_| {}), (true, false, "Minitest".into()), "it follows the one that was in front, without the keys");
    assert_eq!(run(&mut s, &|s| { s.dispatch(Command::Terminal(T::Focus(true))); }), (true, true, "RSpec".into()), "the keys stay in the tab they were in");
    let hidden = run(&mut s, &|s| { s.dispatch(Command::Terminal(T::Hide(Panel::Run))); });
    assert_eq!((hidden.0, hidden.1), (false, false), "a hidden panel stays hidden");
}

/// A project whose `.lenz/run.toml` has the test configuration “Api” and the program “Wait”, with a stand-in
/// `bin/rspec` and, for Debug, a stand-in `rdbg` that runs the command it is given.
pub(super) fn project_with_test_configuration(root: &Path) -> Session {
    use std::os::unix::fs::PermissionsExt;
    fake_rspec(root);
    std::fs::create_dir_all(root.join("tools")).unwrap();
    std::fs::write(root.join("tools/rdbg"), "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n").unwrap();
    std::fs::set_permissions(root.join("tools/rdbg"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    std::fs::write(root.join(crate::run_config::FILE), format!("[[configuration]]\nname = \"Api\"\nkind = \"rspec\"\npath = \"spec/api_spec.rb\"\nargs = [\"--seed\", \"1\"]\nenv = {{ X = \"1\", PATH = \"{path}\" }}\n\n\
        [[configuration]]\nname = \"Wait\"\nkind = \"command\"\nprogram = \"sleep\"\nargs = [\"30\"]\n")).unwrap();
    let mut s = project_with(root, &[("spec/api_spec.rb", SPEC), ("spec/other_spec.rb", "RSpec.describe \"Other\" do\nend\n")], "spec/api_spec.rb");
    settle(&mut s, |s| s.state().run_selected() == Some("Api"));
    s
}

/// The variable `name` of the program in the active terminal tab.
fn variable(s: &Session, name: &str) -> Option<String> {
    s.state().terminal().active()?.program()?.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.to_string_lossy().into_owned())
}

#[test]
fn a_test_configuration_runs_as_the_buttons_do_with_its_own_arguments() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let ran = |s: &mut Session| {
        settle(s, tests_ended);
        let args = std::fs::read_to_string(root.join("args")).unwrap();
        std::fs::remove_file(root.join("args")).unwrap();
        args.lines().filter(|l| !l.starts_with("cwd=")).map(str::to_owned).collect::<Vec<_>>()
    };
    let own = ["spec/api_spec.rb", "--seed", "1"];

    s.dispatch(Command::LaunchSelected { debug: false });
    assert_eq!(marks(&s), [(2, '●'), (3, '●'), (7, '●')]);
    // One run at a time, however it is started.
    s.dispatch(Command::Launch { name: "Api".into(), debug: false });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: A test run is in progress"));
    assert_eq!(ran(&mut s), own);
    assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (7, '✓')]);
    assert_eq!((s.disabled(CommandId::ShowTestDifference), s.state().run_selected()), (None, Some("Api")));
    assert_eq!((s.state().terminal().active().unwrap().label(), variable(&s, "X").as_deref()), ("Api", Some("1")));
    assert!(s.state().messages.iter().any(|m| m.contains("Api: 1 passed, 1 failed")), "{:?}", s.state().messages);

    for again in [Command::RerunTests { failed: false }, Command::Relaunch(On::Focus)] {
        s.dispatch(again);
        assert_eq!((ran(&mut s), variable(&s, "X").as_deref()), (own.map(str::to_owned).to_vec(), Some("1")));
    }
    // The failed tests, and the button beside one, run without the configuration's own settings.
    for command in [Command::RerunTests { failed: true }, Command::RunTests(RunScope::Line(3))] {
        s.dispatch(command);
        assert_eq!((ran(&mut s), variable(&s, "X")), (vec!["spec/api_spec.rb:4".to_owned()], None));
    }
    // The run widget's choice is still what Rerun Program runs.
    s.dispatch(Command::Relaunch(On::Focus));
    assert_eq!(ran(&mut s), own);

    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: "\n".into() }], kind: crate::text::EditKind::Paste });
    s.dispatch(Command::Launch { name: "Api".into(), debug: false });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: Save api_spec.rb first"));
    assert!(!s.state().test_results().running() && !root.join("args").exists());
}

#[test]
fn a_test_configuration_runs_beside_a_program_and_stop_ends_the_chosen_one() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\nexec sleep 30\n").unwrap();
    s.dispatch(Command::Launch { name: "Wait".into(), debug: false });
    s.dispatch(Command::Launch { name: "Api".into(), debug: false });
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    s.dispatch(Command::Launch { name: "Api".into(), debug: true });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: A test run is in progress"));
    settle(&mut s, |s| s.state().terminal().tabs().iter().filter(|t| t.running()).count() == 2);
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!(s.disabled(CommandId::StopLaunch), None, "the program goes on");
    s.dispatch(Command::Launch { name: "Api".into(), debug: true });
    assert_eq!((s.running("Api"), s.running("Wait")), (Some(Running::Debugged), Some(Running::Runs)), "{:?}", s.state().messages);
    for name in ["Api", "Wait"] { s.dispatch(Command::StopLaunch(On::Named(name.into()))); }
    settle(&mut s, |s| s.disabled(CommandId::StopLaunch).is_some());
    // With no program, Stop is the test run's.
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    assert_eq!(s.disabled(CommandId::StopLaunch), None);
    s.dispatch(Command::StopLaunch(On::Focus));
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!(s.disabled(CommandId::StopLaunch), Some("Nothing is running"));
}

#[test]
fn a_refused_test_configuration_is_not_what_rerun_runs() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    s.dispatch(Command::Launch { name: "Wait".into(), debug: false });
    settle(&mut s, |s| s.state().terminal().tabs().iter().any(|t| t.running()));
    let (tab, expected) = (s.state().active().unwrap().id(), s.state().current_source().unwrap().key());
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: 0..0, text: "\n".into() }], kind: crate::text::EditKind::Paste });
    s.dispatch(Command::Launch { name: "Api".into(), debug: false });
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: Save api_spec.rb first"));
    s.dispatch(Command::Relaunch(On::Focus));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Restarting Wait…"));
}

#[test]
fn rerun_on_a_running_test_run_stops_it_and_runs_it_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\necho x >> starts\nexec sleep 30\n").unwrap();
    let starts = |root: &Path| std::fs::read_to_string(root.join("starts")).unwrap_or_default().lines().count();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |_| starts(&root) == 1);
    for _ in 0..2 { s.dispatch(Command::Relaunch(On::Tab)); }
    settle(&mut s, |s| starts(&root) == 2 && s.state().test_results().running());
    assert_eq!(s.state().terminal().view(Panel::Run).tabs().count(), 1);
    s.dispatch(Command::StopTestRun);
    assert!(s.state().terminal().prompt().is_none(), "it asks nothing");
    settle(&mut s, tests_ended);
    assert_eq!(starts(&root), 2);
}

#[test]
fn a_test_debugged_at_the_caret_is_what_rerun_debugs_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    ruby_provider_env(&mut s, &root, serde_json::json!({"PATH": path}));
    caret_to(&mut s, 3);
    let args = |s: &Session| s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).filter(|a| !a.contains(".sock")).collect::<Vec<_>>();
    s.dispatch(Command::DebugTests(RunScope::Caret));
    settle(&mut s, |s| tests_ended(s) && s.disabled(CommandId::StopLaunch).is_some());
    let first = args(&s);
    assert!(first.iter().any(|a| a.contains("api_spec.rb:4")), "{first:?}");
    for on in [On::Session, On::Focus] {
        s.dispatch(Command::Relaunch(on));
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        settle(&mut s, |s| tests_ended(s) && s.disabled(CommandId::StopLaunch).is_some());
        assert_eq!(args(&s), first);
    }
}

#[test]
fn a_test_is_debugged_beside_running_programs() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\nexec sleep 30\n").unwrap();
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    ruby_provider_env(&mut s, &root, serde_json::json!({"PATH": path}));
    s.dispatch(Command::Launch { name: "Wait".into(), debug: true });
    assert_eq!(s.running("Wait"), Some(Running::Debugged), "{:?}", s.state().messages);
    caret_to(&mut s, 3);
    let args = |s: &Session| s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).filter(|a| !a.contains(".sock")).collect::<Vec<_>>();
    let labels = |s: &Session| s.state().debug_sessions().into_iter().map(|r| r.label).collect::<Vec<_>>();
    s.dispatch(Command::DebugTests(RunScope::Caret));
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    let (first, both) = (args(&s), labels(&s));
    assert!(both.len() == 2 && both[0] == "Wait" && both[1].contains("api_spec.rb") && !both[1].starts_with("Debug"), "{both:?}");
    s.dispatch(Command::DebugTests(RunScope::Caret));
    assert_eq!(s.state().messages.last().map(String::as_str), Some("Run Tests: A test run is in progress"));
    s.dispatch(Command::StopLaunch(On::Session));
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!(s.running("Wait"), Some(Running::Debugged));
    s.dispatch(Command::Relaunch(On::Session));
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    assert_eq!((args(&s), labels(&s)), (first, both));
}

#[test]
fn a_configuration_is_not_run_again_in_another_folder() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root.join("one"));
    s.dispatch(Command::LaunchSelected { debug: false });
    settle(&mut s, tests_ended);
    assert_eq!((s.disabled(CommandId::Relaunch), s.disabled(CommandId::RerunTests)), (None, None));
    std::fs::create_dir_all(root.join("two")).unwrap();
    s.dispatch(Command::OpenRoot(root.join("two")));
    assert_eq!((s.disabled(CommandId::Relaunch), s.disabled(CommandId::RerunTests)), (Some("Nothing was run yet"), Some("No test run yet")));
}

#[test]
fn debugging_a_test_configuration_runs_the_same_command_under_the_debugger() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    s.dispatch(Command::LaunchSelected { debug: true });
    assert!(s.state().debug().is_some(), "{:?}", s.state().messages);
    let program = s.state().terminal().active().unwrap().program().unwrap().clone();
    let args: Vec<String> = program.args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
    assert_eq!((&*program.program.to_string_lossy(), &args[args.len() - 5..]), ("rdbg", &["--", &*root.join("bin/rspec").to_string_lossy(), "spec/api_spec.rb", "--seed", "1"].map(str::to_owned)[..]));
    settle(&mut s, tests_ended);
    assert_eq!(marks(&s), [(2, '✗'), (3, '✗'), (7, '✓')]);
}

#[test]
fn a_file_lenz_cannot_test_says_so_without_naming_a_language() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    let mut s = project_with(&root, &[("app/x.rb", "class X\nend\n"), ("x.lua", "x = 1\n")], "app/x.rb");
    assert_eq!((s.disabled(CommandId::RunTestAtCaret), s.disabled(CommandId::RunTestsInFile)), (Some("No tests in this file"), None));
    s.dispatch(Command::OpenRetained(root.join("x.lua")));
    settle(&mut s, |s| s.state().active().is_some_and(|t| t.title() == "x.lua") && s.state().current_source().is_some());
    for id in [CommandId::RunTestAtCaret, CommandId::RunTestsInFile, CommandId::DebugTestAtCaret] { assert_eq!(s.disabled(id), Some("Lenz has no test runner for this kind of file yet"), "{id:?}") }
    assert_eq!(s.disabled(CommandId::CreateTest), Some("Lenz cannot create tests for this kind of file yet"));
    assert!(!s.tab_menu().contains(&MenuEntry::Command(CommandId::RunTestsInFile)));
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
    settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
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
        // Closing the tab asks; Stop does not.
        if close {
            s.dispatch(Command::Terminal(T::Close));
            let ticket = s.state().terminal().prompt().unwrap().ticket;
            s.dispatch(Command::Terminal(T::Confirm { ticket, accept: true }));
        } else {
            s.dispatch(Command::StopTestRun);
        }
        settle(&mut s, tests_ended);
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
    settle(&mut s, tests_ended);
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
    assert_eq!(menu[..5], [MenuEntry::Command(CommandId::RunTestAtCaret), MenuEntry::Command(CommandId::DebugTestAtCaret), MenuEntry::Command(CommandId::RunTestsInFile), MenuEntry::Command(CommandId::RunTestsInDirectory), MenuEntry::Separator]);
    assert_eq!(s.tab_menu()[..3], [MenuEntry::Command(CommandId::RunTestsInFile), MenuEntry::Command(CommandId::RunTestsInDirectory), MenuEntry::Separator]);
    caret_to(&mut s, 8);
    let crate::actions::CatalogAction::Command(command) = s.action(CommandId::RunTestAtCaret) else { panic!("disabled") };
    s.dispatch(command);
    settle(&mut s, tests_ended);
    let args = || std::fs::read_to_string(root.join("args")).unwrap();
    assert!(args().starts_with("spec/api_spec.rb:8\n"), "{}", args());

    // The explorer's highlighted source file runs its test, whole.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("lib/api.rb".into()), top: None }));
    assert!(s.tree_menu().contains(&MenuEntry::Command(CommandId::RunExplorerTests)));
    assert_eq!(s.disabled(CommandId::RunExplorerTests), None);
    let crate::actions::CatalogAction::Command(command) = s.action(CommandId::RunExplorerTests) else { panic!("disabled") };
    s.dispatch(command);
    settle(&mut s, tests_ended);
    assert!(args().ends_with(&format!("spec/api_spec.rb\ncwd={}\n", root.display())), "{}", args());
    for (selected, why) in [("notes.txt", Some("Lenz has no test runner for this kind of file yet")), ("spec", None), ("gone.rb", Some("Highlight a file or a folder in the explorer"))] {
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

/// Debug stands beside Run: in the text's menu, in the menu of a run mark, and in what the mark says when pointed at.
#[test]
fn debug_stands_beside_run_in_the_menus_and_the_tooltip() {
    use MenuEntry::Command as C;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    std::fs::create_dir_all(&root).unwrap();
    fake_rspec(&root);
    let mut s = project_with(&root, &[("Gemfile", "\n"), ("spec/api_spec.rb", SPEC), ("lib/api.rb", "class Api\nend\n")], "spec/api_spec.rb");
    caret_to(&mut s, 3);
    assert_eq!(s.context_menu()[..3], [C(CommandId::RunTestAtCaret), C(CommandId::DebugTestAtCaret), C(CommandId::RunTestsInFile)]);
    assert_eq!(s.test_mark_menu(), [C(CommandId::RunTestAtCaret), C(CommandId::DebugTestAtCaret)]);
    assert_eq!(s.key_hint(CommandId::DebugTestAtCaret).as_deref(), Some("Ctrl+Shift+F9"));
    assert_eq!(s.disabled(CommandId::DebugTestAtCaret), None);
    assert_eq!(s.caret_test_tooltip().as_deref(), Some("Run “Api matches” · right-click to debug"));
    open_and_settle(&mut s, &root.join("lib/api.rb"));
    assert_eq!(s.test_mark_menu(), [], "no tests, no marks");
}

/// A stand-in program at `path`: it appends its own path, its arguments and the Ruby variables it was given to `log`.
fn stand_in(path: &Path, log: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let script = format!("#!/bin/sh\n{{ printf 'ran=%s\\n' \"$0\"; printf 'arg=%s\\n' \"$@\"; printf 'GEM_HOME=%s\\nGEM_PATH=%s\\nRUBYOPT=%s\\nPATH=%s\\n' \"$GEM_HOME\" \"$GEM_PATH\" \"$RUBYOPT\" \"$PATH\"; }} >> '{}'\n", log.display());
    std::fs::write(path, script).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(super) fn ruby_provider_env(s: &mut Session, dir: &Path, env: serde_json::Value) {
    provider_env(s, dir, "ruby-lsp", env);
}

/// The language server `id` given `env` in the session's settings file, read again as after a restart.
pub(super) fn provider_env(s: &mut Session, dir: &Path, id: &str, env: serde_json::Value) { provider(s, dir, id, "env", env) }

/// A `PATH` of the project's `tools` and the computer's own folders, without the programs whose names begin with `left_out`. A
/// folder that has one is stood in for by links to its others.
pub(super) fn path_without(root: &Path, left_out: &str) -> String {
    let own = std::env::var_os("PATH").unwrap_or_default();
    let names = |dir: &Path| -> Vec<std::ffi::OsString> { std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name()).collect() };
    let is = |name: &std::ffi::OsString| name.to_string_lossy().starts_with(left_out);
    let folders = std::env::split_paths(&own).enumerate().map(|(i, dir)| {
        let all = names(&dir);
        if !all.iter().any(is) { return dir }
        let links = root.join("tools/path").join(i.to_string());
        std::fs::create_dir_all(&links).unwrap();
        for name in all.iter().filter(|n| !is(n)) { std::os::unix::fs::symlink(dir.join(name), links.join(name)).unwrap() }
        links
    });
    std::env::join_paths(std::iter::once(root.join("tools")).chain(folders)).unwrap().into_string().unwrap()
}

/// Sets `key` of provider `id`.
pub(super) fn provider(s: &mut Session, dir: &Path, id: &str, key: &str, value: serde_json::Value) {
    let providers = dir.join("config/lenz-code/providers.json");
    let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(&providers).unwrap()).unwrap();
    settings["providers"][id][key] = value;
    std::fs::write(providers, settings.to_string()).unwrap();
    s.state.semantics.reload_runtime(id);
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
    settle(&mut s, tests_ended);
    let seen = ran(&log);
    assert!(seen.starts_with(&format!("ran={}\narg=exec\narg=ruby\narg=-Itest\n", bin.join("bundle").display())), "{seen}");
    assert!(seen.contains("\nGEM_HOME=/gems/3.3\nGEM_PATH=/gems/3.3:/gems/3.3@global\n") && seen.contains(&format!("\nPATH={path}\n")), "{seen}");
    let rubyopt = seen.lines().find_map(|l| l.strip_prefix("RUBYOPT=")).unwrap();
    assert!(rubyopt.starts_with("-W0 -r") && rubyopt.contains("lenz_test_reporter"), "the reporter joins the provider's RUBYOPT: {rubyopt}");
    assert!(s.state().messages.iter().any(|m| m == &format!("Running Minitest: test/calc_test.rb (Ruby from providers.ruby-lsp: {})", bin.join("ruby").display())), "{:?}", s.state().messages);
    drop(s);

    // Rails: `bin/rails` starts with `#!/usr/bin/env ruby`, which finds the provider's Ruby on the PATH it is given.
    std::fs::remove_file(&log).unwrap();
    let app = d.path().join("app");
    let mut s = project_with(&app, &[("Gemfile", "\n"), ("bin/rails", "#!/usr/bin/env ruby\n"), ("test/models/calc_test.rb", UNIT)], "test/models/calc_test.rb");
    std::fs::set_permissions(app.join("bin/rails"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    ruby_provider_env(&mut s, &app, env);
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, tests_ended);
    let seen = ran(&log);
    assert!(seen.starts_with(&format!("ran={}\narg={}\narg=test\narg=test/models/calc_test.rb\n", bin.join("ruby").display(), app.join("bin/rails").display())), "{seen}");
    assert!(seen.contains("\nGEM_HOME=/gems/3.3\n") && seen.contains("lenz_test_reporter"), "{seen}");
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
    settle(&mut s, tests_ended);
    let seen = std::fs::read_to_string(root.join("seen")).unwrap();
    let of = |key: &str| seen.lines().find_map(|l| l.strip_prefix(key)).unwrap().to_owned();
    assert_eq!(of("PATH="), std::env::var("PATH").unwrap_or_default());
    assert_eq!(of("GEM_HOME="), std::env::var("GEM_HOME").unwrap_or_default());
    assert!(of("RUBYOPT=").contains("lenz_test_reporter"), "{seen}");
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
        // a Minitest file under the same folder runs after them; an engine with its own Gemfile is another project
        ("spec/models/legacy_test.rb", "\n"), ("engines/billing/Gemfile", "\n"), ("engines/billing/spec/invoice_spec.rb", SPEC),
    ];
    let engine = root.join("engines/billing");
    fake_rspec(&engine);
    stand_in_runner(&root, "rails", false, &[]);
    let mut s = project_with(&root, &files, "spec/models/user_spec.rb");
    let labels = |s: &Session| run_tabs(s).into_iter().map(|(_, l)| l).collect::<Vec<_>>();
    let args = || std::fs::read_to_string(root.join("args")).unwrap();
    let run = |s: &mut Session, command: Command| {
        let _ = std::fs::remove_file(root.join("args"));
        s.dispatch(command);
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        settle(s, tests_ended);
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
    assert_eq!(labels(&s), ["RSpec: spec/models (2 files)", "Minitest: spec/models (1 file)"]);
    // Rerun runs the same files under the same name.
    run(&mut s, Command::RerunTests { failed: false });
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 2);
    assert_eq!(labels(&s), ["RSpec: spec/models (2 files)", "Minitest: spec/models (1 file)"]);

    // From the explorer: a highlighted folder, and the open folder itself; the engine's own project runs by itself.
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec".into()), top: None }));
    run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 3, "{}", args());
    assert!(args().ends_with(&format!("cwd={}\n", root.display())), "from the project's root");
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(String::new()), top: None }));
    run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(args().lines().filter(|l| l.ends_with("_spec.rb")).count(), 3, "the engine's spec is another project's: {}", args());
    assert_eq!(labels(&s), ["RSpec: . (3 files)", "RSpec: engines/billing (1 file)", "Minitest: . (1 file)"]);
    // The engine's folder runs its tests with its own runner, from its own root.
    std::fs::remove_file(engine.join("args")).unwrap();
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
    let host = crate::host::Host { hidden_groups: vec![crate::actions::CommandGroup::Run, crate::actions::CommandGroup::Terminal], hidden: vec![], plain: true, panel: true, ..Default::default() };
    s.dispatch(Command::SetHost(Some(host)));
    assert!(!s.state().has_test_controls(tab) && s.state().test_controls(tab, 0..100).is_empty() && s.state().test_control_tooltip(tab, 2).is_none());
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    assert!(!s.state().test_results().running() && !s.state().terminal().view(Panel::Run).shown(), "no run starts");
    s.dispatch(Command::SetHost(None));
    assert!(s.state().has_test_controls(tab));
}

/// The rows of the list `scope`, each with what is said beside its name.
fn listed(s: &mut Session, scope: crate::navigation::Scope) -> Vec<(String, String)> {
    super::run_debug::choices(s, scope).into_iter().map(|r| (r.label, r.detail)).collect()
}

#[test]
fn the_last_tests_are_chosen_in_the_run_widget_and_first_in_its_lists() {
    use crate::navigation::Scope;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let before = listed(&mut s, Scope::Configurations).len();
    s.dispatch(Command::RunTests(RunScope::File));
    let file = "RSpec: spec/api_spec.rb".to_owned();
    assert_eq!(s.run_widget(), RunWidget { name: Some(file.clone()), running: Some(Running::Runs), buttons: vec![CommandId::Relaunch, CommandId::DebugSelectedConfiguration, CommandId::StopLaunch] });
    assert_eq!(listed(&mut s, Scope::Configurations)[0], (file.clone(), "running · selected · last test run".into()));
    test_run_over(&mut s);
    assert_eq!(s.run_widget(), RunWidget { name: Some(file.clone()), running: None, buttons: vec![CommandId::RunSelectedConfiguration, CommandId::DebugSelectedConfiguration] });
    let all = listed(&mut s, Scope::Configurations);
    assert_eq!((all.len(), &all[0]), (before + 1, &(file.clone(), "selected · last test run".into())));
    assert_eq!(listed(&mut s, Scope::Run)[0], (file.clone(), "last test run".into()));

    // The next run takes its place.
    caret_to(&mut s, 3);
    s.dispatch(Command::RunTests(RunScope::Caret));
    test_run_over(&mut s);
    let caret = s.run_widget().name.unwrap();
    let all = listed(&mut s, Scope::Configurations);
    assert!(caret != file && all.len() == before + 1 && all[0].0 == caret, "{caret}: {all:?}");

    // One of a configuration has its own entry: the tests before it keep theirs, and can be chosen again.
    s.dispatch(Command::Launch { name: "Api".into(), debug: false });
    test_run_over(&mut s);
    assert_eq!(s.run_widget().name.as_deref(), Some("Api"));
    let all = listed(&mut s, Scope::Configurations);
    assert_eq!((all.len(), &all[0]), (before + 1, &(caret.clone(), "last test run".into())));
    s.dispatch(Command::SelectRunConfiguration(caret.clone()));
    s.reread_runs();
    assert_eq!(s.run_widget().name, Some(caret), "also when the project's file is read again");
}

#[test]
fn the_last_tests_run_debug_and_stop_from_the_run_widget() {
    use crate::navigation::Scope;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    ruby_provider_env(&mut s, &root, serde_json::json!({"PATH": path}));
    caret_to(&mut s, 3);
    s.dispatch(Command::RunTests(RunScope::Caret));
    test_run_over(&mut s);
    let name = s.run_widget().name.unwrap();
    let args = |root: &Path| std::fs::read_to_string(root.join("args")).unwrap_or_default();
    let first = args(&root);
    // Another program and another file's tests in front change nothing of it.
    open(&mut s, Command::Open(root.join("spec/other_spec.rb")), "other_spec.rb");
    for command in [Command::LaunchSelected { debug: false }, Command::Launch { name: name.clone(), debug: false }] {
        std::fs::remove_file(root.join("args")).unwrap();
        s.dispatch(command);
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        test_run_over(&mut s);
        assert_eq!(args(&root), first);
    }
    assert_eq!(super::run_debug::choices(&mut s, Scope::Debug)[0].disabled, None);
    s.dispatch(Command::Launch { name: name.clone(), debug: true });
    assert_eq!((s.running(&name), s.run_widget().name), (Some(Running::Debugged), Some(name.clone())), "{:?}", s.state().messages);
    settle(&mut s, |s| tests_ended(s) && s.disabled(CommandId::StopLaunch).is_some());
    assert_eq!(s.running(&name), None);

    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\nexec sleep 30\n").unwrap();
    for debug in [false, true] {
        s.dispatch(Command::Launch { name: name.clone(), debug });
        assert_eq!(s.running(&name), Some(if debug { Running::Debugged } else { Running::Runs }), "{:?}", s.state().messages);
        s.dispatch(Command::StopLaunch(On::Named(name.clone())));
        settle(&mut s, |s| tests_ended(s) && s.disabled(CommandId::StopLaunch).is_some());
        assert_eq!(s.running(&name), None);
    }
}

#[test]
fn the_last_tests_leave_the_run_lists_with_their_folder() {
    use crate::navigation::Scope;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    s.dispatch(Command::RunTests(RunScope::File));
    test_run_over(&mut s);
    let other = root.join("tools");
    s.dispatch(Command::OpenRoot(other.clone()));
    settle(&mut s, |s| s.state().project().is_some_and(|p| p.root() == other));
    assert_eq!(s.run_widget().name, None);
    assert!(listed(&mut s, Scope::Run).iter().all(|(name, _)| !name.starts_with("RSpec: ")));
    s.dispatch(Command::Launch { name: "RSpec: spec/api_spec.rb".into(), debug: false });
    assert!(!s.state().test_results().running());
}

#[test]
fn tests_of_two_frameworks_say_why_they_are_not_debugged_together() {
    use crate::navigation::Scope;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    stand_in_runner(&root, "rspec", false, &RSPEC_RESULTS);
    stand_in_runner(&root, "rails", false, &MINITEST_RESULTS);
    let mut s = project_with_two_frameworks(&root);
    s.dispatch(Command::RunTests(RunScope::Explorer));
    test_run_over(&mut s);
    assert_eq!(s.run_widget().name.as_deref(), Some("Tests (2 groups)"));
    let why = "They run in several programs: debug the tests of one";
    assert_eq!(super::run_debug::choices(&mut s, Scope::Debug)[0].disabled, Some(why));
    assert_eq!(s.disabled(CommandId::DebugSelectedConfiguration), Some(why));
    s.dispatch(Command::Launch { name: "Tests (2 groups)".into(), debug: true });
    assert!(!s.state().test_results().running() && s.state().messages.last().is_some_and(|m| m.contains(why)), "{:?}", s.state().messages);
    s.dispatch(Command::LaunchSelected { debug: false });
    test_run_over(&mut s);
    assert_eq!(order(&root).len(), 8, "both ran again");
}
