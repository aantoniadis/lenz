use super::*;
use lenz_agent::result::lineage::{Direction, Node, NodeKind};
use lenz_agent::result::{Anchor, Pinned, Support, Value};

const RECIPE: Recipe = Recipe { language: "Shell", extensions: &["sh"], driver: Driver::Scratch { extension: "sh" }, command: &["sh", "{driver}"],
    variants: &[], env: &[], runtime: Runtime::Plain, helper: None, instructions: "Write a POSIX shell script.", note: "", create: false, edit: false, stand_ins: &[], build: "" };

fn node(file: &str, line: u32, label: &str, value: Option<&str>) -> Node {
    Node { id: label.into(), kind: NodeKind::Transform, source: None, anchor: Pinned { anchor: Anchor { file: file.into(), start: line, end: line, symbol: None }, hash: String::new(), first: None },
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
        created, edited, stand_ins: vec!["rm".into()], not_recordable: None, module: None };
    let plan = Plan::new(7, RECIPE, "local", "count", recording(vec![], vec![]), &root, &private).unwrap();
    assert_eq!(plan.driver, private.join("recording-7.sh"));
    assert_eq!(plan.command, ["sh".to_owned(), private.join("recording-7.sh").to_string_lossy().into_owned()]);
    let text = plan.text();
    assert!(text.starts_with("Record the values of count in one real run (Shell, driver by local)."), "{text}");
    assert!(text.contains("The driver: Adds 3 to a new cart\nRuns: sh ") && text.contains(&format!("In: {}\n", root.display())), "{text}");
    assert!(text.contains("Adds to the project: nothing (the driver is a scratch file Lenz removes afterwards)\nChanges: no project files\nStand-ins: rm (programs first on PATH that only log their arguments)"), "{text}");
    assert!(text.ends_with("Driver:\necho > \"$LENZ_PROBE_FILE\""), "{text}");

    // A project driver goes in the recipe's folder and is listed with the files the run adds; changed files mean a worktree.
    let project = Recipe { driver: Driver::Project { folder: "test", suffix: "_test.rb" }, command: &["ruby", "-Itest", "{driver}"], edit: true, ..RECIPE };
    let changed = vec![File { path: "cart.rb".into(), content: "# probed".into() }];
    let plan = Plan::new(8, project, "local", "count", recording(vec![File { path: "test/helper.rb".into(), content: String::new() }], changed), &root, &private).unwrap();
    assert_eq!((plan.driver.clone(), plan.command_line()), (root.join("test/lenz_recording_test.rb"), "ruby -Itest test/lenz_recording_test.rb".to_owned()));
    assert!(plan.worktree());
    let text = plan.text();
    assert!(text.contains("In: a throwaway copy of the project (a Git worktree with your uncommitted changes), removed afterwards"), "{text}");
    assert!(text.contains("Adds to the project: test/lenz_recording_test.rb, test/helper.rb (you keep or remove each afterwards)"), "{text}");
    assert!(text.contains("Changes: cart.rb (only in the throwaway copy)"), "{text}");
    std::fs::write(root.join("test/lenz_recording_test.rb"), "").unwrap();
    assert_eq!(Plan::new(9, project, "local", "count", recording(vec![], vec![]), &root, &private).unwrap_err(), "test/lenz_recording_test.rb already exists; remove it before recording");
    assert!(RECIPE.records("lib/x.sh") && !RECIPE.records("x.rb"));
    assert_eq!(project.rules(), Rules { create: true, edit: true, stand_ins: vec![], probes: Probes::Written, module: false }, "a project driver adds a file");
}

#[test]
fn a_project_s_files_select_how_its_ruby_runs() {
    let dir = tempfile::tempdir().unwrap();
    let ruby = *recipes().iter().find(|r| r.language == "Ruby").expect("Ruby's recipe");
    assert!(ruby.records("app/models/cart.rb") && ruby.records("lib/tasks/x.rake") && !ruby.records("cart.py"));
    assert_eq!(ruby.rules(), Rules { create: false, edit: false, stand_ins: vec![], probes: Probes::Loaded, module: false }, "a scratch driver that loads the helper");
    let plain = ruby.for_project(dir.path());
    assert_eq!((plain.command_text(), plain.env, plain.instructions_text()), ("ruby <driver>".to_owned(), &[][..], ruby.instructions.to_owned()));
    std::fs::write(dir.path().join("Gemfile"), "").unwrap();
    assert_eq!(ruby.for_project(dir.path()).command_text(), "ruby <driver>", "without a lockfile, bundle exec would write one");
    std::fs::write(dir.path().join("Gemfile.lock"), "").unwrap();
    let bundled = ruby.for_project(dir.path());
    assert_eq!((bundled.command_text(), bundled.env), ("bundle exec ruby <driver>".to_owned(), &[("BUNDLE_FROZEN", "true")][..]));
    assert!(bundled.instructions_text().ends_with("It runs with bundle exec, so the Gemfile's gems can be required by name."));
    std::fs::create_dir_all(dir.path().join("bin")).unwrap();
    std::fs::write(dir.path().join("bin/rails"), "").unwrap();
    let rails = ruby.for_project(dir.path());
    assert_eq!((rails.command_text(), rails.env), ("bin/rails runner <driver>".to_owned(), &[("DISABLE_SPRING", "1"), ("DISABLE_BOOTSNAP", "1"), ("BUNDLE_FROZEN", "true")][..]));
    assert!(rails.instructions_text().contains("ActiveRecord::Rollback") && rails.variants.is_empty());
}

#[test]
fn the_steps_file_names_each_step_by_its_path_in_the_run_s_folder() {
    let steps = [Watch { file: "lib/cart.rb".into(), line: 3, name: "count".into() }];
    let json: serde_json::Value = serde_json::from_str(&steps_text(Steps::Json, &steps, Path::new("/work/copy"))).unwrap();
    assert_eq!(json, serde_json::json!([{"file": "/work/copy/lib/cart.rb", "line": 3, "name": "count"}]));
    let tabbed = [Watch { file: "deploy.sh".into(), line: 4, name: "tag".into() }, Watch { file: "a\tb.sh".into(), line: 1, name: "x".into() }];
    assert_eq!(steps_text(Steps::Tabs, &tabbed, Path::new("/work")), "/work/deploy.sh\t4\ttag\n", "a path with a tab is left out");
}

/// Lenz's Ruby helper alone, on the Ruby on `PATH`: a parameter on a `def` line and a block's, each pass of a loop,
/// an instance variable and a constant, and a step whose file is named through a symlinked folder. Skipped without
/// `ruby`.
#[cfg(unix)]
#[test]
fn the_ruby_helper_records_parameters_loops_and_instance_variables() {
    if crate::semantics::provider::find_executable(Path::new("ruby"), None).is_none() { eprintln!("skipped: no ruby"); return; }
    let dir = tempfile::tempdir().unwrap();
    let (real, link) = (dir.path().join("real"), dir.path().join("link"));
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    std::fs::write(real.join("shop.rb"), "class Shop\n  RATE = 2\n  def total(items)\n    sum = 0\n    items.each do |price|\n      sum += price * RATE\n    end\n    @last = sum\n    sum\n  end\nend\n").unwrap();
    let watch = |line, name: &str| Watch { file: "shop.rb".into(), line, name: name.into() };
    let steps = [watch(3, "items"), watch(5, "price"), watch(6, "sum"), watch(6, "RATE"), watch(8, "@last"), watch(9, "nope"), watch(4, "self.x")];
    let helper = dir.path().join(ruby::HELPER.file);
    std::fs::write(&helper, ruby::HELPER.source).unwrap();
    std::fs::write(dir.path().join("steps.json"), steps_text(Steps::Json, &steps, &link)).unwrap();
    std::fs::write(dir.path().join("driver.rb"), "require ENV.fetch(\"LENZ_PROBE_HELPER\")\nrequire File.join(ARGV[0], \"shop\")\nputs LenzProbe.record { Shop.new.total([1, 2]) }\nShop.new.total([5])\n").unwrap();
    let probes = dir.path().join("probes.jsonl");
    let out = std::process::Command::new("ruby").arg(dir.path().join("driver.rb")).arg(&real).current_dir(dir.path())
        .env(HELPER_ENV, &helper).env(STEPS_ENV, dir.path().join("steps.json")).env(lenz_agent::result::recording::PROBE_ENV, &probes).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "6\n", "record returns the block's value");
    let mut reader = Reader::new(probes, vec![real.clone(), std::fs::canonicalize(&real).unwrap()], Vec::new());
    reader.poll();
    let seen: Vec<(u32, &str, &str, u32)> = reader.records.iter().map(|p| (p.line, p.name.as_str(), p.value.as_str(), p.hit)).collect();
    assert!(reader.records.iter().all(|p| p.file == "shop.rb"), "{:?}", reader.records);
    assert_eq!(seen, [(3, "items", "[1, 2]", 1), (5, "price", "1", 1), (6, "sum", "2", 1), (6, "RATE", "2", 1), (5, "price", "2", 2), (6, "sum", "6", 2), (6, "RATE", "2", 2), (8, "@last", "6", 1)],
        "only inside record, each pass once, missing and unreadable names skipped");
}

#[test]
fn each_extension_has_one_recipe_and_typescript_runs_with_its_types_stripped() {
    for (i, recipe) in recipes().iter().enumerate() {
        for ext in recipe.extensions {
            let file = format!("x.{ext}");
            assert_eq!(recipes().iter().position(|r| r.records(&file)), Some(i), "{file}");
        }
    }
    let by = |language: &str| *recipes().iter().find(|r| r.language == language).expect("a recipe");
    let (js, ts) = (by("JavaScript"), by("TypeScript"));
    assert!(js.records("src/a.mjs") && js.records("a.cjs") && !js.records("a.ts") && ts.records("a.mts") && !ts.records("a.tsx"));
    assert_eq!(js.rules(), Rules { create: false, edit: false, stand_ins: vec![], probes: Probes::Loaded, module: false });
    assert_eq!((js.command_text(), ts.command_text()), ("node <driver>".to_owned(), "node --experimental-strip-types --disable-warning=ExperimentalWarning <driver>".to_owned()));
    assert!(ts.instructions_text().contains("type stripping") && js.instructions_text().contains("not_recordable"));
}

/// Lenz's JavaScript helper alone, on the Node on `PATH`: a value across an `await`, a nested call's, one left as it
/// was by an exception, a property or a method on
/// a return line but never a getter, and nothing after `record` returns. Skipped without `node`.
#[test]
fn the_javascript_helper_reads_steps_across_await_calls_and_exceptions() {
    if crate::semantics::provider::find_executable(Path::new("node"), None).is_none() { eprintln!("skipped: no node"); return; }
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("flow.js"), "const sleep = (ms) => new Promise((r) => setTimeout(r, ms));\nfunction double(n) {\n  const twice = n * 2;\n  return twice;\n}\nasync function run(x) {\n  const a = double(x) + 1;\n  const b = await sleep(5).then(() => a * 10);\n  let c = 0;\n  try {\n    c = boom(b);\n  } catch (e) {\n    c = -1;\n  }\n  return [a, b, c];\n}\nfunction boom(v) { throw new Error('no ' + v); }\nfunction peek(o) {\n  return o.v;\n}\nmodule.exports = { run, peek };\n").unwrap();
    let watch = |line, name: &str| Watch { file: "flow.js".into(), line, name: name.into() };
    let steps = [watch(3, "twice"), watch(7, "a"), watch(8, "b"), watch(11, "c"), watch(13, "c"), watch(13, "nope"), watch(19, "o.v"), watch(19, "o.g"), watch(19, "o.v.toFixed")];
    let helper = dir.path().join(javascript::HELPER.file);
    std::fs::write(&helper, javascript::HELPER.source).unwrap();
    std::fs::write(dir.path().join("steps.json"), steps_text(Steps::Json, &steps, dir.path())).unwrap();
    std::fs::write(dir.path().join("driver.mjs"), "import { createRequire } from 'node:module';\nconst require = createRequire(process.cwd() + '/');\nconst probe = require(process.env.LENZ_PROBE_HELPER);\nconst { run, peek } = require('./flow.js');\nconst box = { v: 2, get g() { globalThis.ran = true; return 1; } };\nconsole.log(JSON.stringify(await probe.record(async () => { const r = await run(3); peek(box); return r; })), globalThis.ran);\nawait run(4);\n").unwrap();
    let probes = dir.path().join("probes.jsonl");
    let out = std::process::Command::new("node").arg(dir.path().join("driver.mjs")).current_dir(dir.path())
        .env(HELPER_ENV, &helper).env(STEPS_ENV, dir.path().join("steps.json")).env(lenz_agent::result::recording::PROBE_ENV, &probes).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "[7,70,-1] undefined\n", "record resolves to the call's value, and no getter ran");
    let mut reader = Reader::new(probes, vec![dir.path().to_path_buf(), std::fs::canonicalize(dir.path()).unwrap()], Vec::new());
    reader.poll();
    let seen: Vec<(u32, &str, &str)> = reader.records.iter().map(|p| (p.line, p.name.as_str(), p.value.as_str())).collect();
    assert_eq!(seen, [(3, "twice", "6"), (7, "a", "7"), (8, "b", "70"), (11, "c", "0"), (13, "c", "-1"), (19, "o.v", "2"), (19, "o.v.toFixed", "[Function: toFixed]")], "{:?}", reader.records);
}

#[test]
fn a_jvm_project_s_build_files_select_its_build_and_the_plan_names_it() {
    let dir = tempfile::tempdir().unwrap();
    let (root, private) = (dir.path().join("project"), dir.path().join("private"));
    std::fs::create_dir_all(&root).unwrap();
    let by = |language: &str| *recipes().iter().find(|r| r.language == language).expect("a recipe");
    let (java, kotlin) = (by("Java"), by("Kotlin"));
    assert_eq!(java.rules().probes, Probes::Run, "the helper runs the driver");
    let build = |recipe: Recipe| { let r = recipe.for_project(&root); (r.command_text(), r.build) };
    assert_eq!(build(java), ("java <Lenz's helper> javac <driver>".to_owned(), "javac compiles the project's .java files into Lenz's private folder"));
    for file in ["settings.gradle", "build.gradle", "build.gradle.kts"] {
        std::fs::write(root.join(file), "").unwrap();
        assert_eq!(build(java).0, "java <Lenz's helper> gradle <driver>", "{file}");
    }
    std::fs::write(root.join("pom.xml"), "").unwrap();
    assert_eq!(build(java).0, "java <Lenz's helper> maven <driver>");
    assert!(build(java).1.starts_with("Maven resolves the dependencies"));
    assert_eq!(build(kotlin).0, "java <Lenz's helper> gradle <driver>", "Kotlin builds with Gradle only");
    assert!(kotlin.instructions_text().contains("CartKt") && kotlin.instructions_text().contains("record(() -> ...)"));

    let recording = Recording { summary: "Adds 5".into(), driver: "class R { static <T> T record(Callable<T> c) {} }".into(), created: vec![], edited: vec![],
        stand_ins: vec![], not_recordable: None, module: None };
    let mut plan = Plan::new(3, java.for_project(&root), "local", "count", recording, &root, &private).unwrap();
    let helper = private.join("lenz_probe.java").to_string_lossy().into_owned();
    assert_eq!(plan.command, ["java".to_owned(), helper, "maven".into(), private.join("recording-3.java").to_string_lossy().into_owned()]);
    assert!(plan.text().contains("Build: Maven resolves the dependencies (mvn dependency:build-classpath) and javac compiles src/main/java into Lenz's private folder (its time is shown when it ends)\n"), "{}", plan.text());
    plan.last_build = Some(std::time::Duration::from_millis(12_340));
    assert!(plan.text().contains("into Lenz's private folder (the last build took 12.3s)\n"), "{}", plan.text());
    plan.recipe = by("Ruby");
    assert!(!plan.text().contains("Build:"), "a recipe that does not build names none");
}

/// Rust's driver is a test module: the plan appends `mod lenz_recording` to the end of the file the Agent named, only
/// in the worktree, so every existing line keeps its number, and the command names that file.
#[test]
fn a_rust_driver_is_a_test_module_appended_to_the_file_the_agent_names() {
    let dir = tempfile::tempdir().unwrap();
    let (root, private) = (dir.path().join("project"), dir.path().join("private"));
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("src/cart.rs"), "pub fn add(n: u32) -> u32 {\n    n + 1\n}").unwrap();
    let rust = *recipes().iter().find(|r| r.language == "Rust").expect("a recipe");
    assert!(rust.records("src/cart.rs") && rust.rules().module && rust.rules().probes == Probes::Run);
    assert_eq!(rust.command_text(), "python3 <Lenz's helper> <module> <driver>");
    let recording = |module: Option<&str>| Recording { summary: "Adds 1".into(), driver: "use super::*;\n#[test]\nfn record() { add(1); }\n".into(),
        created: vec![], edited: vec![], stand_ins: vec![], not_recordable: None, module: module.map(str::to_owned) };

    let plan = Plan::new(4, rust, "local", "n", recording(Some("src/cart.rs")), &root, &private).unwrap();
    let driver = private.join("recording-4.rs");
    assert_eq!(plan.driver, driver);
    assert_eq!(plan.command, ["python3".to_owned(), private.join("lenz_probe_gdb.py").to_string_lossy().into_owned(), "src/cart.rs".into(), driver.to_string_lossy().into_owned()]);
    assert_eq!(plan.edited.len(), 1);
    assert_eq!(plan.edited[0].content, format!("pub fn add(n: u32) -> u32 {{\n    n + 1\n}}\n\n#[cfg(test)]\n#[path = {:?}]\nmod lenz_recording;\n", driver.to_string_lossy()));
    assert!(plan.worktree() && plan.scratch());
    let text = plan.text();
    assert!(text.contains("In: a throwaway copy of the project (a Git worktree with your uncommitted changes), removed afterwards\n"), "{text}");
    assert!(text.contains("Changes: src/cart.rs (only in the throwaway copy)\n") && text.contains("Build: cargo builds the package's tests"), "{text}");
    assert_eq!(std::fs::read_to_string(root.join("src/cart.rs")).unwrap(), "pub fn add(n: u32) -> u32 {\n    n + 1\n}", "the project's file is unchanged");

    assert!(Plan::new(5, rust, "local", "n", recording(None), &root, &private).is_err(), "a test module needs its file");
    assert!(Plan::new(5, rust, "local", "n", recording(Some("../outside.rs")), &root, &private).is_err(), "inside the project only");
}
