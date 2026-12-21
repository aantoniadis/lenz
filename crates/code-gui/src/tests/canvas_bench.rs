//! Frame cost of a canvas: the window drawn without one, then with one of 15 stops, one at the limits and a map at its limit,
//! still and scrolled; last, the one at the limits as Sheet.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support canvas_perf -- --ignored --nocapture`.
use super::*;
use super::companion::{shows, with_claude};
use code_core::agent::canvas::{CanvasId, Step};
use code_core::session::canvas_demo::{self, CART, ORDERS};
use code_core::session::CanvasCommand;

/// Median and p95 of 300 draws, each with what comes before it, in milliseconds.
fn frames(v: &mut VisualTestContext, mut before: impl FnMut(&mut VisualTestContext, usize)) -> [f64; 2] {
    let mut ms: Vec<f64> = (0..300).map(|n| {
        let started = std::time::Instant::now();
        before(v, n);
        draw(v);
        started.elapsed().as_secs_f64() * 1000.0
    }).collect();
    ms.sort_by(f64::total_cmp);
    [ms[ms.len() / 2], ms[ms.len() * 95 / 100]]
}

#[gpui::test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn canvas_perf(cx: &mut TestAppContext) {
    let (f, _, mut claude) = with_claude(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    draw(&mut v);
    let bare = frames(&mut v, |_, _| {});
    for canvas in [canvas_demo::canvas("usual", "How an item is added", 15, 18), canvas_demo::canvas("most", "All there can be", 120, 240)] { shows(&mut v, &f, &mut claude, &canvas); }
    let mut map = canvas_demo::canvas("map", "A map of all there can be", 40, 80);
    map["canvas"]["shape"] = "map".into();
    map["canvas"]["lines"] = (0..7).map(|n| serde_json::json!({"id": format!("l{n}")})).collect();
    for (n, way) in map["canvas"]["edges"].as_array_mut().unwrap().iter_mut().enumerate() { way["line"] = format!("l{}", n % 7).into(); }
    shows(&mut v, &f, &mut claude, &map);
    // The same with two states, every fourth stop only in the second: on its way back to the first.
    map["id"] = "moving".into();
    map["canvas"]["states"] = serde_json::json!([{"id": "now", "label": "Now"}, {"id": "after", "label": "After"}]);
    for stop in map["canvas"]["nodes"].as_array_mut().unwrap().iter_mut().skip(3).step_by(4) { stop["states"] = vec!["after"].into(); }
    shows(&mut v, &f, &mut claude, &map);
    let show = |v: &mut VisualTestContext, name: &str, stops: usize| {
        f.view.update(v, |r, cx| r.dispatch(Command::ShowCanvas(CanvasId(name.into())), cx));
        draw(v);
        assert_eq!(f.view.read_with(v, |r, _| r.session().state().canvas().map(|c| c.rows())), Some(stops));
        f.view.update(v, |r, cx| r.canvas_layouts(cx)).remove(0).body.center()
    };
    show(&mut v, "usual", 15);
    let started = std::time::Instant::now();
    for _ in 0..1000 { f.view.update(&mut v, |r, cx| { std::hint::black_box(r.canvas_layouts(cx)); }); }
    let layout = started.elapsed().as_secs_f64() * 1000.0;
    let usual = frames(&mut v, |_, _| {});
    let at = show(&mut v, "most", 120);
    let most = frames(&mut v, |_, _| {});
    let scroll = frames(&mut v, |v, n| v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(if n / 100 % 2 == 0 { -40.0 } else { 40.0 }))), ..Default::default() }));
    // Every stop open, with its code: still, and a step at each draw, which reads the code again.
    let run = |v: &mut VisualTestContext, does: CanvasCommand| f.view.update(v, |r, cx| r.dispatch(Command::Canvas(does), cx));
    run(&mut v, CanvasCommand::ExpandAll);
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().canvas().is_some_and(|c| c.all_open())));
    let open = frames(&mut v, |_, _| {});
    let step = frames(&mut v, |v, n| run(v, CanvasCommand::Step(if n / 100 % 2 == 0 { Step::Next } else { Step::Back })));
    let at = show(&mut v, "map", 40);
    let map = frames(&mut v, |_, _| {});
    let map_scroll = frames(&mut v, |v, n| { let by = px(if n / 100 % 2 == 0 { -40.0 } else { 40.0 }); v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(by, by)), ..Default::default() }) });
    let map_step = frames(&mut v, |v, n| run(v, CanvasCommand::Step(if n / 100 % 2 == 0 { Step::Next } else { Step::Back })));
    show(&mut v, "moving", 30);
    for _ in 0..2 { run(&mut v, CanvasCommand::NextState); draw(&mut v); }
    // The test's clock stands still, so each draw is the first of the way: the old lines, what goes and what stays.
    let moving = frames(&mut v, |_, _| {});
    assert!(f.view.update(&mut v, |r, cx| r.canvas_layouts(cx)).remove(0).moving.is_some());
    // Sheet: every stop's code, still, scrolled and stepped; the first draw lays it out.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetCanvasSheet(true), cx));
    let at = show(&mut v, "most", 120);
    let started = std::time::Instant::now();
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Canvas(CanvasCommand::Step(Step::Next)), cx));
    draw(&mut v);
    let sheet_first = started.elapsed().as_secs_f64() * 1000.0;
    let sheet = frames(&mut v, |_, _| {});
    let sheet_scroll = frames(&mut v, |v, n| v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(if n / 100 % 2 == 0 { 40.0 } else { -40.0 }))), ..Default::default() }));
    let sheet_step = frames(&mut v, |v, n| run(v, CanvasCommand::Step(if n / 100 % 2 == 0 { Step::Next } else { Step::Back })));
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", serde_json::json!({"schema": 3, "probe": "gui_canvas", "window": "1440x900", "draws": 300, "bare_frame_ms": bare, "canvas_layout_us": layout, "canvas_frame_ms": usual, "canvas_most_frame_ms": most, "canvas_open_frame_ms": open, "canvas_open_step_ms": step, "canvas_scroll_frame_ms": scroll, "canvas_map_frame_ms": map, "canvas_map_scroll_frame_ms": map_scroll, "canvas_map_step_ms": map_step, "canvas_map_moving_frame_ms": moving, "sheet_first_ms": sheet_first, "sheet_frame_ms": sheet, "sheet_scroll_frame_ms": sheet_scroll, "sheet_step_ms": sheet_step}));
    }
}
