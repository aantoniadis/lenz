//! Window draw cost while scrolling a large Ruby class whose every method overrides one and is overridden (a ↑ and a ↓
//! on each), after the symbol index has read the project, and the first draw after opening it. It uses no marker API,
//! so the same probe measures a build without them.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support hierarchy_markers_perf -- --ignored --nocapture`.
use super::*;

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

/// Up to a minute of wall time: the probe also runs on a loaded machine.
fn wait(cx: &mut TestAppContext, f: &Fixture, done: impl Fn(&ReaderView) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !f.view.read_with(cx, |v, _| done(v)) {
        assert!(std::time::Instant::now() < until, "did not settle");
        cx.run_until_parked();
        f.view.update(cx, |v, cx| v.poll(cx));
        std::thread::sleep(std::time::Duration::from_micros(200));
    }
}

/// Three 3,002-line classes, `Sub < Big < Base`, each defining the same 1,000 methods.
pub(crate) fn hierarchy_fixture(root: &std::path::Path) {
    std::fs::create_dir_all(root.join("lib")).unwrap();
    let methods: String = (0..1000).map(|i| format!("  def m{i}\n    {i}\n  end\n")).collect();
    for (file, head) in [("base.rb", "class Base"), ("big.rb", "class Big < Base"), ("sub.rb", "class Sub < Big")] {
        std::fs::write(root.join("lib").join(file), format!("{head}\n{methods}end\n")).unwrap();
    }
}

#[gpui::test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn hierarchy_markers_perf(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("proj");
    hierarchy_fixture(&root);
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    wait(cx, &f, |v| scanned(v) && v.session().state().index_coverage().complete() && v.session().state().index_coverage().indexed >= 3);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    let started = std::time::Instant::now();
    f.view.update(&mut v, |r, cx| r.open(root.join("lib/big.rb"), cx));
    wait(cx, &f, |r| active_is("big.rb")(r));
    draw(&mut v);
    let first_ms = started.elapsed().as_secs_f64() * 1e3;
    wait(cx, &f, |r| r.session().state().highlights().is_some());
    for _ in 0..30 { draw(&mut v); }
    let mut samples = Vec::with_capacity(600);
    for k in 0..600usize {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Scroll(k * 37 % 2950), cx));
        let start = std::time::Instant::now();
        draw(&mut v);
        samples.push(start.elapsed().as_secs_f64() * 1e6);
    }
    let n = samples.len();
    let mean = samples.iter().sum::<f64>() / n as f64;
    let (median, p95) = (percentile(&mut samples, 0.5), percentile(&mut samples, 0.95));
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{{\"probe\":\"hierarchy_markers_perf\",\"workload\":\"lib/big.rb\",\"first_draw_ms\":{first_ms:.2},\"draws\":{n},\"mean_us\":{mean:.1},\"median_us\":{median:.1},\"p95_us\":{p95:.1}}}");
    }
}
