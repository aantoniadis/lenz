//! The agents' panel beside the editor and its results: its place, the keys it keeps, and the pointer.
use super::*;
use code_core::{session::CommandId, terminal::Panel};
use crossterm::event::MouseEvent;

fn with_claude(text: &str) -> (tempfile::TempDir, App) {
    let dir = folder(Some(NUMBERS));
    let mut c = config(dir.path());
    let (runtime, program) = (dir.path().join("run"), dir.path().join("claude"));
    std::fs::create_dir_all(&runtime).unwrap();
    // It repeats what it is told.
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    c.claude = Some((runtime.canonicalize().unwrap(), program));
    let mut app = App::new(c);
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, text).unwrap();
    app.editor.0.dispatch(Code::Open(path));
    settle_until(&mut app, |app| app.editor.session().state().active().is_some_and(|t| t.loaded()) && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    (dir, app)
}

fn agent_text(app: &App) -> String {
    app.editor.session().state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).map(|f| f.cells.iter().map(|c| c.text.as_str()).collect()).unwrap_or_default()
}

fn keys_are_the_agents(app: &App) -> bool { app.sql.area() == Area::Editor && app.editor.session().state().terminal().focused() }

fn click(app: &mut App, column: u16, row: u16) {
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }
}

#[test]
fn an_agent_stands_beside_the_editor_and_its_results_and_keeps_its_keys() {
    let (_dir, mut app) = with_claude("select x from t;\n");
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    screen(&mut app, 160, 40);
    let all = app.pane_at;
    assert_eq!(all.x, 0);

    app.editor.0.run(CommandId::StartClaudeCode);
    screen(&mut app, 160, 40);
    settle_until(&mut app, |a| a.editor.session().state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    let rows = screen(&mut app, 160, 40);
    let pane = app.pane_at;
    // At the left, with the whole height, a line beside it; the results and the run buttons share what it leaves.
    let edge = pane.x - 1;
    assert!(pane.x > 30 && (pane.right(), pane.bottom()) == (all.right(), all.bottom()), "{pane:?} {all:?}");
    assert!((1..39).all(|y| rows[y].chars().nth(edge as usize) == Some('│')), "{rows:#?}");
    assert!(rows[1].find("Run").is_some_and(|x| rows[1][..x].chars().count() > edge as usize), "{}", rows[1]);

    // Its keys: the run key goes to the agent, Lenz SQL's other keys do not.
    assert!(keys_are_the_agents(&app));
    let before = sqls(&app).len();
    keys(&mut app, &"how much".chars().map(KeyCode::Char).collect::<Vec<_>>());
    settle_until(&mut app, |a| agent_text(a).contains("how much"));
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    assert_eq!(sqls(&app).len(), before);
    assert!(!app.sql.busy());
    keys(&mut app, &[KeyCode::F(6)]);
    assert_eq!(app.sql.area(), Area::Results);
    keys(&mut app, &[KeyCode::F(6)]);
    assert!(keys_are_the_agents(&app));

    // The status bar says which connections it reaches; a click opens the list, where one can be taken away and added.
    let bar = screen(&mut app, 160, 40).pop().unwrap();
    let x = bar.find("Agent: ").map(|at| bar[..at].chars().count() as u16).unwrap_or_else(|| panic!("{bar}"));
    click(&mut app, x + 2, 39);
    let rows = screen(&mut app, 160, 40);
    assert!(shows(&rows, "Connections the Agent May Use") && shows(&rows, "[x] "), "{rows:#?}");
    keys(&mut app, &[KeyCode::Char(' ')]);
    let rows = screen(&mut app, 160, 40);
    assert!(shows(&rows, "[ ] ") && shows(&rows, "Agent: no connection"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Char(' '), KeyCode::Esc]);
    assert!(app.sql.dialog().is_none() && !shows(&screen(&mut app, 160, 40), "no connection"));

    // The pointer: a click in the results is theirs, one beside them in the agent's panel the agent's.
    click(&mut app, pane.x + 5, pane.y + 3);
    assert_eq!(app.sql.area(), Area::Results);
    click(&mut app, 5, pane.y + 3);
    assert!(keys_are_the_agents(&app));

    // Lenz Code's popups keep to the room above the results.
    app.editor.0.run(CommandId::FindAction);
    let menu = screen(&mut app, 160, 40);
    assert!((pane.y..pane.bottom()).any(|y| menu[usize::from(y)].contains("x INTEGER")), "the results stay under a dialog: {menu:#?}");
    keys(&mut app, &[KeyCode::Esc]);

    for &(w, h) in SIZES {
        screen(&mut app, w, h);
        assert!(app.pane_at.right() <= w && app.pane_at.bottom() <= h, "{:?} at {w} × {h}", app.pane_at);
    }
    // Hidden, the rest has the whole width again.
    app.editor.0.run(CommandId::ShowAgentPanel);
    screen(&mut app, 160, 40);
    assert_eq!(app.pane_at, all);
}

/// An agent's call, which goes on while the app is driven.
fn calls(app: &mut App, tool: &'static str, given: serde_json::Value) -> std::thread::JoinHandle<(String, bool)> {
    use lenz_agent::companion::stand_in::{self, Claude};
    let env = app.editor.session().claude_env_for_test();
    std::thread::spawn(move || {
        let claude = Claude::start(&env, 1).unwrap();
        let (port, token) = claude.address();
        stand_in::tool(port, &token, tool, &given).unwrap()
    })
}

#[test]
fn an_answer_comes_to_the_front_beside_the_agent_and_waits_in_the_status_bar_elsewhere() {
    let (_dir, mut app) = with_claude("select x from t;\n");
    let given = |title: &str| serde_json::json!({ "title": title, "sql": "select x, x * 2 as y from t", "assumptions": ["Every row counts"], "chart": { "kind": "bar", "x": "x", "y": ["y"] } });
    screen(&mut app, 160, 40);
    let call = calls(&mut app, "show_result", given("Doubles"));
    settle_until(&mut app, |a| a.sql.answer_waiting().is_some() && call.is_finished());
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("opens it from the status bar"), "{said}");
    let rows = screen(&mut app, 160, 40);
    let bar = rows.last().unwrap();
    let x = bar.find("✻ New answer: Doubles").map(|at| bar[..at].chars().count()).unwrap_or_else(|| panic!("{bar}"));
    assert!(active_text(&app).starts_with("select x"));
    click(&mut app, x as u16 + 3, 39);
    let shown = |a: &App| a.sql.results(a.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.plot.is_some());
    settle_until(&mut app, shown);
    let rows = screen(&mut app, 160, 40);
    assert!(active_text(&app).starts_with("-- chart: Doubles\n-- bar, x x, y y\n-- Assumes: Every row counts\n") && app.sql.area() == Area::Results, "{rows:#?}");
    assert!(shows(&rows, "✻ Doubles") && shows(&rows, "✻ Claude assumes: Every row counts") && !rows.last().unwrap().contains("New answer"), "{rows:#?}");
    assert!(shows(&rows, "-- Assumes: Every row counts") && app.editor.session().state().top_line() == 0, "the block is in view: {rows:#?}");
    click_control(&mut app, &Command::AboutAnswer);
    let rows = screen(&mut app, 160, 40);
    assert!(shows(&rows, "• Every row counts") && shows(&rows, "About This Answer"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    for &(w, h) in SIZES { screen(&mut app, w, h); }

    // Alt+Shift+A, as either kind of terminal says it, attaches the chart; a click in the status bar takes it back.
    let env = app.editor.session().claude_env_for_test();
    let claude = std::thread::spawn(move || lenz_agent::companion::stand_in::Claude::start(&env, 1).unwrap());
    settle_until(&mut app, |a| claude.is_finished() && a.editor.session().agent_connected());
    let claude = claude.join().unwrap();
    for (code, more) in [('A', KeyModifiers::NONE), ('a', KeyModifiers::SHIFT), ('A', KeyModifiers::SHIFT)] {
        if app.sql.area() != Area::Results { app.command(Command::SwitchArea); }
        app.handle(Event::Key(KeyEvent::new(KeyCode::Char(code), KeyModifiers::ALT | more)));
        let rows = screen(&mut app, 160, 40);
        let bar = rows.last().unwrap();
        let x = bar.find("About: chart of ").map(|at| bar[..at].chars().count()).unwrap_or_else(|| panic!("{bar}"));
        for &(w, h) in SIZES { screen(&mut app, w, h); }
        screen(&mut app, 160, 40);
        click(&mut app, x as u16 + 2, 39);
        assert!(app.sql.agent_about().is_none() && !shows(&screen(&mut app, 160, 40), "About: chart"));
    }
    drop(claude);

    // In the agent's panel it comes by itself, and the keys stay the agent's.
    app.editor.0.run(CommandId::StartClaudeCode);
    screen(&mut app, 160, 40);
    settle_until(&mut app, |a| keys_are_the_agents(a) && a.editor.session().state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    let call = calls(&mut app, "show_result", given("Again"));
    settle_until(&mut app, |a| call.is_finished() && active_text(a).contains("-- chart: Again\n"));
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("The user sees “Again” now"), "{said}");
    assert!(keys_are_the_agents(&app) && app.sql.results(app.editor.session()).unwrap().statements.len() == 2);
    screen(&mut app, 160, 40);
    keys(&mut app, &"more".chars().map(KeyCode::Char).collect::<Vec<_>>());
    settle_until(&mut app, |a| agent_text(a).contains("more"));
}

#[test]
fn an_agents_dashboard_waits_in_the_status_bar_and_comes_to_the_front_beside_the_agent() {
    let (_dir, mut app) = with_claude("select x from t;\n");
    screen(&mut app, 160, 40);
    for title in ["One", "Two"] {
        let call = calls(&mut app, "save_chart", serde_json::json!({ "title": title, "sql": "select x, x * 2 as y from t", "chart": { "kind": "bar", "x": "x", "y": ["y"] } }));
        settle_until(&mut app, |_| call.is_finished());
        let (said, refused) = call.join().unwrap();
        assert!(!refused && said.contains(&format!("/charts/{title}`")), "{said}");
    }
    let page = |titles: &[&str]| serde_json::json!({ "title": "Numbers", "charts": titles.iter().map(|t| serde_json::json!({ "chart": format!("Numbers/charts/{t}") })).collect::<Vec<_>>() });
    let cells = |n: usize| move |a: &App| a.sql.board(a.editor.session()).is_some_and(|b| b.cells.len() == n && b.cells.iter().all(|c| c.shown.is_some()));
    let call = calls(&mut app, "save_dashboard", page(&["One"]));
    settle_until(&mut app, |a| a.sql.answer_waiting().is_some() && call.is_finished());
    assert!(!call.join().unwrap().1);
    let rows = screen(&mut app, 160, 40);
    let bar = rows.last().unwrap();
    let x = bar.find("✻ New dashboard: Numbers").map(|at| bar[..at].chars().count()).unwrap_or_else(|| panic!("{bar}"));
    click(&mut app, x as u16 + 3, 39);
    settle_until(&mut app, cells(1));
    let rows = screen(&mut app, 160, 40);
    assert!(shows(&rows, "Numbers") && shows(&rows, "One") && !rows.last().unwrap().contains("New dashboard"), "{rows:#?}");
    // The agent reaches the connection of the dashboard's charts, and with the keys in its panel a change comes by itself.
    app.editor.0.run(CommandId::StartClaudeCode);
    screen(&mut app, 160, 40);
    settle_until(&mut app, |a| keys_are_the_agents(a) && a.editor.session().state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()));
    let call = calls(&mut app, "query", serde_json::json!({ "sql": "select count(*) from t" }));
    settle_until(&mut app, |_| call.is_finished());
    assert!(!call.join().unwrap().1);
    let call = calls(&mut app, "save_dashboard", page(&["One", "Two"]));
    settle_until(&mut app, |a| call.is_finished() && cells(2)(a));
    let (said, refused) = call.join().unwrap();
    assert!(!refused && said.contains("The user sees it now"), "{said}");
    assert!(keys_are_the_agents(&app) && shows(&screen(&mut app, 160, 40), "Two"));
}
