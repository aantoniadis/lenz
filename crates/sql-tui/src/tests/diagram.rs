//! The schema diagram's list through the terminal's keys and pointer: the tables and the selected one's relations,
//! hiding and showing columns, the find, going to a relation's other end and opening a table; drawn at every size.
use super::*;

const STORE: &str = "create table customers(id integer primary key, name text);
    create table orders(id integer primary key, customer_id integer references customers(id), note text);
    create table items(id integer primary key, order_id integer references orders(id), qty integer);
    create table settings(key text primary key, value text);";

/// Lenz SQL with a console open and, over it, the diagram of its connection's schema, opened from the command menu.
fn opened() -> (tempfile::TempDir, App) {
    let dir = folder(Some(STORE));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select 1;").unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == path && t.loaded()));
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::Right, KeyCode::End, KeyCode::Right]);
    settle_until(&mut app, |app| app.sql.panel().rows().iter().any(|r| r.label == "orders"));
    menu(&mut app);
    (dir, app)
}

fn menu(app: &mut App) {
    keys(app, &[KeyCode::F(7)]);
    type_text(app, "schema diagram");
    keys(app, &[KeyCode::Enter]);
    settle_until(app, |app| app.sql.diagram().is_some());
}

fn diagram(app: &App) -> &sql_core::diagram::Diagram { app.sql.diagram().expect("the diagram is in front") }

/// Where `text` is first drawn on a 100×30 screen.
fn place(app: &mut App, text: &str) -> (u16, u16) {
    let rows = screen(app, 100, 30);
    rows.iter().enumerate().find_map(|(y, row)| row.find(text).map(|x| (row[..x].chars().count() as u16, y as u16))).unwrap_or_else(|| panic!("{text:?} is drawn: {rows:#?}"))
}

#[test]
fn the_diagram_lists_tables_and_relations_and_its_keys_move_fold_find_follow_and_open() {
    let (_dir, mut app) = opened();
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Schema of Numbers") && shows(&rows, "4 tables · 2 references") && shows(&rows, "/ finds a table"), "{rows:#?}");
    // Four tables show their columns: a key's with ⚷, a reference's with →; each row counts its relations.
    assert!(shows(&rows, " ▾ customers  2 columns  ← 1") && shows(&rows, " ▾ orders  3 columns  → 1  ← 1") && shows(&rows, "⚷ id") && shows(&rows, "→ customer_id"), "{rows:#?}");
    assert!(shows(&rows, "Enter opens") && shows(&rows, "Esc closes") && !shows(&rows, "Shift+F10"), "the status bar's keys are the diagram's: {rows:#?}");
    // The arrows go through the tables; the selected one's relations stand under it.
    keys(&mut app, &[KeyCode::Home, KeyCode::Down, KeyCode::Down]);
    assert_eq!(diagram(&app).selected, Some(2));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "→ customers  orders.customer_id → customers.id") && shows(&rows, "← items      items.order_id → orders.id"), "{rows:#?}");
    // Tab marks a relation, g goes to its other end.
    keys(&mut app, &[KeyCode::Tab, KeyCode::Tab]);
    assert_eq!(diagram(&app).relation, Some(1));
    keys(&mut app, &[KeyCode::BackTab, KeyCode::Char('g')]);
    assert_eq!(diagram(&app).selected, Some(0));
    // Left hides the selected table's columns, Right shows them, Space does either, c every table's.
    keys(&mut app, &[KeyCode::Left, KeyCode::Left]);
    assert!(diagram(&app).collapsed[0] && shows(&screen(&mut app, 100, 30), "▸ customers"));
    keys(&mut app, &[KeyCode::Right, KeyCode::Right]);
    assert!(!diagram(&app).collapsed[0]);
    keys(&mut app, &[KeyCode::Char(' '), KeyCode::Char('c')]);
    assert!(diagram(&app).all_collapsed() && !shows(&screen(&mut app, 100, 30), "⚷ id"));
    keys(&mut app, &[KeyCode::Char('c')]);
    assert!(!diagram(&app).collapsed.contains(&true));
    keys(&mut app, &[KeyCode::End, KeyCode::PageUp]);
    assert_eq!(diagram(&app).selected, Some(0));

    // The find takes the typing and a paste, and narrows the list; Enter keeps what it found, Escape lets it go.
    keys(&mut app, &[KeyCode::Char('/')]);
    type_text(&mut app, "set");
    app.handle(Event::Paste("t".into()));
    assert_eq!((diagram(&app).find.as_str(), diagram(&app).selected, diagram(&app).finding), ("sett", Some(3), true));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "/ sett") && shows(&rows, "settings") && !shows(&rows, "customers"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Enter]);
    assert!(!diagram(&app).finding && shows(&screen(&mut app, 100, 30), "1 of 4"));
    type_text(&mut app, "/zz");
    assert!(shows(&screen(&mut app, 100, 30), "No table's name holds “settzz”"));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((diagram(&app).find.as_str(), diagram(&app).finding), ("", false));

    // Neither keys nor a paste reach the file under the diagram, and the command menu opens over it.
    app.handle(Event::Paste("xyz".into()));
    type_text(&mut app, "xyz");
    assert_eq!(active_text(&app), "select 1;");
    keys(&mut app, &[KeyCode::F(7)]);
    let rows = screen(&mut app, 100, 30);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Commands { .. })) && shows(&rows, "Schema Diagram ──") && shows(&rows, "Find Table in Diagram"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // Enter opens the selected table, and the diagram is as it was the next time; Escape closes it.
    keys(&mut app, &[KeyCode::Home, KeyCode::Down, KeyCode::Enter]);
    settle_until(&mut app, |app| app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.state == State::Done) && !app.sql.busy());
    assert!(app.sql.diagram().is_none() && app.editor.session().state().active().unwrap().source().ends_with(".tables/items.sql"));
    assert!(!shows(&screen(&mut app, 100, 30), "Schema of Numbers"));
    menu(&mut app);
    assert_eq!(diagram(&app).selected, Some(1));
    keys(&mut app, &[KeyCode::Esc]);
    assert!(app.sql.diagram().is_none());
}

#[test]
fn the_diagrams_rows_take_clicks_and_the_wheel_scrolls_a_long_list() {
    let (_dir, mut app) = opened();
    // A press on a table's arrow hides its columns; one on its name selects it, and one on a relation goes there.
    let (x, y) = place(&mut app, "▾ orders");
    click(&mut app, x, y);
    assert_eq!((diagram(&app).collapsed[2], diagram(&app).selected), (true, None));
    let (x, y) = place(&mut app, "▸ orders");
    click(&mut app, x + 3, y);
    assert_eq!(diagram(&app).selected, Some(2));
    // The table stays on the row it was pressed on, so a second press there opens it.
    assert_eq!(place(&mut app, "▸ orders"), (x, y));
    let (rx, ry) = place(&mut app, "← items");
    click(&mut app, rx, ry);
    assert_eq!(diagram(&app).selected, Some(1));
    // A press on the find opens it, and one on the list closes it.
    let (fx, fy) = place(&mut app, "/ finds a table");
    click(&mut app, fx + 4, fy);
    assert!(diagram(&app).finding);
    let (x, y) = place(&mut app, "customers");
    click(&mut app, x + 2, y);
    assert_eq!((diagram(&app).finding, diagram(&app).selected), (false, Some(0)));
    // The wheel scrolls the list, to its end at most.
    let first = screen(&mut app, 40, 8);
    for _ in 0..3 { app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: 5, row: 3, modifiers: KeyModifiers::NONE })); }
    let scrolled = screen(&mut app, 40, 8);
    assert!(first != scrolled && shows(&scrolled, "settings") && !shows(&scrolled, "customers"), "{scrolled:#?}");
    for _ in 0..9 { app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollUp, column: 5, row: 3, modifiers: KeyModifiers::NONE })); }
    assert_eq!(screen(&mut app, 40, 8), first);
    // Two presses on a table open it.
    let (x, y) = place(&mut app, "settings");
    click(&mut app, x + 2, y);
    click(&mut app, x + 2, y);
    settle_until(&mut app, |app| app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.state == State::Done) && !app.sql.busy());
    assert!(app.sql.diagram().is_none() && app.editor.session().state().active().unwrap().source().ends_with(".tables/settings.sql"));
}

#[test]
fn shift_twice_leaves_the_diagram_for_the_search_and_it_opens_again_as_it_was() {
    let (_dir, mut app) = opened();
    screen(&mut app, 100, 30);
    keys(&mut app, &[KeyCode::Home, KeyCode::Left]);
    for kind in [KeyEventKind::Press, KeyEventKind::Release, KeyEventKind::Press, KeyEventKind::Release] {
        app.handle(Event::Key(KeyEvent::new_with_kind(KeyCode::Modifier(crossterm::event::ModifierKeyCode::LeftShift), KeyModifiers::SHIFT, kind)));
    }
    assert!(app.sql.diagram().is_none() && app.editor.session().state().navigation().is_some());
    keys(&mut app, &[KeyCode::Esc]);
    menu(&mut app);
    assert!(diagram(&app).collapsed[0]);
}
