//! What Vitest, Jest, Node and Bun say of their tests: Bun's results as it wrote them, and the four in runs of those installed.

use super::*;
use crate::{run_config::{Env, Kind, javascript::{BUN_TEST, JEST, NODE_TEST, VITEST, fixture::put, tests::APART}}, test_run::{Plan, Target}};

/// The events of a report.
fn read(path: &Path) -> Vec<Event> {
    let mut reader = Reader::new(path.to_path_buf());
    let events = reader.poll().unwrap();
    assert_eq!((reader.malformed(), reader.oversized(), reader.capped()), (0, 0, false));
    events
}

fn examples(events: &[Event]) -> Vec<&Example> {
    events.iter().filter_map(|e| if let Event::Example(e) = e { Some(e) } else { None }).collect()
}

/// A result as a line: where, its name, how it went, what it says first, its two values and the project's places.
fn shown(e: &Example) -> String {
    let message = e.message.as_ref().map_or_else(String::new, |m| format!(" {:?}", m.lines().next().unwrap_or_default()));
    let values = e.expected.as_ref().map_or_else(String::new, |x| format!(" {x:?} not {:?}", e.actual.as_deref().unwrap_or_default()));
    let place = e.backtrace.iter().map(|f| format!(" @{}:{} {}", f.file.display(), f.line, f.label)).collect::<String>();
    let extent = if e.extent == Extent::Test { String::new() } else { format!(" [{:?}]", e.extent) };
    format!("{}:{} {} {:?}{extent}{message}{values}{place}", e.file.display(), e.line, e.name, e.status)
}

/// Tests of every kind, for the three that are written alike.
const KINDS: &str = "test('passes', () => {});
describe('Cart', () => {
  test('adds (both) prices', () => {
    expect({ a: 1, b: [1, 2] }).toEqual({ a: 1, b: [1, 3] });
  });
  test('joins', () => { expect('one\\ntwo').toBe('one\\nthree'); });
  test('throws', () => { total(); });
  test.skip('later', () => {});
  test.todo('soon');
  test.each([1, 2, 3])('price %i', (n) => { expect(n === 2).toBe(false); });
  describe('deep', () => { test('is', () => {}); });
});
describe('Shop', () => {
  beforeAll(() => { throw new Error('no database'); });
  test('opens', () => {});
});
function total() { throw new TypeError('no total'); }
";

const NODE_KINDS: &str = "test('passes', () => {});
describe('Cart', () => {
  test('adds (both) prices', () => {
    assert.deepStrictEqual({ a: 1, b: [1, 2] }, { a: 1, b: [1, 3] });
  });
  test('joins', () => { assert.equal('one\\ntwo', 'one\\nthree'); });
  test('throws', () => { total(); });
  test('later', { skip: true }, () => {});
  test('soon', { todo: true }, () => {});
  for (const n of [1, 2, 3]) test(`price ${n}`, () => { assert.strictEqual(n === 2, false); });
  describe('deep', () => { test('is', () => {}); });
});
describe('Shop', () => {
  before(() => { throw new Error('no database'); });
  test('opens', () => {});
});
function total() { throw new TypeError('no total'); }
test('outer', async (t) => {
  await t.test('inner', () => {});
});
";

/// The first line of a test file for `kind`, then its tests.
fn kinds(kind: Kind) -> String {
    match kind.id {
        "node-test" => format!("import {{ before, describe, test }} from 'node:test'; import assert from 'node:assert/strict';\n{NODE_KINDS}"),
        "jest" => format!("const {{ beforeAll, describe, expect, test }} = require('@jest/globals');\n{KINDS}"),
        "bun-test" => format!("import {{ beforeAll, describe, expect, test }} from 'bun:test';\n{KINDS}"),
        _ => format!("import {{ beforeAll, describe, expect, test }} from 'vitest';\n{KINDS}"),
    }
}

#[test]
fn bun_results_are_read() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    put(root, "kinds.test.ts", &kinds(&BUN_TEST));
    put(root, "gone.test.ts", "import './nowhere';\ntest('x', () => {});\n");
    put(root, "empty.test.ts", "export {};\n");
    let tap = |xml: &str, names: &[&str]| {
        put(root, "run.xml", xml);
        let _ = std::fs::remove_file(root.join("run.jsonl"));
        let files = ["./kinds.test.ts", "gone.test.ts", "empty.test.ts"].map(str::to_owned).to_vec();
        BunTap { file: root.join("run.jsonl"), xml: root.join("run.xml"), cwd: root.to_path_buf(), files, names: names.iter().map(|n| (*n).to_owned()).collect() }.end().unwrap();
        examples(&read(&root.join("run.jsonl"))).into_iter().map(shown).collect::<Vec<_>>()
    };
    let xml = include_str!("bun_kinds.xml");
    assert_eq!(tap(xml, &[]), [
        "kinds.test.ts:2 passes Passed",
        r#"kinds.test.ts:4 Cart › adds (both) prices Failed "expect(received).toEqual(expected)" "    1,\n    3,\n  ]," not "    1,\n    2,\n  ]," @kinds.test.ts:5 "#,
        r#"kinds.test.ts:7 Cart › joins Failed "expect(received).toBe(expected)" "\"one\nthree\"" not "\"one\ntwo\"" @kinds.test.ts:7 "#,
        r#"kinds.test.ts:8 Cart › throws Error "no total" @kinds.test.ts:18 total @kinds.test.ts:8 "#,
        "kinds.test.ts:9 Cart › later Skipped",
        "kinds.test.ts:10 Cart › soon Pending",
        "kinds.test.ts:11 Cart › price 1 Passed",
        r#"kinds.test.ts:11 Cart › price 2 Failed "expect(received).toBe(expected)" "false" not "true" @kinds.test.ts:11 "#,
        "kinds.test.ts:11 Cart › price 3 Passed",
        "kinds.test.ts:12 Cart › deep › is Passed",
        r#"kinds.test.ts:14 Shop Error [Package] "no database" @kinds.test.ts:15 "#,
        r#"gone.test.ts:1 gone.test.ts: did not load Error [Package] "The run's tab says why""#,
    ]);
    // With names, the others are listed as skipped, and a file without them is not missed.
    assert_eq!(tap("<testsuites><testsuite name='kinds.test.ts' file='kinds.test.ts'><testcase name='passes' file='kinds.test.ts' line='2'><skipped/></testcase>
        <testcase name='price 1' file='kinds.test.ts' line='11'><skipped/></testcase></testsuite></testsuites>", &["price %i"]), ["kinds.test.ts:11 price 1 Skipped"]);
    // Before 1.4 a failure says nothing.
    assert_eq!(tap("<testsuites><testsuite name='kinds.test.ts'><testcase name='a' file='kinds.test.ts'><failure type='AssertionError' /></testcase></testsuite></testsuites>", &["a"]), ["kinds.test.ts:1 a Failed"]);
    // One that was cut off is said, not taken for a run without tests.
    put(root, "run.xml", xml.split_at(900).0);
    std::fs::remove_file(root.join("run.jsonl")).unwrap();
    BunTap { file: root.join("run.jsonl"), xml: root.join("run.xml"), cwd: root.to_path_buf(), files: Vec::new(), names: Vec::new() }.end().unwrap();
    let mut reader = Reader::new(root.join("run.jsonl"));
    assert_eq!((reader.poll().unwrap(), reader.malformed()), (Vec::new(), 1));
    std::fs::remove_file(root.join("run.xml")).unwrap();
    std::fs::remove_file(root.join("run.jsonl")).unwrap();
    BunTap { file: root.join("run.jsonl"), xml: root.join("run.xml"), cwd: root.to_path_buf(), files: Vec::new(), names: Vec::new() }.end().unwrap();
    assert!(!root.join("run.jsonl").exists(), "one that was stopped wrote none");
}

/// A project for `kind` whose packages are those of `LENZ_JS_MODULES`, or of the folder named here.
struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    kind: Kind,
    path: std::ffi::OsString,
}

impl Project {
    fn new(kind: Kind, modules: Option<&Path>, path: Option<&str>, files: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        // A blank, as a user's folder may have.
        let root = dir.path().canonicalize().unwrap().join("my project");
        for (name, text) in [("package.json", "{}"), ("jest.config.json", "{}")].iter().chain(files) { put(&root, name, text) }
        if let Some(modules) = modules { std::os::unix::fs::symlink(modules, root.join("node_modules")).unwrap() }
        let own = std::env::var("PATH").unwrap();
        Self { _dir: dir, root, kind, path: path.map_or(own.clone(), |p| format!("{p}:{own}")).into() }
    }

    fn plan(&self, targets: &[Target]) -> Plan {
        let env = Env { vars: vec![("PATH".into(), self.path.to_str().unwrap().to_owned())], ..Default::default() };
        (self.kind.tests.unwrap().plan)(targets, &self.root, &env).unwrap()
    }

    /// The text and the exit code of `plan`, and what `report` has then.
    fn run(&self, plan: &Plan, report: Option<&Path>) -> (String, Option<i32>, Vec<Event>) {
        let mut command = std::process::Command::new(&plan.program);
        command.args(&plan.args).current_dir(&plan.cwd).envs(plan.env.iter().cloned()).env("NO_COLOR", "1").stdin(std::process::Stdio::null());
        for name in ["CI", "FORCE_COLOR", "NODE_TEST_CONTEXT"] { command.env_remove(name); }
        // Some of them say less to an agent.
        for (name, _) in std::env::vars().filter(|(n, _)| n.contains("CLAUDE") || n.contains("AGENT")) { command.env_remove(name); }
        let out = command.output().unwrap();
        if let Some(tap) = &plan.tap { Tapped::new(tap).unwrap().end().unwrap() }
        (format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)), out.status.code(), report.map(read).unwrap_or_default())
    }

    fn whole(&self, file: &str) -> Target {
        Target::whole(self.root.join(file), self.kind)
    }

    /// The plan with its results asked for, in a new report.
    fn reported(&self, targets: &[Target]) -> (Plan, PathBuf) {
        let report = crate::test_run::Report { cache: self.root.with_file_name("my cache"), file: self.root.with_file_name("run.jsonl") };
        let _ = std::fs::remove_file(&report.file);
        let mut plan = self.plan(targets);
        (self.kind.tests.unwrap().report)(&mut plan, &report).unwrap();
        (plan, report.file)
    }
}

/// The runners to try: each kind, the modules and the folder of its program. `LENZ_JS_TESTS` allows it, `LENZ_JS_MODULES`
/// names the installed packages, and `LENZ_JS_OTHERS` holds more of them: `vitest:<modules>`, `node-test:<bin>`, `;` between.
fn runners() -> Vec<(Kind, Option<PathBuf>, Option<String>)> {
    if std::env::var_os("LENZ_JS_TESTS").is_none() { return Vec::new() }
    let modules = std::env::var_os("LENZ_JS_MODULES").map(PathBuf::from);
    let mut all: Vec<(Kind, Option<PathBuf>, Option<String>)> = vec![(&NODE_TEST, modules.clone(), None), (&BUN_TEST, None, None)];
    if modules.is_some() { all.extend([(&VITEST as Kind, modules.clone(), None), (&JEST, modules.clone(), None)]) }
    for other in std::env::var("LENZ_JS_OTHERS").unwrap_or_default().split(';').filter(|o| !o.is_empty()) {
        let (kind, at) = other.split_once(':').unwrap();
        let kind = [&VITEST as Kind, &JEST, &NODE_TEST, &BUN_TEST].into_iter().find(|k| k.id == kind).unwrap();
        let program = matches!(kind.id, "node-test" | "bun-test");
        all.push((kind, if program { modules.clone() } else { Some(at.into()) }, program.then(|| at.to_owned())));
    }
    all
}

/// Calls `check` for every runner, all at the same time, and says for which it failed.
fn each(check: fn(Kind, Option<&Path>, Option<&str>)) {
    let failed: Vec<String> = std::thread::scope(|s| {
        let all: Vec<_> = runners().into_iter().map(|(kind, modules, path)| {
            let name = format!("{} {} {}", kind.id, modules.as_deref().unwrap_or(Path::new("")).display(), path.as_deref().unwrap_or_default());
            (name, s.spawn(move || check(kind, modules.as_deref(), path.as_deref())))
        }).collect();
        all.into_iter().filter_map(|(name, thread)| thread.join().is_err().then_some(name)).collect()
    });
    assert_eq!(failed, Vec::<String>::new());
}

/// The file's name in a project for `kind`: Jest reads TypeScript only with what a project adds to it.
fn named(kind: Kind) -> &'static str {
    if kind == &JEST { "kinds.test.js" } else { "kinds.test.ts" }
}

#[test]
fn reporters_say_what_happened() {
    each(|kind, modules, path| {
        let (text, file) = (kinds(kind), named(kind));
        let gone = file.replace("kinds", "gone");
        let broken = if kind == &JEST { "require('./nowhere');\ntest('x', () => {});\n" } else { "import './nowhere.js';\ntest('x', () => {});\n" };
        let p = Project::new(kind, modules, path, &[(file, &text), (&gone, broken)]);
        let (plan, report) = p.reported(&[p.whole(file), p.whole(&gone)]);
        let (out, code, events) = p.run(&plan, Some(&report));
        let all = examples(&events);
        // The line a title is written on; Node 18 cannot say it where tsx had to read the file.
        let version = || String::from_utf8(std::process::Command::new("node").arg("--version").env("PATH", &p.path).output().unwrap().stdout).unwrap();
        let blind = kind == &NODE_TEST && version().starts_with("v18.");
        let one_line = all.iter().find(|e| e.name == "passes").map_or(1, |e| e.line);
        let line = |title: &str| if blind { one_line } else { 1 + text.lines().position(|l| l.contains(&format!("'{title}'")) || l.contains(&format!("`{title}"))).unwrap() as u32 };
        let said = all.iter().map(|e| shown(e)).collect::<Vec<_>>().join("\n");
        assert_eq!(code, Some(1), "{out}");
        assert!(out.contains("adds (both) prices"), "its own text is there: {out}");
        let one = |name: &str| *all.iter().find(|e| e.name == name && e.file.ends_with(file)).unwrap_or_else(|| panic!("{kind:?}: no {name} in\n{said}\n{out}"));
        let at = |e: &Example| if kind == &BUN_TEST { p.root.join(&e.file) } else { e.file.clone() };
        assert_eq!(at(one("passes")), p.root.join(file));
        for (name, title, status) in [("passes", "passes", Status::Passed), ("Cart › adds (both) prices", "adds (both) prices", Status::Failed), ("Cart › joins", "joins", Status::Failed), ("Cart › throws", "throws", Status::Error),
            ("Cart › later", "later", Status::Skipped), ("Cart › soon", "soon", Status::Pending), ("Cart › price 1", "price ", Status::Passed), ("Cart › price 2", "price ", Status::Failed), ("Cart › price 3", "price ", Status::Passed), ("Cart › deep › is", "is", Status::Passed)] {
            let e = one(name);
            let title = if title == "price " && kind != &NODE_TEST { "price %i" } else { title };
            assert_eq!((e.status, e.line, e.extent), (status, line(title), Extent::Test), "{kind:?} {name}\n{said}");
        }
        // Both values, ready to compare, and where it failed.
        let both = one("Cart › adds (both) prices");
        let (expected, actual) = (both.expected.as_deref().unwrap(), both.actual.as_deref().unwrap());
        let differ: Vec<(&str, &str)> = expected.lines().zip(actual.lines()).filter(|(a, b)| a != b).collect();
        assert!(expected.lines().count() == actual.lines().count() && matches!(differ[..], [(a, b)] if a.trim_matches([' ', ',']) == "3" && b.trim_matches([' ', ',']) == "2"), "{kind:?} {expected}\n{actual}");
        assert_eq!(both.backtrace.first().map(|f| (f.file.ends_with(file), f.line)), Some((true, if blind { both.backtrace[0].line } else { 5 })), "{kind:?} {said}");
        let quoted = |t: &str| if kind == &BUN_TEST { format!("\"{t}\"") } else { t.to_owned() };
        assert_eq!((one("Cart › joins").expected.clone(), one("Cart › joins").actual.clone()), (Some(quoted("one\nthree")), Some(quoted("one\ntwo"))), "{kind:?}");
        assert_eq!((one("Cart › price 2").expected.as_deref(), one("Cart › price 2").actual.as_deref()), (Some("false"), Some("true")), "{kind:?}");
        let thrown = one("Cart › throws");
        assert!(thrown.message.as_deref().unwrap().contains("no total") && thrown.expected.is_none() && thrown.backtrace.first().is_some_and(|f| f.label.ends_with("total")), "{kind:?} {said}");
        // What kept the suite's test from running is said once, by the suite or by the test.
        let hook: Vec<_> = all.iter().filter(|e| e.message.as_deref().is_some_and(|m| m.contains("no database"))).collect();
        assert!(matches!(hook[..], [e] if e.status == Status::Error && e.name.starts_with("Shop") && (blind || !e.backtrace.is_empty())), "{kind:?} {said}");
        assert!(all.iter().filter(|e| e.name == "Shop › opens").all(|e| kind == &JEST || e.status == Status::Skipped), "{kind:?} {said}");
        // So is why a file did not load.
        let lost: Vec<_> = all.iter().filter(|e| e.file.ends_with(&gone)).collect();
        assert!(matches!(lost[..], [e] if e.extent == Extent::Package && e.status == Status::Error && e.name == format!("{gone}: did not load") && (kind == &BUN_TEST || e.message.as_deref().is_some_and(|m| m.contains("nowhere")))), "{kind:?} {said}\n{out}");
        if kind == &NODE_TEST {
            assert_eq!((one("outer").extent, one("outer").status, one("outer › inner").extent), (Extent::Outer, Status::Passed, Extent::Test), "{said}");
        }
        // What began has ended: with a result, or as a group.
        let mut open: Vec<&str> = Vec::new();
        for event in &events {
            match event {
                Event::Begin { name, .. } => open.push(name),
                Event::End { name, .. } => open.retain(|n| n != name),
                Event::Example(e) => open.retain(|n| *n != e.name),
                _ => {}
            }
        }
        assert_eq!(open, Vec::<&str>::new(), "{kind:?}");
        let old = modules.is_some_and(|m| std::fs::read_to_string(m.join("jest/package.json")).is_ok_and(|t| t.contains("\"version\": \"27.")));
        assert!(kind == &BUN_TEST || old || events.iter().any(|e| matches!(e, Event::Begin { .. })), "{kind:?}");
    });
}

#[test]
fn chosen_tests_run_and_no_others() {
    each(|kind, modules, path| {
        let (text, file) = (kinds(kind), named(kind));
        let p = Project::new(kind, modules, path, &[(file, &text)]);
        let run = |names: &[(&str, bool)]| {
            let targets: Vec<Target> = names.iter().map(|(name, inside)| Target { selector: Some(if *inside { Selector::Class((*name).into()) } else { Selector::Method((*name).into()) }), ..p.whole(file) }).collect();
            let (plan, report) = p.reported(&targets);
            let (_, _, events) = p.run(&plan, Some(&report));
            let mut all: Vec<String> = examples(&events).into_iter().filter(|e| e.extent != Extent::Package).map(|e| e.name.clone()).collect();
            all.sort();
            all
        };
        use crate::test_run::Selector;
        let is = |parts: &[&str]| parts.join(APART);
        assert_eq!(run(&[(&is(&["Cart", "adds (both) prices"]), false)]), [is(&["Cart", "adds (both) prices"])], "{kind:?}");
        let table = if kind == &NODE_TEST { "price ${n}" } else { "price %i" };
        assert_eq!(run(&[(&is(&["Cart", table]), false)]), ["price 1", "price 2", "price 3"].map(|t| is(&["Cart", t])), "{kind:?}");
        assert_eq!(run(&[(&is(&["Cart", "deep"]), true)]), [is(&["Cart", "deep", "is"])], "{kind:?}");
        assert_eq!(run(&[("passes", false), (&is(&["Cart", "deep", "is"]), false)]), [is(&["Cart", "deep", "is"]), "passes".into()], "{kind:?}");
    });
}

#[test]
fn a_reporter_never_breaks_the_run() {
    each(|kind, modules, path| {
        let file = named(kind);
        // A value that cannot be read, and tests that take the report's name out of the environment for their own.
        let awkward = "
test('odd', () => { const odd = { get a() { throw new Error('unreadable'); } }; same(process.env.LENZ_TEST_REPORT ?? 'none', 'none'); own(odd); });
function own(odd) { const e = new Error('mine'); e.expected = odd; e.actual = 1; throw e; }
";
        let same = if kind == &NODE_TEST { "const same = (a, b) => assert.equal(a, b);\n" } else { "const same = (a, b) => expect(a).toBe(b);\n" };
        let text = format!("{}{same}{awkward}", kinds(kind));
        let p = Project::new(kind, modules, path, &[(file, &text)]);
        let mut own = p.plan(&[p.whole(file)]);
        // What Node writes to a terminal, which is what a run has.
        if kind == &NODE_TEST { own.args.insert(1, "--test-reporter=spec".into()) }
        let plain = p.run(&own, None);
        let (plan, report) = p.reported(&[p.whole(file)]);
        let (out, code, events) = p.run(&plan, Some(&report));
        // How long each took differs, so does Jest's order of what it prints, and Vitest and Node now know their tests' lines.
        let stable = |text: &str| {
            let mut lines: Vec<String> = text.lines().filter(|l| !["duration", "Duration", "Time:", "Start at", "Ran "].iter().any(|w| l.contains(w)))
                .map(|l| l.chars().filter(|c| !c.is_ascii_digit() && !matches!(c, '.' | ':' | ' ')).collect::<String>().replace("(ms)", "").replace("[ms]", "")).collect();
            lines.sort();
            lines
        };
        let same = |out: &str, code: Option<i32>| {
            let (a, b) = (stable(out), stable(&plain.0));
            let only = |a: &[String], b: &[String]| a.iter().filter(|l| !b.contains(l)).cloned().collect::<Vec<_>>();
            assert_eq!((code, a.len(), only(&a, &b), only(&b, &a)), (plain.1, b.len(), Vec::new(), Vec::new()), "{} {}", kind.id, p.root.join("node_modules").canonicalize().unwrap_or_default().display());
        };
        same(&out, code);
        // Vitest 3 fails itself over that value, and says so of the file.
        let odd: Vec<_> = examples(&events).into_iter().filter(|e| e.message.as_deref().is_some_and(|m| m.contains("mine") || m.contains("unreadable"))).collect();
        assert!(matches!(odd[..], [e] if e.name == "odd" || e.extent == Extent::Package), "{kind:?} {odd:?}");
        // A report that cannot be written changes nothing.
        let mut plan = plan;
        for (name, value) in &mut plan.env { if name == "LENZ_TEST_REPORT" { *value = p.root.join("none/run.jsonl").into() } }
        plan.tap = None;
        let (out, code, _) = p.run(&plan, None);
        same(&out, code);
    });
}
