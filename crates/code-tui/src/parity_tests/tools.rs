//! The same keys install the same tools on the Language Tools page of both adapters, and write the same settings.
use super::*;
use crate::app::tests::tools::shop;

/// The rows as their list shows them, the one in use, which list it is, and the text about the row; the two sides' own
/// folders under one name.
fn shown(s: &Session) -> Option<(Vec<[String; 4]>, usize, bool, String)> {
    let page = s.state().tools()?;
    let one = |text: &str| ["gui", "tui"].iter().fold(text.to_owned(), |text, side| text.replace(&format!("/{side}/"), "/side/"));
    let row = |r: &code_core::tools::Row| [r.heading(), format!("{} {:?}", r.tool.name, r.version), one(&r.says()), r.button().map_or("", |b| b.label()).to_owned()];
    Some((page.rows.iter().map(row).collect(), page.at, page.all, one(&page.detail)))
}

#[gpui::test]
fn both_adapters_install_the_same_tools_from_their_own_keys(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(dir.path()).unwrap();
    let configs = ["gui", "tui"].map(|name| config(&home.join(name)));
    let files = configs.each_ref().map(|c| c.providers.clone());
    let root = files.each_ref().map(|providers| {
        let root = shop(&home, providers);
        let mut settings: serde_json::Value = serde_json::from_slice(&std::fs::read(providers).unwrap()).unwrap();
        settings["providers"]["bash-language-server"] = serde_json::json!({ "env": { "PATH": "/nonexistent" } });
        std::fs::write(providers, settings.to_string()).unwrap();
        root
    })[0].clone();
    let hold = home.join("hold");
    std::fs::write(&hold, "").unwrap();
    let [for_gui, for_tui] = configs;
    let gui = cx.new(|cx| ReaderView::new(Session::new(for_gui), Some(root.clone()), cx));
    let window = code_gui::testing::window(cx, &gui);
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(for_tui, Some(root.clone()));
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 30)).unwrap();
    let mut wait = |visual: &mut VisualTestContext, tui: &mut App, what: &str, done: &dyn Fn(&Session) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            gui.update(visual, |v, cx| v.poll(cx));
            while let Ok(done) = tui.session.completions().try_recv() { tui.apply(done); }
            visual.update(|w, cx| { let _ = w.draw(cx); });
            terminal.draw(|f| tui.draw(f)).unwrap();
            if gui.read_with(visual, |v, _| done(v.session())) && done(&tui.session) { break }
            assert!(Instant::now() < deadline, "{what}: {:?}", shown(&tui.session));
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(gui.read_with(visual, |v, _| shown(v.session())), shown(&tui.session), "{what}");
        shown(&tui.session)
    };
    let key = |visual: &mut VisualTestContext, tui: &mut App, keys: &str, code: KeyCode| { visual.simulate_keystrokes(keys); tui.handle(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))) };
    wait(&mut visual, &mut tui, "scan", &|s| s.state().project().is_some_and(|p| matches!(p.coverage(), code_core::project::Coverage::Complete(_))));
    // From the menu, then all languages.
    key(&mut visual, &mut tui, "f2", KeyCode::F(2));
    let at = tui.session.language_server_rows().iter().position(|(_, id)| *id == Some(CommandId::LanguageTools)).unwrap();
    key(&mut visual, &mut tui, "home", KeyCode::Home);
    for _ in 0..at { key(&mut visual, &mut tui, "down", KeyCode::Down); }
    key(&mut visual, &mut tui, "enter", KeyCode::Enter);
    let looked = |s: &Session| s.state().tools().is_some_and(|page| !page.looking);
    let project = wait(&mut visual, &mut tui, "open", &looked).unwrap();
    assert_eq!(project.0.len(), 2);
    key(&mut visual, &mut tui, "a", KeyCode::Char('a'));
    let all = wait(&mut visual, &mut tui, "all languages", &|s| looked(s) && s.state().tools().is_some_and(|page| page.all)).unwrap();
    let place = |name: &str| all.0.iter().position(|row| row[1].starts_with(name)).unwrap();
    // gopls installs, Delve waits and is cancelled.
    let mut here = all.1;
    let mut go = |visual: &mut VisualTestContext, tui: &mut App, to: usize| {
        for _ in here..to { key(visual, tui, "down", KeyCode::Down); }
        for _ in to..here { key(visual, tui, "up", KeyCode::Up); }
        here = to;
    };
    go(&mut visual, &mut tui, place("gopls"));
    key(&mut visual, &mut tui, "enter", KeyCode::Enter);
    go(&mut visual, &mut tui, place("Delve"));
    key(&mut visual, &mut tui, "enter", KeyCode::Enter);
    let state = |page: &(Vec<[String; 4]>, usize, bool, String), name: &str| { let row = &page.0[place(name)]; (row[2].clone(), row[3].clone()) };
    let both = wait(&mut visual, &mut tui, "two installs", &looked).unwrap();
    assert_eq!((state(&both, "gopls"), state(&both, "Delve")), (("Installing…".into(), "Cancel".into()), ("Waiting".into(), "Cancel".into())));
    key(&mut visual, &mut tui, "c", KeyCode::Char('c'));
    let one = wait(&mut visual, &mut tui, "cancelled", &looked).unwrap();
    assert_eq!(state(&one, "Delve"), ("Missing".into(), "Install".into()));
    // What a server runs on is chosen over the page, and Escape leads back to it.
    go(&mut visual, &mut tui, place("bash-language-server"));
    let bash = wait(&mut visual, &mut tui, "a server that needs Node.js", &looked).unwrap();
    assert_eq!(state(&bash, "bash-language-server").1, "Choose Runtime");
    for (keys, code) in [("enter", KeyCode::Enter), ("r", KeyCode::Char('r'))] {
        key(&mut visual, &mut tui, keys, code);
        wait(&mut visual, &mut tui, "runtime", &|s| s.state().server_runtime().is_some());
        key(&mut visual, &mut tui, "escape", KeyCode::Esc);
        wait(&mut visual, &mut tui, "back", &|s| s.state().server_runtime().is_none() && s.state().tools().is_some());
    }
    // Closed, the install goes on; both write the same.
    key(&mut visual, &mut tui, "escape", KeyCode::Esc);
    assert_eq!(wait(&mut visual, &mut tui, "closed", &|s| s.state().tools().is_none() && s.installing() == Some("gopls")), None);
    std::fs::remove_file(hold).unwrap();
    wait(&mut visual, &mut tui, "installed", &|s| s.installing().is_none());
    let notices = |s: &Session| format!("{:?}", s.state().notices());
    assert_eq!(gui.read_with(&visual, |v, _| notices(v.session())), notices(&tui.session));
    let [of_gui, of_tui] = files.map(|f| std::fs::read_to_string(f).unwrap());
    assert_eq!(of_gui.replace("/gui/", "/tui/"), of_tui);
    let settings: serde_json::Value = serde_json::from_str(&of_tui).unwrap();
    assert!(settings["providers"]["gopls"]["executable"].as_str().is_some_and(|path| path.ends_with("servers/gopls/bin/gopls")), "{settings}");
}
