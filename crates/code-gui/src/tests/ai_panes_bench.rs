//! Frame cost of the Agent's panes: the window drawn with none of them, with the chat pane and a long conversation,
//! and then with a Lineage, a canvas of 15 stops, one at the limits (still, and scrolled), a Sketch, a Compare and a Sketch
//! of a method of 180 lines (still, and from line to line) in the text's place in turn.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support ai_panes_perf -- --ignored --nocapture`.
use super::*;
use code_core::agent::canvas::{CanvasId, Owner};
use code_core::agent::sketch::{Case, Status};
use code_core::session::canvas_demo;
use code_core::session::lineage_demo::{answer as lineage, CART};
use code_core::session::sketch_demo::{express, pickup, priced, CHECKOUT, GOLD, LOCAL, ORDERS, PRICING, SHIPPING};
use code_core::session::{AgentsPaths, ChatCommand, ScriptedAgent, SketchCommand, TestAgentsHost};

fn scripted(answers: Vec<String>) -> std::sync::Arc<ScriptedAgent> { std::sync::Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// Median and p95 of 300 draws of the window as it stands, in milliseconds.
fn frames(v: &mut VisualTestContext) -> (f64, f64) { frames_after(v, |_, _| {}) }

/// The same, each with what comes before it.
fn frames_after(v: &mut VisualTestContext, mut before: impl FnMut(&mut VisualTestContext, usize)) -> (f64, f64) {
    let mut ms: Vec<f64> = (0..300).map(|n| {
        let started = std::time::Instant::now();
        before(v, n);
        draw(v);
        started.elapsed().as_secs_f64() * 1000.0
    }).collect();
    ms.sort_by(f64::total_cmp);
    (ms[ms.len() / 2], ms[ms.len() * 95 / 100])
}

/// What one of 1000 calls takes, in microseconds.
fn each_us(mut call: impl FnMut()) -> f64 {
    let started = std::time::Instant::now();
    for _ in 0..1000 { call(); }
    started.elapsed().as_secs_f64() * 1000.0
}

/// Shows `name` of the project with the caret at `line` and `column`, once a Lineage or a Sketch can be asked there.
fn open_at(cx: &mut TestAppContext, f: &Fixture, v: &mut VisualTestContext, name: &'static str, line: u32, column: u32) {
    let root = f.dir.path().join("project");
    f.view.update(v, |r, cx| r.dispatch(Command::Open(root.join(name)), cx));
    settle(cx, f, move |r| r.session().state().loading().is_none() && r.session().state().current_source().is_some_and(|d| d.source().ends_with(name)));
    f.view.update(v, |r, cx| r.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line, column: Some(column) }), cx));
    settle(cx, f, |r| r.session.disabled(CommandId::SketchCase).is_none());
}

#[gpui::test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn ai_panes_perf(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    // Both demos' callers: the Lineage's answer names lines of its own, which come first.
    std::fs::write(root.join("orders.rb"), format!("{}{ORDERS}", code_core::session::lineage_demo::ORDERS)).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let answer = serde_json::json!({"answer": "## Why\n\n`cost` adds a **fee** for express.\n\n- one\n- two\n\n```ruby\nfee = 9.0\n```", "cites": [{"file": "shipping.rb", "start": 3, "end": 5}]}).to_string();
    let asked = scripted(vec![answer]);
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_chat_env(asked.clone());
        v.session.set_lineage_env(scripted(vec![lineage()]), None);
        v.session.set_sketch_env(scripted(vec![express(), pickup()]), None);
        v.dispatch(Command::OpenRoot(r.clone()), cx);
    }));
    settle(cx, &f, |v| v.session().state().project().is_some());
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(root.join("shipping.rb")), cx));
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("shipping.rb")));
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 3, column: Some(5) }), cx));
    settle(cx, &f, |v| v.session.disabled(CommandId::SketchCase).is_none());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    draw(&mut v);
    let bare = frames(&mut v);

    // The chat pane with thirty answered questions.
    choose_menu_command(&mut v, &f, CommandId::AiChat);
    draw(&mut v);
    for i in 0..30 {
        v.simulate_input(&format!("Why is the fee added here, question {i}?"));
        v.simulate_keystrokes("enter");
        settle(cx, &f, move |r| r.session().state().chat().is_some_and(|c| c.turns.len() > i && c.running().is_none()));
    }
    draw(&mut v);
    let chat = frames(&mut v);

    // A trace in its tab, as a canvas.
    open_at(cx, &f, &mut v, "cart.rb", 4, 14);
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.steps() == 4));
    draw(&mut v);
    let canvas_layout = each_us(|| { f.view.update(&mut v, |r, cx| { std::hint::black_box(r.canvas_layouts(cx)); }); });
    let trace = frames(&mut v);

    // Canvases the Agent draws: one of a usual size, and the largest there can be, still and while the wheel turns.
    *asked.draws.lock().unwrap() = vec![canvas_demo::canvas("usual", "How an item is added", 15, 18), canvas_demo::canvas("most", "All there can be", 120, 240)];
    let turns = f.view.read_with(&v, |r, _| r.session().state().chat().unwrap().turns.len());
    for command in [ChatCommand::Edit(lenz_content::field_edit::Command::Insert("Draw it".into())), ChatCommand::Send] { f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(command), cx)); }
    settle(cx, &f, move |r| r.session().state().chat().is_some_and(|c| c.turns.len() > turns && c.running().is_none()));
    let show = |v: &mut VisualTestContext, name: &str, stops: usize| {
        let id = CanvasId { owner: Owner::Chat(f.view.read_with(v, |r, _| r.session().state().chat().unwrap().id)), name: name.into() };
        f.view.update(v, |r, cx| r.dispatch(Command::ShowCanvas(id), cx));
        draw(v);
        assert_eq!(f.view.read_with(v, |r, _| r.session().state().canvas().map(|c| c.rows())), Some(stops), "{:?}", asked.replies.lock().unwrap());
        f.view.update(v, |r, cx| r.canvas_layouts(cx)).remove(0).body.center()
    };
    show(&mut v, "usual", 15);
    let canvas = frames(&mut v);
    let at = show(&mut v, "most", 120);
    let most = frames(&mut v);
    let scroll = frames_after(&mut v, |v, n| v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(if n / 100 % 2 == 0 { -40.0 } else { 40.0 }))), ..Default::default() }));
    open_at(cx, &f, &mut v, "shipping.rb", 3, 5);

    // A Sketch in its tab, then a Compare.
    let case = |value: &str| Case { subject: "speed".into(), value: value.into() };
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Ask { case: case(":express"), compare: false }), cx));
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs.first().is_some_and(|r| r.status == Status::Done)));
    draw(&mut v);
    let layout = each_us(|| { f.view.update(&mut v, |r, cx| { std::hint::black_box(r.canvas_layouts(cx)); }); });
    let sketch = frames(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Ask { case: case(":pickup"), compare: true }), cx));
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs.len() == 2 && s.runs.iter().all(|r| r.status == Status::Done) && s.comparison.is_some()));
    draw(&mut v);
    let compare = frames(&mut v);

    // A Sketch of a method as long as real ones, still and while the user goes through its lines: each is laid out anew.
    std::fs::write(f.dir.path().join("project/pricing.ts"), PRICING).unwrap();
    std::fs::write(f.dir.path().join("project/checkout.ts"), CHECKOUT).unwrap();
    open_at(cx, &f, &mut v, "pricing.ts", 12, 5);
    f.view.update(&mut v, |r, cx| {
        r.session.set_sketch_env(scripted(vec![priced(GOLD)]), None);
        r.dispatch(Command::Sketch(SketchCommand::Ask { case: Case { subject: "rule".into(), value: GOLD.into() }, compare: false }), cx);
    });
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs.len() == 1 && s.runs[0].status == Status::Done && s.list().len() == 25));
    draw(&mut v);
    let long = frames(&mut v);
    let step = frames_after(&mut v, |v, n| f.view.update(v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Select { run: 0, line: n % 25 }), cx)));
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", serde_json::json!({
            "schema": 5, "probe": "gui_ai_panes", "window": "1440x900", "draws": 300,
            "bare_frame_ms": [bare.0, bare.1], "chat_frame_ms": [chat.0, chat.1],
            "trace_frame_ms": [trace.0, trace.1], "canvas_layout_us": canvas_layout,
            "canvas_frame_ms": [canvas.0, canvas.1], "canvas_most_frame_ms": [most.0, most.1], "canvas_scroll_frame_ms": [scroll.0, scroll.1],
            "sketch_frame_ms": [sketch.0, sketch.1], "compare_frame_ms": [compare.0, compare.1], "sketch_layout_us": layout,
            "long_sketch_frame_ms": [long.0, long.1], "long_sketch_step_frame_ms": [step.0, step.1],
        }));
    }
}
