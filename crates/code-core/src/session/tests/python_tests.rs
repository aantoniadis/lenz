//! Python's programs and tests run from the editor: which Python and which command each button starts, and what of it the
//! marks show.

use super::*;
use super::run_debug::wait;
use crate::session::DialogCommand;

/// An environment in `dir` whose Python notes its folder and arguments in `ran`, writes what the file `out` holds as the
/// run's report and goes on while there is a file `wait`.
pub(super) fn venv(root: &Path, dir: &str) {
    use std::os::unix::fs::PermissionsExt;
    let bin = root.join(dir).join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(root.join(dir).join("lib/python3.14/site-packages/pytest")).unwrap();
    std::fs::write(root.join(dir).join("pyvenv.cfg"), "version = 3.14.0\n").unwrap();
    std::fs::write(bin.join("python"), format!("#!/bin/sh\necho \"${{PWD##*/}}\" >> '{0}/ran'\nfor a in \"$@\"; do echo \"$a\" >> '{0}/ran'; done\n[ ! -e '{0}/out' ] || cat '{0}/out' > \"$LENZ_TEST_REPORT\"\necho .\n[ ! -e '{0}/wait' ] || sleep 60\n", root.display())).unwrap();
    std::fs::set_permissions(bin.join("python"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn a_python_script_runs_with_its_projects_environment() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    venv(&root, "api/.venv");
    let mut s = project_with(&root, &[("api/pyproject.toml", "[project]\nname = \"api\"\n"), ("api/seed.py", "print(1)\n")], "api/seed.py");
    s.dispatch(Command::LaunchFile { debug: false });
    assert!(s.state().messages.iter().any(|m| m.contains("Python: api/seed.py (Python: api/.venv/bin/python)")), "{:?}", s.state().messages);
    wait(&mut s, "the script", |s| s.state().terminal().active().is_some_and(|t| t.exit().is_some()));
    assert_eq!(std::fs::read_to_string(root.join("ran")).unwrap(), "api\nseed.py\n");
    // A configured environment that is gone is said, and nothing else runs.
    std::fs::write(root.join("api/pyproject.toml"), "[tool.pyright]\nvenvPath = \".\"\nvenv = \"gone\"\n").unwrap();
    let tabs = s.state().terminal().tabs().len();
    s.dispatch(Command::LaunchFile { debug: false });
    let said = s.state().messages.last().unwrap();
    assert!(said.contains("api/gone does not exist") && said.contains("python3 -m venv") && !said.contains("Pyright"), "{said}");
    assert_eq!(s.state().terminal().tabs().len(), tabs);
}

#[test]
fn a_form_says_that_a_script_or_a_module_is_needed() {
    let d = tempfile::tempdir().unwrap();
    let mut s = project_with(d.path(), &[("x.py", "def x(): pass\n")], "x.py");
    s.dispatch(Command::RunDialog(DialogCommand::Open(None)));
    s.dispatch(Command::RunDialog(DialogCommand::Add { kind: &crate::run_config::python::PYTHON, folder: None }));
    let error = |s: &Session, id: &str| s.state().run_dialog().unwrap().fields().into_iter().find(|f| f.id == id).unwrap().error;
    let set = |s: &mut Session, id: &'static str, text: &str| { s.dispatch(Command::RunDialog(DialogCommand::SetField(id, text.into()))); };
    assert_eq!((error(&s, "script"), error(&s, "module")), (Some("It needs a script or a module"), None));
    set(&mut s, "module", "shop.worker");
    assert_eq!(error(&s, "script"), None);
    set(&mut s, "script", "x.py");
    assert_eq!(error(&s, "script"), Some("Give a script or a module, not both"));
    set(&mut s, "module", "");
    assert_eq!((error(&s, "script"), error(&s, "module")), (None, None));
}

const CART_TEST: &str = "import pytest

@pytest.mark.parametrize(\"n\", [1, 2])
def test_prices(n):
    pass

class TestCart:
    def test_total(self):
        pass

    def test_tax(self):
        pass
";

/// A project in the folder `api` with its own environment ([`venv`]), whose tests are open.
pub(super) fn python_project(root: &Path, more: &[(&str, &str)]) -> Session {
    venv(root, "api/.venv");
    let mut files = vec![("x.rb", "x = 1\n"), (".gitignore", ".venv\n"), ("api/pyproject.toml", "[project]\nname = \"api\"\n"), ("api/shop/cart.py", "def test_not(): pass\n"),
        ("api/tests/requirements.txt", "pytest\n"), ("api/tests/shop/test_cart.py", CART_TEST), ("api/tests/test_tax.py", "def test_rate(): pass\n")];
    files.extend(more);
    let mut s = project_with(root, &files, "x.rb");
    open(&mut s, &root.join("api/tests/shop/test_cart.py"));
    s
}

pub(super) fn open(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path) && s.state.active().is_some_and(|t| t.highlights.is_some()));
}

/// The folder and arguments of what `command` started.
pub(super) fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, |s| !s.state().test_results().running());
    std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn pytest(args: &[&str]) -> Vec<String> {
    ["api", "-m", "pytest"].iter().chain(args).map(|a| (*a).to_owned()).collect()
}

pub(super) fn explorer(s: &mut Session, path: &str) {
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(path.into()), top: None }));
}

fn labels(s: &Session) -> Vec<String> {
    s.state().terminal().view(crate::terminal::Panel::Run).tabs().map(|t| t.label().to_owned()).collect()
}

#[test]
fn run_buttons_run_python_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[]);
    let run = |s: &mut Session, scope| ran(s, &root, Command::RunTests(scope));
    assert_eq!(run(&mut s, RunScope::Line(3)), pytest(&["tests/shop/test_cart.py::test_prices"]));
    assert_eq!(run(&mut s, RunScope::Line(7)), pytest(&["tests/shop/test_cart.py::TestCart::test_total"]));
    assert_eq!(labels(&s), ["pytest: TestCart::test_total"]);
    assert_eq!(run(&mut s, RunScope::Line(6)), pytest(&["tests/shop/test_cart.py::TestCart"]));
    assert_eq!(run(&mut s, RunScope::File), pytest(&["tests/shop/test_cart.py"]));
    assert_eq!(labels(&s), ["pytest: tests/shop/test_cart.py"]);
    explorer(&mut s, "api/tests");
    assert_eq!(run(&mut s, RunScope::Explorer), pytest(&["tests/test_tax.py", "tests/shop/test_cart.py"]));
    assert_eq!(labels(&s), ["pytest: api/tests (2 files)"]);
}

#[test]
fn a_python_source_file_runs_its_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[]);
    open(&mut s, &root.join("api/shop/cart.py"));
    assert!(s.state().tests().is_none(), "an ordinary Python file pays for no search of tests");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), pytest(&["tests/shop/test_cart.py"]));
}

#[test]
fn a_pytest_configuration_marks_what_it_covers() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let entry = |name: &str, path: &str| format!("[[configuration]]\nname = \"{name}\"\nkind = \"pytest\"\n{path}cwd = \"api\"\n");
    let text = [("all", ""), ("folder", "path = \"tests/shop\"\n"), ("file", "path = \"tests/test_tax.py\"\n"), ("one", "path = \"tests/shop/test_cart.py\"\ntest = \"TestCart::test_tax\"\n")].map(|(n, p)| entry(n, p)).concat();
    let mut s = python_project(&root, &[(crate::run_config::FILE, &text)]);
    let shown = |s: &Session| {
        let tab = s.state().active().unwrap().id();
        s.state().test_controls(tab, 0..100).iter().filter(|c| c.mark.glyph() == '●').count()
    };
    for (name, cart, tax) in [("all", 4, 1), ("folder", 4, 0), ("file", 0, 1), ("one", 2, 0)] {
        for (file, running) in [("api/tests/shop/test_cart.py", cart), ("api/tests/test_tax.py", tax)] {
            open(&mut s, &root.join(file));
            s.dispatch(Command::Launch { name: name.into(), debug: false });
            assert_eq!(shown(&s), running, "{name} {file} {:?}", s.state().messages);
            settle(&mut s, |s| !s.state().test_results().running());
        }
    }
}

#[test]
fn three_languages_run_their_tests_in_turn() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    for (tool, name) in [("bin/rspec", "rspec"), ("tools/go", "go")] {
        std::fs::create_dir_all(root.join(tool).parent().unwrap()).unwrap();
        std::fs::write(root.join(tool), format!("#!/bin/sh\necho {name} >> '{}/ran'\n", root.display())).unwrap();
        std::fs::set_permissions(root.join(tool), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut s = python_project(&root, &[("Gemfile", "\n"), ("spec/a_spec.rb", "describe 'a' do\n  it 'b' do; end\nend\n"), ("go/go.mod", "module x\n"), ("go/x_test.go", "package x\n\nfunc TestX(t *testing.T) {}\n")]);
    test_runs::provider_env(&mut s, &root, "gopls", serde_json::json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    explorer(&mut s, "");
    let mut lines = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    lines.retain(|l| ["rspec", "go", "pytest"].contains(&l.as_str()));
    lines.sort();
    assert_eq!(lines, ["go", "pytest", "rspec"]);
    let mut shown = labels(&s);
    shown.sort();
    assert_eq!(shown, ["RSpec: . (1 file)", "go test: go (1 file)", "pytest: api (2 files)"]);
}

pub(super) fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

/// What the plugin writes of a test in `tests/shop/test_cart.py`: that it begins, and how it ended.
fn begins(name: &str) -> String {
    format!("{{\"event\":\"begin\",\"file\":\"tests/shop/test_cart.py\",\"line\":3,\"name\":\"{name}\"}}\n")
}

fn ends(name: &str, more: &str) -> String {
    format!("{}{{\"event\":\"example\",\"file\":\"tests/shop/test_cart.py\",\"line\":3,\"name\":\"{name}\",{more}}}\n", begins(name))
}

#[test]
fn python_results_mark_their_tests_and_lead_to_the_failure() {
    let d = tempfile::tempdir().unwrap();
    // Opened through a link, whose real name Python uses.
    std::fs::create_dir(d.path().join("real")).unwrap();
    std::os::unix::fs::symlink(d.path().join("real"), d.path().join("opened")).unwrap();
    let root = d.path().join("opened");
    let mut s = python_project(&root, &[]);
    let failed = "\"status\":\"failed\",\"message\":\"assert [1, 2] == [1, 3]\",\"kind\":\"text\",\"expected\":\"[1, 3]\",\"actual\":\"[1, 2]\",\"backtrace\":[{\"file\":\"tests/shop/test_cart.py\",\"line\":5,\"label\":\"test_prices\"}]";
    std::fs::write(root.join("out"), [ends("test_prices[1]", "\"status\":\"passed\""), ends("test_prices[2]", failed), ends("TestCart::test_total", "\"status\":\"passed\""), ends("TestCart::test_tax", "\"status\":\"skipped\"")].concat()).unwrap();
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    assert_eq!(marks(&s), [(3, '✗'), (6, '○'), (7, '✓'), (10, '○')]);
    assert!(s.state().messages.iter().any(|m| m == "pytest: tests/shop/test_cart.py: 2 passed, 1 failed, 1 skipped"), "{:?}", s.state().messages);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(4));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), pytest(&["tests/shop/test_cart.py::test_prices[2]"]));
    // The plugin is given beside what the run has already.
    let env = &s.state().terminal().view(crate::terminal::Panel::Run).active().unwrap().program().unwrap().env;
    let given = |name: &str| env.iter().rev().find(|(k, _)| k == name).unwrap().1.to_string_lossy().into_owned();
    assert!(std::path::Path::new(given("PYTHONPATH").split(':').next().unwrap()).join("lenz_pytest.py").is_file());
    assert_eq!(given("PYTEST_PLUGINS"), "lenz_pytest");
}

#[test]
fn a_test_that_never_ends_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[]);
    std::fs::write(root.join("out"), ends("TestCart::test_total", "\"status\":\"passed\"") + &begins("TestCart::test_tax")).unwrap();
    ran(&mut s, &root, Command::RunTests(RunScope::File));
    let shown = |s: &Session| s.state().test_results().failures().map(|(f, e)| (f.strip_prefix(&root).unwrap().to_string_lossy().into_owned(), e.name.clone(), e.message.clone())).collect::<Vec<_>>();
    let unfinished = [("api/tests/shop/test_cart.py".to_owned(), "TestCart::test_tax".to_owned(), Some("It did not finish".to_owned()))];
    assert_eq!(shown(&s), unfinished);
    assert_eq!(marks(&s), [(3, '▶'), (6, '✗'), (7, '✓'), (10, '✗')]);
    assert!(s.state().messages.iter().any(|m| m.ends_with("1 passed, 1 failed")), "{:?}", s.state().messages);
    // The one that runs when the run is stopped did not fail.
    std::fs::write(root.join("wait"), "").unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| s.state().test_results().entries(&root.join("api/tests/shop/test_cart.py")).iter().any(|e| e.name == "TestCart::test_total"));
    assert_eq!(shown(&s), []);
    s.dispatch(Command::StopTestRun);
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!(shown(&s), []);
    assert_eq!(marks(&s), [(3, '▶'), (6, '✓'), (7, '✓'), (10, '▶')]);
}

#[test]
fn a_python_that_reads_no_environment_runs_without_results() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[(crate::run_config::FILE, "[[configuration]]\nname = \"all\"\nkind = \"pytest\"\ncwd = \"api\"\npython_args = [\"-bE\"]\n")]);
    assert_eq!(ran(&mut s, &root, Command::Launch { name: "all".into(), debug: false })[..3], ["api", "-bE", "-m"]);
    assert!(s.state().messages.iter().any(|m| m.starts_with("Results and Show Difference are unavailable: Python's -E")), "{:?}", s.state().messages);
}

#[test]
fn create_test_makes_a_python_test_and_opens_it() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    let mut s = project_with(&root, &[("pyproject.toml", "[project]\nname = \"shop\"\n"), ("tests/test_a.py", "def test_a(): pass\n"), ("tests/base.py", "x = 1\n"), ("shop/cart.py", "def total(): pass\n")], "shop/cart.py");
    assert_eq!(s.disabled(CommandId::CreateTest), None);
    for bad in ["tests/cart.py", "tests/tests.py", "tests/test_cart.rb", "test_shop/cart.py"] { assert_eq!(s.create_test_refusal(bad).as_deref(), Some("A Python test's name is test_….py or …_test.py"), "{bad}") }
    assert_eq!(s.create_test_refusal("tests/cart_test.py"), None);
    s.dispatch(Command::CreateTest);
    let made = root.join("tests/test_cart.py");
    assert_eq!(std::fs::read_to_string(&made).unwrap(), "from shop import cart\n\n\ndef test_cart():\n    pass\n");
    settle(&mut s, |s| s.state().current_source().is_some_and(|d| d.source() == made));
    settle(&mut s, |s| s.state().selection().is_some());
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(3));
    assert_eq!(s.disabled(CommandId::CreateTest), Some("This file is a test"));
    s.dispatch(Command::GoToTest);
    settle(&mut s, |s| s.state().current_source().is_some_and(|d| d.source() == root.join("shop/cart.py")) && s.state().project().unwrap().paths().iter().any(|p| **p == *"tests/test_cart.py"));
    s.dispatch(Command::CreateTest);
    assert!(s.state().notices().iter().any(|m| m.contains("already has a test, tests/test_cart.py")), "{:?}", s.state().notices());
}

const CASES: &str = "import unittest

class CartTest(unittest.TestCase):
    def test_total(self):
        pass

    def test_tax(self):
        pass

def test_plain():
    pass
";

pub(super) const MANAGE: &str = "import os, sys\nos.environ['DJANGO_SETTINGS_MODULE'] = 'settings'\nfrom django.core.management import execute_from_command_line\nif __name__ == '__main__':\n    execute_from_command_line(sys.argv)\n";

pub(super) fn choose_runner(s: &mut Session, folder: &Path, id: &str) {
    super::run_debug::choose_tools(s, folder, "python", |tools| tools.runner = Some(id.into()));
}

#[test]
fn a_chosen_runner_runs_python_tests_by_their_modules() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[("api/tests/test_cases.py", CASES)]);
    open(&mut s, &root.join("api/tests/test_cases.py"));
    let run = |s: &mut Session, command| ran(s, &root, command);
    let unittest = |args: &str| ["api", "-m", "unittest"].into_iter().chain(args.split(' ')).map(str::to_owned).collect::<Vec<_>>();
    // Nothing chosen: as ever.
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(3))), pytest(&["tests/test_cases.py::CartTest::test_total"]));
    choose_runner(&mut s, &root.join("api"), "unittest");
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(3))), unittest("test_cases.CartTest.test_total"));
    assert_eq!(labels(&s), ["unittest: CartTest::test_total"]);
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(2))), unittest("test_cases.CartTest"));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), unittest("test_cases"));
    // A function is pytest's, whatever is chosen; in a folder each file goes to its runner.
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(9))), pytest(&["tests/test_cases.py::test_plain"]));
    explorer(&mut s, "api/tests");
    let lines = run(&mut s, Command::RunTests(RunScope::Explorer));
    assert_eq!(lines, [pytest(&["tests/test_tax.py", "tests/shop/test_cart.py"]), unittest("test_cases")].concat());
}

#[test]
fn a_test_only_pytest_runs_says_when_pytest_is_not_there() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[("api/tests/test_cases.py", CASES)]);
    std::fs::remove_dir(root.join("api/.venv/lib/python3.14/site-packages/pytest")).unwrap();
    open(&mut s, &root.join("api/tests/test_cases.py"));
    s.dispatch(Command::RunTests(RunScope::Line(9)));
    assert_eq!(s.state().messages.last().unwrap(), "Run Tests: Only pytest runs these tests, and the project's Python environment does not have it");
    assert!(labels(&s).is_empty());
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::Line(3)))[..3], ["api", "-m", "unittest"]);
}

#[test]
fn a_unittest_configuration_marks_what_it_covers() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let entry = |name: &str, more: &str| format!("[[configuration]]\nname = \"{name}\"\nkind = \"unittest\"\n{more}cwd = \"api\"\n");
    let text = [entry("all", ""), entry("one", "path = \"tests/test_cases.py\"\ntest = \"CartTest.test_total\"\n")].concat();
    // Its own framework says what it covers, though pytest is the project's runner.
    let mut s = python_project(&root, &[(crate::run_config::FILE, &text), ("api/tests/test_cases.py", CASES)]);
    for (name, running) in [("all", [2, 3, 6, 9].as_slice()), ("one", &[2, 3])] {
        for (file, lines) in [("api/tests/test_cases.py", running), ("api/tests/test_tax.py", &[])] {
            open(&mut s, &root.join(file));
            s.dispatch(Command::Launch { name: name.into(), debug: false });
            assert_eq!(marks(&s).into_iter().filter(|(_, m)| *m == '●').map(|(l, _)| l).collect::<Vec<_>>(), lines, "{name} {file} {:?}", s.state().messages);
            settle(&mut s, |s| !s.state().test_results().running());
        }
    }
}

#[test]
fn a_failed_import_or_set_up_runs_again_as_that_file_or_class() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = python_project(&root, &[("api/tests/test_cases.py", CASES)]);
    choose_runner(&mut s, &root, "unittest");
    open(&mut s, &root.join("api/tests/test_cases.py"));
    let failed = |name: &str, more: &str| format!("{{\"event\":\"example\",\"file\":\"tests/test_cases.py\",\"line\":3,\"name\":\"{name}\",\"status\":\"error\"{more}}}\n");
    for (written, again) in [(failed("CartTest", ""), "test_cases.CartTest"), (failed("tests/test_cases.py: cannot be imported", ",\"extent\":\"package\""), "test_cases"), (failed("tests/test_cases.py: setUpModule", ",\"extent\":\"package\""), "test_cases")] {
        std::fs::write(root.join("out"), written).unwrap();
        ran(&mut s, &root, Command::RunTests(RunScope::File));
        assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }), ["api", "-m", "unittest", again], "{:?}", s.state().messages);
    }
}

/// With the installed Python and Django, in a real terminal.
#[test]
fn the_installed_python_runs_tests_with_unittest_and_django() {
    let Some(python) = std::env::var_os("LENZ_PYTHON_TESTS") else { return };
    let d = tempfile::tempdir().unwrap();
    // Opened by a link, for Python knows its files by their real paths.
    let (real, root) = (d.path().canonicalize().unwrap().join("real"), d.path().canonicalize().unwrap().join("link"));
    std::fs::create_dir(&real).unwrap();
    std::os::unix::fs::symlink(&real, &root).unwrap();
    std::os::unix::fs::symlink(Path::new(&python).ancestors().nth(2).unwrap(), root.join(".venv")).unwrap();
    // A helper beside the tests, whose folder is no package.
    let test = "import unittest\nimport helper\nfrom shop import cart\n\nclass CartTest(unittest.TestCase):\n    def test_total(self):\n        self.assertEqual(cart.total(), helper.TOTAL)\n\n    def test_wrong(self):\n        self.assertEqual(cart.total(), 4)\n";
    let django = "from django.test import SimpleTestCase\n\nclass WebTest(SimpleTestCase):\n    def test_web(self):\n        self.assertIn('x', 'xyz')\n";
    let files = [(".gitignore", ".venv\n"), ("pyproject.toml", "[project]\nname = \"shop\"\n"), ("shop/__init__.py", ""), ("shop/cart.py", "def total():\n    return 3\n"), ("tests/helper.py", "TOTAL = 3\n"), ("tests/test_cart.py", test),
        ("web/manage.py", MANAGE), ("web/settings.py", "SECRET_KEY = 'x'\nINSTALLED_APPS = ['apps.shop']\nDATABASES = {}\n"), ("web/page/__init__.py", ""), ("web/page/tests.py", django),
        ("web/apps/shop/__init__.py", ""), ("web/apps/shop/models.py", "from django.db import models\n\nclass Cart(models.Model):\n    total = models.IntegerField()\n"),
        ("web/apps/shop/tests.py", "from django.test import SimpleTestCase\nfrom .models import Cart\n\nclass CartTest(SimpleTestCase):\n    def test_cart(self):\n        self.assertEqual(Cart(total=3).total, 3)\n"),
        ("web/page/test_bad.py", "LIMIT = undefined_name\n")];
    let mut s = project_with(&root, &files, "tests/test_cart.py");
    choose_runner(&mut s, &root, "unittest");
    let run = |s: &mut Session, command| { s.dispatch(command); wait(s, "the tests", |s| !s.state().test_results().running()); s.state().messages.last().unwrap().clone() };
    settle(&mut s, |s| s.state().tests().is_some());
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(5))), "unittest: CartTest::test_total: 1 passed, 0 failed");
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), "unittest: tests/test_cart.py: 1 passed, 1 failed");
    assert_eq!(marks(&s), [(4, '✗'), (5, '✓'), (8, '✗')]);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(9));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    assert_eq!(run(&mut s, Command::RerunTests { failed: true }), "unittest: CartTest::test_wrong: 0 passed, 1 failed");
    explorer(&mut s, "tests");
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Explorer)), "unittest: tests (1 file): 1 passed, 1 failed");
    if !Path::new(&python).with_file_name("django-admin").is_file() { return }
    choose_runner(&mut s, &root.join("web"), "django-test");
    open(&mut s, &root.join("web/page/tests.py"));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Line(3))), "Django tests: WebTest::test_web: 1 passed, 0 failed");
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), "Django tests: page/tests.py: 1 passed, 0 failed");
    assert_eq!(marks(&s), [(2, '✓'), (3, '✓')]);
    // An app in a folder that is no package, and a file that cannot be read beside one that can.
    open(&mut s, &root.join("web/apps/shop/tests.py"));
    assert_eq!(run(&mut s, Command::RunTests(RunScope::File)), "Django tests: apps/shop/tests.py: 1 passed, 0 failed");
    explorer(&mut s, "web/page");
    assert_eq!(run(&mut s, Command::RunTests(RunScope::Explorer)), "Django tests: web/page (2 files): 1 passed, 1 failed");
}
