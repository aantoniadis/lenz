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
        // Fixed places: a release build does not know where "chart" is.
        let mut on = 0;
        let mut ms: Vec<f64> = (0..21).map(|n| {
            f.v.simulate_mouse_move(gpui::point(px(300.0 + n as f32 * 11.0), px(860.0)), None, Modifiers::none());
            on += usize::from(read(&mut f, |w, _| w.chart_hover.is_some()));
            let t = std::time::Instant::now();
            draw(&mut f.v);
            t.elapsed().as_secs_f64() * 1e3
        }).collect();
        ms.sort_by(f64::total_cmp);
        let plotted = read(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.plot.as_ref().map(|p| (p.plotted, p.problem))));
        println!("BENCH {:<16} x {x} median {:.2} ms, min {:.2}, max {:.2} {plotted:?}", kind.label(), ms[10], ms[0], ms[20]);
        println!("      pointed at a place in {on} of 21");
    }
}

/// Each kind and the column across it: every row's own place, or one of 12.
const KINDS: [(Kind, usize); 16] = [(Kind::Line, 0), (Kind::Scatter, 0), (Kind::Bar, 0), (Kind::Histogram, 0), (Kind::Bar, 2), (Kind::HorizontalBar, 0), (Kind::HorizontalBar, 2),
    (Kind::Area, 0), (Kind::BarLine, 2), (Kind::Pie, 2), (Kind::Donut, 2), (Kind::Heatmap, 2), (Kind::Number, 0), (Kind::Pie, 0), (Kind::Pivot, 0), (Kind::Pivot, 2)];

/// A dashboard of 20 charts of 10,000 rows each: read, then painted as the pointer moves over a chart, a bar is picked and
/// the page scrolls.
#[gpui::test]
#[ignore = "a benchmark"]
fn dashboard_bench(cx: &mut TestAppContext) {
    let lines = ["area, x day by month, y sum v, series few, stacked", "line, x day by day, y sum v", "horizontal bar, x few, y sum v", "bar, x day by week, y sum v, series few, stacked", "scatter, x day, y v"];
    dashboard_of("mixed", &lines, cx);
    if std::env::var_os("KINDS").is_some() { for line in lines.iter().chain(&["pivot table, rows day, by month, columns few, y sum v, shaded"]) { dashboard_of(&line[..line.find(',').unwrap()], &[line], cx); } }
}

fn dashboard_of(kinds: &str, lines: &[&str], cx: &mut TestAppContext) {
    use sql_core::dash::Dash;
    let mut f = fixture(cx, Some(SALES));
    let own = f._dir.path().join("data/lenz-sql");
    std::fs::create_dir_all(own.join("consoles/Numbers/charts")).unwrap();
    std::fs::create_dir_all(own.join("dashboards")).unwrap();
    let mut page = String::from("[lenz-dashboard]\ntitle = \"Large\"\n");
    for i in 0..20 {
        let sql = format!("-- chart: C{i}\n-- {}\nwith recursive n(i) as (select 0 union all select i + 1 from n where i < 9999) select date('2025-01-01', '+' || (i % 700) || ' days') as day, (i * 7919 + {i}) % 1000 as v, 'k' || (i % 6) as few from n;\n", lines[i % lines.len()]);
        std::fs::write(own.join(format!("consoles/Numbers/charts/c{i}.sql")), sql).unwrap();
        page += &format!("\n[[chart]]\nfile = \"../consoles/Numbers/charts/c{i}.sql\"\nheight = 8\n");
    }
    let file = own.join("dashboards/Large.toml");
    std::fs::write(&file, page).unwrap();
    let t = std::time::Instant::now();
    editor(&mut f, Code::Open(file));
    settle(&mut f, |w, cx| w.sql.board(w.session(cx)).is_some_and(|b| b.cells.len() == 20 && b.cells.iter().all(|c| c.shown.is_some() && !c.reading)));
    println!("BENCH dashboard of {kinds}, read 20 charts {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    for (what, tall) in [("window of 1440 x 900", 900.0), ("all 20 in view", 3200.0)] {
        f.v.simulate_resize(size(px(1440.0), px(tall)));
        draw(&mut f.v);
        let seen = read(&mut f, |w, _| w.page.tiles.len());
        let mut time = |name: &str, act: &mut dyn FnMut(&mut Fixture, usize)| {
            let mut ms: Vec<f64> = (0..41).map(|n| { let t = std::time::Instant::now(); act(&mut f, n); draw(&mut f.v); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH dashboard of {kinds}, {what} ({seen} painted), {name:<8} median {:.2} ms, p95 {:.2}, max {:.2}", ms[20], ms[38], ms[40]);
        };
        time("point", &mut |f, n| f.v.simulate_mouse_move(gpui::point(px(150.0 + n as f32 * 11.0), px(170.0)), None, Modifiers::none()));
        time("pick", &mut |f, n| f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(Dash::PickSeries { tile: 0, series: n % 6, add: false }), window, cx)).unwrap());
        f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(Dash::ClearPicks), window, cx)).ok();
        let mut time = |name: &str, act: &mut dyn FnMut(&mut Fixture, usize)| {
            let mut ms: Vec<f64> = (0..41).map(|n| { let t = std::time::Instant::now(); act(&mut f, n); draw(&mut f.v); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH dashboard of {kinds}, {what} ({seen} painted), {name:<8} median {:.2} ms, p95 {:.2}, max {:.2}", ms[20], ms[38], ms[40]);
        };
        time("scroll", &mut |f, n| f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(Dash::Scroll(n as u16)), window, cx)).unwrap());
    }
}
