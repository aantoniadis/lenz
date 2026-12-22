//! Ruby test runs through both adapters' real menus: the same runner arguments, marks and results.
use super::*;
use std::path::PathBuf;

const SPEC: &str = "RSpec.describe \"Api\" do\n  it \"matches\" do\n    expect(1).to eq 2\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A stand-in `bin/rspec` that records its arguments and writes what Lenz's reporter would.
fn fake_rspec(root: &Path) {
    let file = root.join("spec/api_spec.rb");
    let report = [
        r#"{"event":"start","framework":"rspec"}"#.to_owned(),
        format!(r#"{{"event":"example","file":"{}","line":2,"name":"Api matches","status":"failed","message":"expected: 2\n     got: 1"}}"#, file.display()),
        format!(r#"{{"event":"example","file":"{}","line":6,"name":"Api passes","status":"passed"}}"#, file.display()),
        r#"{"event":"finish","examples":2,"failures":1}"#.to_owned(),
    ];
    code_core::test_run::fake_rspec(root, &report, false, "");
}

fn marks(s: &Session) -> Vec<(usize, char, bool)> {
    let Some(tab) = s.state().active() else { return Vec::new() };
    s.state().test_controls(tab.id(), 0..100).iter().map(|c| (c.line, c.mark.glyph(), c.stale)).collect()
}

fn args(root: &Path) -> String {
    std::fs::read_to_string(root.join("args")).unwrap_or_default()
}

#[gpui::test]
fn test_runs_from_the_run_menu_match_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let make = |side: &str| -> (Config, PathBuf) {
        let root = dir.path().join(side).join("project");
        std::fs::create_dir_all(root.join("spec")).unwrap();
        std::fs::write(root.join("Gemfile"), "\n").unwrap();
        std::fs::write(root.join("spec/api_spec.rb"), SPEC).unwrap();
        fake_rspec(&root);
        (config(&dir.path().join(side).join("private")), root)
    };
    let ((gc, groot), (tc, troot)) = (make("gui"), make("tui"));
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("spec/api_spec.rb")), cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(700.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(tc, Some(troot.clone()));
    tui.dispatch(Command::OpenRetained(troot.join("spec/api_spec.rb")));
    tui.focus = crate::app::Focus::Text;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 32)).unwrap();
    let settle = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, done: &dyn Fn(&Session) -> bool| {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            gui.update(visual, |v, cx| v.poll(cx));
            while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
            visual.update(|w, cx| { let _ = w.draw(cx); });
            terminal.draw(|f| tui.draw(f)).unwrap();
            if gui.read_with(visual, |v, _| done(v.session())) && done(&tui.session) { break; }
            assert!(Instant::now() < until, "GUI {:?}; TUI {:?}", gui.read_with(visual, |v, _| v.session().state().notices()), tui.session.state().notices());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let same = |visual: &VisualTestContext, tui: &App| {
        assert_eq!(gui.read_with(visual, |v, _| marks(v.session())), marks(&tui.session));
        assert_eq!(args(&groot), args(&troot));
    };
    settle(&mut visual, &mut tui, &mut terminal, &|s| marks(s).len() == 3);
    same(&visual, &tui);
    assert_eq!(marks(&tui.session), [(0, '▶', false), (1, '▶', false), (5, '▶', false)]);

    // Run Tests in File through each adapter's application menu, with the same keys.
    visual.simulate_click(gpui::point(gpui::px(12.0), gpui::px(10.0)), gpui::Modifiers::default());
    let button = tui.layout.app_menu;
    tui.handle(Event::Mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), column: button.x + 1, row: button.y, modifiers: KeyModifiers::NONE }));
    for row in menu_path(&tui.session, CommandId::RunTestsInFile) {
        visual.simulate_keystrokes(&format!("home {}enter", "down ".repeat(row)));
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE)));
        for _ in 0..row { tui.handle(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))); }
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    }
    settle(&mut visual, &mut tui, &mut terminal, &|s| !s.state().test_results().running() && marks(s).iter().all(|m| m.1 != '▶' && m.1 != '●'));
    same(&visual, &tui);
    assert_eq!(args(&troot), "spec/api_spec.rb\n");
    assert_eq!(marks(&tui.session), [(0, '✗', false), (1, '✗', false), (5, '✓', false)]);

    // Rerun Failed (menu) runs exactly the failure in both.
    for root in [&groot, &troot] { std::fs::remove_file(root.join("args")).unwrap(); }
    gui.update(&mut visual, |v, cx| v.dispatch_for_test(Command::RerunTests { failed: true }, cx));
    tui.run(CommandId::RerunFailedTests);
    settle(&mut visual, &mut tui, &mut terminal, &|s| !s.state().test_results().running() && marks(s)[1].1 != '●');
    same(&visual, &tui);
    assert_eq!(args(&troot), "spec/api_spec.rb:2\n");

    // The Test Results list holds the same rows in both.
    gui.update(&mut visual, |v, cx| v.dispatch_for_test(Command::ShowTestResults, cx));
    tui.run(CommandId::ShowTestResults);
    let rows = |s: &Session| s.state().results().map(|r| r.hits().iter().map(|h| h.text.to_string()).collect::<Vec<_>>());
    settle(&mut visual, &mut tui, &mut terminal, &|s| rows(s).is_some());
    assert_eq!(gui.read_with(&visual, |v, _| rows(v.session())), rows(&tui.session));
    assert!(rows(&tui.session).unwrap().iter().any(|t| t.starts_with("✗ Api matches")));
    for (root, original) in [(&groot, SPEC), (&troot, SPEC)] {
        assert_eq!(std::fs::read_to_string(root.join("spec/api_spec.rb")).unwrap(), original, "runs never write the file");
    }
}
