//! pytest, and which of Python's runners runs a file's tests: the one the user chose, else pytest wherever it may be there.

use std::{ffi::OsString, path::{Path, PathBuf}};

use super::{CWD, Configuration, DJANGO_TEST, ENV, Env, Field, Framework, GROUP, Icon, Input, NAME, PYTHON, PYTHON_ARGS, Part, TEST_FOLDERS, Tests, UNITTEST, args, collected, has_option, head, import_from, is_django, part, python, python_args, run_of, take, test_file};
use crate::{run_config::{Starts, Asked, Folders, Found, Kind, quote_arg}, semantics::provider::Settings, test_items::{TabTests, Test}, test_run::{Plan, Report, Selector, Target}};

pub static PYTEST: Framework = Framework {
    id: "pytest",
    label: "pytest",
    heading: "pytest",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("path", "Test file or folder", "tests (all tests when empty)", Input::Path, Part::What), Field::new("test", "Test name", "TestCart::test_total, or part of a name", Input::Text, Part::What),
        args("Pytest arguments"), ENV, PYTHON_ARGS, CWD],
    line: |c| {
        let chosen: String = chosen(c).iter().map(|a| format!(" {}", quote_arg(a))).collect();
        format!("python{} -m pytest{chosen}", python_args(c))
    },
    plan: |c, place| {
        let mut args: Vec<OsString> = vec!["-m".into(), "pytest".into()];
        args.extend(chosen(c).into_iter().map(Into::into));
        let plan = python(c, place, args)?;
        Ok(Plan { start: Some(plan.own + 2), ..plan })
    },
    tests: Some(&TESTS),
};

pub(super) static TESTS: Tests = Tests {
    file: test_file,
    left_out: |_| false,
    home,
    select,
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    covers: |c| Some((c.text("path").unwrap_or(".").to_owned(), true, c.text("test").map(str::to_owned))),
    // A test's cases (`test_prices[one]`), and what is in a class.
    within: |name, of| crate::test_results::within(name, of, &['[', ':']),
    exact: true,
    report,
    starts: Some(Starts { row: "pytest starts with", shown: |_, _| Some("python -m pytest".to_owned()), beside: true }),
};

/// The project of a test file: the nearest folder with one of Python's manifests.
pub(super) fn home(file: &Path, stop: Option<&Path>) -> PathBuf {
    let own = file.parent().unwrap_or(file);
    // A folder of tests may keep a list of what they need: they still import the project above it.
    let holds = |dir: &Path, file: &str| (file != "requirements.txt" || !dir.file_name().is_some_and(|n| TEST_FOLDERS.iter().any(|t| n == *t))) && dir.join(file).is_file();
    let project = own.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| GROUP.manifests.iter().any(|m| holds(d, m)));
    project.or(stop).unwrap_or(own).to_path_buf()
}

pub(super) fn select(_: &TabTests, test: &Test) -> Option<Selector> {
    Some(if test.is_group() { Selector::Class(test.item.name.clone()) } else { Selector::Method(test.item.name.clone()) })
}

/// Loads Lenz's plugin into `plan`'s run, beside those its environment names already: it never replaces them.
fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    // Such a Python reads neither variable.
    if has_option(plan, &['E', 'I']) { return Err("Python's -E and -I leave out the plugin that reads them".into()) }
    let plugin = part(report, crate::test_report::PYTEST)?;
    import_from(&mut plan.env, vec![plugin])?;
    let mut plugins = take(&mut plan.env, "PYTEST_PLUGINS").unwrap_or_default();
    if !plugins.is_empty() { plugins.push(",") }
    plugins.push("lenz_pytest");
    plan.env.extend([("PYTEST_PLUGINS".into(), plugins), ("LENZ_TEST_REPORT".into(), report.file.clone().into())]);
    Ok(())
}

/// The command that runs `targets` from their project's folder `home`: each by its name in its file, or whole files.
pub(super) fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let mut ids: Vec<String> = Vec::new();
    for t in targets {
        let file = t.file.strip_prefix(home).unwrap_or(&t.file).to_string_lossy();
        let id = match &t.selector { Some(Selector::Method(name) | Selector::Class(name)) => format!("{file}::{name}"), _ => file.into_owned() };
        if !ids.contains(&id) { ids.push(id) }
    }
    run_of(targets, home, env, ["-m".to_owned(), "pytest".to_owned()].into_iter().chain(ids).map(OsString::from).collect())
}

/// The tests `c` runs: one of a file by its name there, else those whose names match.
fn chosen(c: &Configuration) -> Vec<String> {
    let (path, test) = (c.text("path"), c.text("test"));
    match (path, test) {
        (Some(file), Some(test)) if file.ends_with(".py") => vec![format!("{file}::{test}")],
        (path, test) => path.map(str::to_owned).into_iter().chain(test.into_iter().flat_map(|t| ["-k".to_owned(), t.to_owned()])).collect(),
    }
}

/// The runner of a file's tests: the chosen one, else the usual one of its project. A test that only pytest runs is its own.
pub(super) fn runner(&Asked { file, root, test, chosen, settings }: &Asked, folders: Option<&mut Folders>) -> Result<Kind, &'static str> {
    let dir = file.parent().unwrap_or(file);
    if chosen == Some(&PYTEST) { return Ok(&PYTEST) }
    let look = || { let (kind, lacks) = usual(dir, root, settings); (vec![kind], lacks) };
    let (usual, lacks) = match folders {
        Some(folders) => folders.entry(dir.to_path_buf()).or_insert_with(look).clone(),
        None => look(),
    };
    let kind = chosen.or_else(|| usual.first().copied()).unwrap_or(&PYTEST);
    if kind == &PYTEST || !crate::run_config::head(file, 1 << 20).is_some_and(|text| only_pytest(&text, test)) { return Ok(kind) }
    if lacks { Err("Only pytest runs these tests, and the project's Python environment does not have it") } else { Ok(&PYTEST) }
}

/// Whether only pytest runs the test `test` of this text, or all of the text's: functions, and classes without a base class.
fn only_pytest(text: &str, test: Option<&str>) -> bool {
    if let Some(name) = test {
        let (first, rest) = name.split_once("::").unwrap_or((name, ""));
        // unittest looks in no class for another.
        return rest.contains("::") || !text.lines().filter_map(class).any(|(name, based)| name == first && based);
    }
    // In the lines of a class: whether it has a base.
    let (mut held, mut only) = (None, false);
    for line in text.lines() {
        if let Some((name, based)) = class(line).filter(|_| line.starts_with("class")) {
            held = Some(based);
            if based && name.to_lowercase().contains("test") { return false }
            continue;
        }
        let inner = line.starts_with([' ', '\t']);
        if !inner && !line.is_empty() && !line.starts_with(['#', ')']) { held = None }
        let line = line.trim_start();
        if !line.strip_prefix("async ").unwrap_or(line).starts_with("def test") { continue }
        if inner && held == Some(true) { return false }
        only = only || !inner || held == Some(false);
    }
    only
}

/// The name of the class that a line begins, and whether it has a base class.
fn class(line: &str) -> Option<(&str, bool)> {
    let line = line.trim_start().strip_prefix("class ")?.trim_start();
    let (name, rest) = line.split_at(line.find(|c: char| !c.is_alphanumeric() && c != '_')?);
    let bases = rest.split_once('(').map(|(_, bases)| bases.split_once(')').map_or(bases, |(bases, _)| bases));
    // Nothing after the bracket: they are on the lines that follow.
    let based = bases.is_some_and(|b| b.trim().is_empty() && !rest.contains(')') || b.split(',').map(str::trim).any(|b| !b.is_empty() && b != "object" && !b.contains('=')));
    Some((name, based))
}

/// What runs the tests of the folder `dir` while the user chose nothing, and whether its project's Python is known to be
/// without pytest. Only then, and where the project names pytest nowhere, it is another.
pub(super) fn usual(dir: &Path, root: &Path, settings: &Settings) -> (Kind, bool) {
    let up = |is: &dyn Fn(&Path) -> bool| dir.ancestors().take_while(|d| d.starts_with(root)).any(is);
    let lacks = lacks_pytest(dir, root, settings);
    let named = || up(&names_pytest) || TEST_FOLDERS.iter().any(|t| home(&dir.join("x.py"), Some(root)).join(t).join("conftest.py").is_file());
    (if !lacks || named() { &PYTEST } else if up(&is_django) { &DJANGO_TEST } else { &UNITTEST }, lacks)
}

/// Whether the Python that the project in `dir` runs with is an environment of its own that has no pytest. Of any other it is
/// not known.
fn lacks_pytest(dir: &Path, root: &Path, settings: &Settings) -> bool {
    let Ok(Env { own: Some(Ok(own)), .. }) = crate::run_config::env(&PYTHON, &Found::default(), settings, root, dir, &[]) else { return false };
    let Some(home) = own.program.parent().and_then(Path::parent) else { return false };
    let apart = match std::fs::read_to_string(home.join("pyvenv.cfg")) {
        Ok(text) => !text.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| k.trim() == "include-system-site-packages" && v.trim().eq_ignore_ascii_case("true")),
        Err(_) => home.join("conda-meta").is_dir(),
    };
    if !apart { return false }
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
    let has = |site: &Path| site.join("pytest").is_dir() || site.join("pytest.py").is_file();
    // What else such a file leads to is part of the environment too.
    let leads = |site: &Path| entries(site).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "pth")).any(|p| head(&p).is_some_and(|text| text.lines().any(|l| has(&site.join(l.trim())))));
    let mut sites = entries(&home.join("lib")).filter(|e| e.file_name().to_string_lossy().starts_with("python3")).map(|e| e.path().join("site-packages")).filter(|site| site.is_dir()).peekable();
    sites.peek().is_some() && !sites.any(|site| has(&site) || leads(&site))
}

/// Whether the folder `dir` has settings of pytest's, or its `conftest.py`.
fn names_pytest(dir: &Path) -> bool {
    let says = |file: &str, section: &str| head(&dir.join(file)).is_some_and(|text| text.lines().any(|l| l.trim_start().starts_with(section)));
    ["pytest.ini", "conftest.py"].iter().any(|f| dir.join(f).is_file()) || says("pyproject.toml", "[tool.pytest") || says("tox.ini", "[pytest]") || says("setup.cfg", "[tool:pytest]")
}

/// Whether the project in `dir` names pytest, or has files that a runner finds tests in: beside its manifest, or in its folder
/// of tests and the folders in that.
pub(super) fn has_tests(dir: &Path) -> bool {
    if names_pytest(dir) { return true }
    let entries = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().take(1000);
    let holds = |dir: &Path| entries(dir).any(|e| e.file_name().to_str().is_some_and(|name| name == "conftest.py" || collected(name)));
    holds(dir) || TEST_FOLDERS.iter().map(|name| dir.join(name)).any(|dir| holds(&dir) || entries(&dir).any(|e| e.file_type().is_ok_and(|t| t.is_dir()) && holds(&e.path())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{found, put, venv};
    use crate::run_config::{find, runner, runners};
    use serde_json::json;

    /// Settings that choose `id` for the project in `root`.
    fn choosing(root: &Path, id: &str) -> Settings {
        let folders = json!({root.to_string_lossy(): {"python": {"runner": id}}});
        Settings { tools: folders.as_object().map(|f| f.clone().into()).unwrap(), ..Default::default() }
    }

    const MIXED: &str = "import unittest\nfrom shop import Base, Color\n\ndef test_a(): pass\n\nclass TestB:\n    def test_x(self): pass\n    class TestIn(Base):\n        def test_x(self): pass\n\nclass TestC(Base):\n    pass\n\nclass D(unittest.TestCase):\n    def test_x(self): pass\n\nclass E(\n    Base,\n    metaclass=Meta,\n):\n    def test_x(self): pass\n\nclass F(object, metaclass=Meta):\n    def test_x(self): pass\n";

    #[test]
    fn a_python_test_goes_to_its_runner() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "tests/test_mixed.py", MIXED);
        put(root, "tests/test_functions.py", "class Fake(Cart):\n    x = 1\n\nasync def test_a(): pass\n");
        put(root, "tests/test_cases.py", "class CartTest(Base):\n    pass\n");
        put(root, "tests/test_all.py", "from tests.shared import *\n");
        for (id, runs) in [("unittest", &UNITTEST), ("django-test", &DJANGO_TEST)] {
            let settings = choosing(root, id);
            let of = |test: &str| runner(&PYTEST, &root.join("tests/test_mixed.py"), Some(root), Some(test), &settings).unwrap().id;
            assert_eq!(["test_a", "TestB::test_x", "TestB", "TestB::TestIn::test_x", "F::test_x"].map(of), ["pytest"; 5]);
            assert_eq!(["TestC::test_x", "TestC", "D::test_x", "E::test_x"].map(of), [id; 4]);
            let whole = |file: &str| runner(&PYTEST, &root.join(file), Some(root), None, &settings).unwrap();
            assert_eq!(["tests/test_mixed.py", "tests/test_functions.py", "tests/test_cases.py", "tests/test_all.py"].map(whole), [runs, &PYTEST, runs, runs]);
        }
        let of = |id: &str| runner(&PYTEST, &root.join("tests/test_cases.py"), Some(root), None, &choosing(root, id)).unwrap().id;
        assert_eq!(["pytest", "automatic", "nose"].map(of), ["pytest"; 3]);
    }

    #[test]
    fn without_pytest_automatic_is_djangos_runner_or_unittest() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let none = Settings::default();
        let of = |file: &str| usual(root.join(file).parent().unwrap(), root, &none);
        put(root, "pyproject.toml", "[project]\n");
        // Of a Python that is no environment nothing is known.
        assert_eq!(of("tests/test_a.py"), (&PYTEST as Kind, false));
        venv(root, ".venv");
        assert_eq!(of("tests/test_a.py"), (&UNITTEST as Kind, true));
        put(root, "backend/manage.py", "from django.core.management import execute_from_command_line\n");
        assert_eq!((of("backend/shop/tests.py").0, of("backend/test_a.py").0, of("tests/test_a.py").0), (&DJANGO_TEST as Kind, &DJANGO_TEST as Kind, &UNITTEST as Kind));
        for (file, text) in [("pytest.ini", ""), ("conftest.py", ""), ("tests/conftest.py", ""), ("pyproject.toml", "[tool.pytest.ini_options]\n"), ("tox.ini", "[pytest]\n"), ("setup.cfg", "[tool:pytest]\n")] {
            let was = std::fs::read_to_string(root.join(file)).ok();
            put(root, file, text);
            assert_eq!(of("tests/test_a.py"), (&PYTEST as Kind, true), "{file}");
            match was { Some(text) => put(root, file, &text), None => std::fs::remove_file(root.join(file)).unwrap() }
        }
        let site = ".venv/lib/python3.14/site-packages";
        for (file, text) in [(".venv/pyvenv.cfg", "include-system-site-packages = true\n"), (&*format!("{site}/pytest/__init__.py"), ""), (&*format!("{site}/more.pth"), "../../../../elsewhere\n")] {
            put(root, "elsewhere/pytest/__init__.py", "");
            put(root, file, text);
            assert_eq!(of("tests/test_a.py"), (&PYTEST as Kind, false), "{file}");
            if file.ends_with("cfg") { put(root, file, "version = 3.14.0\n") } else if file.ends_with("pth") { std::fs::remove_file(root.join(file)).unwrap() } else { std::fs::remove_dir_all(root.join(site).join("pytest")).unwrap() }
        }
        // One of another make, and conda's.
        std::fs::rename(root.join(".venv/lib/python3.14"), root.join(".venv/lib/pypy3.11")).unwrap();
        assert!(!of("tests/test_a.py").1);
        assert_eq!(found(root, &["pyproject.toml"]), [], "without tests there is nothing to offer");
    }

    #[test]
    fn what_only_pytest_runs_says_when_it_is_not_there() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        venv(root, ".venv");
        put(root, "tests/test_mixed.py", MIXED);
        put(root, "tests/test_plain.py", "def test_a(): pass\n");
        put(root, "tests/test_cases.py", "class CartTest(Base): pass\n");
        let why = "Only pytest runs these tests, and the project's Python environment does not have it";
        let file = root.join("tests/test_mixed.py");
        assert_eq!(runner(&PYTEST, &file, Some(root), Some("test_a"), &Settings::default()), Err(why));
        assert_eq!(runner(&PYTEST, &file, Some(root), Some("D::test_x"), &Settings::default()), Ok(&UNITTEST as Kind));
        // Of a folder the others run.
        let files = ["tests/test_plain.py", "tests/test_cases.py"].map(|f| (f.to_owned(), &PYTEST as Kind)).to_vec();
        assert_eq!(runners(root, files.clone(), &Settings::default(), None), (vec![("tests/test_cases.py".to_owned(), &UNITTEST as Kind)], Some(why)));
        // What a configuration of pytest's covers is all of them, whatever the project's runner is.
        assert_eq!(runners(root, files.clone(), &choosing(root, "unittest"), Some(&PYTEST)), (files, None));
    }

    #[test]
    fn the_offered_python_tests_are_those_of_the_projects_runner() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "pyproject.toml", "[project]\n");
        put(root, "tests/test_a.py", "");
        put(root, "backend/manage.py", "import django\n");
        put(root, "backend/shop/tests.py", "");
        let offered = |settings: &Settings| find(root, ["pyproject.toml", "backend/manage.py"], settings).configurations.into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(offered(&Settings::default()), ["pytest", "backend: Django server"]);
        assert_eq!(offered(&choosing(root, "unittest")), ["unittest", "backend: Django server"]);
        assert_eq!(offered(&choosing(&root.join("backend"), "django-test")), ["pytest", "backend: Django server", "backend: Django tests"]);
        venv(root, ".venv");
        assert_eq!(offered(&Settings::default()), ["unittest", "backend: Django server", "backend: Django tests"]);
    }
}
