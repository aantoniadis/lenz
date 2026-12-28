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
