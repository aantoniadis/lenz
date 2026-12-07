use std::{path::Path, time::{Duration, Instant}};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use sql_core::{Config, Dialog, Effect, State};

use crate::{App, Area};

pub(crate) fn config(dir: &Path) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    Config::under(Some(config.join("lenz-sql")), Some(state.join("lenz-sql")), Some(dir.join("cache/lenz-sql")),
        lenz_content::theme::ThemePaths::shared_under(&config, &state), Default::default(), true)
}

pub(crate) const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";

/// A folder with a connection list naming one SQLite database built by `setup`, and notebook `text` when given.
pub(crate) fn folder(text: Option<&str>, setup: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    if let Some(setup) = setup {
        let db = dir.path().join("a.db");
        rusqlite_setup(&db, setup);
        std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"sqlite\"\npath = {:?}\n", db.display().to_string())).unwrap();
    }
    if let Some(text) = text { std::fs::write(dir.path().join("notes.sql"), text).unwrap(); }
    dir
}

fn rusqlite_setup(path: &Path, sql: &str) {
    rusqlite::Connection::open(path).unwrap().execute_batch(sql).unwrap();
}

fn app() -> (tempfile::TempDir, App) {
    let dir = folder(None, None);
    let app = App::new(config(dir.path()), None);
    (dir, app)
}

pub(crate) fn notebook(text: &str) -> (tempfile::TempDir, App) {
    let dir = folder(Some(text), Some(NUMBERS));
    let app = App::new(config(dir.path()), Some(dir.path().join("notes.sql")));
    (dir, app)
}

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Option<Effect> {
    app.key(KeyEvent::new(code, modifiers))
}

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes { press(app, code, KeyModifiers::NONE); }
}

fn type_text(app: &mut App, text: &str) {
    for c in text.chars() { press(app, if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }, KeyModifiers::NONE); }
}

/// Applies replies until nothing is in flight.
pub(crate) fn settle(app: &mut App) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        app.sql.drain(&mut app.editor);
        while let Ok(c) = app.editor.completions().try_recv() { app.editor.dispatch(c); }
        if !app.sql.busy() { return; }
        assert!(Instant::now() < until, "still busy: {:?}", app.sql.status());
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Connects through the command menu: Commands, the Connect… row, the first connection.
pub(crate) fn connect(app: &mut App) {
    keys(app, &[KeyCode::F(10)]);
    let at = sql_core::MENU.iter().position(|c| *c == sql_core::Command::Connect).unwrap();
    for _ in 0..at { keys(app, &[KeyCode::Down]); }
    keys(app, &[KeyCode::Enter, KeyCode::Enter]);
    settle(app);
    assert_eq!(app.sql.connection(), Some(("Numbers", false)));
}

/// The screen's text, one string per row.
fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect()
}

fn shows(rows: &[String], text: &str) -> bool {
    rows.iter().any(|row| row.contains(text))
}

const SIZES: &[(u16, u16)] = &[(0, 0), (1, 1), (2, 1), (5, 2), (12, 3), (20, 5), (30, 8), (80, 24)];

#[test]
fn the_empty_notebook_renders_at_every_size_and_says_how_to_connect() {
    let (_dir, mut app) = app();
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 24);
    assert!(shows(&rows, "Lenz SQL: Untitled notebook — not connected"), "{rows:#?}");
    assert!(shows(&rows, "[1] SQL"), "{rows:#?}");
    assert!(shows(&rows, "F5 Run"), "{rows:#?}");
    assert_eq!(press(&mut app, KeyCode::F(5), KeyModifiers::NONE), Some(Effect::None));
    assert!(shows(&screen(&mut app, 100, 24), "Connect to a database first"), "F5 says why it waits");
}

#[test]
fn the_command_menu_shows_disabled_reasons_and_runs_about_then_escape_dismisses() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10)]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::Commands { selected: 0 }));
    let rows = screen(&mut app, 100, 40);
    assert!(shows(&rows, "Run Selection — Connect to a database first"), "{rows:#?}");
    assert!(shows(&rows, "Connect… — No connections yet"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // Enter on a disabled row keeps the menu; End, Up chooses About.
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::Commands { selected: 0 }));
    keys(&mut app, &[KeyCode::End, KeyCode::Up, KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::About));
    let rows = screen(&mut app, 80, 24);
    assert!(shows(&rows, "About Lenz SQL") && shows(&rows, env!("CARGO_PKG_VERSION")), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    assert!(shows(&screen(&mut app, 24, 4), "Lenz SQL"));
}

#[test]
fn the_command_menu_keeps_the_selection_in_a_short_box() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10), KeyCode::End]);
    assert!(shows(&screen(&mut app, 24, 4), "Quit"), "the selected last row is in view");
    keys(&mut app, &[KeyCode::Home]);
    assert!(shows(&screen(&mut app, 24, 4), "Run Cell"), "the selected first row is in view");
}

#[test]
fn about_scrolls_in_a_tiny_terminal_and_closes_from_a_scrolled_position() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10), KeyCode::End, KeyCode::Up, KeyCode::Enter]);
    let top = screen(&mut app, 16, 5);
    keys(&mut app, &[KeyCode::End]);
    let end = screen(&mut app, 16, 5);
    assert_ne!(top, end, "End scrolls a dialog taller than the terminal");
    keys(&mut app, &[KeyCode::End, KeyCode::End, KeyCode::Up]);
    let up = screen(&mut app, 16, 5);
    assert_ne!(up, end, "Up after End moves at once: the scroll was clamped to the last page");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::PageDown, KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
}

#[test]
fn a_dialog_holds_the_keys_and_a_release_does_nothing() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10), KeyCode::Down, KeyCode::Down]);
    // F5 and typing are held by the menu: nothing runs, nothing is typed.
    press(&mut app, KeyCode::F(5), KeyModifiers::NONE);
    type_text(&mut app, "x");
    assert_eq!(app.sql.dialog(), Some(&Dialog::Commands { selected: 2 }));
    assert_eq!(&*app.sql.cell_text(0, &app.editor), "");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.key(KeyEvent::new_with_kind(KeyCode::F(10), KeyModifiers::NONE, KeyEventKind::Release)), None);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL), Some(Effect::Quit));
}

#[test]
fn f5_runs_the_typed_cell_and_the_grid_shows_types_null_and_empty_text() {
    let (dir, mut app) = notebook("");
    connect(&mut app);
    type_text(&mut app, "select x, label from t order by x;\nselect nope;\nselect 3");
    keys(&mut app, &[KeyCode::F(5)]);
    settle(&mut app);
    let states: Vec<State> = app.sql.book().cells()[0].results.iter().map(|s| s.state.clone()).collect();
    assert!(matches!(&states[..], [State::Done, State::Failed(_), State::Skipped]), "{states:?}");
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "[1 ✓] 2 ✗  3 –"), "{rows:#?}");
    assert!(shows(&rows, "[1] SQL · 2 of 3 statements ran in"), "{rows:#?}");
    assert!(shows(&rows, "x INTEGER") && shows(&rows, "label TEXT"), "{rows:#?}");
    assert!(shows(&rows, "one") && shows(&rows, "NULL"), "{rows:#?}");
    assert!(shows(&rows, "3 rows · "), "{rows:#?}");
    assert!(shows(&rows, "Ran 2 statements in"), "{rows:#?}");
    // The second tab shows the database's error.
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char(']')]);
    assert!(shows(&screen(&mut app, 100, 30), "no such column: nope"));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    assert_eq!(press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL), Some(Effect::None));
    assert_eq!(std::fs::read_to_string(dir.path().join("notes.sql")).unwrap(), "select x, label from t order by x;\nselect nope;\nselect 3");
}

#[test]
fn the_result_grid_moves_sorts_filters_and_opens_a_value() {
    let (_dir, mut app) = notebook("select x, label from t order by x");
    connect(&mut app);
    keys(&mut app, &[KeyCode::F(5)]);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6)]);
    assert_eq!(app.sql.area(), Area::Results);
    keys(&mut app, &[KeyCode::Char('s'), KeyCode::Char('s')]);
    let s = &app.sql.book().cells()[0].results[0];
    assert_eq!(s.view.sort, Some((0, false)));
    keys(&mut app, &[KeyCode::Right, KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::Value { title: "label · row 3".into(), text: "NULL".into() }));
    keys(&mut app, &[KeyCode::Esc, KeyCode::Char('/')]);
    type_text(&mut app, "one");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.book().cells()[0].results[0].order.len(), 1);
    assert!(shows(&screen(&mut app, 100, 30), "filter: one"));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.area(), Area::Editor);
}

#[test]
fn shift_f5_runs_all_cells_and_ctrl_f2_stops_a_long_one() {
    let long = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";
    let (_dir, mut app) = notebook(&format!("-- %%\nselect 1;\n-- %%\n{long};\n-- %%\nselect 3;\n"));
    connect(&mut app);
    press(&mut app, KeyCode::F(5), KeyModifiers::SHIFT);
    let until = Instant::now() + Duration::from_secs(10);
    while app.sql.running().is_none_or(|(cell, _)| cell != app.sql.book().cells()[1].id) {
        app.sql.drain(&mut app.editor);
        assert!(Instant::now() < until);
    }
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Cell 2 · Running statement 1 of 1 · "), "{rows:#?}");
    press(&mut app, KeyCode::F(2), KeyModifiers::CONTROL);
    settle(&mut app);
    let cells = app.sql.book().cells();
    assert_eq!(cells[0].results[0].state, State::Done);
    assert_eq!(cells[1].results[0].state, State::Stopped);
    assert!(cells[2].results.is_empty());
}

#[test]
fn moving_past_a_cells_last_line_focuses_the_next_and_quit_asks_about_unsaved_cells() {
    let (dir, mut app) = notebook("-- %%\nselect 1;\n-- %% md\n# Notes\n");
    keys(&mut app, &[KeyCode::Down, KeyCode::Down]);
    assert_eq!(app.sql.book().focused(), 1);
    keys(&mut app, &[KeyCode::Up]);
    assert_eq!(app.sql.book().focused(), 0);
    press(&mut app, KeyCode::Down, KeyModifiers::ALT);
    assert_eq!(app.sql.book().focused(), 1);
    type_text(&mut app, "x");
    let rows = screen(&mut app, 80, 24);
    assert!(shows(&rows, "notes.sql •"), "{rows:#?}");
    assert_eq!(press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL), Some(Effect::None));
    assert_eq!(app.sql.dialog(), Some(&Dialog::Unsaved));
    assert!(shows(&screen(&mut app, 80, 24), "Quit without saving"));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL), Some(Effect::None));
    assert_eq!(press(&mut app, KeyCode::Char('d'), KeyModifiers::NONE), Some(Effect::Quit));
    assert_eq!(std::fs::read_to_string(dir.path().join("notes.sql")).unwrap(), "-- %%\nselect 1;\n-- %% md\n# Notes\n", "discarding writes nothing");
}

#[test]
fn run_selection_waits_for_a_selection() {
    let (_dir, mut app) = notebook("select 1; select 2;");
    connect(&mut app);
    keys(&mut app, &[KeyCode::F(10)]);
    assert!(shows(&screen(&mut app, 100, 40), "Run Selection — Select text in the focused cell first"));
    keys(&mut app, &[KeyCode::Esc]);
    // Shift+End from the start selects the whole line: Run sends exactly that text.
    press(&mut app, KeyCode::Home, KeyModifiers::CONTROL);
    for _ in 0.."select 1;".len() { press(&mut app, KeyCode::Right, KeyModifiers::SHIFT); }
    keys(&mut app, &[KeyCode::F(5)]);
    settle(&mut app);
    let results = &app.sql.book().cells()[0].results;
    assert_eq!(results.iter().map(|s| s.sql.as_str()).collect::<Vec<_>>(), ["select 1"]);
}

#[test]
fn completion_opens_over_the_notebook_and_enter_takes_the_suggestion() {
    let (_dir, mut app) = notebook("-- %%\n\n-- %%\nselect 2;\n");
    connect(&mut app);
    for c in "select * from t".chars() { keys(&mut app, &[KeyCode::Char(c)]); }
    // The editor's SQL worker answers on its own thread.
    let until = Instant::now() + Duration::from_secs(10);
    while app.editor.state().completion().is_none_or(|c| c.rows().next().is_none()) {
        settle(&mut app);
        assert!(Instant::now() < until, "no suggestions");
        std::thread::sleep(Duration::from_millis(5));
    }
    let rows = screen(&mut app, 80, 12);
    let completion = app.editor.state().completion().map(|c| c.rows().map(|r| r.label.clone()).collect::<Vec<_>>());
    assert!(completion.as_ref().is_some_and(|rows| rows.iter().any(|r| r == "t")), "{completion:?}");
    // The list is drawn, below the one-line cell over the next cell's text.
    assert!(rows.iter().any(|r| r.contains("›t  Explicit catalog snapshot")), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert!(app.editor.state().completion().is_none());
    assert_eq!(app.sql.cell_text(0, &app.editor).as_ref(), "select * from t");
    // A dialog draws over the list.
    for c in " x".chars() { keys(&mut app, &[KeyCode::Char(c)]); }
    keys(&mut app, &[KeyCode::F(10)]);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn history_lists_run_statements_and_typing_filters_them() {
    let (_dir, mut app) = notebook("select 1;\nselect label from t;");
    connect(&mut app);
    keys(&mut app, &[KeyCode::F(5)]);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(10)]);
    let at = sql_core::MENU.iter().position(|c| *c == sql_core::Command::History).unwrap();
    for _ in 0..at { keys(&mut app, &[KeyCode::Down]); }
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 100, 20);
    assert!(shows(&rows, "select label from t · just now · ") && shows(&rows, "3 rows · done"), "{rows:#?}");
    type_text(&mut app, "label");
    assert_eq!(app.sql.dialog(), Some(&Dialog::History { selected: 0, filter: "label".into() }));
    let rows = screen(&mut app, 100, 20);
    assert!(!shows(&rows, "select 1 ·"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(app.sql.cell_text(0, &app.editor).as_ref(), "select 1;\nselect label from t;", "typing went to the list");
}
