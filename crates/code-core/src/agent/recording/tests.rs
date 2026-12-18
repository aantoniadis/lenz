use super::*;
use lenz_agent::result::lineage::{Direction, Node, NodeKind};
use lenz_agent::result::{Anchor, Pinned, Support, Value};

const RECIPE: Recipe = Recipe { language: "Shell", extensions: &["sh"], driver: Driver::Scratch { extension: "sh" }, command: &["sh", "{driver}"],
    instructions: "Write a POSIX shell script.", create: false, edit: false, stand_ins: &[] };

fn node(file: &str, line: u32, label: &str, value: Option<&str>) -> Node {
    Node { id: label.into(), kind: NodeKind::Transform, source: None, anchor: Pinned { anchor: Anchor { file: file.into(), start: line, end: line, symbol: None }, hash: String::new() },
        label: label.into(), explanation: String::new(), value: value.map(Value::illustrative), before: None, after: None, support: Support::Claimed }
}

/// qty arrives, is converted, summed in a loop and stored; two steps share line 6.
fn graph() -> Lineage {
    Lineage { format: lenz_agent::result::FORMAT, direction: Direction::CameFrom, focus: 4,
        nodes: vec![node("orders.rb", 3, "qty", Some("\"3\"")), node("cart.rb", 3, "count", Some("3")), node("cart.rb", 5, "@total", Some("6")),
            node("cart.rb", 6, "line", None), node("cart.rb", 6, "sum", Some("6"))],
        edges: vec![], steps: vec![0, 1, 2, 3, 4] }
}

fn probe(file: &str, line: u32, name: &str, value: &str, hit: u32) -> Probe { Probe { file: file.into(), line, name: name.into(), value: value.into(), hit } }

#[test]
fn probes_map_to_steps_with_hits_mismatches_and_steps_not_reached() {
    let g = graph();
    let examples: Vec<Option<String>> = g.nodes.iter().map(|n| n.value.as_ref().map(|v| v.text.clone())).collect();
    let probes = [probe("orders.rb", 3, "qty", "3", 1), probe("cart.rb", 3, "count", "3", 1),
        probe("cart.rb", 6, "sum", "9", 2), probe("cart.rb", 6, "sum", "4", 1), probe("cart.rb", 6, "other", "x", 1), probe("cart.rb", 99, "x", "1", 1)];
    let r = observe(&g, &probes, &examples);
    let at = |n: usize| r.steps[n].as_ref().unwrap();
    assert_eq!(at(0).observed, Observed::Recorded, "\"3\" and 3 print the same value");
    assert_eq!(at(1).observed, Observed::Recorded);
    assert_eq!((at(2).observed.clone(), at(2).hits.len()), (Observed::NotReached, 0));
    assert_eq!((at(3).observed.clone(), at(3).hits.clone()), (Observed::NotReached, vec![]), "a probe named otherwise on a shared line is not this step's");
    assert_eq!(at(4).hits, ["4", "9"], "hits in order");
    assert_eq!(at(4).observed, Observed::Mismatch, "the first hit differs from the example");
    assert_eq!(at(4).note().as_deref(), Some("hit 1 of 2; the Agent said 6"));
    assert_eq!(r.summary, "Recorded 3 of 5 steps · 2 not reached in this run · 1 differs from the Agent's example");
}

#[test]
fn the_reader_reads_whole_lines_as_they_arrive_and_drops_what_is_not_a_probe() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.jsonl");
    let root = dir.path().join("project");
    let mut reader = Reader::new(path.clone(), vec![root.clone()], vec![]);
    assert_eq!(reader.poll(), 0, "no file yet");
    std::fs::write(&path, format!("{{\"anchor\": \"cart.rb:3\", \"name\": \"count\", \"value\": 3, \"hit\": 1}}\n{{\"anchor\": {{\"file\": \"{}\", \"line\": 5}}, \"name\": \"t\", \"value\": [1, 2]}}\nnot json\n{{\"anchor\": \"/elsewhere/x.rb:1\", \"name\": \"x\", \"value\": 1}}\n{{\"anchor\": \"cart.rb:6\", \"na",
        root.join("lib/cart.rb").display())).unwrap();
    assert_eq!(reader.poll(), 2);
    assert_eq!(reader.records, [probe("cart.rb", 3, "count", "3", 1), probe("lib/cart.rb", 5, "t", "[1,2]", 1)], "an absolute path inside the project is made relative");
    assert_eq!(reader.dropped, 2, "the broken line and the file outside the project");
    let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
    std::io::Write::write_all(&mut file, b"me\": \"sum\", \"value\": \"a\\nb\", \"hit\": 2}\n").unwrap();
    assert_eq!(reader.poll(), 1, "the half line completes");
    assert_eq!(reader.records[2], probe("cart.rb", 6, "sum", "a b", 2), "values stay on one line");
}

#[test]
fn long_values_are_cut_and_the_reader_stops_at_its_limits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.jsonl");
    let long = "x".repeat(500);
    let lines: String = (0..MAX_RECORDS + 3).map(|i| format!("{{\"anchor\": \"a.rb:1\", \"name\": \"v\", \"value\": \"{}\", \"hit\": {}}}\n", if i == 0 { long.as_str() } else { "1" }, i + 1)).collect();
    std::fs::write(&path, lines).unwrap();
    let mut reader = Reader::new(path, vec![], vec![]);
    reader.poll();
    assert_eq!(reader.records.len(), MAX_RECORDS);
    assert_eq!(reader.dropped, 3);
    let first = &reader.records[0].value;
    assert_eq!(first.chars().count(), MAX_VALUE);
    assert!(first.ends_with('…'));
}

#[test]
fn secrets_are_redacted_by_name_by_value_and_by_format() {
    let secrets = secrets_of([("API_TOKEN".to_owned(), "hunter2-and-more".to_owned()), ("HOME".to_owned(), "/home/someone".to_owned()), ("DB_PASSWORD".to_owned(), "abc".to_owned())]);
    assert_eq!(secrets, ["hunter2-and-more"], "only values of secret names, long enough to matter");
    assert_eq!(redact("password", "anything", &secrets), REDACTED);
    assert_eq!(redact("api_key", "x", &secrets), REDACTED);
    assert_eq!(redact("config", "{token: hunter2-and-more, user: ann}", &secrets), "{token: [redacted], user: ann}");
    assert_eq!(redact("headers", "Authorization: Bearer abcdefgh12345", &[]), "Authorization: Bearer [redacted]");
    assert_eq!(redact("client", "key=sk-ant-0123456789abcdef rest", &[]), "key=[redacted] rest");
    assert_eq!(redact("aws", "AKIAABCDEFGHIJKLMNOP", &[]), "[redacted]");
    assert_eq!(redact("pem", "-----BEGIN RSA PRIVATE KEY-----\nMII", &[]), REDACTED);
    assert_eq!(redact("qty", "3", &secrets), "3", "ordinary values stay");
    assert_eq!(redact("note", "sk-short", &[]), "sk-short", "too short for a key");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("probe.jsonl");
    std::fs::write(&path, "{\"anchor\": \"a.rb:1\", \"name\": \"env\", \"value\": \"TOKEN=hunter2-and-more\"}\n{\"anchor\": \"a.rb:2\", \"name\": \"secret\", \"value\": 42}\n").unwrap();
    let mut reader = Reader::new(path, vec![], secrets);
    reader.poll();
    assert_eq!(reader.records.iter().map(|r| r.value.as_str()).collect::<Vec<_>>(), ["TOKEN=[redacted]", REDACTED]);
}

#[test]
fn a_plan_names_what_runs_where_and_which_files_it_adds_and_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (root, private) = (dir.path().join("project"), dir.path().join("private"));
    std::fs::create_dir_all(root.join("test")).unwrap();
    let recording = |created: Vec<File>, edited: Vec<File>| Recording { summary: "Adds 3 to a new cart".into(), driver: "echo > \"$LENZ_PROBE_FILE\"".into(),
        created, edited, stand_ins: vec!["rm".into()] };
    let plan = Plan::new(7, RECIPE, "local", "count", recording(vec![], vec![]), &root, &private).unwrap();
    assert_eq!(plan.driver, private.join("recording-7.sh"));
    assert_eq!(plan.command, ["sh".to_owned(), private.join("recording-7.sh").to_string_lossy().into_owned()]);
    let text = plan.text();
    assert!(text.starts_with("Record the values of count in one real run (Shell, driver by local)."), "{text}");
    assert!(text.contains("The driver: Adds 3 to a new cart\nRuns: sh ") && text.contains(&format!("In: {}\n", root.display())), "{text}");
    assert!(text.contains("Adds to the project: nothing (the driver is a scratch file Lenz removes afterwards)\nChanges: no project files\nStand-ins: rm (these only log their arguments)"), "{text}");
    assert!(text.ends_with("Driver:\necho > \"$LENZ_PROBE_FILE\""), "{text}");

    // A project driver goes in the recipe's folder and is listed with the files the run adds; changed files mean a worktree.
    let project = Recipe { driver: Driver::Project { folder: "test", suffix: "_test.rb" }, command: &["ruby", "-Itest", "{driver}"], edit: true, ..RECIPE };
    let changed = vec![File { path: "cart.rb".into(), content: "# probed".into() }];
    let plan = Plan::new(8, project, "local", "count", recording(vec![File { path: "test/helper.rb".into(), content: String::new() }], changed), &root, &private).unwrap();
    assert_eq!((plan.driver.clone(), plan.command_line()), (root.join("test/lenz_recording_test.rb"), "ruby -Itest test/lenz_recording_test.rb".to_owned()));
    assert!(plan.worktree());
    let text = plan.text();
    assert!(text.contains("In: a throwaway copy of the project (a Git worktree), removed afterwards"), "{text}");
    assert!(text.contains("Adds to the project: test/lenz_recording_test.rb, test/helper.rb (you keep or remove each afterwards)"), "{text}");
    assert!(text.contains("Changes: cart.rb (only in the throwaway copy)"), "{text}");
    std::fs::write(root.join("test/lenz_recording_test.rb"), "").unwrap();
    assert_eq!(Plan::new(9, project, "local", "count", recording(vec![], vec![]), &root, &private).unwrap_err(), "test/lenz_recording_test.rb already exists; remove it before recording");
    assert!(RECIPE.records("lib/x.sh") && !RECIPE.records("x.rb"));
    assert_eq!(project.rules(), Rules { create: true, edit: true, stand_ins: vec![] }, "a project driver adds a file");
}
