//! The terminal's controls for the command menu's filter, the grid's menu, rows added and previewed, column filters,
//! paged dialogs, the schema diagram, result tabs' ×, the panel's title buttons and a dialog's ×, through its keys
//! and pointer; each new dialog drawn at every size.
use super::*;

const SHOP: &str = "create table c(id integer primary key, name text);
    create table o(id integer primary key, c_id integer references c(id), note text);
    insert into c values (1, 'Ada'), (2, 'Bob');
    insert into o values (1, 1, 'first'), (2, 2, 'second'), (3, 1, 'third');";

fn mouse_at(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    settle(app);
}

/// Where `text` is first drawn on a 100×30 screen.
fn find(app: &mut App, text: &str) -> (u16, u16) {
    let rows = screen(app, 100, 30);
    rows.iter().enumerate().find_map(|(y, row)| row.find(text).map(|x| (row[..x].chars().count() as u16, y as u16)))
        .unwrap_or_else(|| panic!("{text:?} is drawn: {rows:#?}"))
}

/// The panel shows connection Numbers' tables.
fn tables(app: &mut App) {
    press(app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(app, &[KeyCode::Right, KeyCode::End, KeyCode::Right]);
    settle_until(app, |app| app.sql.panel().rows().iter().any(|r| r.label == "o"));
}

#[test]
fn f7_narrows_by_typing_under_its_groups_and_a_click_runs_a_row() {
    let dir = folder(Some(SHOP));
    let mut app = App::new(config(dir.path()));
    keys(&mut app, &[KeyCode::F(7)]);
    type_text(&mut app, "about");
    assert_eq!(app.sql.dialog(), Some(&Dialog::Commands { selected: 0, filter: "about".into() }));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, " about ") && shows(&rows, "Lenz SQL ──") && shows(&rows, " About Lenz SQL"), "{rows:#?}");
    assert!(!shows(&rows, " Run ──"), "no heading without rows: {rows:#?}");
    // The box keeps its height as the filter narrows it.
    let height = |rows: &[String]| rows.iter().filter(|r| r.contains('│')).count();
    let narrowed = height(&rows);
    keys(&mut app, &[KeyCode::Backspace, KeyCode::Backspace, KeyCode::Backspace, KeyCode::Backspace, KeyCode::Backspace]);
    assert_eq!(height(&screen(&mut app, 100, 30)), narrowed);
    type_text(&mut app, "about");
    let (x, y) = find(&mut app, " About Lenz SQL");
    click(&mut app, x + 2, y);
    assert_eq!(app.sql.dialog(), Some(&Dialog::About));
    // Its × closes it.
    let rows = screen(&mut app, 100, 30);
    let (x, y) = rows.iter().enumerate().find_map(|(y, r)| r.find("× ╮").map(|x| (r[..x].chars().count() as u16, y as u16))).expect("a ×");
    click(&mut app, x, y);
    assert_eq!(app.sql.dialog(), None);
    for &(w, h) in SIZES { keys(&mut app, &[KeyCode::F(7)]); screen(&mut app, w, h); keys(&mut app, &[KeyCode::Esc]); }
}

#[test]
fn the_grid_menu_opens_at_a_right_click_and_by_keys_and_runs_its_rows() {
    let (_dir, mut app, _path) = console("select x, label from t order by x;");
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6)]);
    screen(&mut app, 100, 30);
    let (r, _) = app.cells_at.iter().find(|(_, c)| *c == crate::Cell::Value(1, 1)).cloned().expect("a cell");
    mouse_at(&mut app, MouseEventKind::Down(MouseButton::Right), r.x, r.y);
    assert_eq!(app.sql.dialog(), Some(&Dialog::GridMenu { selected: 0 }));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "label") && shows(&rows, "Copy As…") && shows(&rows, "Filter by This Value") && shows(&rows, "Insert Row"), "{rows:#?}");
    // A click on Filter by This Value: the cell's value narrows its column.
    let (x, y) = find(&mut app, "Filter by This Value");
    click(&mut app, x, y);
    assert_eq!(app.sql.dialog(), None);
    let s = app.sql.results(app.editor.session()).unwrap().shown().unwrap();
    assert_eq!(s.view.columns.get(&1).map(String::as_str), Some("="));
    assert!(shows(&screen(&mut app, 100, 30), "label TEXT ▿"), "the header marks the filtered column");
    // Shift+F10 opens it under the cursor; Escape closes it; = and F filter by keys.
    press(&mut app, KeyCode::F(10), KeyModifiers::SHIFT);
    assert!(matches!(app.sql.dialog(), Some(Dialog::GridMenu { .. })));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Esc, KeyCode::Char('F')]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Prompt(p)) if p.title == "Filter label"));
    keys(&mut app, &[KeyCode::Esc]);
    assert!(app.sql.results(app.editor.session()).unwrap().shown().unwrap().summary().contains("shown by 1 column filter"));
}

#[test]
fn rows_insert_duplicate_and_preview_by_keys_and_the_pages_turn() {
    let dir = folder(Some(SHOP));
    let mut app = App::new(config(dir.path()));
    tables(&mut app);
    let i = app.sql.panel().rows().iter().position(|r| r.label == "c").unwrap();
    app.sql.run(Command::PanelSelect(i), &mut app.editor).unwrap();
    keys(&mut app, &[KeyCode::F(4)]);
    settle_until(&mut app, |app| app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.edit.is_some()) && !app.sql.busy());
    // Insert adds a row and types in its first cell; Escape leaves it NULL.
    keys(&mut app, &[KeyCode::Insert]);
    type_text(&mut app, "9");
    keys(&mut app, &[KeyCode::Enter, KeyCode::Up, KeyCode::Char('D'), KeyCode::Esc]);
    let s = app.sql.results(app.editor.session()).unwrap().shown().unwrap();
    assert_eq!((s.edits.added.len(), s.mark(2, 0), s.order.len()), (2, sql_core::table::Mark::Added, 4));
    let rows = screen(&mut app, 140, 30);
    assert!(shows(&rows, "2 rows to insert") && shows(&rows, " Preview   Discard   Allow Writes… "), "{rows:#?}");
    // A row to insert in the added files' colour.
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let (cell, _) = app.cells_at.iter().find(|(_, c)| *c == crate::Cell::Value(2, 0)).cloned().unwrap();
    let palette = **app.editor.session().state().palette();
    assert_eq!(terminal.backend().buffer()[(cell.x + cell.width - 1, cell.y)].fg, Color::from_u32(palette.status[0]));
    // P previews the statements, highlighted; the heading's Preview does too.
    keys(&mut app, &[KeyCode::Char('P')]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Pages { title, .. }) if title == "Pending Changes · 2"));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "INSERT INTO \"c\" (\"id\") VALUES (9);") && shows(&rows, "INSERT INTO \"c\" (\"name\") VALUES ('Bob');"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Esc]);
    screen(&mut app, 140, 30);
    click_control(&mut app, &Command::PreviewChanges);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Pages { .. })));
    keys(&mut app, &[KeyCode::Esc]);
    // Object Details' pages: Tab, a digit and a click on a tab turn them.
    keys(&mut app, &[KeyCode::Esc]);
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::F(3)]);
    settle_until(&mut app, |app| matches!(app.sql.dialog(), Some(Dialog::Pages { .. })));
    let page = |app: &App| match app.sql.dialog() { Some(Dialog::Pages { page, .. }) => *page, other => panic!("{other:?}") };
    keys(&mut app, &[KeyCode::Tab]);
    assert_eq!(page(&app), 1);
    keys(&mut app, &[KeyCode::Char('3')]);
    assert_eq!(page(&app), 2);
    assert!(shows(&screen(&mut app, 100, 30), "CREATE TABLE c"));
    let (x, y) = find(&mut app, " Columns ");
    click(&mut app, x + 1, y);
    assert_eq!(page(&app), 0);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn the_diagram_lists_tables_with_keys_and_references_and_a_double_click_opens_one() {
    let dir = folder(Some(SHOP));
    let mut app = App::new(config(dir.path()));
    tables(&mut app);
    app.sql.run(Command::SchemaDiagram, &mut app.editor).unwrap();
    settle_until(&mut app, |app| matches!(app.sql.dialog(), Some(Dialog::Diagram(_))));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Schema of Numbers · 2 tables · 1 references") && shows(&rows, " ▣ c") && shows(&rows, "⚷ id") && shows(&rows, "→ c_id"), "{rows:#?}");
    assert!(shows(&rows, " → c.id"), "the reference names its column: {rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // A click selects a table, a second opens it.
    let (x, y) = find(&mut app, " ▣ o");
    click(&mut app, x + 2, y);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Diagram(d)) if d.selected == 1));
    click(&mut app, x + 2, y);
    settle_until(&mut app, |app| app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.state == State::Done) && !app.sql.busy());
    assert_eq!(app.sql.dialog(), None);
    assert!(app.editor.session().state().active().unwrap().source().ends_with(".tables/o.sql"));
    // The result's tab is titled by its table, and its × closes it.
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, " ✓ o ◇ × "), "{rows:#?}");
    click_control(&mut app, &Command::CloseResult(0));
    assert!(app.sql.results(app.editor.session()).is_none_or(|r| r.statements.is_empty()));
}

#[test]
fn the_panels_title_buttons_refresh_collapse_and_filter_and_an_empty_pane_adds_a_connection() {
    let dir = folder(Some(SHOP));
    let mut app = App::new(config(dir.path()));
    tables(&mut app);
    let rows = screen(&mut app, 100, 30);
    let title = rows.iter().find(|r| r.contains(" Database")).unwrap().clone();
    assert!(title.trim_end().ends_with("↻ ⊟ / + ×"), "{title:?}");
    let x = |glyph: &str| (title[..title.find(glyph).unwrap()].chars().count()) as u16;
    let y = rows.iter().position(|r| r.contains(" Database")).unwrap() as u16;
    click(&mut app, x("⊟"), y);
    assert_eq!(app.sql.panel().rows().len(), 1, "Collapse All leaves the connection");
    click(&mut app, x("/"), y);
    assert_eq!(app.sql.panel().filter(), Some(""), "the filter opens");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.panel().filter(), None);
    // A narrow panel keeps the filter, + and ×.
    app.sql.run(Command::PanelWidth(16), &mut app.editor).unwrap();
    let title = screen(&mut app, 100, 30).into_iter().find(|r| r.contains(" Datab")).unwrap();
    assert!(title.trim_end().ends_with("/ + ×") && !title.contains('↻'), "{title:?}");

    let dir = folder(None);
    let mut app = App::new(config(dir.path()));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, sql_core::START.0) && shows(&rows, sql_core::START.1), "{rows:#?}");
    // The start screen: Down and Enter, or a click, add a connection of the row's kind; its last row opens a file.
    let kind = |app: &App| match app.sql.dialog() { Some(Dialog::Form(form)) => Some(form.kind), _ => None };
    keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
    assert_eq!(kind(&app), Some(sql_core::connections::Kind::ALL[1]));
    keys(&mut app, &[KeyCode::Esc]);
    let (x, y) = find(&mut app, "PostgreSQL");
    click(&mut app, x, y);
    assert_eq!(kind(&app), Some(sql_core::connections::Kind::Postgresql));
    keys(&mut app, &[KeyCode::Esc]);
    let (x, y) = find(&mut app, "Open a .sql file");
    click(&mut app, x, y);
    assert!(app.editor.0.modal(), "Lenz Code asks for the file");
    let rows = screen(&mut app, 100, 30);
    assert!(!shows(&rows, "No connections yet"), "{rows:#?}");
    // Its rows wait under the question, and it goes with a file open: the pane's button adds a connection then.
    keys(&mut app, &[KeyCode::Up, KeyCode::Esc]);
    let path = app.sql.consoles().join("a.sql");
    std::fs::create_dir_all(app.sql.consoles()).unwrap();
    std::fs::write(&path, "select 1;").unwrap();
    app.editor.0.dispatch(Code::Open(path));
    settle_until(&mut app, |app| app.editor.session().state().active().is_some_and(|t| t.loaded()));
    let rows = screen(&mut app, 100, 30);
    assert!(!shows(&rows, sql_core::START.0) && shows(&rows, "No connections yet") && shows(&rows, " Add Connection… "), "{rows:#?}");
    click_control(&mut app, &Command::AddConnection);
    assert!(kind(&app).is_some());
}

/// The frame's cells through the pointer: the menu, the commands' field, the access, Run over the tabs, the panel's
/// switch; and its keys follow what has the keyboard. Nothing in it acts under a dialog.
#[test]
fn the_bars_run_by_clicks_and_name_the_keys_of_what_has_the_keyboard() {
    let (_dir, mut app, _path) = console("select x, label from t order by x;");
    let rows = screen(&mut app, 140, 30);
    assert!(rows[0].contains("Numbers  SQLite") && rows[0].contains("Read-only") && rows[0].contains("Search or run a command"), "{rows:#?}");
    assert!(rows[29].starts_with(" Database ") && rows[29].contains("Ln 1") && rows[29].trim_end().ends_with("F7 commands"), "{rows:#?}");
    let press_at = |app: &mut App, press: &crate::bars::Press| {
        let (r, _) = app.bars_at.iter().find(|(_, p)| p == press).cloned().unwrap_or_else(|| panic!("{press:?} is drawn: {:?}", app.bars_at));
        click(app, r.x, r.y);
    };
    use crate::bars::Press;
    press_at(&mut app, &Press::Sql(Command::Run));
    assert_eq!(states(&app), [State::Done]);
    let rows = screen(&mut app, 140, 30);
    assert!(rows[29].contains("F6 results") && !shows(&rows[29..], "Esc editor"), "{rows:#?}");
    keys(&mut app, &[KeyCode::F(6)]);
    let rows = screen(&mut app, 140, 30);
    assert!(rows[29].contains("/ filter") && rows[29].contains("Esc editor") && !rows[29].contains("Ln 1"), "{rows:#?}");
    // The menu opens under its button; a press on the bar closes it.
    press_at(&mut app, &Press::Menu);
    assert!(app.editor.0.modal());
    screen(&mut app, 140, 30);
    click(&mut app, 1, 0);
    assert!(!app.editor.0.modal());
    press_at(&mut app, &Press::Sql(Command::ShowCommands));
    assert!(matches!(app.sql.dialog(), Some(Dialog::Commands { .. })));
    screen(&mut app, 140, 30);
    click(&mut app, 3, 29);
    assert!(app.sql.panel().shown && app.sql.dialog().is_some(), "the frame waits under a dialog");
    keys(&mut app, &[KeyCode::Esc]);
    press_at(&mut app, &Press::Sql(Command::TogglePanel));
    assert!(!app.sql.panel().shown);
    press_at(&mut app, &Press::Sql(Command::AllowWrites));
    settle_until(&mut app, |app| app.sql.place(app.editor.session()).and_then(|p| p.writes) == Some(true));
    assert!(screen(&mut app, 140, 30)[0].contains("Writes allowed"));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn words_wrap_at_spaces_and_a_long_word_breaks() {
    assert_eq!(crate::wrap_words("one two three", 8), ["one two ", "three"]);
    assert_eq!(crate::wrap_words("one two", 3), ["one", "two"]);
    assert_eq!(crate::wrap_words("  abcdefgh i", 5), ["  abc", "defgh", "i"]);
    assert_eq!(crate::wrap_words("", 5), [""]);
    for w in 1..12 { assert!(crate::wrap_words("漢字 漢字漢字 ab", w.max(2)).iter().all(|l| unicode_width::UnicodeWidthStr::width(l.as_str()) <= w.max(2))); }
}
