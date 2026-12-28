//! pytest's results: what its plugin wrote in a real run, and the plugin in the runs of the pytest installed.

use super::*;

/// The results in a report, each as a line.
pub(super) fn results(events: &[Event]) -> Vec<String> {
    events.iter().filter_map(|e| if let Event::Example(e) = e { Some(e) } else { None }).map(|e| {
        let place = e.backtrace.iter().map(|f| format!(" @{}:{} {}", f.file.display(), f.line, f.label)).collect::<String>();
        let values = e.expected.as_ref().map_or_else(String::new, |x| format!(" {x:?} not {:?}", e.actual.as_deref().unwrap_or_default()));
        let message = e.message.as_ref().map_or_else(String::new, |m| format!(" {:?}", m.lines().next().unwrap_or_default()));
        format!("{}:{} {} {:?}{message}{values}{place}", e.file.display(), e.line, e.name, e.status)
    }).collect()
}

pub(super) fn read(path: &Path) -> Vec<Event> {
    let mut reader = Reader::new(path.to_path_buf());
    let events = reader.poll().unwrap();
    assert_eq!((reader.malformed(), reader.oversized(), reader.capped()), (0, 0, false));
    events
}

/// The results of `pytest_kinds.py`, by pytest 9.2 (`pytest_kinds.jsonl`).
const KINDS: &[&str] = &[
    "tests/test_kinds.py:1 test_borrowed Passed",
    "tests/test_kinds.py:20 test_total Passed",
    r#"tests/test_kinds.py:24 test_wrong Failed "AssertionError: assert {'a': 1, 'b': [1, 2]} == {'a': 1, 'b': [1, 3]}" "{'a': 1, 'b': [1, 3]}" not "{'a': 1, 'b': [1, 2]}" @tests/test_kinds.py:26 test_wrong"#,
    "tests/test_kinds.py:29 test_prices[one: a[b]] Passed",
    r#"tests/test_kinds.py:29 test_prices[two] Failed "assert 2 == 3" "3" not "2" @tests/test_kinds.py:31 test_prices"#,
    r#"tests/test_kinds.py:34 test_skipped Skipped "later""#,
    r#"tests/test_kinds.py:39 test_known Pending "known""#,
    r#"tests/test_kinds.py:44 test_strict Failed "[XPASS(strict)] ""#,
    r#"tests/test_kinds.py:49 test_setup Error "RuntimeError: no database" @tests/test_kinds.py:11 broken"#,
    r#"tests/test_kinds.py:53 test_teardown Error "RuntimeError: cannot close" @tests/test_kinds.py:17 leaky"#,
    r#"tests/test_kinds.py:57 test_both Error "AssertionError: assert 'é' == 'e'" "e" not "é" @tests/test_kinds.py:58 test_both"#,
    "tests/test_kinds.py:63 TestCart::TestInner::test_deep Passed",
    r#"tests/test_kinds.py:66 TestCart::test_method Failed "AssertionError: assert 'a b' == 'a c'" "a c" not "a b" @tests/test_kinds.py:67 test_method"#,
    // Written in another file: at the line of the class that has it here.
    r#"tests/test_kinds.py:73 TestMine::test_shared Failed "AssertionError" @tests/base.py:3 test_shared"#,
    r#"tests/test_kinds.py:81 OldCart::test_different Failed "AssertionError: 1 == 1" @tests/test_kinds.py:82 test_different"#,
    r#"tests/test_kinds.py:78 OldCart::test_equal Failed "AssertionError: Lists differ: [1, 2] != [1, 3]" "[1, 3]" not "[1, 2]" @tests/test_kinds.py:79 test_equal"#,
    r#"tests/test_kinds.py:84 OldCart::test_subs Failed "(i=1): AssertionError: 1 != 0" "0" not "1" @tests/test_kinds.py:87 test_subs"#,
    r#"tests/test_kinds.py:90 test_other_values Failed "ValueError: later" @tests/test_kinds.py:94 test_other_values"#,
    r#"tests/test_kinds.py:97 test_not_equal Failed "assert 1 != 1" @tests/test_kinds.py:98 test_not_equal"#,
    r#"tests/test_kinds.py:101 test_same_text Failed "AssertionError: assert '1' == 1" "1" not "'1'" @tests/test_kinds.py:102 test_same_text"#,
    r#"tests/test_kinds.py:110 test_without_text Failed "AssertionError: assert <[RuntimeError('no text') raised in repr()] Silent object at 0x7f0000000000> == 1" @tests/test_kinds.py:111 test_without_text"#,
];

#[test]
fn pytest_results_are_read() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("run.jsonl");
    std::fs::write(&path, include_str!("pytest_kinds.jsonl")).unwrap();
    let events = read(&path);
    assert_eq!(results(&events), KINDS);
    assert_eq!((events.first(), events.last()), (Some(&Event::Start { framework: "pytest".into() }), Some(&Event::Finish { examples: 21, failures: 15 })));
    let begun: Vec<&str> = events.iter().filter_map(|e| if let Event::Begin { name, .. } = e { Some(name.as_str()) } else { None }).collect();
    assert_eq!((begun.len(), begun.get(4)), (21, Some(&"test_prices[two]")));
}

/// A project with these test files, whose results the installed pytest reports.
pub(super) struct Project {
    _dir: tempfile::TempDir,
    pub(super) root: PathBuf,
    python: std::ffi::OsString,
}

impl Project {
    /// `LENZ_PYTHON_TESTS` names a Python with pytest, pytest-xdist and pytest-cov.
    pub(super) fn new(files: &[(&str, &str)]) -> Option<Self> {
        let python = std::env::var_os("LENZ_PYTHON_TESTS")?;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("project");
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Some(Self { _dir: dir, root, python })
    }

    /// The text and the exit code of a run, and with a `report` the events it wrote there.
    fn run(&self, args: &[&str], folder: &str, report: Option<&Path>, env: &[(&str, &str)]) -> (String, Option<i32>, Vec<Event>) {
        let args = [&["-m", "pytest", "-p", "no:cacheprovider"], args].concat();
        let Some(report) = report else { return self.python(&args, folder, None, env) };
        let folders = self.installed(PYTEST);
        self.python(&args, folder, Some(report), &[&[("PYTHONPATH", &*folders), ("PYTEST_PLUGINS", "lenz_pytest"), ("LENZ_TEST_REPORT", report.to_str().unwrap())], env].concat())
    }

    /// The same for any program of Python's, whose environment has to ask for the report.
    pub(super) fn python(&self, args: &[&str], folder: &str, report: Option<&Path>, env: &[(&str, &str)]) -> (String, Option<i32>, Vec<Event>) {
        if let Some(report) = report { let _ = std::fs::remove_file(report); }
        let out = std::process::Command::new(&self.python).args(args).current_dir(self.root.join(folder)).envs(env.iter().copied()).env("PYTHONDONTWRITEBYTECODE", "1").output().unwrap();
        (format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)), out.status.code(), report.map(read).unwrap_or_default())
    }

    /// The folder that holds this part of Lenz's.
    pub(super) fn installed(&self, part: (&str, &str)) -> String {
        install(&self.root.with_file_name("cache"), part, |_| false).unwrap().parent().unwrap().to_str().unwrap().to_owned()
    }

    pub(super) fn report(&self) -> PathBuf {
        self.root.with_file_name("run.jsonl")
    }
}

/// `text` without the times and the addresses in it, which differ between any two runs.
pub(super) fn stable(text: &str) -> String {
    let mut out = String::new();
    for (i, part) in text.split("0x").enumerate() {
        if i > 0 { out.push_str("0x7f0000000000") }
        out.push_str(if i > 0 { part.trim_start_matches(|c: char| c.is_ascii_hexdigit()) } else { part });
    }
    out.lines().map(|l| l.split(" in ").next().unwrap_or(l).trim_end_matches('=')).collect::<Vec<_>>().join("\n")
}

const BASE: &str = "class Shared:\n    def test_shared(self):\n        assert 1 == 2\n\n\ndef test_borrowed():\n    pass\n";

#[test]
fn the_installed_pytest_reports_the_same() {
    let Some(p) = Project::new(&[("tests/__init__.py", ""), ("tests/base.py", BASE), ("tests/test_kinds.py", include_str!("pytest_kinds.py"))]) else { return };
    let report = p.report();
    let (plain, code, _) = p.run(&["tests"], "", None, &[]);
    let (text, reported, events) = p.run(&["tests"], "", Some(&report), &[]);
    let own: Vec<String> = results(&events).iter().map(|r| stable(r)).collect();
    // Before pytest 9 the first part of a test that fails is the whole test's failure.
    let expected: Vec<String> = KINDS.iter().map(|r| if plain.contains("SUBFAILED") { stable(r) } else { stable(&r.replace("(i=1): ", "")) }).collect();
    assert_eq!(own, expected);
    assert_eq!((stable(&text), reported), (stable(&plain), code), "the run is as it is without the plugin");
    // Workers write nothing of their own: each result once.
    let sorted = |events: &[Event]| { let mut all: Vec<String> = results(events).iter().map(|r| stable(r).replace("(i='1')", "(i=1)")).collect(); all.sort(); all };
    let (_, _, shared) = p.run(&["tests", "-n2"], "", Some(&report), &[]);
    assert_eq!(sorted(&shared), sorted(&events));
    // Nor does Python complain of the plugin when it is asked to look for what is left open.
    let (text, ..) = p.run(&["tests/test_kinds.py"], "", Some(&report), &[("PYTHONWARNINGS", "always")]);
    assert!(!text.contains("ResourceWarning"), "{text}");
    // A report that cannot be written changes nothing.
    let (text, reported, _) = {
        let missing = p.root.join("none/run.jsonl");
        let plugin = install(&p.root.with_file_name("cache"), PYTEST, |_| false).unwrap();
        let folder = plugin.parent().unwrap().to_str().unwrap().to_owned();
        p.run(&["tests"], "", None, &[("PYTHONPATH", &folder), ("PYTEST_PLUGINS", "lenz_pytest"), ("LENZ_TEST_REPORT", missing.to_str().unwrap())])
    };
    assert_eq!((stable(&text), reported), (stable(&plain), code));
}

#[test]
fn the_installed_pytest_says_what_it_cannot_read_and_what_never_ended() {
    let dies = "import os\n\ndef test_first():\n    pass\n\ndef test_dies():\n    os._exit(4)\n";
    let inner = "import subprocess, sys\n\ndef test_outer(tmp_path):\n    (tmp_path / 'test_inner.py').write_text('def test_inner(): pass')\n    subprocess.run([sys.executable, '-m', 'pytest', str(tmp_path)], check=True)\n";
    let odd = "def test_lone():\n    assert 'a\\ud800' == 'b'\n\ndef test_long():\n    assert 'x' * (2 << 20) == 'y'\n";
    let Some(p) = Project::new(&[("pytest.ini", "[pytest]\n"), ("api/bad/test_syntax.py", "x = 1\ndef test_a(:\n    pass\n"), ("api/bad/test_import.py", "\nimport nothing_here\n"), ("api/bad/test_name.py", "def test_a():\n    pass\n\nlater()\n"),
        ("api/bad/test_why.py", "try:\n    int('x')\nexcept ValueError as e:\n    raise RuntimeError('no database') from e\n"),
        ("api/dies/test_dies.py", dies), ("api/ok/test_inner.py", inner), ("api/ok/test_odd.py", odd)]) else { return };
    let report = p.report();
    // pytest names files from the folder of its settings, which is above the one the run is in.
    let (_, _, events) = p.run(&["bad"], "api", Some(&report), &[]);
    let found = results(&events);
    assert_eq!(found[3], r#"bad/test_why.py:4 api/bad/test_why.py: cannot be imported Error "RuntimeError: no database" @bad/test_why.py:4 <module>"#);
    assert!(found[2].starts_with(r#"bad/test_syntax.py:2 api/bad/test_syntax.py: cannot be imported Error "SyntaxError: "#), "{found:?}");
    assert_eq!(found[..2], [r#"bad/test_import.py:2 api/bad/test_import.py: cannot be imported Error "ModuleNotFoundError: No module named 'nothing_here'" @bad/test_import.py:2 <module>"#,
        r#"bad/test_name.py:4 api/bad/test_name.py: cannot be imported Error "NameError: name 'later' is not defined" @bad/test_name.py:4 <module>"#]);
    assert!(events.iter().all(|e| !matches!(e, Event::Example(e) if e.extent != Extent::Package)));
    let (_, code, events) = p.run(&["dies"], "api", Some(&report), &[]);
    assert_eq!((code, results(&events)), (Some(4), vec!["dies/test_dies.py:3 test_first Passed".to_owned()]));
    assert_eq!(events.last(), Some(&Event::Begin { file: "dies/test_dies.py".into(), line: 6, name: "test_dies".into() }));
    // A pytest that a test runs is not this run.
    let (_, _, events) = p.run(&["ok"], "api", Some(&report), &[]);
    let found = results(&events);
    assert_eq!((found.len(), &*found[0]), (3, "ok/test_inner.py:3 test_outer Passed"), "{found:?}");
    assert!(found[1].contains(r#""b" not "a?""#) && !found[2].contains(" not "), "{:?}", found[1]);
}

#[test]
fn the_installed_pytest_runs_debugged_tests_in_its_own_process() {
    let test = "import os\n\ndef test_a():\n    print('worker', os.environ.get('PYTEST_XDIST_WORKER'))\n    import sys\n    print('measured', 'coverage' in str(sys.gettrace()) or getattr(sys, 'monitoring', None) and sys.monitoring.get_tool(1) == 'coverage.py')\n";
    let Some(p) = Project::new(&[("pytest.ini", "[pytest]\naddopts = -n2 --cov=.\n"), ("test_a.py", test)]) else { return };
    let report = p.report();
    let (text, ..) = p.run(&["-s"], "", Some(&report), &[("LENZ_TEST_DEBUG", "1")]);
    assert!(text.contains("worker None") && !text.contains("measured True"), "{text}");
    // pytest without either plugin has no options of theirs.
    let (text, code, _) = p.run(&["-p", "no:xdist", "-p", "no:cov", "-p", "no:pytest_cov", "-c", "/dev/null", "test_a.py"], "", Some(&report), &[("LENZ_TEST_DEBUG", "1")]);
    assert_eq!(code, Some(0), "{text}");
}
