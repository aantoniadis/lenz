//! Times frames with a chart in them, without a graphics card: run in release, `-- --ignored --nocapture`.
use super::*;
use sql_core::chart::Kind;

/// Repainting 50,000 rows' chart as the pointer moves over it, in each kind.
#[gpui::test]
#[ignore = "a benchmark"]
fn chart_paint_bench(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SALES));
    console(&mut f, "with recursive n(i) as (select 0 union all select i + 1 from n where i < 49999) select i, i * 7919 % 1000 as v, 'k' || (i % 12) as few from n;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::FetchAll, window, cx)).unwrap();
    settle(&mut f, |_, _| true);
    f.v.simulate_resize(size(px(1400.0), px(1000.0)));
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::ShowChart, window, cx)).unwrap();
    for (kind, x) in KINDS {
        for command in [Command::ChartX(x), Command::ChartKind(kind)] { f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap(); }
        draw(&mut f.v);
        let at = f.v.debug_bounds("chart").unwrap();
        let mut ms: Vec<f64> = (0..21).map(|n| {
            f.v.simulate_mouse_move(at.origin + gpui::point(at.size.width * (0.2 + n as f32 * 0.02), at.size.height * 0.5), None, Modifiers::none());
            let t = std::time::Instant::now();
            draw(&mut f.v);
            t.elapsed().as_secs_f64() * 1e3
        }).collect();
        ms.sort_by(f64::total_cmp);
        let plotted = read(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.plot.as_ref().map(|p| (p.plotted, p.problem))));
        println!("BENCH {:<16} x {x} median {:.2} ms, min {:.2}, max {:.2} {plotted:?}", kind.label(), ms[10], ms[0], ms[20]);
    }
}

/// Each kind and the column across it: every row's own place, or one of 12.
const KINDS: [(Kind, usize); 14] = [(Kind::Line, 0), (Kind::Scatter, 0), (Kind::Bar, 0), (Kind::Histogram, 0), (Kind::Bar, 2), (Kind::HorizontalBar, 0), (Kind::HorizontalBar, 2),
    (Kind::Area, 0), (Kind::BarLine, 2), (Kind::Pie, 2), (Kind::Donut, 2), (Kind::Heatmap, 2), (Kind::Number, 0), (Kind::Pie, 0)];
