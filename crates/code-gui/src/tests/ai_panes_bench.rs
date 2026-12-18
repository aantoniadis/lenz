//! Frame cost of the Agent's panes: the window drawn with none of them, with the chat pane and a long conversation,
//! and then with a Lineage (its cards, its Replay), a Sketch and a Compare in the text's place in turn.
//! Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support ai_panes_perf -- --ignored --nocapture`.
use super::*;
use code_core::agent::sketch::{Case, Status};
use code_core::session::lineage_demo::{answer as lineage, CART};
use code_core::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use code_core::session::{AgentsPaths, LineageCommand, ScriptedAgent, SketchCommand, TestAgentsHost};
use code_core::agent::lineage::Step;

fn scripted(answers: Vec<String>) -> std::sync::Arc<ScriptedAgent> { std::sync::Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// Median and p95 of 300 draws of the window as it stands, in milliseconds.
fn frames(v: &mut VisualTestContext) -> (f64, f64) {
    let mut ms: Vec<f64> = (0..300).map(|_| {
        let started = std::time::Instant::now();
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
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_chat_env(scripted(vec![answer]));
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

    // A Lineage in its tab: the cards, then Replay at its last step.
    open_at(cx, &f, &mut v, "cart.rb", 4, 14);
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.steps() == 4));
    draw(&mut v);
    let lineage_layout = each_us(|| { f.view.update(&mut v, |r, _| { std::hint::black_box(r.lineage_layout()); }); });
    let diagram = frames(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Lineage(LineageCommand::ToggleReplay), cx));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Lineage(LineageCommand::Step(Step::Last)), cx));
    settle(cx, &f, |r| r.session().state().loading().is_none());
    draw(&mut v);
    let replay = frames(&mut v);
    open_at(cx, &f, &mut v, "shipping.rb", 3, 5);

    // A Sketch in its tab, then a Compare.
    let case = |value: &str| Case { subject: "speed".into(), value: value.into() };
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Ask { case: case(":express"), compare: false }), cx));
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs.first().is_some_and(|r| r.status == Status::Done)));
    draw(&mut v);
    let layout = each_us(|| { f.view.update(&mut v, |r, _| { std::hint::black_box(r.sketch_layout()); }); });
    let sketch = frames(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Ask { case: case(":pickup"), compare: true }), cx));
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| s.runs.len() == 2 && s.runs.iter().all(|r| r.status == Status::Done) && s.comparison.is_some()));
    draw(&mut v);
    let compare = frames(&mut v);
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", serde_json::json!({
            "schema": 3, "probe": "gui_ai_panes", "window": "1440x900", "draws": 300,
            "bare_frame_ms": [bare.0, bare.1], "chat_frame_ms": [chat.0, chat.1],
            "diagram_frame_ms": [diagram.0, diagram.1], "replay_frame_ms": [replay.0, replay.1], "lineage_layout_us": lineage_layout,
            "sketch_frame_ms": [sketch.0, sketch.1], "compare_frame_ms": [compare.0, compare.1], "sketch_layout_us": layout,
        }));
    }
}
