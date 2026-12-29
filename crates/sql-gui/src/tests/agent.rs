//! The agents' panel beside the editor and its results: its place, the keys it keeps, and the pointer.
use super::*;
use code_core::{session::CommandId, terminal::Panel};

fn with_claude(dir: &Path, dark: bool) -> Config {
    let mut c = config(dir, dark);
    let (runtime, program) = (dir.join("run"), dir.join("claude"));
    std::fs::create_dir_all(&runtime).unwrap();
    // It repeats what it is told.
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    c.claude = Some((runtime.canonicalize().unwrap(), program));
    c
}

fn run(f: &mut Fixture, id: CommandId) {
    f.window.update(&mut f.v, |w, window, cx| w.editor.update(cx, |v, cx| v.run(id, window, cx))).unwrap();
}

fn agent_text(w: &SqlWindow, cx: &gpui::App) -> String {
    w.session(cx).state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).map(|f| f.cells.iter().map(|c| c.text.as_str()).collect()).unwrap_or_default()
}

fn keys_are_the_agents(w: &SqlWindow, cx: &gpui::App) -> bool { w.sql.area() == Area::Editor && w.session(cx).state().terminal().focused() }

#[gpui::test]
fn an_agent_stands_beside_the_editor_and_its_results_and_keeps_its_keys(cx: &mut TestAppContext) {
    let mut f = made(cx, Some(NUMBERS), None, with_claude);
    f.v.simulate_resize(size(px(1400.0), px(800.0)));
    console(&mut f, "select x from t;", 3);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some());
    let all = f.v.debug_bounds("pane").unwrap();
    assert_eq!(all.left(), px(0.0));

    run(&mut f, CommandId::StartClaudeCode);
    settle(&mut f, |w, cx| w.session(cx).state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    draw(&mut f.v);
    let agent = read(&mut f, |w, cx| w.editor.read(cx).agent_panel_for_test()).unwrap().0;
    let (pane, status, run_button) = (f.v.debug_bounds("pane").unwrap(), f.v.debug_bounds("panel-switch").unwrap(), f.v.debug_bounds("Run").unwrap());
    // At the left, with the whole height; the results and the run buttons share what it leaves.
    assert!(agent.left() == px(0.0) && agent.bottom() >= status.top() - px(4.0) && agent.top() < px(60.0), "{agent:?} {status:?}");
    assert_eq!((pane.left(), pane.right(), pane.bottom()), (agent.right(), all.right(), all.bottom()));
    assert!(run_button.left() > agent.right() && run_button.right() <= pane.right(), "{run_button:?}");

    // Its keys: the run key goes to the agent, Lenz SQL's own function keys do not.
    assert!(read(&mut f, keys_are_the_agents));
    let before = read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().id);
    f.v.simulate_input("how much");
    settle(&mut f, |w, cx| agent_text(w, cx).contains("how much"));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().id), before);
    f.v.simulate_keystrokes("f6");
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Results);
    f.v.simulate_keystrokes("f6");
    assert!(read(&mut f, keys_are_the_agents));

    // The pointer: a click in the results is theirs, one in the lower half of the agent's panel the agent's.
    // Its first value, under the tabs and the header row.
    f.v.simulate_click(pane.origin + gpui::point(px(70.0), px(75.0)), Modifiers::none());
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Results);
    f.v.simulate_click(gpui::point(agent.center().x, pane.center().y), Modifiers::none());
    f.v.simulate_input("more");
    settle(&mut f, |w, cx| agent_text(w, cx).contains("more"));
    assert!(read(&mut f, keys_are_the_agents));

    // The status bar says which connections it reaches; a click opens the list, where one can be taken away and added.
    let says = |f: &mut Fixture| read(f, |w, cx| w.sql.agent_connections(w.session(cx)).unwrap());
    settle(&mut f, |w, cx| w.sql.agent_connections(w.session(cx)).is_some());
    assert_eq!(says(&mut f), "Agent: Numbers");
    click(&mut f, "status-agent");
    draw(&mut f.v);
    f.v.simulate_keystrokes("space");
    assert_eq!(says(&mut f), "Agent: no connection");
    draw(&mut f.v);
    f.v.simulate_keystrokes("space escape");
    assert!(says(&mut f) == "Agent: Numbers" && dialog(&mut f).is_none());

    // In a narrow window it takes the editor's place while it has the keys; every size draws.
    for (w, h) in [(420.0, 300.0), (240.0, 160.0), (80.0, 40.0), (1400.0, 800.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        let shown = f.v.debug_bounds("pane").unwrap();
        assert!(shown.left() >= px(0.0) && shown.right() <= px(w.max(1.0)), "{shown:?} at {w}");
    }
    // Hidden, the rest has the whole width again.
    run(&mut f, CommandId::ShowAgentPanel);
    draw(&mut f.v);
    assert_eq!(f.v.debug_bounds("pane").unwrap(), all);
}

/// An agent's call, which goes on while the window is driven.
fn calls(f: &mut Fixture, tool: &'static str, given: serde_json::Value) -> std::thread::JoinHandle<(String, bool)> {
    use lenz_agent::companion::stand_in::{self, Claude};
    let env = read(f, |w, cx| w.session(cx).claude_env_for_test());
    std::thread::spawn(move || {
        let claude = Claude::start(&env, 1).unwrap();
        let (port, token) = claude.address();
        stand_in::tool(port, &token, tool, &given).unwrap()
    })
}

#[gpui::test]
fn an_answer_comes_to_the_front_beside_the_agent_and_waits_in_the_status_bar_elsewhere(cx: &mut TestAppContext) {
    let mut f = made(cx, Some(NUMBERS), None, with_claude);
    f.v.simulate_resize(size(px(1400.0), px(800.0)));
    console(&mut f, "select x from t;", 3);
    let given = |title: &str| serde_json::json!({ "title": title, "sql": "select x, x * 2 as y from t", "assumptions": ["Every row counts"], "chart": { "kind": "bar", "x": "x", "y": ["y"] } });
    let text = |w: &SqlWindow, cx: &gpui::App| { let s = w.session(cx).state(); s.active().and_then(|t| s.view(t.id())).and_then(|v| { let snap = v.snapshot(); snap.copy_range(0..snap.len_bytes()) }).unwrap_or_default() };
    let call = calls(&mut f, "show_result", given("Doubles"));
    settle(&mut f, |w, _| w.sql.answer_waiting().is_some() && call.is_finished());
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("opens it from the status bar"), "{said}");
    assert!(read(&mut f, text).starts_with("select x") && f.v.debug_bounds("answer").is_none());
    click(&mut f, "status-answer");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).is_some_and(|s| s.plot.is_some()));
    assert!(read(&mut f, text).starts_with("-- chart: Doubles\n-- bar, x x, y y\n-- Assumes: Every row counts\n") && read(&mut f, |w, _| w.sql.area()) == Area::Results);
    assert!(f.v.debug_bounds("status-answer").is_none());
    assert_eq!(read(&mut f, |w, cx| w.session(cx).state().top_line()), 0, "the block is in view");
    // The chart stands under the answer's line.
    let (answer, pane) = (f.v.debug_bounds("answer").unwrap(), f.v.debug_bounds("pane").unwrap());
    assert!(answer.left() >= pane.left() && answer.right() <= pane.right() && answer.top() > pane.top(), "{answer:?} {pane:?}");
    click(&mut f, "answer");
    assert!(read(&mut f, |w, _| matches!(w.sql.dialog(), Some(Dialog::Pages { pages, .. }) if pages[0].text.contains("• Every row counts"))));
    f.v.simulate_keystrokes("escape");
    // As a table, its last row is above the pane's edge with the line there too.
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::ShowTable, window, cx)).unwrap();
    for (w, h) in [(420.0, 300.0), (240.0, 160.0), (80.0, 40.0), (1400.0, 800.0)] { f.v.simulate_resize(size(px(w), px(h))); draw(&mut f.v); }

    // Alt+Shift+A attaches the selected value; a click in the status bar takes it back.
    let env = read(&mut f, |w, cx| w.session(cx).claude_env_for_test());
    let claude = std::thread::spawn(move || lenz_agent::companion::stand_in::Claude::start(&env, 1).unwrap());
    settle(&mut f, |w, cx| claude.is_finished() && w.session(cx).agent_connected());
    let claude = claude.join().unwrap();
    f.window.update(&mut f.v, |w, window, cx| { if w.sql.area() != Area::Results { w.command(Command::SwitchArea, window, cx) } }).unwrap();
    f.v.simulate_keystrokes("alt-shift-a");
    assert_eq!(read(&mut f, |w, _| w.sql.agent_about()).as_deref(), Some("About: 1 value of ✻ Doubles ×"));
    for (w, h) in [(420.0, 300.0), (240.0, 160.0), (80.0, 40.0), (1400.0, 800.0)] { f.v.simulate_resize(size(px(w), px(h))); draw(&mut f.v); }
    click(&mut f, "status-about");
    draw(&mut f.v);
    assert!(read(&mut f, |w, _| w.sql.agent_about()).is_none() && f.v.debug_bounds("status-about").is_none());
    drop(claude);

    // In the agent's panel it comes by itself, and the keys stay the agent's.
    run(&mut f, CommandId::StartClaudeCode);
    settle(&mut f, |w, cx| keys_are_the_agents(w, cx) && w.session(cx).state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    let call = calls(&mut f, "show_result", given("Again"));
    settle(&mut f, |w, cx| call.is_finished() && text(w, cx).contains("-- chart: Again\n"));
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("The user sees “Again” now"), "{said}");
    assert!(read(&mut f, keys_are_the_agents) && read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().statements.len()) == 2);
    f.v.simulate_input("more");
    settle(&mut f, |w, cx| agent_text(w, cx).contains("more"));
}

#[gpui::test]
fn an_agents_dashboard_waits_in_the_status_bar_and_comes_to_the_front_beside_the_agent(cx: &mut TestAppContext) {
    let mut f = made(cx, Some(NUMBERS), None, with_claude);
    f.v.simulate_resize(size(px(1400.0), px(800.0)));
    console(&mut f, "select x from t;", 3);
    for title in ["One", "Two"] {
        let call = calls(&mut f, "save_chart", serde_json::json!({ "title": title, "sql": "select x, x * 2 as y from t", "chart": { "kind": "bar", "x": "x", "y": ["y"] } }));
        settle(&mut f, |_, _| call.is_finished());
        let (said, refused) = call.join().unwrap();
        assert!(!refused && said.contains(&format!("/charts/{title}`")), "{said}");
    }
    let page = |titles: &[&str]| serde_json::json!({ "title": "Numbers", "charts": titles.iter().map(|t| serde_json::json!({ "chart": format!("Numbers/charts/{t}") })).collect::<Vec<_>>() });
    let cells = |n: usize| move |w: &SqlWindow, cx: &gpui::App| w.sql.board(w.session(cx)).is_some_and(|b| b.cells.len() == n && b.cells.iter().all(|c| c.shown.is_some()));
    let call = calls(&mut f, "save_dashboard", page(&["One"]));
    settle(&mut f, |w, _| w.sql.answer_waiting().is_some() && call.is_finished());
    assert!(!call.join().unwrap().1);
    draw(&mut f.v);
    click(&mut f, "status-answer");
    settle(&mut f, cells(1));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("status-answer").is_none() && read(&mut f, |w, _| w.page.tiles.iter().any(|t| t.tile == 0)));
    // With the keys in the agent's panel it comes by itself, and they stay there.
    run(&mut f, CommandId::StartClaudeCode);
    settle(&mut f, |w, cx| keys_are_the_agents(w, cx) && w.session(cx).state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    let call = calls(&mut f, "save_dashboard", page(&["One", "Two"]));
    settle(&mut f, |w, cx| call.is_finished() && cells(2)(w, cx));
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("The user sees it now"), "{said}");
    assert!(read(&mut f, keys_are_the_agents));
}
