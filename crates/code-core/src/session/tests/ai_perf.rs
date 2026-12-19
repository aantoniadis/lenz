//! Release probes for the AI feature: what one question costs on a large project (the capture on the UI thread, then
//! the profile, repository map and Context Pack on the worker), and whether opening and closing Lineage and Sketch
//! panes many times settles in a stable memory range. Both are `#[ignore]`d; run them in release, alone:
//!
//! ```sh
//! cargo test --locked --release -p code-core --lib ai_ -- --ignored --nocapture --test-threads=1
//! ```
use super::*;
use crate::agent::canvas::Step;
use crate::agent::context::{Ask, Wanted};
use crate::agent::sketch::Pick;
use crate::session::{AgentsPaths, CanvasCommand, LineageCommand, ScriptedAgent, SketchCommand, TestAgentsHost};
use lenz_agent::result::lineage::Direction;
use lenz_agent::result::Lines;
use lenz_agent::tools::Cancel;

/// [`settle`] with a longer wait, for a large project's scan and index.
fn settle_for(s: &mut Session, seconds: u64, done: impl Fn(&Session) -> bool) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_secs(seconds);
    while !done(s) {
        assert!(std::time::Instant::now() < until, "timed out");
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

fn ms(since: std::time::Instant) -> f64 { since.elapsed().as_secs_f64() * 1000.0 }

fn median(mut samples: Vec<f64>) -> f64 { samples.sort_by(f64::total_cmp); samples[samples.len() / 2] }

/// File `n` of the generated project: a type, its methods and a helper, each calling helpers of other files, so the
/// map has declarations and references to count.
fn generated(n: usize, files: usize) -> String {
    let (a, b, c) = ((n * 7 + 3) % files, (n * 13 + 5) % files, (n * 31 + 11) % files);
    let mut text = format!("//! Module {n}: generated for the AI context probe.\nuse std::collections::HashMap;\n\n\
        pub struct Item{n} {{\n    pub value: u64,\n    pub names: HashMap<String, u64>,\n}}\n\n\
        impl Item{n} {{\n    pub fn new(value: u64) -> Self {{\n        Self {{ value, names: HashMap::new() }}\n    }}\n\n\
        pub fn total(&self) -> u64 {{\n        let first = helper_{a}(self.value);\n        let second = helper_{b}(first);\n        first + second\n    }}\n\n\
        pub fn name(&mut self, key: &str) -> u64 {{\n        let next = helper_{c}(self.names.len() as u64);\n        *self.names.entry(key.to_owned()).or_insert(next)\n    }}\n}}\n\n\
        pub fn helper_{n}(x: u64) -> u64 {{\n    let doubled = x.wrapping_mul(2);\n    doubled.wrapping_add({n})\n}}\n\n\
        pub const LIMIT_{n}: u64 = {n};\n");
    for line in 0..20 { text.push_str(&format!("// padding line {line} of module {n}: ordinary comments a real file has.\n")); }
    text
}

/// One question's context on a generated project of 10,000 Rust files: the UI thread's capture, then the worker's
/// profile, repository map (bounded by its file and byte limits) and Context Pack, with process memory around them.
#[test]
#[ignore = "explicit release probe: AI context cost on a large project"]
fn ai_context_release_probe() {
    const DIRS: usize = 200;
    const PER_DIR: usize = 50;
    let files = DIRS * PER_DIR;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("project");
    for dir in 0..DIRS {
        std::fs::create_dir_all(root.join(format!("src/m{dir:03}"))).unwrap();
        for i in 0..PER_DIR {
            let n = dir * PER_DIR + i;
            std::fs::write(root.join(format!("src/m{dir:03}/f{n:05}.rs")), generated(n, files)).unwrap();
        }
    }
    std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"big\"\nversion = \"0.1.0\"\nedition = \"2021\"\n").unwrap();
    std::fs::write(root.join("AGENTS.md"), "# Agents\nRun cargo test.\n").unwrap();

    let rss_start = memory_mib();
    let mut s = session(&d.path().join("session"));
    let opened = std::time::Instant::now();
    s.dispatch(Command::OpenRoot(root.clone()));
    settle_for(&mut s, 600, |s| scanned(s) && s.state().index_coverage().pending == 0);
    let index_ms = ms(opened);
    let coverage = s.state().index_coverage();
    let rss_indexed = memory_mib();
    open(&mut s, Command::Open(root.join("src/m000/f00000.rs")), "f00000.rs");

    let mut capture = Vec::new();
    for _ in 0..21 {
        let now = std::time::Instant::now();
        let workspace = s.agent_workspace().expect("a project");
        capture.push(ms(now));
        assert_eq!(workspace.files().len(), files + 2);
    }
    let workspace = s.agent_workspace().expect("a project");
    let cancel = Cancel::default();
    let mut profile = Vec::new();
    for _ in 0..11 {
        let now = std::time::Instant::now();
        let found = workspace.profile();
        profile.push(ms(now));
        assert!(found.conventions.iter().any(|c| c.file == "AGENTS.md"), "{found:?}");
    }
    let rss_before_maps = memory_mib();
    let (mut map, mut counted_files, mut skipped, mut symbols) = (Vec::new(), 0, 0, 0);
    for _ in 0..5 {
        let now = std::time::Instant::now();
        let (built, counted) = workspace.repo_map(&cancel).expect("a map");
        map.push(ms(now));
        (counted_files, skipped, symbols) = (counted.files, counted.skipped, built.files.iter().map(|f| f.symbols.len()).sum::<usize>());
        assert!(symbols > 0 && counted_files > 0);
    }
    let rss_after_maps = memory_mib();
    let ask = Ask {
        text: "Where did the value of `first` come from?".into(),
        target: Some(Wanted { file: "src/m000/f00000.rs".into(), lines: Lines { start: 15, end: 19 }, why: "the asked method".into(), focus: Some(16) }),
        related: vec![Wanted { file: "src/m000/f00003.rs".into(), lines: Lines { start: 27, end: 30 }, why: "a helper it calls".into(), focus: None }],
    };
    let mut pack = Vec::new();
    let mut pack_chars = 0;
    for _ in 0..5 {
        let now = std::time::Instant::now();
        let built = workspace.pack(&ask, 24_000, false, &cancel).expect("a pack");
        pack.push(ms(now));
        let text = built.render();
        pack_chars = text.len();
        assert!(text.contains("helper_3(self.value)"), "the pack holds the asked code");
    }
    let rss_end = memory_mib();
    eprintln!("AI_CONTEXT_PROBE {}", serde_json::json!({
        "workload_version": 1, "files": files + 2, "bytes_per_file": generated(1, files).len(),
        "index_ms": index_ms, "indexed_files": coverage.indexed, "index_limited": coverage.limited,
        "capture_ms": capture.clone(), "capture_ms_median": median(capture),
        "profile_ms": profile.clone(), "profile_ms_median": median(profile),
        "map_ms": map.clone(), "map_ms_median": median(map), "map_files": counted_files, "map_skipped": skipped, "map_symbols": symbols,
        "pack_ms": pack.clone(), "pack_ms_median": median(pack), "pack_chars": pack_chars,
        "rss_mib": {"start": rss_start, "indexed": rss_indexed, "before_maps": rss_before_maps, "after_maps": rss_after_maps, "end": rss_end},
        "memory_kind": memory_kind(),
        "correctness": "every capture lists every file; the profile finds AGENTS.md; every map has symbols; every pack holds the asked code",
    }));
}

/// A session with `files` in a project, a local Agent answering `answers` for Lineage and Sketch, and `file` open.
fn ai_session(d: &Path, files: &[(&str, &str)], answers: Vec<String>, file: &str) -> (Session, PathBuf, Arc<ScriptedAgent>) {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, crate::session::lineage_demo::LOCAL).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    for (name, text) in files { std::fs::write(root.join(name), text).unwrap(); }
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = Arc::new(ScriptedAgent { answers, ..Default::default() });
    s.set_lineage_env(agent.clone(), None);
    s.set_sketch_env(agent.clone(), None);
    open(&mut s, Command::Open(root.join(file)), file);
    (s, root, agent)
}

/// What only a test build keeps (each question and Pack, for assertions), dropped so memory shows what a release
/// build keeps. Workload version 2: version 1 kept them and grew by about 1 KiB a cycle. Version 3: results have tabs of
/// their own, so the trace's first step is opened from its canvas and the Case is picked by its chip; and the
/// cycles have a rest between them.
fn forget_test_records(s: &mut Session, agent: &ScriptedAgent) {
    s.forget_lineage_packs_for_test();
    s.forget_sketch_packs_for_test();
    for kept in [&agent.asked, &agent.told] { *kept.lock().unwrap() = Vec::new(); }
    *agent.conversations.lock().unwrap() = Vec::new();
}

/// The rest between two cycles, with what the workers sent taken in: thousands of files opened in a second pile up their
/// background work, and memory would show that queue.
fn rest(s: &mut Session) {
    std::thread::sleep(Duration::from_millis(5));
    let rx = s.completions();
    while let Ok(c) = rx.try_recv() { s.dispatch(c); }
}

/// Lineage and Sketch opened, used and closed again and again (a scripted Agent; the first step's code opens beside it):
/// memory is sampled every 25 cycles and must settle in a stable range, and every Close leaves no pane, chip or fade.
/// A first phase only moves between the same files, with no Agent, so Lineage's memory can be read against it.
#[test]
#[ignore = "explicit release probe: AI pane open/close memory stability"]
fn ai_panes_release_probe() {
    use crate::session::{lineage_demo, sketch_demo};
    let cycles: usize = std::env::var("LENZ_AI_PANES_CYCLES").ok().and_then(|c| c.parse().ok()).unwrap_or(300);
    let start = std::time::Instant::now();
    let mut samples = vec![serde_json::json!({"phase": "start", "cycle": 0, "seconds": 0.0, "rss_mib": memory_mib()})];
    // The same files opened and moved between with no Agent: what navigation alone costs, for comparison.
    {
        let d = tempfile::tempdir().unwrap();
        let (mut s, root, _agent) = ai_session(d.path(), &[("cart.rb", lineage_demo::CART), ("orders.rb", lineage_demo::ORDERS)], Vec::new(), "cart.rb");
        for cycle in 1..=cycles {
            open(&mut s, Command::Open(root.join("cart.rb")), "cart.rb");
            s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
            open(&mut s, Command::Open(root.join("orders.rb")), "orders.rb");
            rest(&mut s);
            if cycle % 25 == 0 { samples.push(serde_json::json!({"phase": "navigation", "cycle": cycle, "seconds": start.elapsed().as_secs_f64(), "rss_mib": memory_mib()})); }
        }
    }
    let mut lineage_ms = Vec::new();
    {
        let d = tempfile::tempdir().unwrap();
        let (mut s, root, agent) = ai_session(d.path(), &[("cart.rb", lineage_demo::CART), ("orders.rb", lineage_demo::ORDERS)], vec![lineage_demo::answer()], "cart.rb");
        for cycle in 1..=cycles {
            open(&mut s, Command::Open(root.join("cart.rb")), "cart.rb");
            s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
            let now = std::time::Instant::now();
            s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
            settle(&mut s, |s| s.state().lineage().is_some_and(|v| v.status == crate::agent::lineage::Status::Done));
            lineage_ms.push(ms(now));
            assert_eq!(s.state().lineage().map(|v| v.steps()), Some(4));
            s.dispatch(Command::Canvas(CanvasCommand::Step(Step::First)));
            s.dispatch(Command::OpenResultCode);
            settle(&mut s, |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with("orders.rb")));
            s.dispatch(Command::Lineage(LineageCommand::Close));
            let tab = s.state().active().map(|t| t.id).expect("a tab");
            assert!(s.state().lineage().is_none() && s.state().lineage_chips(tab).is_empty());
            forget_test_records(&mut s, &agent);
            rest(&mut s);
            if cycle % 25 == 0 { samples.push(serde_json::json!({"phase": "lineage", "cycle": cycle, "seconds": start.elapsed().as_secs_f64(), "rss_mib": memory_mib()})); }
        }
    }
    let mut sketch_ms = Vec::new();
    {
        let d = tempfile::tempdir().unwrap();
        let (mut s, _root, agent) = ai_session(d.path(), &[("shipping.rb", sketch_demo::SHIPPING), ("orders.rb", sketch_demo::ORDERS)], vec![sketch_demo::express()], "shipping.rb");
        s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
        for cycle in 1..=cycles {
            // The file behind the closed tab is read again first.
            settle(&mut s, |s| s.disabled(CommandId::SketchCase).is_none());
            let now = std::time::Instant::now();
            s.dispatch(Command::Sketch(SketchCommand::Open { compare: false }));
            settle(&mut s, |s| s.state().sketch().is_some_and(|v| !v.cases.loading));
            s.dispatch(Command::Sketch(SketchCommand::Pick(Pick::Case(1))));
            settle(&mut s, |s| s.state().sketch().is_some_and(|v| v.runs.first().is_some_and(|r| r.status == crate::agent::sketch::Status::Done)));
            sketch_ms.push(ms(now));
            s.dispatch(Command::Sketch(SketchCommand::Close));
            let tab = s.state().active().map(|t| t.id).expect("a tab");
            assert!(s.state().sketch().is_none() && s.state().sketch_fades(tab).is_empty());
            forget_test_records(&mut s, &agent);
            rest(&mut s);
            if cycle % 25 == 0 { samples.push(serde_json::json!({"phase": "sketch", "cycle": cycle, "seconds": start.elapsed().as_secs_f64(), "rss_mib": memory_mib()})); }
        }
    }
    samples.push(serde_json::json!({"phase": "end", "cycle": cycles, "seconds": start.elapsed().as_secs_f64(), "rss_mib": memory_mib()}));
    eprintln!("AI_PANES_PROBE {}", serde_json::json!({
        "workload_version": 3, "cycles_each": cycles, "seconds": start.elapsed().as_secs_f64(),
        "lineage_ms_median": median(lineage_ms), "sketch_ms_median": median(sketch_ms),
        "samples": samples, "memory_kind": memory_kind(),
        "correctness": "every Lineage has 4 steps and the first one opens orders.rb; every Sketch run is Done; every Close leaves no pane, chips or fades",
    }));
}
