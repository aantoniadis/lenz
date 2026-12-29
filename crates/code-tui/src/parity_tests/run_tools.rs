//! The same keys choose the same versions and test runners for the same projects, and write the same settings.
use super::*;
use crate::app::tests::run_tools::{JS, shop};
use code_core::session::DialogCommand;

/// The *Tools* row in use, what its fields show, the open list, and whether that still waits for versions.
type Shown = (String, Vec<(&'static str, String, String)>, Vec<(String, String)>, bool);

fn shown(s: &State) -> Option<Shown> {
    let d = s.run_dialog()?;
    let row = d.tree().into_iter().find(|r| r.tool.is_some() && r.tool == d.tool())?.label;
    let list = d.picker.iter().flat_map(|p| p.shown()).map(|o| (o.label, o.note)).collect();
    Some((row, d.fields().into_iter().map(|f| (f.label, f.value, f.placeholder.into_owned())).collect(), list, d.picker.as_ref().is_some_and(|p| p.waiting)))
}

#[gpui::test]
fn the_same_keys_choose_the_same_tools_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let configs = ["gui", "tui"].map(|name| config(&home.join(name)));
    let files = configs.each_ref().map(|c| c.providers.clone());
    let root = files.each_ref().map(|providers| shop(&home, providers))[0].clone();
    std::fs::write(root.join("package.json"), r#"{"devDependencies": {"vitest": "5"}}"#).unwrap();
    let [for_gui, for_tui] = configs;
    let gui = cx.new(|cx| ReaderView::new(Session::new(for_gui), Some(root.clone()), cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(for_tui, Some(root.clone()));
    gui.update(&mut visual, |v, _| v.session_mut_for_tests().set_home_for_test(home.clone()));
    tui.session.set_home_for_test(home.clone());
    let deadline = Instant::now() + Duration::from_secs(20);
    // Until the inner project is found, which the row's chevron says.
    let found = |s: &State| s.run_dialog().is_some_and(|d| d.tree().iter().any(|r| r.open.is_some()));
    loop {
        for command in [DialogCommand::Press(code_core::session::DialogButton::Cancel), DialogCommand::Open(None)] {
            gui.update(&mut visual, |v, cx| { v.poll(cx); v.dispatch_for_test(Command::RunDialog(command.clone()), cx) });
            while let Ok(done) = tui.session.completions().try_recv() { tui.apply(done); }
            tui.dispatch(Command::RunDialog(command));
        }
        if gui.read_with(&visual, |v, _| found(v.session().state())) && found(tui.session.state()) { break }
        assert!(Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    // From the last configuration to the project: a version for it, a runner and what that begins with; then Automatic for
    // the one inside it.
    let mut steps = vec![
        ("shift-tab", KeyCode::BackTab, JS, false), ("down", KeyCode::Down, JS, false), ("down", KeyCode::Down, JS, false), ("tab", KeyCode::Tab, JS, false), ("enter", KeyCode::Enter, JS, true), ("down", KeyCode::Down, JS, true), ("enter", KeyCode::Enter, JS, false),
        ("tab", KeyCode::Tab, JS, false), ("space", KeyCode::Char(' '), JS, true), ("down", KeyCode::Down, JS, true), ("down", KeyCode::Down, JS, true), ("enter", KeyCode::Enter, JS, false), ("tab", KeyCode::Tab, JS, false),
    ];
    for (keys, c) in [("n", 'n'), ("p", 'p'), ("x", 'x'), ("space", ' '), ("j", 'j')] { steps.push((keys, KeyCode::Char(c), JS, false)); }
    for _ in 0..3 { steps.push(("shift-tab", KeyCode::BackTab, JS, false)); }
    steps.extend([
        ("right", KeyCode::Right, JS, false), ("down", KeyCode::Down, "web", false), ("tab", KeyCode::Tab, "web", false), ("space", KeyCode::Char(' '), "web", true), ("down", KeyCode::Down, "web", true), ("enter", KeyCode::Enter, "web", false),
    ]);
    for (i, (keys, code, row, list)) in steps.into_iter().enumerate() {
        visual.simulate_keystrokes(keys);
        tui.handle(Event::Key(KeyEvent::new(code, if code == KeyCode::BackTab { KeyModifiers::SHIFT } else { KeyModifiers::NONE })));
        while gui.read_with(&visual, |v, _| shown(v.session().state()).is_some_and(|s| s.3)) || shown(tui.session.state()).is_some_and(|s| s.3) {
            gui.update(&mut visual, |v, cx| v.poll(cx));
            while let Ok(done) = tui.session.completions().try_recv() { tui.apply(done); }
            assert!(Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        visual.update(|w, cx| { let _ = w.draw(cx); });
        terminal.draw(|f| tui.draw(f)).unwrap();
        let state = shown(tui.session.state());
        assert_eq!(state, gui.read_with(&visual, |v, _| shown(v.session().state())), "after {keys}");
        // The first keys leave the configuration's fields, and pass the one that was found.
        if i > 1 { assert_eq!(state.map(|s| (s.0, !s.2.is_empty())), Some((row.to_owned(), list)), "after {keys}"); }
    }
    visual.simulate_keystrokes("shift-tab enter");
    for code in [KeyCode::BackTab, KeyCode::Enter] { tui.handle(Event::Key(KeyEvent::new(code, if code == KeyCode::BackTab { KeyModifiers::SHIFT } else { KeyModifiers::NONE }))); }
    let [of_gui, of_tui] = files.map(|f| serde_json::from_slice::<serde_json::Value>(&std::fs::read(f).unwrap()).unwrap()["tools"].clone());
    assert_eq!(of_gui, of_tui);
    let node = home.join(".nvm/versions/node/v24.2.0");
    assert_eq!(of_tui, serde_json::json!({ root.to_str().unwrap(): { "javascript": { "environment": node, "runner": "jest", "starts_with": { "jest": "npx j" } } }, root.join("web").to_str().unwrap(): { "javascript": { "environment": "automatic" } } }));
}
