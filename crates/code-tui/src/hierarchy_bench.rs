//! Terminal draw cost while scrolling a large Ruby class whose every method overrides one and is overridden (a ↑ and a ↓
//! on each), after the symbol index has read the project, and the first draw after opening it. It uses no marker API,
//! so the same probe measures a build without them.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-tui hierarchy_markers_tui_perf -- --ignored --nocapture`.
use crate::app::App;
use code_core::session::{Command, Config};
use lenz_content::theme::{ThemeOverrides, ThemePaths};
use std::{sync::Arc, time::{Duration, Instant}};

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

#[test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn hierarchy_markers_tui_perf() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("proj");
    std::fs::create_dir_all(root.join("lib")).unwrap();
    let methods: String = (0..1000).map(|i| format!("  def m{i}\n    {i}\n  end\n")).collect();
    for (file, head) in [("base.rb", "class Base"), ("big.rb", "class Big < Base"), ("sub.rb", "class Sub < Big")] {
        std::fs::write(root.join("lib").join(file), format!("{head}\n{methods}end\n")).unwrap();
    }
    let config = Config {
        themes: ThemePaths::under(&dir.path().join("config"), &dir.path().join("state"), "lenz-code"),
        recent: dir.path().join("state/recent.json"),
        settings: dir.path().join("config/settings.json"),
        providers: dir.path().join("config/providers.json"),
        cache: dir.path().join("cache"),
        idle: Duration::ZERO,
        clock: Arc::new(Instant::now),
        overrides: ThemeOverrides::default(),
        dark: true,
    };
    let mut app = App::new(config, None);
    let settle = |app: &mut App, done: &dyn Fn(&App) -> bool| {
        let until = Instant::now() + Duration::from_secs(60);
        while !done(app) {
            assert!(Instant::now() < until, "did not settle");
            match app.session.completions().try_recv() {
                Ok(c) => { app.apply(c); }
                Err(_) => std::thread::sleep(Duration::from_micros(200)),
            }
        }
    };
    app.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut app, &|a| { let c = a.session.state().index_coverage(); c.complete() && c.indexed >= 3 });
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 48)).unwrap();
    let started = Instant::now();
    app.dispatch(Command::OpenRetained(root.join("lib/big.rb")));
    settle(&mut app, &|a| a.session.state().active().is_some_and(|t| t.loaded() && t.source().ends_with("lib/big.rb")));
    terminal.draw(|f| app.draw(f)).unwrap();
    let first_ms = started.elapsed().as_secs_f64() * 1e3;
    settle(&mut app, &|a| a.session.state().highlights().is_some());
    for _ in 0..30 { terminal.draw(|f| app.draw(f)).unwrap(); }
    let mut samples = Vec::with_capacity(600);
    for k in 0..600usize {
        app.dispatch(Command::Scroll(k * 37 % 2950));
        let start = Instant::now();
        terminal.draw(|f| app.draw(f)).unwrap();
        samples.push(start.elapsed().as_secs_f64() * 1e6);
        while let Ok(c) = app.session.completions().try_recv() { app.apply(c); }
    }
    let n = samples.len();
    let mean = samples.iter().sum::<f64>() / n as f64;
    let (median, p95) = (percentile(&mut samples, 0.5), percentile(&mut samples, 0.95));
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{{\"probe\":\"hierarchy_markers_tui_perf\",\"workload\":\"lib/big.rb\",\"first_draw_ms\":{first_ms:.2},\"draws\":{n},\"mean_us\":{mean:.1},\"median_us\":{median:.1},\"p95_us\":{p95:.1}}}");
    }
}
