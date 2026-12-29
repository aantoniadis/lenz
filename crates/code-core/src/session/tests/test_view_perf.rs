//! What the results view costs with 10,000 results in 200 files, 500 of them in the open one.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-core --lib test_view_perf -- --ignored --nocapture`.
use super::test_runs::test_run_over;
use super::*;
use crate::session::TestCommand;
use crate::terminal::{Command as T, Panel};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

const FILES: usize = 200;
const TESTS: usize = 10_000;

/// The tests of the `n`th file: 500 in the first, the open one, and the rest shared out.
fn tests_of(n: usize) -> usize {
    if n == 0 { 500 } else { 47 + usize::from(n <= 147) }
}

/// A test's report; each hundredth fails.
fn event(root: &Path, file: usize, test: usize) -> String {
    let name = root.join(format!("spec/part{file:03}_spec.rb"));
    let failed = (file * 50 + test).is_multiple_of(100);
    let more = if failed { ",\"message\":\"expected: 30\\n     got: 25\",\"backtrace\":[]" } else { "" };
    format!("{{\"event\":\"example\",\"file\":\"{}\",\"line\":{},\"name\":\"Part {file} does thing {test}\",\"status\":\"{}\",\"duration\":0.002{more}}}\n",
        name.display(), test * 3 + 3, if failed { "failed" } else { "passed" })
}

fn rss_kib() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status").ok()?.lines().find(|l| l.starts_with("VmRSS:"))?.split_whitespace().nth(1)?.parse().ok()
}

fn ms(since: std::time::Instant) -> f64 { since.elapsed().as_secs_f64() * 1000.0 }

fn shown(samples: &[f64]) -> serde_json::Value {
    let mut all = samples.to_vec();
    all.sort_by(f64::total_cmp);
    serde_json::json!({ "median_ms": all[all.len() / 2], "p95_ms": all[all.len() * 19 / 20], "max_ms": all[all.len() - 1] })
}

#[test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn test_view_perf() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("bin")).unwrap();
    // It says where its report is, writes all results at once, and ends once told to.
    std::fs::write(root.join("bin/rspec"), "#!/bin/sh\ncd \"$(dirname \"$0\")/..\"\necho \"$LENZ_TEST_REPORT\" > where\ncat report >> \"$LENZ_TEST_REPORT\"\necho reported\nwhile [ ! -e go ]; do sleep 0.01; done\nrm go\nexit 1\n").unwrap();
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let texts: Vec<(String, String)> = (0..FILES).map(|f| {
        let tests: String = (0..tests_of(f)).map(|t| format!("  it 'does thing {t}' do\n    expect({t}).to eq {t}\n  end\n")).collect();
        (format!("spec/part{f:03}_spec.rb"), format!("# typed here\nRSpec.describe 'Part {f}' do\n{tests}end\n"))
    }).collect();
    let report: String = (0..FILES).flat_map(|f| (0..tests_of(f)).map(move |t| (f, t))).map(|(f, t)| event(&root, f, t)).collect();
    assert_eq!(report.lines().count(), TESTS);
    std::fs::write(root.join("report"), report).unwrap();
    let mut files: Vec<(&str, &str)> = texts.iter().map(|(name, text)| (name.as_str(), text.as_str())).collect();
    files.push(("Gemfile", "\n"));
    let mut s = project_with(&root, &files, "spec/part000_spec.rb");
    s.enable_text_input_for_test();
    let run = |s: &mut Session| {
        let now = std::time::Instant::now();
        s.dispatch(Command::RunTests(RunScope::Directory));
        assert!(s.state().test_results().running(), "{:?}", s.state().messages);
        settle(s, |s| s.state().test_results().last_summary().total() == TESTS && !s.state().test_rows().is_empty());
        ms(now)
    };
    let ends = |s: &mut Session| { std::fs::write(root.join("go"), "").unwrap(); test_run_over(s); };
    let first_ms = run(&mut s);
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
    let summary = s.state().test_results().last_summary();
    assert_eq!((summary.total(), summary.failed), (TESTS, (0..FILES).flat_map(|f| (0..tests_of(f)).map(move |t| f * 50 + t)).filter(|n| n.is_multiple_of(100)).count()));
    let terminal = s.test_runs.tab().unwrap().0;
    let mut to = std::fs::OpenOptions::new().append(true).open(std::fs::read_to_string(root.join("where")).unwrap().trim()).unwrap();
    // One more result arrives: it is read, and the rows are made again where they show; then a key is typed.
    let mut round = |s: &mut Session| {
        let (mut wakes, mut keys) = (Vec::new(), Vec::new());
        for n in 0..200 {
            to.write_all(event(&root, n % FILES, 7).as_bytes()).unwrap();
            let now = std::time::Instant::now();
            s.test_run_wake(terminal);
            s.sync_test_view();
            wakes.push(ms(now));
            let now = std::time::Instant::now();
            s.dispatch(Command::InsertText { text: "x".into(), kind: crate::text::EditKind::Typing });
            keys.push(ms(now));
            while let Ok(c) = s.completions().try_recv() { s.dispatch(c); }
        }
        (shown(&wakes), shown(&keys))
    };
    settle(&mut s, |s| s.state().test_rows().len() > FILES);
    let rows = s.state().test_rows().len();
    let some_open = round(&mut s);
    // Every file open: the most there can be to make.
    for f in 0..FILES {
        let name = format!("spec/part{f:03}_spec.rb");
        let at = s.state().test_rows().iter().position(|r| r.name == name).unwrap();
        if s.state().test_rows()[at].open == Some(false) { s.dispatch(Command::Tests(TestCommand::Fold(at, true))); }
    }
    settle(&mut s, |s| s.state().test_rows().len() == 2 * FILES + TESTS);
    let all_open = round(&mut s);
    s.dispatch(Command::Terminal(T::Hide(Panel::Run)));
    let hidden = round(&mut s);
    s.dispatch(Command::Terminal(T::Show(Panel::Run)));
    ends(&mut s);
    let tab = s.state().active().unwrap().id();
    s.dispatch(Command::Save { tab });
    settle(&mut s, |s| !s.state().view(tab).unwrap().dirty());
    let rss = rss_kib();
    let again_ms: Vec<f64> = (0..10).map(|_| { let took = run(&mut s); ends(&mut s); took }).collect();
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", serde_json::json!({
            "schema": 1, "probe": "core_test_view", "files": FILES, "tests": TESTS, "first_run_ms": first_ms, "run_again_ms": again_ms,
            "some_open": { "rows": rows, "result": some_open.0, "key": some_open.1 },
            "all_open": { "rows": 2 * FILES + TESTS, "result": all_open.0, "key": all_open.1 },
            "hidden": { "result": hidden.0, "key": hidden.1 }, "rss_kib": rss, "rss_after_ten_runs_kib": rss_kib(),
        }));
    }
}
