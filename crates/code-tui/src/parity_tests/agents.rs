//! AI Agents… replayed with the same keys in both adapters: the application menu opens the core's dialog, the same
//! form is filled in, and both write the same `agents.toml`, keep the same keyring and name the same Agent.
use super::*;
use code_core::session::{AgentsPaths, TestAgentsHost};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use std::path::PathBuf;

const SOURCE: &str = "fn main() {}\n";

#[gpui::test]
fn ai_agents_set_up_alike_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let make = |side: &str| -> (Config, PathBuf, AgentsPaths) {
        let root = dir.path().join(side).join("project");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("main.rs"), SOURCE).unwrap();
        let config_dir = dir.path().join(side).join("config/lenz");
        (config(&dir.path().join(side).join("private")), root, AgentsPaths { agents: config_dir.join("agents.toml"), secrets: config_dir.join("secrets.toml") })
    };
    let ((gc, groot, gpaths), (tc, troot, tpaths)) = (make("gui"), make("tui"));
    let host = || Arc::new(TestAgentsHost { programs: vec!["claude"], ..Default::default() });
    let (ghost, thost) = (host(), host());
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("main.rs")), cx));
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| gui.clone())).unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1000.0), gpui::px(600.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let (p, h) = (gpaths.clone(), ghost.clone());
    gui.update(&mut visual, |v, _| v.set_agents_env_for_test(p, h));
    let mut tui = App::new(tc, Some(troot.join("main.rs")));
    tui.dispatch(Command::OpenRoot(troot.clone()));
    tui.session.set_agents_env(tpaths.clone(), thost.clone());
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 32)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(gui.read_with(&visual, |v, _| v.session().state().current_source().is_some()) && tui.session.state().current_source().is_some() && tui.session.state().project().is_some()) {
        gui.update(&mut visual, |v, cx| v.poll(cx));
        while let Ok(c) = tui.session.completions().try_recv() { tui.apply(c); }
        assert!(Instant::now() < deadline, "the adapters did not open main.rs");
        std::thread::sleep(Duration::from_millis(2));
    }
    visual.update(|w, cx| { let _ = w.draw(cx); });
    terminal.draw(|f| tui.draw(f)).unwrap();

    // AI Agents… from each adapter's application menu, with the same keys.
    visual.simulate_click(gpui::point(gpui::px(12.0), gpui::px(10.0)), gpui::Modifiers::default());
    let button = tui.layout.app_menu;
    tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: button.x + 1, row: button.y, modifiers: KeyModifiers::NONE }));
    for row in menu_path(&tui.session, CommandId::AiAgents) {
        visual.simulate_keystrokes(&format!("home {}enter", "down ".repeat(row)));
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE)));
        for _ in 0..row { tui.handle(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))); }
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    }
    let titles = |gui: &gpui::Entity<ReaderView>, visual: &mut VisualTestContext, tui: &App| {
        (gui.read_with(visual, |v, _| v.session().state().agents().map(|d| d.title())), tui.session.state().agents().map(|d| d.title()))
    };
    assert_eq!(titles(&gui, &mut visual, &tui), (Some("Choose an Agent"), Some("Choose an Agent")));
    // The detected Claude Code, its form, the Model field replaced, saved.
    fn both(visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, gui_keys: &str, code: KeyCode, modifiers: KeyModifiers) {
        visual.simulate_keystrokes(gui_keys);
        tui.handle(Event::Key(KeyEvent::new(code, modifiers)));
        visual.update(|w, cx| { let _ = w.draw(cx); });
        terminal.draw(|f| tui.draw(f)).unwrap();
    }
    both(&mut visual, &mut tui, &mut terminal, "enter", KeyCode::Enter, KeyModifiers::NONE);
    for _ in 0..16 {
        let focused = |s: &Session| s.state().agents_sheet().and_then(|s| s.focus.map(|i| s.lines[i].label.clone()));
        if focused(&tui.session).as_deref() == Some("Model") { break; }
        both(&mut visual, &mut tui, &mut terminal, "tab", KeyCode::Tab, KeyModifiers::NONE);
    }
    both(&mut visual, &mut tui, &mut terminal, "ctrl-a", KeyCode::Char('a'), KeyModifiers::CONTROL);
    for c in "opus".chars() { both(&mut visual, &mut tui, &mut terminal, &c.to_string(), KeyCode::Char(c), KeyModifiers::NONE); }
    let sheet = |s: &Session| s.state().agents_sheet().map(|s| (s.title, s.focus, s.lines.iter().map(|l| (l.label.clone(), l.value.clone())).collect::<Vec<_>>()));
    assert_eq!(gui.read_with(&visual, |v, _| sheet(v.session())), sheet(&tui.session), "the same form");
    both(&mut visual, &mut tui, &mut terminal, "enter", KeyCode::Enter, KeyModifiers::NONE);
    let titles_now = (gui.read_with(&visual, |v, _| v.session().state().agents().map(|d| d.title())), tui.session.state().agents().map(|d| d.title()));
    assert_eq!(titles_now, (Some("AI Agents"), Some("AI Agents")));
    both(&mut visual, &mut tui, &mut terminal, "escape", KeyCode::Esc, KeyModifiers::NONE);

    let written = std::fs::read_to_string(&tpaths.agents).unwrap();
    assert!(written.contains("opus"), "{written}");
    assert_eq!(std::fs::read_to_string(&gpaths.agents).unwrap(), written, "the same agents.toml");
    assert!(!gpaths.secrets.exists() && !tpaths.secrets.exists());
    assert_eq!(*ghost.keys.lock().unwrap(), *thost.keys.lock().unwrap());
    assert_eq!(gui.read_with(&visual, |v, _| v.session().agent_status()), tui.session.agent_status());
    assert!(gui.read_with(&visual, |v, _| v.session().state().agents().is_none()) && tui.session.state().agents().is_none() && tui.modal.is_none());

    // An AI command asks before Claude Code sends this project's code: the same text and answers in both; Escape sends
    // nothing, S sends and both remember the destination for their project alike.
    let ask = |gui: &gpui::Entity<ReaderView>, visual: &mut VisualTestContext, tui: &mut App| {
        gui.update(visual, |v, _| v.ask_agent_for_test(code_core::session::AiFeature::Lineage, "this method")).unwrap();
        tui.session.ask_agent_for_test(code_core::session::AiFeature::Lineage, "this method").unwrap();
        tui.show_documentation();
    };
    let real = |root: &PathBuf| std::fs::canonicalize(root).unwrap().display().to_string();
    let (greal, treal) = (real(&groot), real(&troot));
    let consent = |gui: &gpui::Entity<ReaderView>, visual: &mut VisualTestContext, tui: &App| {
        (gui.read_with(visual, |v, _| v.session().consent_text()).map(|t| t.replace(&greal, "ROOT")), tui.session.consent_text().map(|t| t.replace(&treal, "ROOT")))
    };
    ask(&gui, &mut visual, &mut tui);
    let (g, t) = consent(&gui, &mut visual, &tui);
    assert!(t.as_deref().is_some_and(|t| t.contains("Claude Code") && t.contains("ROOT")), "{t:?}");
    assert_eq!(g, t, "the same confirmation");
    both(&mut visual, &mut tui, &mut terminal, "escape", KeyCode::Esc, KeyModifiers::NONE);
    assert_eq!(consent(&gui, &mut visual, &tui), (None, None));
    let sends = |gui: &gpui::Entity<ReaderView>, visual: &mut VisualTestContext, tui: &App| (gui.read_with(visual, |v, _| v.session().agent_sends_for_test().to_vec()), tui.session.agent_sends_for_test().to_vec());
    assert_eq!(sends(&gui, &mut visual, &tui), (vec![], vec![]));
    ask(&gui, &mut visual, &mut tui);
    both(&mut visual, &mut tui, &mut terminal, "s", KeyCode::Char('s'), KeyModifiers::NONE);
    assert_eq!(sends(&gui, &mut visual, &tui), (vec!["claude".to_string()], vec!["claude".to_string()]));
    let remembered = std::fs::read_to_string(&tpaths.agents).unwrap().replace(&treal, "ROOT");
    assert!(remembered.contains("send_to = [\"claude-code\"]"), "{remembered}");
    assert_eq!(std::fs::read_to_string(&gpaths.agents).unwrap().replace(&greal, "ROOT"), remembered, "both remember it alike");
    assert!(gui.read_with(&visual, |v, _| v.modal.is_none()) && tui.modal.is_none());
    for root in [groot, troot] { assert_eq!(std::fs::read_to_string(root.join("main.rs")).unwrap(), SOURCE); }
}
