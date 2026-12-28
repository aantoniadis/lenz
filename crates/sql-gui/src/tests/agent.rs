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
