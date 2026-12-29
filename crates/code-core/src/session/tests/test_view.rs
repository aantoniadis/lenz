//! The Tests tab of the Run and Debug windows: its rows, what is selected, and what its commands do.
use super::test_runs::{caret_to, project_with_test_configuration, project_with_two_frameworks, ruby_provider_env, run_tabs, screen, stand_in_runner, test_run_over};
use super::*;
use crate::actions::CatalogAction;
use crate::session::{DebugCommand, DebugTab, Detail, On, TestCommand, TestTab};
use crate::terminal::{Command as T, Panel};
use crate::test_results::{Mark, Outcome};
use std::os::unix::fs::PermissionsExt;

const CART: &str = "RSpec.describe 'Cart' do\n  it 'starts empty' do\n  end\n  it 'adds both prices' do\n  end\n  context 'with a voucher' do\n    it 'takes it once' do\n    end\n    it 'refuses an old one' do\n    end\n  end\nend\n";
const TAX: &str = "RSpec.describe 'Tax' do\n  it 'is paid' do\n  end\nend\n";

/// A `bin/rspec` that notes its arguments, reports what the test [`says`], one after the other, and ends once told to.
fn told_runner(root: &Path) {
    let script = "#!/bin/sh\ncd \"$(dirname \"$0\")/..\"\necho \"$*\" >> args\necho ready\nn=1\nwhile :; do\n  if [ -e say$n ]; then cat say$n >> \"$LENZ_TEST_REPORT\"; rm say$n; echo \"said $n\"; n=$((n+1)); continue; fi\n  [ -e go ] && break\n  sleep 0.01\ndone\nrm go\nexit 1\n";
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), script).unwrap();
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// An example's report: `more` has its message and what else it says.
fn example(root: &Path, file: &str, line: u32, name: &str, status: &str, more: &str) -> String {
    format!("{{\"event\":\"example\",\"file\":\"{}\",\"line\":{line},\"name\":\"{name}\",\"status\":\"{status}\"{more}}}\n", root.join(file).display())
}

/// The runner's `n`th words.
fn says(root: &Path, n: usize, events: &[String]) {
    std::fs::write(root.join("words"), events.concat()).unwrap();
    std::fs::rename(root.join("words"), root.join(format!("say{n}"))).unwrap();
}

fn ends(s: &mut Session, root: &Path) {
    std::fs::write(root.join("go"), "").unwrap();
    test_run_over(s);
}

/// A project with the cart's and the tax's specs, the cart's open, and the runner that waits to be told.
fn cart(root: &Path) -> Session {
    told_runner(root);
    project_with(root, &[("Gemfile", "\n"), ("spec/cart_spec.rb", CART), ("spec/tax_spec.rb", TAX)], "spec/cart_spec.rb")
}

fn tests(s: &mut Session, c: TestCommand) -> Effect {
    s.dispatch(Command::Tests(c))
}

/// Starts `command`'s tests, and gives their list the keys.
fn begins(s: &mut Session, command: Command) {
    s.dispatch(command);
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
}

fn shown(s: &Session) -> Vec<String> {
    s.state().test_rows().iter().enumerate().map(|(i, r)| {
        let at = if s.state().test_row() == Some(i) { ">" } else { "" };
        format!("{}{at}{} {}", "  ".repeat(r.depth.into()), r.mark.map_or(r.note.to_owned(), |m| m.glyph().to_string()), r.name)
    }).collect()
}

fn row(s: &Session, name: &str) -> usize {
    s.state().test_rows().iter().position(|r| r.name == name).unwrap_or_else(|| panic!("{name}: {:?}", shown(s)))
}

fn select(s: &mut Session, name: &str) {
    let at = row(s, name);
    tests(s, TestCommand::Select(at));
}

fn args(root: &Path) -> Vec<String> {
    std::fs::read_to_string(root.join("args")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn said(s: &Session) -> String {
    s.state().messages.last().cloned().unwrap_or_default()
}

/// The place shown: the file's name and the 1-based line of the caret.
fn place(s: &Session) -> (String, usize) {
    let tab = s.state().active().unwrap();
    (tab.source().file_name().unwrap().to_string_lossy().into_owned(), s.caret_line(tab).unwrap() + 1)
}

const FAILED: &str = ",\"message\":\"expected: 30\\n     got: 25\"";

#[test]
fn the_list_fills_while_tests_run_and_selects_the_first_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::Directory));
    assert_eq!(shown(&s), ["● spec/cart_spec.rb", "● spec/tax_spec.rb"], "all files are there from the start");
    assert_eq!(s.state().test_heading().0, Some(Mark::Running));
    assert!(s.state().test_heading().1.starts_with("Running · "), "{:?}", s.state().test_heading());
    assert!(s.state().test_clock_runs());
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", ""), example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "passed", "")]);
    settle(&mut s, |s| s.state().test_heading().1.starts_with("2 passed · "));
    assert_eq!(shown(&s), ["● spec/cart_spec.rb", "● spec/tax_spec.rb"]);
    says(&root, 2, &[example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", FAILED)]);
    settle(&mut s, |s| s.state().test_row().is_some());
    settle(&mut s, |s| s.state().test_rows().len() == 5);
    assert_eq!(shown(&s), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✓ starts empty", "    >✗ adds both prices", "● spec/tax_spec.rb"]);
    assert!(s.state().test_heading().1.starts_with("2 passed · 1 failed · "), "{:?}", s.state().test_heading());
    says(&root, 3, &[example(&root, "spec/cart_spec.rb", 7, "Cart with a voucher takes it once", "failed", ""), example(&root, "spec/cart_spec.rb", 9, "Cart with a voucher refuses an old one", "pending", "")]);
    settle(&mut s, |s| s.state().test_rows().len() == 8);
    assert_eq!(s.state().test_row(), Some(3), "the first failure stays selected");
    ends(&mut s, &root);
    assert_eq!(shown(&s), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✓ starts empty", "    >✗ adds both prices", "    ✗ with a voucher", "      ✗ takes it once", "      ○ refuses an old one", "✓ spec/tax_spec.rb"]);
    let (mark, text) = s.state().test_heading();
    assert_eq!(mark, Some(Mark::Ended(Outcome::Failed)));
    assert!(text.starts_with("2 failed · 2 passed · 1 skipped · "), "{text}");
    assert!(!s.state().test_clock_runs());
}

#[test]
fn a_row_the_user_selected_stays_when_a_failure_arrives() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 7, "Cart with a voucher takes it once", "passed", "")]);
    settle(&mut s, |s| s.state().test_rows().len() == 4);
    select(&mut s, "takes it once");
    says(&root, 2, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "failed", "")]);
    settle(&mut s, |s| s.state().test_rows().len() == 5);
    assert_eq!(shown(&s), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✗ starts empty", "    ● with a voucher", "      >✓ takes it once"]);
    // A group that closes over the selected row is selected in its place; only the user closes one.
    let group = row(&s, "with a voucher");
    tests(&mut s, TestCommand::Fold(group, false));
    says(&root, 3, &[example(&root, "spec/cart_spec.rb", 9, "Cart with a voucher refuses an old one", "failed", "")]);
    settle(&mut s, |s| s.state().test_results().last_summary().failed == 2);
    assert_eq!(shown(&s), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    ✗ starts empty", "    >✗ with a voucher"]);
    // The next failure asked for shows wherever it is.
    s.dispatch(Command::StepTestFailure { forward: false });
    assert_eq!(shown(&s)[3..], ["    ✗ with a voucher", "      ✓ takes it once", "      >✗ refuses an old one"]);
    // A new run knows nothing of it.
    ends(&mut s, &root);
    tests(&mut s, TestCommand::Fold(1, false));
    begins(&mut s, Command::RerunTests { failed: false });
    assert_eq!((shown(&s), s.state().test_row()), (vec!["● spec/cart_spec.rb".to_owned()], None));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "failed", "")]);
    settle(&mut s, |s| s.state().test_rows().len() == 3);
    assert_eq!(shown(&s)[2], "    >✗ starts empty");
}

#[test]
fn a_run_of_many_files_opens_twenty_with_failures() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    told_runner(&root);
    let files: Vec<String> = (10..36).map(|n| format!("spec/t{n}_spec.rb")).collect();
    let all: Vec<(&str, &str)> = files.iter().map(|f| (f.as_str(), TAX)).collect();
    let mut s = project_with(&root, &all, &files[0]);
    begins(&mut s, Command::RunTests(RunScope::Directory));
    // The last file's passes.
    says(&root, 1, &files.iter().enumerate().map(|(i, f)| example(&root, f, 2, "Tax is paid", if i < 25 { "failed" } else { "passed" }, "")).collect::<Vec<_>>());
    settle(&mut s, |s| s.state().test_results().last_summary().total() == 26);
    let open = |s: &Session| s.state().test_rows().iter().filter(|r| r.depth == 0 && r.open == Some(true)).count();
    assert_eq!(open(&s), 20);
    // By hand as many as one likes, and one closed by hand stays closed.
    let last = row(&s, "spec/t35_spec.rb");
    tests(&mut s, TestCommand::Fold(last, true));
    tests(&mut s, TestCommand::Fold(0, false));
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().iter().filter(|r| r.name == "Tax").count() == 20);
    assert_eq!((open(&s), s.state().test_rows()[0].open), (20, Some(false)));
}

#[test]
fn failed_only_stays_on_for_the_next_run() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    assert_eq!(s.disabled(CommandId::ShowFailedTestsOnly), Some("No test run yet"));
    begins(&mut s, Command::RunTests(RunScope::Directory));
    let events = [example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", ""), example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", ""), example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "passed", "")];
    says(&root, 1, &events);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 5);
    select(&mut s, "starts empty");
    assert_eq!(s.state().setting(CommandId::ShowFailedTestsOnly), Some(false));
    let CatalogAction::Command(command) = s.action(CommandId::ShowFailedTestsOnly) else { panic!() };
    assert_eq!(command, Command::Tests(TestCommand::FailedOnly(true)));
    s.dispatch(command);
    assert_eq!(shown(&s), ["✗ spec/cart_spec.rb", "  ✗ Cart", "    >✗ adds both prices"], "a row that is gone gives way to the first failure");
    begins(&mut s, Command::RerunTests { failed: false });
    assert_eq!(s.state().setting(CommandId::ShowFailedTestsOnly), Some(true));
    says(&root, 1, &events[..1]);
    ends(&mut s, &root);
    assert_eq!(shown(&s), [""; 0]);
}

#[test]
fn a_run_without_results_goes_to_output() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    ends(&mut s, &root);
    assert_eq!(s.state().test_tab(), TestTab::Output, "only the runner's text says why");
    tests(&mut s, TestCommand::Tab(TestTab::Tests));
    assert_eq!(shown(&s), ["no result spec/cart_spec.rb"]);
    let (mark, text) = s.state().test_heading();
    assert!(mark.is_none() && text.starts_with("No results · "), "{text}");
}

#[test]
fn the_output_tab_chosen_in_a_run_stays_for_it_and_not_for_the_next() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    assert!(!s.state().test_view_shown());
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", "")]);
    ends(&mut s, &root);
    assert_eq!(s.state().test_tab(), TestTab::Output);
    assert_eq!(shown(&s), ["● spec/cart_spec.rb"], "not made while nobody looks");
    tests(&mut s, TestCommand::Tab(TestTab::Tests));
    assert_eq!(shown(&s)[2], "    >✗ adds both prices");
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    begins(&mut s, Command::RerunTests { failed: false });
    assert_eq!(s.state().test_tab(), TestTab::Tests);
    ends(&mut s, &root);
}

#[test]
fn a_test_a_group_and_a_file_run_from_their_rows_also_when_closed() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    let events = [example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", ""), example(&root, "spec/cart_spec.rb", 7, "Cart with a voucher takes it once", "failed", ""), example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "failed", "")];
    // None of its files is open.
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec".into()), top: None }));
    s.dispatch(Command::CloseTab(tab));
    let mut run_from = |name: &str| {
        begins(&mut s, Command::RunTests(RunScope::Explorer));
        says(&root, 1, &events);
        ends(&mut s, &root);
        settle(&mut s, |s| s.state().test_rows().iter().filter(|r| r.depth > 1).count() == 4);
        select(&mut s, name);
        assert_eq!(s.disabled(CommandId::RunSelectedTest), None);
        begins(&mut s, Command::Tests(TestCommand::Run { debug: false }));
        assert_eq!(shown(&s).len(), 1, "only what runs is listed");
        let marked = s.state().test_results().entries(&root.join("spec/cart_spec.rb")).len();
        ends(&mut s, &root);
        (args(&root).last().unwrap().clone(), marked)
    };
    assert_eq!(run_from("starts empty"), ("spec/cart_spec.rb:2".into(), 1), "the other test's result stays for the margin");
    assert_eq!(run_from("with a voucher"), ("spec/cart_spec.rb:6".into(), 1));
    assert_eq!(run_from("spec/cart_spec.rb"), ("spec/cart_spec.rb".into(), 0));
    assert_eq!(run_from("is paid"), ("spec/tax_spec.rb:2".into(), 2));
}

#[test]
fn debugging_a_row_debugs_that_test_again_on_rerun() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    ruby_provider_env(&mut s, &root, serde_json::json!({"PATH": path}));
    s.dispatch(Command::RunTests(RunScope::File));
    test_run_over(&mut s);
    select(&mut s, "matches");
    let args = |s: &Session| s.state().terminal().active().unwrap().program().unwrap().args.iter().map(|a| a.to_string_lossy().into_owned()).filter(|a| !a.contains(".sock")).collect::<Vec<_>>();
    s.dispatch(Command::Tests(TestCommand::Run { debug: true }));
    assert!(s.state().test_results().running(), "{:?}", s.state().messages);
    settle(&mut s, |s| !s.state().test_results().running() && s.disabled(CommandId::StopLaunch).is_some());
    let first = args(&s);
    assert!(first.iter().any(|a| a.contains("api_spec.rb:4")), "{first:?}");
    s.dispatch(Command::Relaunch(On::Session));
    settle(&mut s, |s| !s.state().test_results().running() && s.disabled(CommandId::StopLaunch).is_some());
    assert_eq!(args(&s), first);
}

#[test]
fn rows_say_why_they_cannot_run() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    let all = [CommandId::RunSelectedTest, CommandId::DebugSelectedTest, CommandId::GoToSelectedTest, CommandId::GoToSelectedFailure, CommandId::CopyTestFailure];
    assert_eq!(all.map(|id| s.disabled(id)), [Some("Select a test in the results"); 5]);
    begins(&mut s, Command::RunTests(RunScope::File));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", "")]);
    settle(&mut s, |s| s.state().test_rows().len() == 3);
    select(&mut s, "starts empty");
    assert_eq!(all.map(|id| s.disabled(id)), [Some("A test run is in progress"), Some("A test run is in progress"), None, Some("The selected test did not fail"), Some("The selected test did not fail")]);
    tests(&mut s, TestCommand::Run { debug: false });
    assert_eq!(said(&s), "Run Selected Test: A test run is in progress");
    ends(&mut s, &root);
    assert_eq!([s.disabled(all[0]), s.disabled(all[1])], [None, None]);
    s.enable_text_input_for_test();
    caret_to(&mut s, 0);
    s.dispatch(Command::InsertText { text: "# ".into(), kind: crate::text::EditKind::Paste });
    assert_eq!([s.disabled(all[0]), s.disabled(all[1])], [Some("Save the file first"); 2]);
    // With its list out of sight nothing is selected.
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    assert_eq!(s.disabled(CommandId::GoToSelectedTest), Some("Select a test in the results"));
}

#[test]
fn a_test_that_is_never_debugged_says_so_in_its_row() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with(&root, &[("x.md", "\n"), ("test/cart.bats", "@test \"adds\" {\n  true\n}\n")], "x.md");
    super::js_tests::open(&mut s, &root.join("test/cart.bats"));
    let bats = root.join("test/bats/bin/bats");
    std::fs::create_dir_all(bats.parent().unwrap()).unwrap();
    std::fs::write(&bats, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&bats, std::fs::Permissions::from_mode(0o755)).unwrap();
    begins(&mut s, Command::RunTests(RunScope::File));
    test_run_over(&mut s);
    tests(&mut s, TestCommand::Tab(TestTab::Tests));
    tests(&mut s, TestCommand::Select(0));
    assert_eq!([CommandId::RunSelectedTest, CommandId::DebugSelectedTest].map(|id| s.disabled(id)), [None, Some("Lenz runs shell scripts, and does not debug them")]);
}

/// The cart's run with a failure that compared two values, which is selected.
fn with_failure(root: &Path, s: &mut Session) {
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/cart.rb"), "class Cart\nend\n").unwrap();
    begins(s, Command::RunTests(RunScope::File));
    let trace = format!(",\"message\":\"expected: 30\\n     got: 25\\n\",\"kind\":\"text\",\"expected\":\"30\",\"actual\":\"25\",\"duration\":0.012,\"backtrace\":[{{\"file\":\"{0}/app/cart.rb\",\"line\":2,\"label\":\"total\"}},{{\"file\":\"{0}/spec/cart_spec.rb\",\"line\":5,\"label\":\"\"}}]", root.display());
    says(root, 1, &[
        example(root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", ",\"duration\":0.002"),
        example(root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", &trace),
        example(root, "spec/cart_spec.rb", 9, "Cart with a voucher refuses an old one", "pending", ",\"message\":\"not yet\""),
    ]);
    ends(s, root);
    settle(s, |s| s.state().test_rows().len() == 6);
    select(s, "adds both prices");
}

#[test]
fn details_of_a_failure_have_its_message_difference_and_frames() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    with_failure(&root, &mut s);
    let (spec, app) = (root.join("spec/cart_spec.rb"), root.join("app/cart.rb"));
    assert_eq!(s.state().test_details(), [
        Detail::Name("Cart adds both prices".into()),
        Detail::Result { mark: Some(Mark::Ended(Outcome::Failed)), text: "failed · 12 ms".into() },
        Detail::Place { text: "spec/cart_spec.rb:4".into(), file: spec.clone(), line: 4 },
        Detail::Message("expected: 30\n     got: 25".into()),
        Detail::Difference,
        Detail::Frame { text: "app/cart.rb:2  in total".into(), file: app, line: 2 },
        Detail::Frame { text: "spec/cart_spec.rb:5".into(), file: spec, line: 5 },
    ]);
    assert_eq!(s.state().test_details().iter().map(Detail::opens).collect::<Vec<_>>(), [false, false, true, false, true, true, true]);
    // Only what opens is chosen; a chosen one opens, and its file takes the keys.
    tests(&mut s, TestCommand::SelectDetail(3));
    assert_eq!(s.state().test_detail(), None);
    tests(&mut s, TestCommand::SelectDetail(5));
    assert_eq!(s.state().test_detail(), Some(5));
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
    assert!(s.test_view_has_keys());
    tests(&mut s, TestCommand::OpenDetail(5));
    settle(&mut s, |s| s.state().current_source().is_some());
    assert_eq!((place(&s), s.test_view_has_keys()), (("cart.rb".into(), 2), false));
    tests(&mut s, TestCommand::OpenDetail(4));
    let bin = d.path().join("lenz");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff-tui"), b"").unwrap();
    assert!(s.take_test_difference(&bin.join("lenz-code"), true).is_some_and(|l| l.is_ok()));
    // Another row has its own.
    select(&mut s, "starts empty");
    assert_eq!(s.state().test_detail(), None);
    assert_eq!(s.state().test_details()[1..], [Detail::Result { mark: Some(Mark::Ended(Outcome::Passed)), text: "passed · 2 ms".into() }, Detail::Place { text: "spec/cart_spec.rb:2".into(), file: root.join("spec/cart_spec.rb"), line: 2 }]);
}

#[test]
fn details_of_a_group_are_its_counts_and_of_a_skipped_test_its_reason() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    with_failure(&root, &mut s);
    let spec = root.join("spec/cart_spec.rb");
    let failed = Some(Mark::Ended(Outcome::Failed));
    select(&mut s, "Cart");
    assert_eq!(s.state().test_details(), [Detail::Name("Cart".into()), Detail::Result { mark: failed, text: "1 failed · 1 passed · 1 skipped · 14 ms".into() }, Detail::Place { text: "spec/cart_spec.rb:1".into(), file: spec.clone(), line: 1 }]);
    select(&mut s, "spec/cart_spec.rb");
    assert_eq!(s.state().test_details(), [Detail::Name("spec/cart_spec.rb".into()), Detail::Result { mark: failed, text: "1 failed · 1 passed · 1 skipped · 14 ms".into() }]);
    select(&mut s, "refuses an old one");
    assert_eq!(s.state().test_details(), [
        Detail::Name("Cart with a voucher refuses an old one".into()), Detail::Result { mark: Some(Mark::Ended(Outcome::Skipped)), text: "skipped".into() },
        Detail::Place { text: "spec/cart_spec.rb:9".into(), file: spec, line: 9 }, Detail::Message("not yet".into()),
    ]);
}

#[test]
fn copy_failure_is_name_message_and_backtrace() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    with_failure(&root, &mut s);
    assert_eq!(tests(&mut s, TestCommand::CopyFailure).copy.as_deref(), Some("Cart adds both prices\n\nexpected: 30\n     got: 25\n\napp/cart.rb:2  in total\nspec/cart_spec.rb:5\n"));
    select(&mut s, "starts empty");
    assert_eq!(tests(&mut s, TestCommand::CopyFailure).copy, None);
    assert_eq!(said(&s), "Copy Failure: The selected test did not fail");
}

#[test]
fn go_to_failure_follows_an_edit_above_the_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    with_failure(&root, &mut s);
    tests(&mut s, TestCommand::GoToFailure);
    assert_eq!(place(&s), ("cart_spec.rb".into(), 5));
    tests(&mut s, TestCommand::GoToTest);
    assert_eq!(place(&s), ("cart_spec.rb".into(), 4));
    s.enable_text_input_for_test();
    caret_to(&mut s, 0);
    s.dispatch(Command::InsertText { text: "#\n#\n".into(), kind: crate::text::EditKind::Paste });
    settle(&mut s, |s| s.state().active().unwrap().tests.as_ref().is_some_and(|t| t.starting(5).is_some()));
    tests(&mut s, TestCommand::GoToFailure);
    assert_eq!(place(&s), ("cart_spec.rb".into(), 7));
    let at = row(&s, "adds both prices");
    tests(&mut s, TestCommand::Open(at));
    assert_eq!(place(&s), ("cart_spec.rb".into(), 7), "a failed test opens where it failed");
    let at = row(&s, "starts empty");
    tests(&mut s, TestCommand::Open(at));
    assert_eq!((place(&s), s.state().test_row()), (("cart_spec.rb".into(), 4), Some(at)));
    // Saved, its results are of the file as it was.
    assert!(!s.state().test_details().iter().any(|d| matches!(d, Detail::Note(_))));
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::Save { tab });
    settle(&mut s, |s| s.state().test_results().stale(&root.join("spec/cart_spec.rb")));
    assert_eq!(s.state().test_details()[3], Detail::Note("file changed since".into()));
    // What runs now is the test where it is.
    begins(&mut s, Command::Tests(TestCommand::Run { debug: false }));
    ends(&mut s, &root);
    assert_eq!(args(&root).last().unwrap(), "spec/cart_spec.rb:4");
}

/// Shows the list of a run that is over, and selects the row of the test `name`.
fn listed(s: &mut Session, name: &str) {
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
    let at = |s: &Session| s.state().test_rows().iter().position(|r| r.key.name.as_deref() == Some(name));
    settle(s, |s| at(s).is_some());
    let at = at(s).unwrap();
    tests(s, TestCommand::Select(at));
}

/// Writes `lines` above all else in the open file, where `test` (0-based) then starts one.
fn write_above(s: &mut Session, lines: &str, test: usize) {
    s.enable_text_input_for_test();
    caret_to(s, 0);
    s.dispatch(Command::InsertText { text: lines.into(), kind: crate::text::EditKind::Paste });
    settle(s, |s| s.state().active().unwrap().tests.as_ref().is_some_and(|t| t.starting(test).is_some()));
}

/// The line that each of the selected row's ways into its file leads to: Go to Test, Go to Failure and the failure's frame.
fn ways(s: &mut Session) -> [usize; 3] {
    let frame = s.state().test_details().iter().position(|d| matches!(d, Detail::Frame { .. })).unwrap();
    [TestCommand::GoToTest, TestCommand::GoToFailure, TestCommand::OpenDetail(frame)].map(|c| { tests(s, c); place(s).1 })
}

/// pytest says of a decorated test the line of its first decorator, and a case has no test of its name in the file.
#[test]
fn rows_of_pytest_lead_to_their_lines_before_and_after_an_edit() {
    let failed = |name: &str| format!("{{\"event\":\"example\",\"file\":\"tests/shop/test_cart.py\",\"line\":3,\"name\":\"{name}\",\"status\":\"failed\",\"message\":\"no\",\"backtrace\":[{{\"file\":\"tests/shop/test_cart.py\",\"line\":5,\"label\":\"test_prices\"}}]}}\n");
    for (name, before, after) in [("test_prices", [4, 5, 5], [6, 7, 7]), ("test_prices[2]", [3, 5, 5], [5, 7, 7])] {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().canonicalize().unwrap();
        let mut s = super::python_tests::python_project(&root, &[]);
        std::fs::write(root.join("out"), failed(name)).unwrap();
        super::python_tests::ran(&mut s, &root, Command::RunTests(RunScope::File));
        listed(&mut s, name);
        assert_eq!(ways(&mut s), before, "{name}");
        write_above(&mut s, "#\n#\n", 5);
        assert_eq!(ways(&mut s), after, "{name}");
    }
}

#[test]
fn a_row_of_a_go_subtest_follows_an_edit_above_its_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = super::go_tests::go_project(&root, &[]);
    super::go_tests::go_says(&root, ">=== RUN   TestTax\n>=== RUN   TestTax/one\n    cart_test.go:10: no\n>--- FAIL: TestTax/one (0.00s)\n>--- FAIL: TestTax (0.00s)\n>=== NAME  \n");
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    listed(&mut s, "TestTax/one");
    tests(&mut s, TestCommand::GoToFailure);
    assert_eq!(place(&s), ("cart_test.go".into(), 10));
    write_above(&mut s, "//\n//\n", 11);
    for way in [TestCommand::GoToFailure, TestCommand::GoToTest] {
        tests(&mut s, way);
        assert_eq!(place(&s), ("cart_test.go".into(), 12));
    }
}

/// An example that a loop writes has no name in the file, and two examples may have one: a row runs and shows its own.
#[test]
fn a_moved_example_runs_from_its_row_where_it_is_now() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    let spec = "RSpec.describe 'Api' do\n  [1, 2].each do |n|\n    it \"adds #{n}\" do\n    end\n  end\n  it 'works' do\n  end\n  it 'works' do\n  end\nend\n";
    std::fs::write(root.join("spec/tax_spec.rb"), spec).unwrap();
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec/tax_spec.rb".into()), top: None }));
    for (name, line) in [("Api adds 1", 3), ("Api works", 8)] {
        begins(&mut s, Command::RunTests(RunScope::Explorer));
        says(&root, 1, &[example(&root, "spec/tax_spec.rb", line, name, "failed", FAILED)]);
        ends(&mut s, &root);
        listed(&mut s, name);
        settle(&mut s, |s| s.state.tests_view.tests.values().any(|t| t.starting(2).is_some()));
        std::fs::write(root.join("spec/tax_spec.rb"), format!("#\n#\n#\n{spec}")).unwrap();
        s.tests_changed(&[root.join("spec/tax_spec.rb")].into(), false);
        tests(&mut s, TestCommand::FailedOnly(false));
        settle(&mut s, |s| s.state.tests_view.tests.values().any(|t| t.starting(3).is_some()));
        listed(&mut s, name);
        begins(&mut s, Command::Tests(TestCommand::Run { debug: false }));
        ends(&mut s, &root);
        assert_eq!(args(&root).last().unwrap(), &format!("spec/tax_spec.rb:{}", line + 3), "{name}");
        std::fs::write(root.join("spec/tax_spec.rb"), spec).unwrap();
    }
}

/// Of two failures with one name the selected one's values are compared.
#[test]
fn show_difference_takes_its_row_of_two_with_one_name() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    std::fs::write(root.join("spec/cart_spec.rb"), CART.replace("adds both prices", "starts empty")).unwrap();
    begins(&mut s, Command::RunTests(RunScope::File));
    let values = |a: &str| format!(",\"kind\":\"text\",\"expected\":\"30\",\"actual\":\"{a}\"");
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "failed", &values("1")), example(&root, "spec/cart_spec.rb", 4, "Cart starts empty", "failed", &values("2"))]);
    ends(&mut s, &root);
    let at = |s: &Session| s.state().test_rows().iter().position(|r| r.key.line == 4);
    settle(&mut s, |s| at(s).is_some());
    let at = at(&s).unwrap();
    tests(&mut s, TestCommand::Select(at));
    let difference = s.state().test_details().iter().position(|d| *d == Detail::Difference).unwrap();
    tests(&mut s, TestCommand::OpenDetail(difference));
    let bin = d.path().join("lenz");
    std::fs::create_dir(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff-tui"), b"").unwrap();
    let launch = s.take_test_difference(&bin.join("lenz-code"), true).unwrap().unwrap();
    let actual = launch.args.iter().find(|a| a.ends_with("actual.txt")).unwrap();
    assert_eq!(std::fs::read_to_string(actual).unwrap(), "2\n");
}

/// The rows may be fewer when a click on one arrives.
#[test]
fn opening_a_row_that_is_gone_opens_nothing() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    with_failure(&root, &mut s);
    let before = place(&s);
    tests(&mut s, TestCommand::Open(99));
    assert_eq!((place(&s), s.test_view_has_keys()), (before, true));
}

#[test]
fn tests_read_for_an_older_run_are_dropped() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec/tax_spec.rb".into()), top: None }));
    begins(&mut s, Command::RunTests(RunScope::Explorer));
    let run = s.test_runs.run_id().unwrap();
    says(&root, 1, &[example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "passed", "")]);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 3);
    begins(&mut s, Command::RerunTests { failed: false });
    says(&root, 1, &[example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "passed", "")]);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 3);
    let other = crate::test_items::read(&root.join("spec/cart_spec.rb"));
    s.dispatch(Completion::TestsRead { run, file: root.join("spec/tax_spec.rb"), tests: other });
    assert_eq!(shown(&s), ["✓ spec/tax_spec.rb", "  ✓ Tax", "    ✓ is paid"]);
}

/// A file that changes on disk is read again, so its rows run what is there now.
#[test]
fn a_listed_file_that_changes_is_read_again() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some("spec/tax_spec.rb".into()), top: None }));
    begins(&mut s, Command::RunTests(RunScope::Explorer));
    says(&root, 1, &[example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "passed", "")]);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 3);
    select(&mut s, "is paid");
    std::fs::write(root.join("spec/tax_spec.rb"), format!("#\n#\n#\n{TAX}")).unwrap();
    s.tests_changed(&[root.join("spec/tax_spec.rb")].into(), false);
    tests(&mut s, TestCommand::Select(2));
    settle(&mut s, |s| s.state.tests_view.tests.values().any(|t| t.starting(3).is_some()));
    begins(&mut s, Command::Tests(TestCommand::Run { debug: false }));
    ends(&mut s, &root);
    assert_eq!(args(&root).last().unwrap(), "spec/tax_spec.rb:5");
}

#[test]
fn nothing_typed_or_pasted_reaches_the_program_behind_the_list() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\necho ready\nexec cat\n").unwrap();
    begins(&mut s, Command::RunTests(RunScope::File));
    let id = run_tabs(&s)[0].0;
    settle(&mut s, |s| screen(s, id).contains("ready"));
    assert!(s.test_view_has_keys());
    let typed = |word: &str| [T::Text(format!("{word}a")), T::Paste(format!("{word}b")), T::Paths(vec![format!("/{word}c").into()])];
    for c in typed("no") {
        s.dispatch(Command::Terminal(c.clone()));
        s.dispatch(Command::Terminal(T::At { id, command: Box::new(c) }));
    }
    assert_eq!(s.disabled(CommandId::SendSelectionToTerminal), Some("Open the test run's Output first"));
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    for c in typed("yes") { s.dispatch(Command::Terminal(c)); }
    settle(&mut s, |s| screen(s, id).contains("yesc"));
    let text = screen(&s, id);
    assert!(text.contains("yesa") && text.contains("yesb") && !text.contains("no"), "{text}");
    // Finding is in the output.
    tests(&mut s, TestCommand::Tab(TestTab::Tests));
    s.dispatch(Command::Terminal(T::Find));
    assert_eq!(s.state().test_tab(), TestTab::Output);
    s.dispatch(Command::StopTestRun);
    test_run_over(&mut s);
}

#[test]
fn every_group_s_tab_has_the_whole_run() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_two_frameworks(&root);
    stand_in_runner(&root, "rspec", true, &[("spec/a_spec.rb", 4, "Api matches", false), ("spec/b_spec.rb", 8, "Api passes", true)]);
    stand_in_runner(&root, "rails", false, &[("spec/c_test.rb", 2, "CTest#test_x", true)]);
    begins(&mut s, Command::RunTests(RunScope::Explorer));
    let all = ["spec/a_spec.rb", "spec/b_spec.rb", "spec/c_test.rb"];
    assert_eq!(shown(&s), all.map(|f| format!("● {f}")));
    std::fs::write(root.join("go"), "").unwrap();
    test_run_over(&mut s);
    let tabs = run_tabs(&s);
    assert_eq!(tabs.len(), 2);
    for (id, _) in tabs {
        s.dispatch(Command::Terminal(T::Activate(id)));
        assert_eq!(s.state().test_tabs(true), [TestTab::Tests, TestTab::Output]);
        assert_eq!(s.state().test_tabs(false), [TestTab::Tests, TestTab::Details, TestTab::Output]);
        let files: Vec<_> = s.state().test_rows().iter().filter(|r| r.depth == 0).map(|r| (r.name.clone(), r.mark.unwrap().glyph())).collect();
        assert_eq!(files, [(all[0].into(), '✗'), (all[1].into(), '✓'), (all[2].into(), '✓')]);
    }
}

#[test]
fn an_older_runs_tab_and_other_programs_have_no_tests_tab() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_two_frameworks(&root);
    stand_in_runner(&root, "rspec", false, &[("spec/a_spec.rb", 4, "Api matches", false)]);
    stand_in_runner(&root, "rails", false, &[("spec/c_test.rb", 2, "CTest#test_x", true)]);
    begins(&mut s, Command::RunTests(RunScope::Explorer));
    test_run_over(&mut s);
    // One group, in the first tab: the second is the run's before.
    begins(&mut s, Command::RunTests(RunScope::File));
    test_run_over(&mut s);
    let tabs = run_tabs(&s);
    s.dispatch(Command::Terminal(T::Activate(tabs[1].0)));
    assert_eq!((s.state().test_tabs(false), s.state().tests_in_run_window(), s.state().test_view_shown()), (vec![], false, false));
    s.dispatch(Command::Terminal(T::Activate(tabs[0].0)));
    assert!(s.state().test_view_shown() && s.state().tests_in_run_window());
    s.dispatch(Command::Terminal(T::New));
    assert!(!s.state().test_view_shown(), "the Terminal window took its place");
    assert_ne!(s.disabled(CommandId::PasteTerminalPath), Some("Open the test run's Output first"), "a shell takes it");
}

#[test]
fn a_debugged_run_has_its_tests_in_the_debug_window_and_ends_there() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = project_with_test_configuration(&root);
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    ruby_provider_env(&mut s, &root, serde_json::json!({"PATH": path}));
    caret_to(&mut s, 3);
    let over = |s: &Session| !s.state().test_results().running() && s.disabled(CommandId::StopLaunch).is_some();
    s.dispatch(Command::DebugTests(RunScope::File));
    let tab = |s: &Session| s.state().debug().unwrap().tab;
    assert_eq!(s.state().debug_tabs(true), [DebugTab::Variables, DebugTab::Console, DebugTab::Breakpoints, DebugTab::Tests, DebugTab::Output]);
    assert_eq!(s.state().debug_tabs(false), [DebugTab::Frames, DebugTab::Variables, DebugTab::Console, DebugTab::Breakpoints, DebugTab::Tests, DebugTab::TestDetails, DebugTab::Output]);
    assert_eq!((tab(&s), s.state().test_view_shown(), s.state().test_tabs(true)), (DebugTab::Variables, false, vec![]));
    settle(&mut s, over);
    assert_eq!((tab(&s), s.state().test_view_shown()), (DebugTab::Tests, true));
    assert!(shown(&s)[2].ends_with(">✗ matches"), "{:?}", shown(&s));
    assert!(s.state().debug_pane().is_empty());
    // Its keys are the Debug window's.
    assert!(!s.test_view_has_keys());
    s.set_debug_keys(true);
    assert!(s.test_view_has_keys());
    // Show Test Results goes there, with the keys.
    s.set_debug_keys(false);
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Console)));
    s.dispatch(Command::ShowTestResults);
    assert_eq!((tab(&s), s.test_view_has_keys()), (DebugTab::Tests, true));
    // Its program had the keys when the list came to the front: they are the list's.
    s.set_debug_keys(false);
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
    assert_eq!((tab(&s), s.state().terminal().focused(), s.test_view_has_keys()), (DebugTab::Output, true, false));
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Tests)));
    assert!(s.test_view_has_keys());
    assert_eq!(s.disabled(CommandId::SendSelectionToTerminal), Some("Open the test run's Output first"));
    // An agent's panel beside the window has its own.
    #[cfg(feature = "ai")]
    {
        s.state.settings.ai_features = true;
        s.run_agent(crate::terminal::Program { program: "/bin/cat".into(), args: vec![], env: vec![], cwd: root.clone(), label: "Claude Code".into(), tap: None }, "claude");
        s.set_debug_keys(true);
        assert!(s.state().test_view_shown() && s.state().terminal().view(Panel::Agents).focused() && !s.test_view_has_keys());
        s.dispatch(Command::Terminal(T::Focus(false)));
    }
    // A tab the user is on stays.
    s.dispatch(Command::Relaunch(On::Session));
    s.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Console)));
    settle(&mut s, over);
    assert_eq!(tab(&s), DebugTab::Console);
}

#[test]
fn show_difference_takes_the_selected_row_only_with_the_keys_there() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    let values = |a: &str| format!(",\"kind\":\"text\",\"expected\":\"30\",\"actual\":\"{a}\"");
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "failed", &values("1")), example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", &values("2")), example(&root, "spec/cart_spec.rb", 7, "Cart with a voucher takes it once", "passed", "")]);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 6);
    let target = |s: &Session| s.difference_target().map(|e| e.name.clone());
    select(&mut s, "adds both prices");
    assert!(s.test_view_has_keys());
    assert_eq!(target(&s).as_deref(), Some("Cart adds both prices"));
    select(&mut s, "takes it once");
    assert_eq!(s.disabled(CommandId::ShowTestDifference), Some("No failed comparison to show"), "not another test's");
    select(&mut s, "adds both prices");
    s.dispatch(Command::Terminal(T::Focus(false)));
    caret_to(&mut s, 1);
    assert_eq!(target(&s).as_deref(), Some("Cart starts empty"), "the test at the caret");
}

#[test]
fn next_failure_selects_its_row() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::Directory));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "failed", ""), example(&root, "spec/tax_spec.rb", 2, "Tax is paid", "failed", "")]);
    ends(&mut s, &root);
    settle(&mut s, |s| s.state().test_rows().len() == 6);
    let tax = row(&s, "spec/tax_spec.rb");
    tests(&mut s, TestCommand::Fold(tax, false));
    for expected in ["starts empty", "is paid"] {
        s.dispatch(Command::StepTestFailure { forward: true });
        let at = s.state().test_row().unwrap();
        assert_eq!(s.state().test_rows()[at].name, expected);
    }
}

#[test]
fn details_are_wrapped_to_the_width_with_each_line_known() {
    use crate::session::{Detail, detail_lines};
    let file = || Path::new("/p/a_spec.rb").to_path_buf();
    let details = [Detail::Name("Cart adds both prices".into()), Detail::Result { mark: None, text: "failed · 12 ms".into() }, Detail::Place { text: "a_spec.rb:4".into(), file: file(), line: 4 },
        Detail::Message("expected: 30\n     got: 25\n\n\tan indented line that is long\u{1b}".into()), Detail::Difference,
        Detail::Frame { text: "a_spec.rb:5".into(), file: file(), line: 5 }, Detail::Frame { text: "b.rb:6  in total".into(), file: file(), line: 6 }];
    let drawn = |columns| detail_lines(&details, columns).into_iter().map(|l| (l.detail, l.text)).collect::<Vec<_>>();
    let text = |at: usize, text: &str| (Some(at), text.to_owned());
    let apart = (None, String::new());
    assert_eq!(drawn(24), [text(0, "Cart adds both prices"), text(1, "failed · 12 ms"), text(2, "a_spec.rb:4"), apart.clone(), text(3, "expected: 30"), text(3, "     got: 25"), text(3, ""),
        text(3, "    an indented line"), text(3, "    that is long"), apart.clone(), text(4, "Show Difference"), apart, text(5, "a_spec.rb:5"), text(6, "b.rb:6  in total")]);
    // Characters two columns wide, in a line without a place to break.
    let wide = detail_lines(&[Detail::Message("数".repeat(10_000))], 41);
    assert_eq!((wide.len(), wide[0].text.chars().count()), (500, 20));
    assert!(!detail_lines(&details, 0).is_empty());
}

#[test]
fn an_empty_list_says_why() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", "")]);
    ends(&mut s, &root);
    assert_eq!(s.state().test_list_note(), None);
    tests(&mut s, TestCommand::FailedOnly(true));
    assert!(s.state().test_rows().is_empty());
    assert_eq!(s.state().test_list_note(), Some("No failed tests"));
}

#[test]
fn the_heading_counts_beside_the_output_too() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 2, "Cart starts empty", "passed", "")]);
    settle(&mut s, |s| s.state().test_heading().1.starts_with("1 passed · "));
    assert!(s.state().test_clock_runs(), "its time shows there");
    ends(&mut s, &root);
    assert!(s.state().test_heading().1.starts_with("1 passed · "), "{:?}", s.state().test_heading());
    assert!(!s.state().test_clock_runs());
}

#[test]
fn a_run_begins_on_its_tests_and_leaves_the_keys() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    s.dispatch(Command::RunTests(RunScope::File));
    assert_eq!((s.state().test_tab(), s.state().test_view_shown()), (TestTab::Tests, true));
    assert!(!s.state().terminal().focused() && !s.test_view_has_keys());
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", "")]);
    ends(&mut s, &root);
    assert_eq!((s.state().test_tab(), shown(&s)[2].as_str()), (TestTab::Tests, "    >✗ adds both prices"));
    assert!(!s.state().terminal().focused() && s.state().results().is_none(), "and no list of its own beside it");
}

#[test]
fn show_test_results_brings_the_list_back() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join(".lenz")).unwrap();
    std::fs::write(root.join(".lenz/run.toml"), "[[configuration]]\nname = \"Say\"\nkind = \"command\"\nprogram = \"true\"\n").unwrap();
    let mut s = cart(&root);
    begins(&mut s, Command::RunTests(RunScope::File));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", "")]);
    ends(&mut s, &root);
    let back = |s: &mut Session, from: &str| {
        assert!(!s.test_view_has_keys(), "{from}");
        s.dispatch(Command::ShowTestResults);
        assert!(s.test_view_has_keys() && s.state().tests_in_run_window(), "{from}");
        assert_eq!(shown(s).len(), 3, "{from}");
    };
    s.dispatch(Command::Terminal(T::Focus(false)));
    back(&mut s, "the editor");
    tests(&mut s, TestCommand::Tab(TestTab::Output));
    back(&mut s, "its output");
    s.dispatch(Command::Terminal(T::Hide(Panel::Run)));
    back(&mut s, "a hidden window");
    s.dispatch(Command::Terminal(T::New));
    back(&mut s, "a shell");
    // Another program's tab in the Run window.
    s.dispatch(Command::Launch { name: "Say".into(), debug: false });
    settle(&mut s, |s| s.state().terminal().view(Panel::Run).active().is_some_and(|t| t.label() == "Say" && !t.running()));
    s.dispatch(Command::Terminal(T::Focus(false)));
    back(&mut s, "another program");
}

#[test]
fn without_the_runs_tab_there_is_no_list() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = cart(&root);
    assert_eq!(s.disabled(CommandId::ShowTestResults), Some("No test run yet"));
    begins(&mut s, Command::RunTests(RunScope::File));
    says(&root, 1, &[example(&root, "spec/cart_spec.rb", 4, "Cart adds both prices", "failed", "")]);
    ends(&mut s, &root);
    assert_eq!(s.disabled(CommandId::ShowTestResults), None);
    s.dispatch(Command::Terminal(T::Close));
    assert_eq!(run_tabs(&s).len(), 0);
    assert_eq!(s.disabled(CommandId::ShowTestResults), Some("The last run's tab was closed: run the tests again"));
    s.dispatch(Command::ShowTestResults);
    assert_eq!(said(&s), "Show Test Results: The last run's tab was closed: run the tests again");
    let tab = s.state().active().unwrap().id();
    assert!(s.state().test_controls(tab, 0..100).iter().any(|c| c.mark.glyph() == '✗'), "the marks stay");
    assert_eq!(s.disabled(CommandId::RerunTests), None, "and it can run again");
}
