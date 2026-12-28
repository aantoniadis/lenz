//! unittest's results: what its reporter wrote in a real run, and the reporter in the runs of the Python installed.

use super::*;
use super::pytest::{Project, read, results, stable};

const BASE: &str = "class Shared:\n    def test_shared(self):\n        assert 1 == 2\n";
const FILES: &[(&str, &str)] = &[
    ("tests/__init__.py", ""),
    ("tests/base.py", BASE),
    ("tests/test_bad.py", "import unittest\n\nimport tests.broken\n"),
    ("tests/broken.py", "\nimport nothing_here\n"),
    ("tests/test_kinds.py", include_str!("unittest_kinds.py")),
    ("tests/test_module.py", "import unittest\n\n\ndef setUpModule():\n    raise RuntimeError('no server')\n\n\nclass ServerTest(unittest.TestCase):\n    def test_up(self):\n        pass\n"),
    ("tests/test_syntax.py", "x = 1\ndef test_a(:\n    pass\n"),
];
const ALL: &[&str] = &["-m", "unittest", "discover", "-s", "tests", "-t", "."];

/// The results of `FILES`, by Python 3.14 (`unittest_kinds.jsonl`).
const KINDS: &[&str] = &[
    // At its own line, where the error may be another file's.
    r#"tests/test_bad.py:3 tests/test_bad.py: cannot be imported Error "ModuleNotFoundError: No module named 'nothing_here'" @tests/broken.py:2 <module> @tests/test_bad.py:3 <module>"#,
    r#"tests/test_kinds.py:8 AsyncTest::test_later Failed "AssertionError: 'a' != 'b'" "b" not "a" @tests/test_kinds.py:9 test_later"#,
    r#"tests/test_kinds.py:12 AwayTest Skipped "no server""#,
    r#"tests/test_kinds.py:22 CartTest::test_different Failed "AssertionError: 1 == 1" @tests/test_kinds.py:23 test_different"#,
    r#"tests/test_kinds.py:25 CartTest::test_fixed Failed "Unexpected success""#,
    "tests/test_kinds.py:29 CartTest::test_known Pending",
    r#"tests/test_kinds.py:33 CartTest::test_other Failed "AssertionError" @tests/test_kinds.py:34 test_other"#,
    r#"tests/test_kinds.py:36 CartTest::test_raises Error "ValueError: no" @tests/test_kinds.py:37 test_raises"#,
    r#"tests/test_kinds.py:39 CartTest::test_skipped Skipped "later""#,
    r#"tests/test_kinds.py:43 CartTest::test_some_skipped Skipped "[away]: no server""#,
    r#"tests/test_kinds.py:47 CartTest::test_subs Failed "(i=1): AssertionError: 1 != 0" "0" not "1" @tests/test_kinds.py:50 test_subs"#,
    "tests/test_kinds.py:52 CartTest::test_total Passed",
    r#"tests/test_kinds.py:55 CartTest::test_wrong Failed "AssertionError: {'a': 1, 'b': [1, 2]} != {'a': 1, 'b': [1, 3]}" "{'a': 1, 'b': [1, 3]}" not "{'a': 1, 'b': [1, 2]}" @tests/test_kinds.py:56 test_wrong"#,
    r#"tests/test_kinds.py:66 CloseTest::test_both Error "AssertionError: 'é' != 'e'" "e" not "é" @tests/test_kinds.py:67 test_both"#,
    // Written in another file: at the line of the class that has it here.
    r#"tests/test_kinds.py:70 MineTest::test_shared Failed "AssertionError" @tests/base.py:3 test_shared"#,
    r#"tests/test_kinds.py:74 OpenTest Error "RuntimeError: no database" @tests/test_kinds.py:77 setUpClass"#,
    r#"tests/test_kinds.py:85 PlannedTest::test_planned Skipped "not yet""#,
    r#"tests/test_module.py:5 tests/test_module.py: setUpModule Error "RuntimeError: no server" @tests/test_module.py:5 setUpModule"#,
    r#"tests/test_syntax.py:2 tests/test_syntax.py: cannot be imported Error "SyntaxError: invalid syntax""#,
];

#[test]
fn unittest_results_are_read() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("run.jsonl");
    std::fs::write(&path, include_str!("unittest_kinds.jsonl")).unwrap();
    let events = read(&path);
    assert_eq!(results(&events), KINDS);
    assert_eq!((events.first(), events.last()), (Some(&Event::Start { framework: "unittest".into() }), Some(&Event::Finish { examples: 19, failures: 13 })));
    let begun: Vec<&str> = events.iter().filter_map(|e| if let Event::Begin { name, .. } = e { Some(name.as_str()) } else { None }).collect();
    assert_eq!((begun.len(), begun.get(1)), (14, Some(&"CartTest::test_different")), "what is no test does not begin");
    let whole: Vec<&str> = events.iter().filter_map(|e| if let Event::Example(e) = e && e.extent == Extent::Package { Some(e.name.as_str()) } else { None }).collect();
    assert_eq!(whole, ["tests/test_bad.py: cannot be imported", "tests/test_module.py: setUpModule", "tests/test_syntax.py: cannot be imported"]);
}

/// A run with Lenz's part in it.
fn run(p: &Project, args: &[&str], env: &[(&str, &str)]) -> (String, Option<i32>, Vec<Event>) {
    let (site, reporter, report) = (p.installed(SITE), p.installed(UNITTEST), p.report());
    p.python(args, "", Some(&report), &[&[("PYTHONPATH", &*site), ("LENZ_TEST_REPORTER", &*reporter), ("LENZ_TEST_REPORT", report.to_str().unwrap())], env].concat())
}

/// `text` without the times in it.
fn told(text: &str) -> String {
    stable(text).lines().map(|l| if l.starts_with("Ran ") { l.split(" in ").next().unwrap() } else { l }).collect::<Vec<_>>().join("\n")
}

#[test]
fn the_installed_unittest_reports_the_same() {
    let Some(p) = Project::new(FILES) else { return };
    let (plain, code, _) = p.python(ALL, "", None, &[]);
    let (text, reported, events) = run(&p, ALL, &[]);
    assert_eq!(results(&events), KINDS);
    assert_eq!((told(&text), reported), (told(&plain), code), "the run is as it is without the reporter");
    // Nor does Python complain of it when it is asked to look for what is left open.
    let (text, ..) = run(&p, &["-X", "dev", "-m", "unittest", "tests.test_kinds"], &[]);
    assert!(!text.contains("ResourceWarning") && text.contains("Ran 14 tests"), "{text}");
    // A report that cannot be written changes nothing, and neither does a reporter that is not there.
    let missing = p.root.join("none/run.jsonl");
    for (name, value) in [("LENZ_TEST_REPORT", missing.to_str().unwrap()), ("LENZ_TEST_REPORTER", "/nowhere")] {
        let _ = std::fs::write(p.report(), "");
        let env = [("PYTHONPATH", &*p.installed(SITE)), ("LENZ_TEST_REPORTER", &*p.installed(UNITTEST)), ("LENZ_TEST_REPORT", p.report().to_str().unwrap())].map(|(k, v)| if k == name { (k, value.to_owned()) } else { (k, v.to_owned()) });
        let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let (text, reported, _) = p.python(ALL, "", None, &env);
        assert_eq!((told(&text), reported), (told(&plain), code), "{name}");
    }
}

#[test]
fn a_test_that_is_gone_or_never_ended_has_no_result() {
    let dies = "import os, unittest\n\nclass DiesTest(unittest.TestCase):\n    def test_a(self):\n        pass\n\n    def test_dies(self):\n        os._exit(4)\n";
    let stops = "import unittest\n\nclass StopsTest(unittest.TestCase):\n    def test_stops(self):\n        raise KeyboardInterrupt\n";
    let Some(p) = Project::new(&[("test_dies.py", dies), ("test_stops.py", stops)]) else { return };
    let (_, code, events) = run(&p, &["-m", "unittest", "test_dies"], &[]);
    assert_eq!((code, results(&events)), (Some(4), vec!["test_dies.py:4 DiesTest::test_a Passed".to_owned()]));
    assert_eq!(events.last(), Some(&Event::Begin { file: "test_dies.py".into(), line: 7, name: "DiesTest::test_dies".into() }));
    let (_, _, events) = run(&p, &["-m", "unittest", "test_stops"], &[]);
    assert_eq!(results(&events), Vec::<String>::new());
    for gone in ["test_dies.DiesTest.test_gone", "test_gone"] {
        let (text, _, events) = run(&p, &["-m", "unittest", gone], &[]);
        assert!(text.contains("test_gone"), "{text}");
        assert_eq!(events, [Event::Start { framework: "unittest".into() }, Event::Finish { examples: 0, failures: 0 }]);
    }
}

#[test]
fn a_file_named_by_itself_that_cannot_be_imported_is_one_error() {
    let good = "import unittest\n\nclass GoodTest(unittest.TestCase):\n    def test_a(self):\n        pass\n";
    let away = "import unittest\nraise unittest.SkipTest('not here')\n";
    let Some(p) = Project::new(&[("test_name.py", "import unittest\n\nLIMIT = undefined_name\n"), ("test_syntax.py", "x = 1\ndef test_a(:\n    pass\n"), ("test_away.py", away), ("test_good.py", good)]) else { return };
    let (text, code, events) = run(&p, &["-m", "unittest", "test_name.NameTest.test_a", "test_syntax", "test_away", "test_good"], &[]);
    let told: Vec<String> = results(&events).iter().map(|r| r.split(": invalid").next().unwrap().to_owned()).collect();
    assert_eq!(told, [r#"test_name.py:3 test_name.py: cannot be imported Error "NameError: name 'undefined_name' is not defined" @test_name.py:3 <module>"#, r#"test_syntax.py:2 test_syntax.py: cannot be imported Error "SyntaxError"#, "test_good.py:4 GoodTest::test_a Passed"], "{text}");
    assert_eq!(code, Some(1));
    assert!(text.contains("NameError: name 'undefined_name' is not defined") && !text.contains("lenz_unittest"), "{text}");
}

#[test]
fn a_class_that_no_file_holds_has_results_of_its_own() {
    let made = "import unittest\nfrom shared import SharedTests\n\nclass ATest(unittest.TestCase):\n    def test_ok(self):\n        pass\n\nMadeTest = type('MadeTest', (SharedTests, unittest.TestCase), {})\n";
    let Some(p) = Project::new(&[("shared.py", "class SharedTests:\n    def test_get(self):\n        self.fail('no')\n"), ("test_made.py", made)]) else { return };
    let (text, _, events) = run(&p, &["-m", "unittest", "test_made"], &[]);
    assert_eq!(results(&events), ["test_made.py:5 ATest::test_ok Passed", r#"test_made.py:1 MadeTest::test_get Failed "AssertionError: no" @shared.py:3 test_get"#], "{text}");
}

#[test]
fn the_next_sitecustomize_runs_once_and_sees_its_own_path() {
    let test = "import sys, unittest\n\nclass PathTest(unittest.TestCase):\n    def test_path(self):\n        print('IN TEST', sys.path)\n";
    let Some(p) = Project::new(&[("test_a.py", test), ("site/sitecustomize.py", "import sys\nprint('SITE', __name__, sys.path)\n"), ("bad/sitecustomize.py", "import nothing_here\n")]) else { return };
    let (site, reporter, report) = (p.installed(SITE), p.installed(UNITTEST), p.report());
    for next in ["site", "bad", "none"] {
        let next = p.root.join(next);
        let next = next.to_str().unwrap();
        let args = ["-m", "unittest", "test_a"];
        let (plain, code, _) = p.python(&args, "", None, &[("PYTHONPATH", next)]);
        let both = format!("{site}:{next}");
        for report in [Some(&report), None] {
            let mut env = vec![("PYTHONPATH", &*both)];
            if let Some(report) = report { env.extend([("LENZ_TEST_REPORTER", &*reporter), ("LENZ_TEST_REPORT", report.to_str().unwrap())]) }
            let (text, reported, events) = p.python(&args, "", report.map(|r| &**r), &env);
            assert_eq!((told(&text), reported), (told(&plain), code), "{next}");
            assert_eq!(text.matches("SITE sitecustomize").count(), usize::from(next.ends_with("/site")), "{text}");
            if report.is_some() { assert_eq!(results(&events), ["test_a.py:4 PathTest::test_path Passed"], "{next}") }
        }
    }
}

#[test]
fn a_run_of_tests_inside_a_test_is_not_reported() {
    let inner = "import unittest\n\nclass InnerTest(unittest.TestCase):\n    def test_inner(self):\n        self.fail('inner')\n";
    let outer = "import io, os, subprocess, sys, unittest\n\nimport inner\n\nclass OuterTest(unittest.TestCase):\n    def test_here(self):\n        suite = unittest.defaultTestLoader.loadTestsFromModule(inner)\n        result = unittest.TextTestRunner(stream=io.StringIO()).run(suite)\n        self.assertEqual(len(result.failures), 1)\n\n    def test_there(self):\n        self.assertEqual(subprocess.run([sys.executable, '-m', 'unittest', 'inner'], capture_output=True).returncode, 1)\n";
    let Some(p) = Project::new(&[("inner.py", inner), ("test_outer.py", outer)]) else { return };
    let (text, _, events) = run(&p, &["-m", "unittest", "test_outer"], &[]);
    assert_eq!(results(&events), ["test_outer.py:6 OuterTest::test_here Passed", "test_outer.py:11 OuterTest::test_there Passed"], "{text}");
}

#[test]
fn django_reports_its_tests_also_from_parallel_workers() {
    let manage = "import os, sys\nos.environ['DJANGO_SETTINGS_MODULE'] = 'settings'\nfrom django.core.management import execute_from_command_line\nif __name__ == '__main__':\n    execute_from_command_line(sys.argv)\n";
    let settings = "SECRET_KEY = 'x'\nINSTALLED_APPS = []\nDATABASES = {'default': {'ENGINE': 'django.db.backends.sqlite3', 'NAME': ':memory:'}}\nDEFAULT_AUTO_FIELD = 'django.db.models.BigAutoField'\n";
    let tests = |class: &str| format!("from django.test import SimpleTestCase\n\n\nclass {class}(SimpleTestCase):\n    def test_a(self):\n        pass\n\n    def test_b(self):\n        with self.subTest(i=1):\n            pass\n");
    let (first, second) = (tests("FirstTest"), tests("SecondTest"));
    let Some(p) = Project::new(&[("manage.py", manage), ("settings.py", settings), ("shop/__init__.py", ""), ("shop/tests/__init__.py", ""), ("shop/tests/test_a.py", &first), ("shop/tests/test_b.py", &second)]) else { return };
    // Django runs with none of the older Pythons.
    if p.python(&["-c", "import django"], "", None, &[]).1 != Some(0) { return }
    let wanted = ["shop/tests/test_a.py:5 FirstTest::test_a Passed", "shop/tests/test_a.py:8 FirstTest::test_b Passed", "shop/tests/test_b.py:5 SecondTest::test_a Passed", "shop/tests/test_b.py:8 SecondTest::test_b Passed"];
    for more in [&[][..], &["--parallel", "2"]] {
        let (text, code, events) = run(&p, &[&["manage.py", "test"], more].concat(), &[]);
        let mut found = results(&events);
        found.sort();
        assert_eq!((found, code), (wanted.map(str::to_owned).to_vec(), Some(0)), "{text}");
        assert_eq!(events.last(), Some(&Event::Finish { examples: 4, failures: 0 }));
    }
}
