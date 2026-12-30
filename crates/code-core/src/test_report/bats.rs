//! Tests of `lenz_bats.sh`, Bats' formatter: with what Bats 1.13 wrote to one, and with the installed Bats.

use std::{io::Write, path::Path, process::{Command, Stdio}};

use super::*;

const CART: &str = r#"#!/usr/bin/env bats
@test "adds two prices" {
  true
}
@test "costs $5 \ \"more\"" {
  false
}
@test "is skipped" { skip "not now"; }
@test 'compares' {
  assert_equal b a
}
"#;

/// What `text`, a stream of Bats' results of the file `test/cart.bats` in `root`, becomes.
fn read(root: &Path, text: &str) -> Vec<Event> { filtered(root, text, None) }

/// The same for a run of the tests that `filter` chooses.
fn filtered(root: &Path, text: &str, filter: Option<&str>) -> Vec<Event> {
    bytes(root, text.replace("ROOT", root.to_str().unwrap()).as_bytes(), filter)
}

fn bytes(root: &Path, text: &[u8], filter: Option<&str>) -> Vec<Event> { with(root, text, filter, None) }

/// The same in `locale`, or in that of the tests.
fn with(root: &Path, text: &[u8], filter: Option<&str>, locale: Option<&str>) -> Vec<Event> {
    std::fs::create_dir_all(root.join("test")).unwrap();
    std::fs::write(root.join("test/cart.bats"), CART).unwrap();
    let file = root.join("report.jsonl");
    let _ = std::fs::remove_file(&file);
    let mut bash = Command::new("bash").arg("-c").arg(BATS.1).current_dir(root).env("LENZ_TEST_REPORT", &file).env_remove("BATS_CWD").envs(filter.map(|f| ("LENZ_BATS_FILTER", f))).envs(locale.map(|l| ("LC_ALL", l))).stdin(Stdio::piped()).spawn().unwrap();
    bash.stdin.take().unwrap().write_all(text).unwrap();
    assert!(bash.wait().unwrap().success());
    let mut reader = Reader::new(file);
    let events = reader.poll().unwrap();
    assert_eq!(reader.malformed(), 0);
    events
}

fn examples(events: Vec<Event>) -> Vec<Example> {
    events.into_iter().filter_map(|e| match e { Event::Example(e) => Some(e), _ => None }).collect()
}

#[test]
fn bats_stream_becomes_results_with_their_places() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let events = read(&root, "1..5\nsuite ROOT/test/cart.bats\nbegin 1 adds two prices\nok 1 adds two prices in 12ms\nbegin 2 costs --tags more\nnot ok 2 costs --tags more\n# (from function `pay' in file bin/cart.sh, line 3,\n#  in test file test/cart.bats, line 6)\n#   `false' failed\n\
        # \u{1b}[1mloud\u{1b}[0m\t\"x\" \\\n#\n# ok 9 not a result\nbegin 3 is skipped\nok 3 is skipped # skip not now\nbegin 4 compares\nnot ok 4 compares\n# -- values do not equal --\n# expected : b\n# actual   : a\n# --\nsuite ROOT/test/cart.bats\nnot ok 5 setup_file failed\n# (from function `setup_file' in test file test/cart.bats, line 1)\n#   `false' failed\n");
    assert_eq!(events.first(), Some(&Event::Start { framework: "bats".into() }));
    assert_eq!(events.last(), Some(&Event::Finish { examples: 5, failures: 3 }));
    let file = root.join("test/cart.bats");
    assert!(events.contains(&Event::Begin { file: file.clone(), line: 5, name: r#"costs $5 \ \"more\""#.into() }), "{events:?}");
    let all = examples(events);
    assert!(all.iter().all(|e| e.file == file && e.duration < 60.0));
    assert_eq!(all.iter().map(|e| (e.name.as_str(), e.line, e.status, e.extent)).collect::<Vec<_>>(), [
        ("adds two prices", 2, Status::Passed, Extent::Test), (r#"costs $5 \ \"more\""#, 5, Status::Failed, Extent::Test), ("is skipped", 8, Status::Skipped, Extent::Test),
        ("compares", 9, Status::Failed, Extent::Test), ("cart.bats: setup_file failed", 1, Status::Error, Extent::Package)]);
    assert_eq!(all.iter().map(|e| e.message.as_deref()).collect::<Vec<_>>(), [None, Some("`false' failed\n\u{1b}[1mloud\u{1b}[0m\t\"x\" \\\n\nok 9 not a result"), Some("not now"), Some("-- values do not equal --\nexpected : b\nactual   : a\n--"), Some("`false' failed")]);
    let frame = |file: &str, line, label: &str| Frame { file: root.join(file), line, label: label.into() };
    assert_eq!(all[1].backtrace, [frame("bin/cart.sh", 3, "pay"), frame("test/cart.bats", 6, "")]);
    assert_eq!((all[3].expected.as_deref(), all[3].actual.as_deref(), all[3].kind), (Some("b"), Some("a"), Some(ValueKind::Text)));
    // One that never ended has only begun, and nothing at all is a run without results.
    let cut = read(&root, "1..1\nsuite ROOT/test/cart.bats\nbegin 1 adds two prices\n");
    assert!(matches!(cut.as_slice(), [Event::Start { .. }, Event::Begin { .. }, Event::Finish { examples: 0, failures: 0 }]), "{cut:?}");
    assert_eq!(read(&root, "").len(), 2);
}

#[test]
fn a_result_goes_to_the_test_that_ran() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    std::fs::write(root.join("a.bats"), "@test \"costs $5\" {\n  false\n}\n@test \"costs $6\" {\n  true\n}\n").unwrap();
    // Bats read `$6` as Bash does.
    let one = "1..1\nsuite ROOT/a.bats\nbegin 1 costs \nok 1 costs \n";
    assert_eq!(examples(filtered(&root, one, Some("^costs .*6$"))).iter().map(|e| (e.name.as_str(), e.line)).collect::<Vec<_>>(), [("costs $6", 4)]);
    assert_eq!(examples(read(&root, "1..2\nsuite ROOT/a.bats\nbegin 1 costs \nnot ok 1 costs \nbegin 2 costs \nok 2 costs \n")).iter().map(|e| (e.name.as_str(), e.status)).collect::<Vec<_>>(), [("costs $5", Status::Failed), ("costs $6", Status::Passed)]);
}

#[test]
fn long_and_coloured_output_is_read_at_once() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let began = std::time::Instant::now();
    let failed = |said: &str| examples(read(&root, &format!("1..1\nsuite ROOT/test/cart.bats\nbegin 1 adds two prices\nnot ok 1 adds two prices\n{said}"))).remove(0).message.unwrap();
    let text = |said: &str| format!("1..1\nsuite ROOT/test/cart.bats\nbegin 1 adds two prices\nnot ok 1 adds two prices\n# {said}").replace("ROOT", root.to_str().unwrap());
    let long = text(&format!("\u{1b}[1m{}\n# after\n", "é".repeat(100_000)));
    // Whatever language the session has, as also one without any.
    for locale in [if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" }, "C"] {
        let line = examples(with(&root, long.as_bytes(), None, Some(locale))).remove(0).message.unwrap();
        assert!(line.starts_with("\u{1b}[1mé") && (60_000..70_000).contains(&line.len()), "{locale}: {}", line.len());
        // Bytes that are no text lose neither the result nor the one after it.
        let all = examples(with(&root, &[text("caf").as_bytes(), b"\xe9\nbegin 2 is skipped\nok 2 is skipped # skip not now\n"].concat(), None, Some(locale)));
        assert_eq!(all.iter().map(|e| (e.name.as_str(), e.message.as_deref())).collect::<Vec<_>>(), [("adds two prices", Some("caf\u{fffd}")), ("is skipped", Some("not now"))], "{locale}");
    }
    let many = failed(&"# \u{1b}[31mred\u{1b}[0m\u{7f}\u{1}\n".repeat(3_000));
    assert!(many.starts_with("\u{1b}[31mred\u{1b}[0m\u{7f}\u{1}\n\u{1b}[31m"));
    assert!(began.elapsed().as_secs() < 10, "{:?}", began.elapsed());
}
