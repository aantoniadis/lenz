//! Python's own `unittest`, and Django's tests, which are unittest's too: both name a test by its module, `tests.test_cart.CartTest.test_total`.

use std::{collections::HashMap, ffi::OsString, path::{Path, PathBuf}};

use super::{CWD, Configuration, ENV, Env, Field, Framework, Icon, Input, NAME, PYTHON_ARGS, Part, TEST_FOLDERS, Tests, args, collected, has_option, import_from, part, pytest, python, python_args, run_of, test_file};
use crate::{run_config::{Place, Starts, nearest, quote_arg}, test_run::{Plan, Report, Selector, Target}};

const PATH: Field = Field::new("path", "Test file or folder", "tests (all tests when empty)", Input::Path, Part::What);
const TEST: Field = Field::new("test", "Test name", "CartTest.test_total, or part of a name", Input::Text, Part::What);

pub static UNITTEST: Framework = Framework {
    id: "unittest",
    label: "unittest",
    heading: "unittest",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("unittest arguments"), ENV, PYTHON_ARGS, CWD],
    line: |c| {
        let path = c.text("path").map(|p| if p.ends_with(".py") { dotted(Path::new(p)) } else { format!("discover -s {}", quote_arg(p)) });
        format!("python{} -m unittest{}", python_args(c), shown(c, path))
    },
    plan: |c, place| {
        let (path, folder) = match c.text("path") {
            Some(path) if path.ends_with(".py") => named(c, &place.file(path), &place.cwd, false),
            Some(path) => (discover(path, place), None),
            None => (without_a_path(&place.cwd), None),
        };
        start(c, place, &["-m", "unittest"], path, folder)
    },
    tests: Some(&TESTS),
};

pub static DJANGO_TEST: Framework = Framework {
    id: "django-test",
    label: "Django tests",
    heading: "Django tests",
    icon: Icon::Tests,
    fields: &[NAME, PATH, TEST, args("Test arguments"), ENV, PYTHON_ARGS, CWD],
    line: |c| {
        let path = c.text("path").map(|p| if p.ends_with(".py") { dotted(Path::new(p)) } else { quote_arg(p) });
        format!("python{} manage.py test{}", python_args(c), shown(c, path))
    },
    plan: |c, place| {
        let Some(home) = place.nearest(has_manage) else { return Err(needs_manage(c.cwd.as_deref().unwrap_or(&place.root.display().to_string()))) };
        let (path, folder) = match c.text("path") {
            Some(path) if path.ends_with(".py") => named(c, &place.file(path), &home, true),
            path => {
                let folder = path.map_or_else(|| place.cwd.clone(), |p| place.file(p));
                (folder.strip_prefix(&home).unwrap_or(&folder).to_str().filter(|p| !p.is_empty()).map(|p| vec![p.to_owned()]).unwrap_or_default(), None)
            }
        };
        // Each worker would be a program of its own, which the debugger does not follow.
        let debugged = if c.args.iter().any(|a| a.starts_with("--parallel")) { vec!["--parallel=1".into()] } else { Vec::new() };
        Ok(Plan { cwd: home, debugged, ..start(c, place, DJANGO, path, folder)? })
    },
    tests: Some(&DJANGO_TESTS),
};

const TESTS: Tests = Tests {
    file: test_file,
    left_out: |_| false,
    home: pytest::home,
    select: pytest::select,
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: |targets, home, env| test_plan(&["-m", "unittest"], targets, home, env),
    covers: |c| Some((c.text("path").unwrap_or(".").to_owned(), true, c.text("test").map(|t| t.replace('.', "::")))),
    within: |name, of| crate::test_results::within(name, of, &[':']),
    exact: true,
    report,
    starts: Some(Starts { row: "unittest starts with", shown: |_, _| Some("python -m unittest".to_owned()), beside: true }),
};

static DJANGO_TESTS: Tests = Tests {
    home: |file, stop| {
        let dir = file.parent().unwrap_or(file);
        let home = dir.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| has_manage(d));
        home.map_or_else(|| pytest::home(file, stop), Path::to_path_buf)
    },
    plan: |targets, home, env| if has_manage(home) { test_plan(DJANGO, targets, home, env) } else { Err(needs_manage(&home.display().to_string())) },
    starts: Some(Starts { row: "Django tests start with", shown: |dir, root| nearest(dir, root, has_manage).map(|_| "python manage.py test".to_owned()), beside: true }),
    ..TESTS
};

const DJANGO: &[&str] = &["manage.py", "test"];

fn has_manage(dir: &Path) -> bool { dir.join("manage.py").is_file() }

fn needs_manage(place: &str) -> String { format!("Django's tests need a manage.py in {place} or above it") }

/// The run of `c`: `command`, then what its path names, imported from `folder` too, then the tests its name fits.
fn start(c: &Configuration, place: &Place, command: &[&str], mut path: Vec<String>, folder: Option<PathBuf>) -> Result<Plan, String> {
    if let Some(name) = c.text("test").filter(|_| !names_file(c)) { path.extend(["-k".into(), name.into()]) }
    let mut plan = python(c, place, command.iter().map(OsString::from).chain(path.into_iter().map(OsString::from)).collect())?;
    plan.imports = folder.into_iter().collect();
    plan.start = Some(plan.own + command.len());
    Ok(plan)
}

/// What follows the command in its shown form, with the test in the file or by its name alone.
fn shown(c: &Configuration, path: Option<String>) -> String {
    let test = c.text("test").map(|t| if names_file(c) { format!(".{}", t.replace("::", ".")) } else { format!(" -k {}", quote_arg(t)) });
    format!("{}{}", path.map(|p| format!(" {p}")).unwrap_or_default(), test.unwrap_or_default())
}

fn names_file(c: &Configuration) -> bool { c.text("path").is_some_and(|p| p.ends_with(".py")) }

/// The name of `c`'s test in the file it names, and the folder that is imported from for it.
fn named(c: &Configuration, file: &Path, home: &Path, django: bool) -> (Vec<String>, Option<PathBuf>) {
    let (from, module) = module(file, home, django);
    let name = c.text("test").map(|t| format!("{module}.{}", t.replace("::", ".")));
    (vec![name.unwrap_or(module)], from)
}

/// Looks for the tests in the folder at `path`: the modules of a package keep their full names.
fn discover(path: &str, place: &Place) -> Vec<String> {
    let mut words = vec!["discover".to_owned(), "-s".into(), path.into()];
    let folder = place.file(path);
    if folder != place.cwd && is_package(&folder) {
        let top = imported_from(&folder, &place.cwd);
        words.extend(["-t".into(), top.strip_prefix(&place.cwd).unwrap_or(&top).to_str().filter(|p| !p.is_empty()).unwrap_or(".").into()]);
    }
    words
}

/// unittest looks in the folder it runs in and its packages, but not in a folder of tests that is none.
fn without_a_path(dir: &Path) -> Vec<String> {
    let holds = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().take(1000).any(|e| e.file_name().to_str().is_some_and(collected));
    let tests = TEST_FOLDERS.iter().find(|t| holds(&dir.join(t)) && !is_package(&dir.join(t))).filter(|_| !holds(dir));
    tests.map(|t| ["discover", "-s", t].map(str::to_owned).to_vec()).unwrap_or_default()
}

/// The command that runs `targets` from their project's folder `home`.
fn test_plan(command: &[&str], targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let (mut ids, mut folders, mut modules) = (Vec::<String>::new(), Vec::new(), HashMap::<String, &Path>::new());
    for t in targets {
        let (from, mut module) = module(&t.file, home, command == DJANGO);
        // Of two files of one name, the second by its folders.
        if modules.get(&module).is_some_and(|f| *f != t.file) { module = dotted(t.file.strip_prefix(home).unwrap_or(&t.file)) }
        modules.insert(module.clone(), &t.file);
        if let Some(from) = from && !folders.contains(&from) { folders.push(from) }
        let id = match &t.selector { Some(Selector::Method(name) | Selector::Class(name)) => format!("{module}.{}", name.replace("::", ".")), _ => module };
        if !ids.contains(&id) { ids.push(id) }
    }
    let mut plan = run_of(targets, home, env, command.iter().map(OsString::from).chain(ids.into_iter().map(OsString::from)).collect())?;
    import_from(&mut plan.env, folders)?;
    Ok(plan)
}

/// The folder that `file` is imported from, when that is not `home` around it, and its module's name.
fn module(file: &Path, home: &Path, django: bool) -> (Option<PathBuf>, String) {
    let dir = file.parent().unwrap_or(home);
    let from = imported_from(dir, home);
    let name = dotted(file.strip_prefix(&from).unwrap_or(file));
    if from == home { return (None, name) }
    // Python has the name from `home` too, where each folder's is one. An installed package may have a folder's name (`tests`),
    // so it is for the files that have no other.
    let whole = file.strip_prefix(home).ok().map(dotted).filter(|name| name.split('.').all(is_name));
    let whole = whole.filter(|_| if from == dir { imports_from_beside(file) } else { django && !is_app_of(dir, &from) });
    // By its real path, as Python knows the folder it runs in: Lenz's reporter compares the two.
    let from = Some(from).filter(|from| whole.is_none() || from == dir);
    (from.map(|from| home.canonicalize().ok().filter(|_| !cfg!(windows)).zip(from.strip_prefix(home).ok()).map_or_else(|| from.clone(), |(real, rel)| real.join(rel))), whole.unwrap_or(name))
}

/// The folder above the outermost package that holds the folder `dir`, below `home`; with none, `dir` itself.
fn imported_from(dir: &Path, home: &Path) -> PathBuf {
    let package = dir.ancestors().take_while(|d| d.starts_with(home) && *d != home).filter(|d| is_package(d)).last();
    package.and_then(Path::parent).unwrap_or(dir).to_path_buf()
}

fn is_name(part: &str) -> bool { part.chars().all(|c| c.is_alphanumeric() || c == '_') && part.starts_with(|c: char| !c.is_ascii_digit()) }

/// Whether `file` has an import that needs the name of its folder: `from .base import VALUE`.
fn imports_from_beside(file: &Path) -> bool { std::fs::read_to_string(file).is_ok_and(|text| text.lines().any(|l| l.trim_start().starts_with("from ."))) }

/// Whether the app that holds the folder `dir` is called by its name in the folder `from`: its `apps.py` says so.
fn is_app_of(dir: &Path, from: &Path) -> bool {
    let named = |line: &str| Some(line.trim().strip_prefix("name")?.trim_start().strip_prefix('=')?.trim().trim_matches(['"', '\'']).to_owned());
    let app = dir.ancestors().take_while(|d| *d != from).find_map(|d| Some((d, std::fs::read_to_string(d.join("apps.py")).ok()?.lines().find_map(named)?)));
    app.is_some_and(|(d, name)| d.strip_prefix(from).is_ok_and(|d| dotted(d) == name))
}

fn is_package(dir: &Path) -> bool { dir.join("__init__.py").is_file() }

/// The name of the module at a path.
fn dotted(path: &Path) -> String {
    path.with_extension("").iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join(".")
}

/// Loads Lenz's reporter into `plan`'s run as Python starts.
fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    if has_option(plan, &['E', 'I', 'S']) { return Err("Python's -E, -I and -S leave out what writes them".into()) }
    import_from(&mut plan.env, vec![part(report, crate::test_report::SITE)?])?;
    let reporter = part(report, crate::test_report::UNITTEST)?;
    plan.env.extend([("LENZ_TEST_REPORTER".into(), reporter.into()), ("LENZ_TEST_REPORT".into(), report.file.clone().into())]);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PYTEST, tests::{own, put, strings}};
    use crate::run_config::{framework, parse, plan};

    fn project() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for file in ["pk/__init__.py", "pk/tests/test_n.py", "pk/unit/__init__.py", "pk/unit/test_u.py", "tests/test_a.py", "tests/int/test_a.py", "tests/int/test_b.py", "test_top.py"] { put(d.path(), file, "") }
        d
    }

    /// The arguments of the run of these tests and the folders it is given to import from.
    fn ran(kind: crate::run_config::Kind, home: &Path, tests: &[(&str, &str)]) -> Result<(Vec<String>, Vec<String>, String), String> {
        let targets: Vec<Target> = tests.iter().map(|(file, name)| Target { selector: (!name.is_empty()).then(|| Selector::Method((*name).into())), ..Target::whole(home.join(file), kind) }).collect();
        let plan = (kind.tests.unwrap().plan)(&targets, home, &own("/v/bin/python"))?;
        assert_eq!(plan.cwd, home);
        Ok((strings(&plan.args), folders(&plan, home), plan.label))
    }

    fn folders(plan: &Plan, home: &Path) -> Vec<String> {
        let path = plan.env.iter().find(|(k, _)| k == "PYTHONPATH").map(|(_, v)| v.clone()).unwrap_or_default();
        std::env::split_paths(&path).filter_map(|p| Some(p.strip_prefix(home).ok()?.to_string_lossy().into_owned())).collect()
    }

    fn words(text: &str) -> Vec<String> { text.split(' ').map(str::to_owned).collect() }

    #[test]
    fn unittest_names_tests_by_their_modules() {
        let d = project();
        let run = |tests: &[(&str, &str)]| ran(&UNITTEST, d.path(), tests).unwrap();
        let given = |args: &str, folders: &[&str], label: &str| (words(&format!("-m unittest {args}")), folders.iter().map(|f| (*f).to_owned()).collect::<Vec<_>>(), format!("unittest: {label}"));
        assert_eq!(run(&[("pk/unit/test_u.py", "CartTest::test_total")]), given("pk.unit.test_u.CartTest.test_total", &[], "CartTest::test_total"));
        // A folder that is no package, below one and by itself.
        assert_eq!(run(&[("pk/tests/test_n.py", "CartTest")]), given("pk.tests.test_n.CartTest", &[], "CartTest"));
        assert_eq!(run(&[("tests/test_a.py", "")]), given("test_a", &["tests"], "tests/test_a.py"));
        assert_eq!(run(&[("test_top.py", "")]), given("test_top", &[], "test_top.py"));
        // Two files of one name.
        assert_eq!(run(&[("tests/test_a.py", ""), ("tests/int/test_a.py", ""), ("tests/int/test_b.py", "")]), given("test_a tests.int.test_a test_b", &["tests", "tests/int"], "3 files"));
        assert_eq!(run(&[("tests/test_a.py", "A::test_x"), ("tests/test_a.py", "A::test_x"), ("test_top.py", "")]).0, words("-m unittest test_a.A.test_x test_top"));
        assert_eq!(ran(&UNITTEST, d.path(), &[]), Err("No tests to run".into()));
    }

    #[test]
    fn django_names_tests_from_its_manage_py() {
        let d = project();
        put(d.path(), "backend/manage.py", "");
        put(d.path(), "backend/shop/__init__.py", "");
        put(d.path(), "backend/shop/tests.py", "");
        put(d.path(), "backend/tests/test_a.py", "");
        put(d.path(), "backend/libs/pyproject.toml", "");
        let home = |file: &str| (DJANGO_TESTS.home)(&d.path().join(file), Some(d.path()));
        assert_eq!((home("backend/shop/tests.py"), home("backend/libs/test_a.py"), home("tests/test_a.py")), (d.path().join("backend"), d.path().join("backend"), d.path().to_path_buf()));
        let backend = d.path().join("backend");
        assert_eq!(ran(&DJANGO_TEST, &backend, &[("shop/tests.py", "CartTest::test_total"), ("tests/test_a.py", "")]).unwrap(), (words("manage.py test shop.tests.CartTest.test_total test_a"), vec!["tests".into()], "Django tests: 2 tests".into()));
        assert_eq!(ran(&DJANGO_TEST, d.path(), &[("tests/test_a.py", "")]), Err(format!("Django's tests need a manage.py in {} or above it", d.path().display())));
    }

    #[test]
    fn an_app_in_a_folder_that_is_no_package_keeps_its_projects_name() {
        let d = project();
        let home = d.path().join("backend");
        for file in ["manage.py", "apps/shop/__init__.py", "apps/shop/tests.py", "apps/blog/__init__.py", "apps/blog/tests/test_a.py", "my-apps/news/__init__.py", "my-apps/news/tests.py"] { put(&home, file, "") }
        put(&home, "apps/blog/apps.py", "from django.apps import AppConfig\n\nclass BlogConfig(AppConfig):\n    name = 'blog'\n");
        let named = |file: &str| { let (args, folders, _) = ran(&DJANGO_TEST, &home, &[(file, "ATest")]).unwrap(); (args.last().unwrap().clone(), folders) };
        assert_eq!(named("apps/shop/tests.py"), ("apps.shop.tests.ATest".into(), vec![]));
        put(&home, "apps/shop/apps.py", "class ShopConfig(AppConfig):\n    name = \"apps.shop\"\n");
        assert_eq!(named("apps/shop/tests.py"), ("apps.shop.tests.ATest".into(), vec![]));
        // One whose settings import from the folder around it says so itself; one whose folder has no such name must.
        assert_eq!(named("apps/blog/tests/test_a.py"), ("blog.tests.test_a.ATest".into(), vec!["apps".into()]));
        assert_eq!(named("my-apps/news/tests.py"), ("news.tests.ATest".into(), vec!["my-apps".into()]));
        // unittest's own names are those of a `src` folder's packages.
        assert_eq!(ran(&UNITTEST, &home, &[("apps/shop/tests.py", "")]).unwrap().0, words("-m unittest shop.tests"));
    }

    #[test]
    fn a_file_that_imports_from_beside_it_is_named_by_its_folder() {
        let d = project();
        for (file, text) in [("tests/test_rel.py", "import unittest\nfrom .base import VALUE\n"), ("tests/test_in.py", "def test_a():\n    from . import base\n"), ("tests/test_not.py", "from shop import cart\n"), ("my-tests/test_rel.py", "from .base import VALUE\n")] { put(d.path(), file, text) }
        let named = |file: &str| { let (args, folders, _) = ran(&UNITTEST, d.path(), &[(file, "")]).unwrap(); (args.last().unwrap().clone(), folders) };
        // What stands beside it is still found by its bare name.
        assert_eq!(named("tests/test_rel.py"), ("tests.test_rel".into(), vec!["tests".into()]));
        assert_eq!(named("tests/test_in.py"), ("tests.test_in".into(), vec!["tests".into()]));
        assert_eq!(named("tests/test_not.py"), ("test_not".into(), vec!["tests".into()]));
        assert_eq!(named("my-tests/test_rel.py"), ("test_rel".into(), vec!["my-tests".into()]));
    }

    #[test]
    fn a_configurations_own_folders_follow_that_of_its_tests() {
        let d = project();
        put(d.path(), "manage.py", "");
        for kind in ["unittest", "django-test"] {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\npath = \"tests/test_a.py\"\nenv = {{ PYTHONPATH = \"src:lib\", X = \"1\" }}\n")).unwrap().configurations.remove(0);
            let p = plan(&c, d.path(), &Env { vars: vec![("PYTHONPATH".into(), "/other".into()), ("X".into(), "0".into())], ..own("/v/bin/python") }, Path::new("")).unwrap();
            let last = |name: &str| p.env.iter().rfind(|(k, _)| k == name).unwrap().1.clone();
            assert_eq!(std::env::split_paths(&last("PYTHONPATH")).collect::<Vec<_>>(), [d.path().canonicalize().unwrap().join("tests"), "src".into(), "lib".into()], "{kind}");
            assert_eq!(last("X"), "1");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_projects_tests_are_imported_by_their_real_folder() {
        let d = project();
        let link = d.path().join("link");
        std::os::unix::fs::symlink(d.path(), &link).unwrap();
        let plan = (TESTS.plan)(&[Target::whole(link.join("tests/test_a.py"), &UNITTEST)], &link, &own("/v/bin/python")).unwrap();
        assert_eq!(plan.env.iter().find(|(k, _)| k == "PYTHONPATH").unwrap().1, d.path().canonicalize().unwrap().join("tests"));
    }

    #[test]
    fn unittest_commands_are_as_written() {
        let d = project();
        put(d.path(), "backend/manage.py", "");
        put(d.path(), "backend/shop/tests/__init__.py", "");
        put(d.path(), "backend/shop/tests/test_a.py", "");
        put(d.path(), "flat/tests/test_a.py", "");
        let of = |kind: &str, cwd: &str, fields: &str| {
            let cwd = if cwd.is_empty() { String::new() } else { format!("cwd = \"{cwd}\"\n") };
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\n{cwd}{fields}")).unwrap().configurations.remove(0);
            assert_eq!(parse(&c.entry()).unwrap().configurations, std::slice::from_ref(&c));
            let p = plan(&c, d.path(), &own("/v/bin/python"), Path::new(""))?;
            Ok::<_, String>((strings(&p.args).join(" "), p.cwd.strip_prefix(d.path()).unwrap().to_string_lossy().into_owned(), folders(&p, d.path()), c.detail(), strings(&p.debugged)))
        };
        let run = |kind: &str, cwd: &str, fields: &str| { let (args, cwd, folders, detail, _) = of(kind, cwd, fields).unwrap(); (args, cwd, folders.join(":"), detail) };
        let given = |args: &str, cwd: &str, folders: &str, detail: &str| (args.to_owned(), cwd.to_owned(), folders.to_owned(), format!("python {detail}"));
        assert_eq!(run("unittest", "", ""), given("-m unittest", "", "", "-m unittest"));
        assert_eq!(run("unittest", "flat", "").0, "-m unittest discover -s tests");
        assert_eq!(run("unittest", "", "path = \"pk/unit/test_u.py\"\ntest = \"CartTest.test_total\"\nargs = [\"-v\"]\n"), given("-m unittest pk.unit.test_u.CartTest.test_total -v", "", "", "-m unittest pk.unit.test_u.CartTest.test_total -v"));
        assert_eq!(run("unittest", "", "path = \"tests/test_a.py\"\ntest = \"A::test_x\"\n"), given("-m unittest test_a.A.test_x", "", "tests", "-m unittest tests.test_a.A.test_x"));
        assert_eq!(run("unittest", "", "path = \"tests\"\ntest = \"total\"\n"), given("-m unittest discover -s tests -k total", "", "", "-m unittest discover -s tests -k total"));
        assert_eq!(run("unittest", "", "path = \"pk/unit\"\n").0, "-m unittest discover -s pk/unit -t .");
        assert_eq!(run("unittest", "", "path = \"backend/shop/tests\"\npython_args = [\"-X\", \"dev\"]\n"), given("-X dev -m unittest discover -s backend/shop/tests -t backend/shop", "", "", "-X dev -m unittest discover -s backend/shop/tests"));
        // Django runs from its manage.py's folder.
        assert_eq!(run("django-test", "backend", ""), given("manage.py test", "backend", "", "manage.py test"));
        assert_eq!(run("django-test", "backend", "path = \"shop/tests\"\ntest = \"total\"\n"), given("manage.py test shop/tests -k total", "backend", "", "manage.py test shop/tests -k total"));
        assert_eq!(run("django-test", "backend/shop", "").0, "manage.py test shop");
        assert_eq!(run("django-test", "backend/shop", "path = \"tests/test_a.py\"\ntest = \"A.test_x\"\n"), given("manage.py test shop.tests.test_a.A.test_x", "backend", "", "manage.py test tests.test_a.A.test_x"));
        assert_eq!(of("django-test", "backend", "args = [\"--parallel\", \"4\"]\n").unwrap().4, ["--parallel=1"]);
        assert_eq!(of("django-test", "backend", "").unwrap().4, Vec::<String>::new());
        assert_eq!(of("django-test", "tests", ""), Err("Django's tests need a manage.py in tests or above it".into()));
    }

    #[test]
    fn python_that_reads_no_variables_runs_without_results() {
        let d = tempfile::tempdir().unwrap();
        let to = Report { cache: d.path().join("cache"), file: d.path().join("run.jsonl") };
        let plan = |args: &[&str]| Plan { args: args.iter().map(OsString::from).collect(), own: args.len().saturating_sub(2), env: vec![("PYTHONPATH".into(), "/a:/b".into())], ..run_of(&[Target::whole("/p/test_a.py".into(), &UNITTEST)], Path::new("/p"), &own("/v/bin/python"), Vec::new()).unwrap() };
        for option in ["-E", "-I", "-S", "-bES"] {
            let mut plan = plan(&[option, "-m", "unittest"]);
            let before = plan.clone();
            assert_eq!((report(&mut plan, &to), plan), (Err("Python's -E, -I and -S leave out what writes them".into()), before), "{option}");
        }
        let mut plan = plan(&["-X", "importtime", "-m", "unittest"]);
        report(&mut plan, &to).unwrap();
        let set = |name: &str| plan.env.iter().find(|(k, _)| k == name).unwrap().1.clone();
        let path: Vec<PathBuf> = std::env::split_paths(&set("PYTHONPATH")).collect();
        assert!(path[0].join("sitecustomize.py").is_file() && path[1..] == [PathBuf::from("/a"), "/b".into()], "{path:?}");
        assert!(Path::new(&set("LENZ_TEST_REPORTER")).join("lenz_unittest.py").is_file());
        assert_eq!(set("LENZ_TEST_REPORT"), to.file);
    }

    #[test]
    fn unittest_configurations_cover_tests_as_their_files_name_them() {
        let covers = |fields: &str| { let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"unittest\"\n{fields}")).unwrap().configurations.remove(0); (TESTS.covers)(&c).unwrap() };
        assert_eq!(covers(""), (".".into(), true, None));
        assert_eq!(covers("path = \"tests/test_a.py\"\ntest = \"CartTest.test_total\"\n"), ("tests/test_a.py".into(), true, Some("CartTest::test_total".into())));
        assert!((TESTS.within)("CartTest::test_total", "CartTest") && !(TESTS.within)("CartTest::test_total", "Cart"));
        assert_eq!([framework("unittest"), framework("django-test"), crate::run_config::test_framework("tests/test_a.py")], [Some(&UNITTEST), Some(&DJANGO_TEST), Some(&PYTEST as crate::run_config::Kind)]);
    }
}
