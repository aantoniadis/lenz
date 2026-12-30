use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

use code_core::session::{Command as Code, CommandId, Selection};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{Terminal, backend::TestBackend, style::Color};
use sql_core::{Command, Config, Dialog, MENU, State};

use crate::{App, Area};

#[cfg(all(feature = "ai", unix))]
mod agent;
pub(crate) mod dash;
mod diagram;
mod diff;
mod extras;
mod fields;
mod pivot;
mod plan;
mod resize;

pub(crate) fn config(dir: &Path) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    let mut c = Config::under(Some(config.join("lenz-sql")), Some(state.join("lenz-sql")), Some(dir.join("cache/lenz-sql")), Some(dir.join("data/lenz-sql")),
        lenz_content::theme::ThemePaths::shared_under(&config, &state), Default::default(), true);
    c.exports = Some(dir.to_owned());
    // Lenz Diff's terminal app is looked for beside this, as the terminal app's `main` sets.
    (c.exe, c.terminal) = (Some(dir.join("bin/lenz-sql")), true);
    c
}

pub(crate) const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";
const ENDLESS: &str = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";

/// A folder with a connection list naming one SQLite database built by `setup` (none: no connections).
pub(crate) fn folder(setup: Option<&str>) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    if let Some(setup) = setup {
        let db = dir.path().join("a.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch(setup).unwrap();
        std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"sqlite\"\npath = {:?}\n", db.display().to_string())).unwrap();
    }
    dir
}

/// Lenz SQL with one connection, its console holding `text`, open.
pub(crate) fn console(text: &str) -> (tempfile::TempDir, App, PathBuf) {
    let dir = folder(Some(NUMBERS));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, text).unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    let p = path.clone();
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == p && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    (dir, app, path)
}

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> bool {
    app.handle(Event::Key(KeyEvent::new(code, modifiers)))
}

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes { press(app, code, KeyModifiers::NONE); }
}

fn caret(app: &mut App, at: usize) { app.editor.0.dispatch(Code::Select(Selection { anchor: at, head: at })); }

/// Applies replies and the editor's work until `done` holds.
pub(crate) fn settle_until(app: &mut App, done: impl Fn(&App) -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        app.sql.drain(&mut app.editor);
        while let Ok(c) = app.editor.session().completions().try_recv() { app.editor.0.apply(c); }
        app.sql.sync(&mut app.editor);
        if done(app) { return; }
        assert!(Instant::now() < until, "not settled: {:?}", app.sql.status(app.editor.session()));
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub(crate) fn settle(app: &mut App) { settle_until(app, |app| !app.sql.busy()); }

/// The screen's text, one string per row.
pub(crate) fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect()
}

fn shows(rows: &[String], text: &str) -> bool { rows.iter().any(|row| row.contains(text)) }

const SIZES: &[(u16, u16)] = &[(0, 0), (1, 1), (2, 1), (5, 2), (12, 3), (20, 6), (40, 10), (100, 30)];

fn sqls(app: &App) -> Vec<String> { app.sql.results(app.editor.session()).unwrap().statements.iter().map(|s| s.sql.clone()).collect() }
fn states(app: &App) -> Vec<State> { app.sql.results(app.editor.session()).unwrap().statements.iter().map(|s| s.state.clone()).collect() }

#[test]
fn without_connections_every_size_renders_and_says_how_to_add_one() {
    let dir = folder(None);
    let mut app = App::new(config(dir.path()));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, sql_core::START.0) && shows(&rows, "PostgreSQL") && shows(&rows, "Open a .sql file"), "{rows:#?}");
}

#[test]
fn f9_runs_the_statement_at_the_caret_and_the_pane_shows_its_result() {
    let text = "select 1;\nselect x, label from t order by x;\nselect 3;\n";
    let (_dir, mut app, path) = console(text);
    let rows = screen(&mut app, 140, 30);
    assert!(rows[0].contains("Numbers  SQLite") && rows[0].contains("Read-only"), "the top bar is Lenz SQL's: {rows:#?}");
    assert!(!shows(&rows, "LSP"), "no language server item");
    caret(&mut app, text.find("select x").unwrap() + 3);
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    assert_eq!(sqls(&app), ["select x, label from t order by x"]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, " ✓ t ◇ × ") && shows(&rows, "3 rows · "), "the tab has its table's name, a pin and a ×: {rows:#?}");
    assert!(shows(&rows, "x INTEGER") && shows(&rows, "NULL"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "running changes no file bytes");
}

#[test]
fn shift_f9_runs_the_file_and_ctrl_f2_stops_it_with_the_running_statement_marked() {
    let text = format!("select 1;\n{ENDLESS};\nselect 2;\n");
    let (_dir, mut app, _) = console(&text);
    press(&mut app, KeyCode::F(9), KeyModifiers::SHIFT);
    settle_until(&mut app, |app| app.sql.running().is_some_and(|(_, r)| r.start > 0));
    let rows = screen(&mut app, 120, 30);
    assert!(shows(&rows, "Running statement 2 of 3"), "{rows:#?}");
    // The running statement's text is painted with the mark's colour.
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let mark = app.editor.session().state().palette().banner_bg;
    let buffer = terminal.backend().buffer();
    let y = (0..30).find(|&y| (0..120).map(|x| buffer[(x, y)].symbol()).collect::<String>().contains("with recursive")).unwrap();
    let x = (0..120u16).find(|&x| buffer[(x, y)].symbol() == "w").unwrap();
    assert_eq!(buffer[(x, y)].bg, Color::Rgb((mark >> 16) as u8, (mark >> 8) as u8, mark as u8));
    press(&mut app, KeyCode::F(2), KeyModifiers::CONTROL);
    settle(&mut app);
    assert_eq!(states(&app), [State::Done, State::Stopped, State::Skipped]);
    assert_eq!(app.editor.session().state().host_mark(app.editor.session().state().active().unwrap()), None);
}

#[test]
fn the_grid_moves_sorts_filters_pages_and_opens_a_value() {
    let many = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000) select i, 'row ' || i from n";
    let (_dir, mut app, _) = console(many);
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6)]);
    assert_eq!(app.sql.area(), Area::Results);
    screen(&mut app, 80, 24);
    keys(&mut app, &[KeyCode::PageDown, KeyCode::PageDown, KeyCode::PageUp]);
    let cursor = |app: &App| app.sql.results(app.editor.session()).unwrap().statements[0].cursor;
    assert_eq!(cursor(&app).0, app.grid_page, "a page is the rows the grid showed");
    keys(&mut app, &[KeyCode::Home]);
    assert_eq!(cursor(&app).0, 0);
    keys(&mut app, &[KeyCode::Char('s'), KeyCode::Char('s')]);
    assert_eq!(app.sql.results(app.editor.session()).unwrap().statements[0].order[0], sql_core::result::PAGE - 1, "descending");
    keys(&mut app, &[KeyCode::Char('f')]);
    settle(&mut app);
    assert_eq!(app.sql.results(app.editor.session()).unwrap().statements[0].rows.len(), 2 * sql_core::result::PAGE);
    keys(&mut app, &[KeyCode::Char('/'), KeyCode::Char('9'), KeyCode::Char('9'), KeyCode::Enter]);
    assert_eq!(app.sql.results(app.editor.session()).unwrap().statements[0].view.filter, "99");
    keys(&mut app, &[KeyCode::Right, KeyCode::Enter]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Value { .. })), "{:?}", app.sql.dialog());
    assert!(shows(&screen(&mut app, 80, 24), "row 99"));
    keys(&mut app, &[KeyCode::Esc, KeyCode::Esc]);
    assert_eq!((app.sql.dialog(), app.sql.area()), (None, Area::Editor));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn the_grid_is_a_table_whose_selection_copies_and_survives_the_wheel() {
    use base64::Engine;
    let many = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 300) select i, 'row ' || i as label from n";
    let (_dir, mut app, _) = console(many);
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "1│") && shows(&rows, "│"), "row numbers and column lines: {rows:#?}");
    let at = |app: &App, cell: crate::Cell| app.cells_at.iter().find(|(_, c)| *c == cell).map(|(r, _)| (r.x, r.y)).unwrap_or_else(|| panic!("{cell:?} is drawn"));
    let mouse = |app: &mut App, kind: MouseEventKind, (column, row): (u16, u16), modifiers: KeyModifiers| { app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers })); };
    let copied = |app: &mut App| {
        let mut out = Vec::new();
        app.editor.0.flush_clipboard(&mut out).unwrap();
        let out = String::from_utf8(out).unwrap();
        let encoded = out.strip_prefix("\x1b]52;c;").and_then(|o| o.strip_suffix('\x07')).unwrap_or_else(|| panic!("an OSC 52 copy: {out:?}"));
        String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()).unwrap()
    };
    // A click selects, a Shift+click extends, Ctrl+C copies; Y adds the names.
    let first = at(&app, crate::Cell::Value(0, 0));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), first, KeyModifiers::NONE);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), first, KeyModifiers::NONE);
    assert_eq!(app.sql.area(), Area::Results);
    let corner = at(&app, crate::Cell::Value(2, 1));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), corner, KeyModifiers::SHIFT);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), corner, KeyModifiers::NONE);
    press(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(copied(&mut app), "1\trow 1\n2\trow 2\n3\trow 3");
    press(&mut app, KeyCode::Char('Y'), KeyModifiers::SHIFT);
    assert_eq!(copied(&mut app), "i\tlabel\n1\trow 1\n2\trow 2\n3\trow 3");
    // Shift+Down extends; a drag extends to where it ends.
    press(&mut app, KeyCode::Down, KeyModifiers::SHIFT);
    keys(&mut app, &[KeyCode::Char('y')]);
    assert_eq!(copied(&mut app).lines().count(), 4);
    screen(&mut app, 100, 30);
    let (start, end) = (at(&app, crate::Cell::Value(1, 0)), at(&app, crate::Cell::Value(4, 0)));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), start, KeyModifiers::NONE);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), end, KeyModifiers::NONE);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), end, KeyModifiers::NONE);
    keys(&mut app, &[KeyCode::Char('y')]);
    assert_eq!(copied(&mut app), "2\n3\n4\n5");
    // The wheel scrolls the rows and keeps the selection.
    mouse(&mut app, MouseEventKind::ScrollDown, end, KeyModifiers::NONE);
    mouse(&mut app, MouseEventKind::ScrollDown, end, KeyModifiers::NONE);
    let rows = screen(&mut app, 100, 30);
    assert!(!rows.iter().any(|r| r.contains(" 1│")), "the rows scrolled: {rows:#?}");
    keys(&mut app, &[KeyCode::Char('y')]);
    assert_eq!(copied(&mut app), "2\n3\n4\n5", "the selection stayed");
    // A row number selects its row; a header sorts.
    let row = at(&app, crate::Cell::Row(7));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), row, KeyModifiers::NONE);
    keys(&mut app, &[KeyCode::Char('y')]);
    assert_eq!(copied(&mut app), "8\trow 8");
    let head = at(&app, crate::Cell::Head(0));
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), head, KeyModifiers::NONE);
    assert_eq!(app.sql.results(app.editor.session()).unwrap().statements[0].view.sort, Some((0, true)));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn f7_lists_lenz_sqls_commands_with_their_reasons_and_about_scrolls_in_a_tiny_terminal() {
    let dir = folder(None);
    let mut app = App::new(config(dir.path()));
    keys(&mut app, &[KeyCode::F(7)]);
    // Tall enough for the whole menu.
    let rows = screen(&mut app, 120, 120);
    assert!(rows.iter().any(|r| r.contains("Run Statement — Open an SQL file first") && r.trim_end().ends_with("F9 │")), "{rows:#?}");
    assert!(shows(&rows, " Run ──") && shows(&rows, " Edit Rows ──") && shows(&rows, "Type a command's name"), "headings and the filter: {rows:#?}");
    assert!(shows(&rows, "About Lenz SQL"));
    let at = sql_core::MENU.iter().position(|c| *c == Command::About).unwrap();
    for _ in 0..at { keys(&mut app, &[KeyCode::Down]); }
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::About));
    screen(&mut app, 20, 5);
    keys(&mut app, &[KeyCode::End]);
    assert!(app.dialog_top > 0 && app.dialog_top == app.dialog_max);
    keys(&mut app, &[KeyCode::Up]);
    assert_eq!(app.dialog_top, app.dialog_max - 1);
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((app.sql.dialog(), app.dialog_top), (None, 0));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

#[test]
fn a_dialog_holds_the_keys_and_the_file_stays_unchanged() {
    let (_dir, mut app, path) = console("select 1;");
    keys(&mut app, &[KeyCode::F(7)]);
    for c in "drop".chars() { keys(&mut app, &[KeyCode::Char(c)]); }
    keys(&mut app, &[KeyCode::Backspace, KeyCode::Delete]);
    app.handle(Event::Paste("xyz".into()));
    app.key(KeyEvent { kind: KeyEventKind::Release, ..KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE) });
    assert!(matches!(app.sql.dialog(), Some(Dialog::Commands { .. })));
    keys(&mut app, &[KeyCode::Esc]);
    let view = app.editor.session().state().view(app.editor.session().state().active().unwrap().id()).unwrap();
    assert_eq!(view.snapshot().copy_range(0..view.snapshot().len_bytes()).unwrap(), "select 1;", "nothing reached the editor");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// A paste goes where the keys go: with the grid or the panel holding them it reaches no text, as in the window.
#[test]
fn a_paste_with_the_grid_or_the_panel_holding_the_keys_leaves_the_console_unchanged() {
    let (_dir, mut app, path) = console("select 1;");
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    press(&mut app, KeyCode::F(6), KeyModifiers::NONE);
    assert_eq!(app.sql.area(), Area::Results);
    app.handle(Event::Paste("xyz".into()));
    assert_eq!(active_text(&app), "select 1;", "a paste with the grid holding the keys");
    // The grid's filter takes one.
    keys(&mut app, &[KeyCode::Char('/')]);
    app.handle(Event::Paste("1".into()));
    assert_eq!(app.sql.filtering(app.editor.session()), Some("1"));
    keys(&mut app, &[KeyCode::Esc]);
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    assert_eq!(app.sql.area(), Area::Panel);
    app.handle(Event::Paste("xyz".into()));
    assert_eq!(active_text(&app), "select 1;", "a paste with the panel holding the keys");
    assert_eq!(app.sql.panel().filter(), None, "the panel's filter took no paste");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// Lenz Code's question holds the pointer as it holds the keys: a click on another result's tab, the grid or the
/// panel under it changes nothing of Lenz SQL's.
#[test]
fn a_click_under_lenz_codes_question_changes_nothing() {
    let (_dir, mut app, _path) = console("select 1; select 2;");
    press(&mut app, KeyCode::F(9), KeyModifiers::SHIFT);
    settle(&mut app);
    screen(&mut app, 100, 30);
    let shown = app.sql.results(app.editor.session()).unwrap().shown;
    caret(&mut app, 19);
    keys(&mut app, &[KeyCode::Char(' ')]);
    keys(&mut app, &menu_row(&Command::Quit));
    assert!(app.editor.0.modal(), "Lenz Code asks about the unsaved console");
    screen(&mut app, 100, 30);
    let other = app.tabs_at.iter().find(|(_, i)| *i != shown).cloned().expect("a second result's tab");
    let y = app.pane_at.y;
    click(&mut app, other.0.start, y);
    click(&mut app, 5, 2);
    assert!(app.editor.0.modal(), "the question is still open");
    assert_eq!(app.sql.results(app.editor.session()).unwrap().shown, shown, "the shown result");
    assert_eq!((app.sql.area(), app.sql.panel().selected(), app.sql.dialog()), (Area::Editor, None, None));
}

/// The panel's edge drag ends on the button's release even when a dialog opened over it, so a later drag elsewhere
/// leaves its width alone; a panel too narrow to show + and × takes no clicks on them.
#[test]
fn the_panels_edge_drag_ends_on_release_and_its_title_takes_only_the_buttons_it_shows() {
    let (_dir, mut app, _path) = console("select 1;");
    screen(&mut app, 100, 30);
    let width = app.sql.panel().width;
    let mouse = |kind, column| Event::Mouse(MouseEvent { kind, column, row: 5, modifiers: KeyModifiers::NONE });
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), width));
    press(&mut app, KeyCode::F(7), KeyModifiers::NONE);
    app.handle(mouse(MouseEventKind::Up(MouseButton::Left), width));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 60));
    app.handle(mouse(MouseEventKind::Drag(MouseButton::Left), 70));
    app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 70));
    assert_eq!(app.sql.panel().width, width, "a drag in Lenz Code's view after the release");
    // Twenty columns give the panel ten: its title shows neither + nor ×, and a click there opens and hides nothing.
    let rows = screen(&mut app, 20, 10);
    assert!(!rows[1].contains('+') && !rows[1].contains('×'), "{rows:#?}");
    let right = app.panel_at.right();
    click(&mut app, right - 4, 1);
    click(&mut app, right - 2, 1);
    assert_eq!((app.sql.dialog(), app.sql.panel().shown), (None, true));
}

#[test]
fn lenz_codes_menu_and_status_under_the_host_show_no_hidden_command() {
    let (_dir, mut app, _) = console("select 1;");
    let host = sql_core::host();
    keys(&mut app, &[KeyCode::F(10)]);
    let rows = screen(&mut app, 120, 40);
    assert!(!shows(&rows, code_core::chrome::ABOUT_TITLE), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    for id in [CommandId::GitBranches, CommandId::About, CommandId::ShowTerminal] {
        // The user's shells are hidden by the session, whose terminals an agent uses.
        assert!(host.hides(id) || id == CommandId::ShowTerminal);
        assert_eq!(app.editor.session().disabled(id), Some(code_core::session::HOST_HIDDEN));
        assert!(app.editor.session().command_menu().iter().all(|a| a.id != id));
    }
    // Lenz Code's keys for hidden commands do nothing: Ctrl+Alt+T would show its terminal.
    press(&mut app, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    assert!(!app.editor.session().state().terminal().any_shown(), "the terminal stays hidden");
}

#[test]
fn the_pane_heading_resizes_and_its_tabs_show_a_result() {
    let (_dir, mut app, _) = console("select 1; select 2;");
    press(&mut app, KeyCode::F(9), KeyModifiers::SHIFT);
    settle(&mut app);
    screen(&mut app, 100, 30);
    let pane = app.pane_at;
    let mouse = |kind, column, row| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    let (tab, _) = app.tabs_at[1].clone();
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), tab.start, pane.y));
    assert_eq!(app.sql.results(app.editor.session()).unwrap().shown, 1);
    let end = pane.right() - 1;
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), end, pane.y));
    app.handle(mouse(MouseEventKind::Drag(MouseButton::Left), end, 10));
    app.handle(mouse(MouseEventKind::Up(MouseButton::Left), end, 10));
    screen(&mut app, 100, 30);
    assert_eq!(app.pane_at.y, 10, "dragged up to row 10");
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), app.pane_at.x + 5, app.pane_at.y + 2));
    assert_eq!(app.sql.area(), Area::Results, "a click in the grid gives it the keys");
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 50, 3));
    assert_eq!(app.sql.area(), Area::Editor, "a click in Lenz Code's view takes them back");
}

#[test]
fn quit_goes_through_lenz_codes_close_and_asks_about_unsaved_files() {
    let (_dir, mut app, path) = console("select 1;");
    caret(&mut app, 9);
    keys(&mut app, &[KeyCode::Char(' ')]);
    assert!(app.editor.session().state().tab_dirty(app.editor.session().state().active().unwrap().id()));
    keys(&mut app, &[KeyCode::F(7)]);
    let at = sql_core::MENU.iter().position(|c| *c == Command::Quit).unwrap();
    for _ in 0..at { keys(&mut app, &[KeyCode::Down]); }
    assert!(!press(&mut app, KeyCode::Enter, KeyModifiers::NONE), "unsaved: asked first");
    assert!(app.editor.0.modal(), "Lenz Code's close question is open");
    assert!(!press(&mut app, KeyCode::Esc, KeyModifiers::NONE), "cancelled");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// The run controls drawn in Lenz Code's gutter, by line: the glyph in the run column's cell.
fn gutter(app: &mut App, lines: usize) -> Vec<(usize, String)> {
    let rows = screen(app, 100, 30);
    (0..lines).filter_map(|line| {
        let (x, y) = app.editor.0.run_control_cell(line)?;
        Some((line, rows[y as usize].chars().nth(x as usize)?.to_string()))
    }).collect()
}

fn click_gutter(app: &mut App, line: usize) {
    let (column, row) = app.editor.0.run_control_cell(line).expect("a run control");
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }
    settle_until(app, |app| !app.sql.busy());
}

#[test]
fn a_click_on_a_statements_gutter_control_runs_it_and_an_outcome_shows_its_result() {
    let text = "select 1;\nselect nope;\nselect 3;";
    let (_dir, mut app, path) = console(text);
    caret(&mut app, 0);
    let marks = |app: &mut App| gutter(app, 3).into_iter().map(|(l, g)| format!("{l}{g}")).collect::<Vec<_>>();
    assert_eq!(marks(&mut app), ["0▶", "1▶", "2▶"]);
    click_gutter(&mut app, 1);
    assert_eq!(sqls(&app), ["select nope"]);
    assert_eq!(marks(&mut app), ["0▶", "1✗", "2▶"]);
    click_gutter(&mut app, 2);
    assert_eq!(marks(&mut app), ["0▶", "1▶", "2✓"]);
    assert_eq!(app.editor.session().state().selection().map(|s| s.head), Some(0), "the caret stays");
    assert!(!app.editor.session().state().test_results().running());
    // Run File, then Stop: the stopped and skipped marks, and an outcome's click shows its tab.
    let endless = format!("select 1;\n{ENDLESS};\nselect 3;");
    app.editor.0.dispatch(Code::SelectAll);
    app.editor.0.dispatch(Code::InsertText { text: endless, kind: code_core::text::EditKind::Paste });
    press(&mut app, KeyCode::Home, KeyModifiers::CONTROL);
    press(&mut app, KeyCode::F(9), KeyModifiers::SHIFT);
    settle_until(&mut app, |app| app.sql.running().is_some_and(|(_, r)| r.start > 0));
    assert_eq!(marks(&mut app), ["0✓", "1●", "2▶"]);
    press(&mut app, KeyCode::F(2), KeyModifiers::CONTROL);
    settle_until(&mut app, |app| !app.sql.busy());
    assert_eq!(marks(&mut app), ["0✓", "1○", "2○"]);
    click_gutter(&mut app, 2);
    assert_eq!((app.sql.results(app.editor.session()).unwrap().shown, states(&app)), (2, vec![State::Done, State::Stopped, State::Skipped]));
    assert_eq!(std::fs::read_to_string(path).unwrap(), text, "nothing was saved");
}

/// Types `text` into the focused field as keys.
fn type_text(app: &mut App, text: &str) {
    for c in text.chars() { press(app, KeyCode::Char(c), KeyModifiers::NONE); }
}

fn menu_row(command: &Command) -> Vec<KeyCode> {
    let mut codes = vec![KeyCode::F(7)];
    codes.extend(std::iter::repeat_n(KeyCode::Down, MENU.iter().position(|c| c == command).unwrap()));
    codes.push(KeyCode::Enter);
    codes
}

#[test]
fn the_connection_form_adds_tests_and_edits_through_keys_and_holds_every_key() {
    let (dir, mut app, path) = console("select 1;\n");
    let list = dir.path().join("config/lenz-sql/connections.toml");
    rusqlite::Connection::open(dir.path().join("config/lenz-sql/b.db")).unwrap().execute_batch(NUMBERS).unwrap();
    let before = std::fs::read_to_string(&list).unwrap();
    keys(&mut app, &menu_row(&Command::AddConnection));
    assert!(matches!(app.sql.dialog(), Some(Dialog::Form(_))));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // Enter with nothing typed: refused with the field's reason, no bytes written.
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Add Connection") && shows(&rows, "Required"), "{rows:#?}");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), before);
    type_text(&mut app, "Bee");
    keys(&mut app, &[KeyCode::Tab]);
    app.handle(Event::Paste("b.\ndb".into()));
    keys(&mut app, &[KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Enter]);
    settle_until(&mut app, |app| !matches!(app.sql.dialog(), Some(Dialog::Form(f)) if matches!(f.test, sql_core::Probe::Testing(_) | sql_core::Probe::Idle)));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Opened read-only: 1 table or view"), "{rows:#?}");
    // Shift+Tab back to Id, then forward to Save; a narrow box keeps the focused button in view.
    press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    keys(&mut app, &[KeyCode::Tab, KeyCode::Tab]);
    let rows = screen(&mut app, 30, 8);
    assert!(shows(&rows, "›Save‹"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(std::fs::read_to_string(&list).unwrap(), format!("{before}\n[[connection]]\nname = \"Bee\"\nkind = \"sqlite\"\npath = \"b.db\"\n"));
    assert!(app.sql.consoles().join("Bee/console.sql").exists());
    // Edit: a rename writes the id; Esc in a form closes it.
    keys(&mut app, &menu_row(&Command::EditConnection));
    keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
    keys(&mut app, &[KeyCode::Backspace, KeyCode::Backspace]);
    type_text(&mut app, "ar");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.notice(), Some("Saved Bar"));
    assert!(std::fs::read_to_string(&list).unwrap().ends_with("name = \"Bar\"\nkind = \"sqlite\"\npath = \"b.db\"\nid = \"Bee\"\n"));
    keys(&mut app, &menu_row(&Command::AddConnection));
    type_text(&mut app, "x");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;\n", "keys typed in the form never reached the console");
    assert_eq!(app.editor.session().state().active().and_then(|t| app.editor.session().state().view(t.id())).map(|v| v.snapshot().len_bytes()), Some(10));
}

#[test]
fn delete_asks_whether_to_keep_the_consoles_folder() {
    let (dir, mut app, _) = console("select 1;\n");
    keys(&mut app, &menu_row(&Command::DeleteConnection));
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Delete Numbers") && shows(&rows, "— Close its") || !cfg!(target_os = "linux"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(std::fs::read_to_string(dir.path().join("config/lenz-sql/connections.toml")).unwrap(), "");
    assert!(app.sql.consoles().join("Numbers/console.sql").exists());
}

fn click(app: &mut App, column: u16, row: u16) {
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    }
    settle(app);
}

/// Opens the list of chart kinds by its name in the side bar, and types `find`.
pub(crate) fn choose_kind(app: &mut App, find: &str) {
    screen(app, 100, 30);
    click_control(app, &Command::ChooseChartKind);
    keys(app, &find.chars().map(KeyCode::Char).collect::<Vec<_>>());
}

/// A click on the drawn control (the results heading's or the chart side bar's) that runs `command`.
pub(crate) fn click_control(app: &mut App, command: &Command) {
    let Some((at, _)) = app.controls_at.iter().find(|(_, c)| c == command).cloned() else { panic!("{command:?} is drawn: {:?}", app.controls_at) };
    click(app, at.x, at.y);
}

fn active_text(app: &App) -> String { buffer(app.editor.session()) }

/// The active file's text as Lenz Code holds it, saved or not.
pub(crate) fn buffer(session: &code_core::session::Session) -> String {
    let s = session.state();
    s.active().and_then(|t| s.view(t.id())).and_then(|v| { let snap = v.snapshot(); snap.copy_range(0..snap.len_bytes()) }).unwrap_or_default()
}

#[test]
fn the_database_panel_opens_a_console_reads_the_schema_and_hides_by_keys_and_the_pointer() {
    let dir = folder(Some(NUMBERS));
    let mut app = App::new(config(dir.path()));
    settle(&mut app);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 30);
    // Docked on the right after its line: Lenz Code's menu and Back/Forward start the top left.
    let panel = |rows: &[String], n: usize| rows[n].chars().skip(70).collect::<String>();
    assert!(rows[0].starts_with(" ☰") && panel(&rows, 1).starts_with(" Database") && panel(&rows, 2).starts_with(" ▸ S Numbers"), "{rows:#?}");
    assert_eq!(rows[1].chars().nth(69), Some('│'), "the panel's line is on its left");
    // Terminals draw no SVG: a connection's kind is its letter in the kind's brand colour (SQLite's blue here).
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let (cell, p) = (terminal.backend().buffer()[(73, 2)].clone(), app.editor.session().state().palette().clone());
    let Color::Rgb(r, g, b) = cell.bg else { panic!("{:?}", cell.bg) };
    let rgb = app.sql.panel().rows()[0].icon(&p).color_on(&p, u32::from_be_bytes([0, r, g, b]));
    assert_eq!((cell.symbol(), cell.fg), ("S", Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)));
    // A click on a node opens it; on a console, opens the console in Lenz Code's view.
    click(&mut app, 80, 2);
    click(&mut app, 80, 3);
    let rows = screen(&mut app, 100, 30);
    assert!(panel(&rows, 3).starts_with("▎  ▾ \u{eaf7} Consoles") && panel(&rows, 4).starts_with("       \u{eae9} console.sql")
        && panel(&rows, 5).starts_with("   ▸ \u{eace} Schema"), "{rows:#?}");
    click(&mut app, 80, 4);
    let console = app.sql.consoles().join("Numbers/console.sql");
    settle_until(&mut app, |app| app.editor.session().state().active().is_some_and(|t| t.source() == console && t.loaded()));
    assert_eq!(app.sql.area(), Area::Editor);
    // Keys: Alt+1 to the panel, End to Schema, Right reads it; speed search finds a column by its name, not its type;
    // Esc twice back to the text.
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::End, KeyCode::Right]);
    settle_until(&mut app, |app| app.sql.panel().rows().iter().any(|r| r.label == "t"));
    keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
    let rows = screen(&mut app, 100, 30);
    // A column's type is dimmed at the row's end, its icon in the colour of its kind of literal.
    assert!(panel(&rows, 7).starts_with("         \u{ea90} x ") && panel(&rows, 7).trim_end().ends_with("INTEGER")
        && panel(&rows, 8).starts_with("         \u{eb8d} label ") && panel(&rows, 8).trim_end().ends_with("TEXT"), "{rows:#?}");
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buf = terminal.backend().buffer().clone();
    assert_eq!(buf[(98, 7)].fg, Color::from_u32(p.dim), "the type is dimmed");
    assert_ne!(buf[(79, 7)].fg, buf[(79, 8)].fg, "a number's icon and a text's differ in colour");
    keys(&mut app, &[KeyCode::Char('l'), KeyCode::Char('a')]);
    assert_eq!(app.sql.panel().selected_row().map(|r| r.label.as_str()), Some("label"));
    keys(&mut app, &[KeyCode::Esc, KeyCode::Esc, KeyCode::Char('x')]);
    assert_eq!(app.sql.area(), Area::Editor);
    assert_eq!(active_text(&app), "x");
    assert_eq!(std::fs::read_to_string(&console).unwrap(), "", "typing went to the text, unsaved");
    // Its edge, the line on its left, drags its width: leftwards widens it; × hides it and gives Lenz Code's view the
    // room; Alt+1 shows it with the keys.
    let mouse = |kind, column| Event::Mouse(MouseEvent { kind, column, row: 5, modifiers: KeyModifiers::NONE });
    app.handle(mouse(MouseEventKind::Down(MouseButton::Left), 69));
    app.handle(mouse(MouseEventKind::Drag(MouseButton::Left), 59));
    app.handle(mouse(MouseEventKind::Up(MouseButton::Left), 59));
    assert_eq!(app.sql.panel().width, 40);
    let rows = screen(&mut app, 100, 30);
    assert_eq!(rows[1].chars().nth(59), Some('│'), "{rows:#?}");
    click(&mut app, 98, 1);
    assert!(!app.sql.panel().shown, "{rows:#?}");
    let rows = screen(&mut app, 100, 30);
    assert!(!rows[1].contains("Database") && rows[1].contains("console.sql"), "{rows:#?}");
    assert_eq!(active_text(&app), "x", "hiding changed no document");
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    assert!(app.sql.panel().shown && app.sql.area() == Area::Panel);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::End, KeyCode::Up, KeyCode::Home, KeyCode::PageDown]);
    // The + in its title opens the connection form.
    screen(&mut app, 100, 30);
    click(&mut app, 96, 1);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Form(_))));
}

/// A connection's row: a right-click opens its menu at the pointer, its Edit mark (under the pointer or on the
/// selected row) and F2 open its form, Shift+F10 its menu under the row; each acts on that row's connection, and
/// no key reaches the console under them.
#[test]
fn a_connections_row_menu_and_edit_mark_open_its_form_by_the_pointer_and_keys() {
    let (_dir, mut app, path) = console("select 1;\n");
    let name = |app: &App| match app.sql.dialog() { Some(Dialog::Form(form)) => form.value(sql_core::Field::Name).to_owned(), other => panic!("no form: {other:?}") };
    let at = |kind, column, row| Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
    screen(&mut app, 100, 30);
    // A right-click opens the menu at the pointer, kept inside the screen, with the row selected.
    app.handle(at(MouseEventKind::Down(MouseButton::Right), 80, 2));
    let rows = screen(&mut app, 100, 30);
    assert_eq!(app.sql.dialog(), Some(&Dialog::RowMenu { selected: 0 }));
    assert!(shows(&rows, "Edit Connection…") && shows(&rows, "Delete Connection…"), "{rows:#?}");
    assert_eq!((app.menu_box.y, app.menu_box.right()), (2, 100), "at the pointer's row, pushed left to fit: {:?}", app.menu_box);
    assert_eq!((app.sql.area(), app.sql.panel().selected()), (Area::Panel, Some(0)));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // Keys move in it, typing goes nowhere; Esc closes it; a click beside it closes it too.
    keys(&mut app, &[KeyCode::Down, KeyCode::Char('x')]);
    assert_eq!(app.sql.dialog(), Some(&Dialog::RowMenu { selected: 1 }));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    app.handle(at(MouseEventKind::Down(MouseButton::Right), 80, 2));
    screen(&mut app, 100, 30);
    click(&mut app, 5, 20);
    assert_eq!(app.sql.dialog(), None);
    // A click on its Edit Connection… opens that connection's form without the chooser.
    app.handle(at(MouseEventKind::Down(MouseButton::Right), 80, 2));
    screen(&mut app, 100, 30);
    let b = app.menu_box;
    click(&mut app, b.x + 2, b.y + 1);
    assert_eq!(name(&app), "Numbers");
    keys(&mut app, &[KeyCode::Esc]);
    // The Edit mark at the row's end, drawn under the pointer, opens the form on a click.
    app.handle(at(MouseEventKind::Moved, 80, 2));
    let rows = screen(&mut app, 100, 30);
    assert_eq!(rows[2].chars().nth(98), Some('\u{ea73}'), "{rows:#?}");
    click(&mut app, 98, 2);
    assert_eq!(name(&app), "Numbers");
    keys(&mut app, &[KeyCode::Esc]);
    // F2 edits the selected connection; Shift+F10 opens its menu under the row.
    assert_eq!(app.sql.area(), Area::Panel);
    keys(&mut app, &[KeyCode::Home, KeyCode::F(2)]);
    assert_eq!(name(&app), "Numbers");
    keys(&mut app, &[KeyCode::Esc, KeyCode::Home]);
    press(&mut app, KeyCode::F(10), KeyModifiers::SHIFT);
    assert_eq!(app.sql.dialog(), Some(&Dialog::RowMenu { selected: 0 }));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Refresh Schema"), "{rows:#?}");
    assert!(app.menu_box.y >= 3, "under the row: {:?}", app.menu_box);
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;\n");
    assert_eq!(active_text(&app), "select 1;\n", "no key in the menu or the form reached the console");
}

/// A connection that did not open: Enter or a click on the reason under its row shows it in full, and its row menu's
/// Connect opens it once fixed; Disconnect closes it again.
#[test]
fn a_failed_connections_reason_connect_and_disconnect_by_the_pointer_and_keys() {
    let (dir, mut app, _) = console("select 1;\n");
    let db = app.sql.connections()[0].path.clone();
    let aside = dir.path().join("aside");
    let pick = |app: &mut App, command: &Command| {
        app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Right), column: 80, row: 2, modifiers: KeyModifiers::NONE }));
        let n = sql_core::PANEL_MENU.iter().position(|c| c == command).unwrap();
        keys(app, &vec![KeyCode::Down; n]);
        keys(app, &[KeyCode::Enter]);
        settle(app);
    };
    screen(&mut app, 100, 30);
    pick(&mut app, &Command::Disconnect);
    assert!(app.sql.status(app.editor.0.session()).ends_with("not connected"));
    std::fs::rename(&db, &aside).unwrap();
    pick(&mut app, &Command::Connect);
    let rows = screen(&mut app, 100, 30);
    let why = app.sql.panel().rows()[1].clone();
    assert_eq!(why.item, sql_core::panel::Item::Problem);
    assert!(rows[3].contains(why.label.split_whitespace().next().unwrap()), "under the connection's row: {rows:#?}");
    click(&mut app, 80, 3);
    assert!(shows(&screen(&mut app, 100, 30), "Numbers is not connected"));
    keys(&mut app, &[KeyCode::Esc, KeyCode::Enter]);
    assert!(shows(&screen(&mut app, 100, 30), "Numbers is not connected"), "Enter opens it too");
    keys(&mut app, &[KeyCode::Esc]);
    std::fs::rename(&aside, &db).unwrap();
    pick(&mut app, &Command::Connect);
    assert_eq!(app.sql.ready(&Command::Run, app.editor.0.session()), Ok(()));
    assert_eq!(app.sql.panel().rows().iter().filter(|r| r.item == sql_core::panel::Item::Problem).count(), 0);
}

pub(crate) const SALES: &str = "create table d(day text, total real, city text); with recursive n(i) as (select 0 union all select i + 1 from n where i < 59) \
    insert into d select date('2026-01-01', '+' || i || ' days'), i * 1.5, case i % 2 when 0 then 'Oslo' else 'Kyoto' end from n;";

#[test]
fn a_result_charts_in_braille_and_exports_through_keys() {
    let dir = folder(Some(SALES));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select day, total, city from d;").unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    let p = path.clone();
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == p && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    caret(&mut app, 0);
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::End]);
    screen(&mut app, 100, 30);
    let scrolled = app.grid;
    assert!(scrolled.1 > 0, "the grid scrolled to its last row");
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, " Table  Chart   Export "), "the heading's toggle and button: {rows:#?}");
    // The Chart segment draws the chart at once, its side bar on the right.
    click_control(&mut app, &Command::ShowChart);
    let rows = screen(&mut app, 100, 30);
    assert_eq!(app.sql.dialog(), None);
    assert!(shows(&rows, "Line chart · plotted 60 rows") && shows(&rows, "2026-01-01") && shows(&rows, " Kind   ‹ Line"), "{rows:#?}");
    assert!(rows.iter().any(|r| r.chars().any(|c| ('\u{2801}'..='\u{28ff}').contains(&c))), "braille: {rows:#?}");
    let plot = |app: &App| app.sql.results(app.editor.session()).and_then(|r| r.shown()).and_then(|s| s.plot.clone());
    let settings = |app: &App| app.sql.results(app.editor.session()).and_then(|r| r.shown()).and_then(|s| s.chart.clone()).unwrap();
    // The side bar's rows change it: the kind forward, text refused as Y with its reason, a Y column off and on.
    click_control(&mut app, &Command::ChartKind(sql_core::chart::Kind::Area));
    assert_eq!(plot(&app).unwrap().kind, sql_core::chart::Kind::Area);
    // A click on its name lists every kind; typing finds one.
    choose_kind(&mut app, "");
    let rows = screen(&mut app, 100, 30);
    assert!(sql_core::chart::Kind::ALL.iter().all(|k| shows(&rows, k.label())), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    choose_kind(&mut app, "scat");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!((plot(&app).unwrap().kind, app.sql.dialog()), (sql_core::chart::Kind::Scatter, None));
    choose_kind(&mut app, "bar");
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 100, 30);
    assert!(rows.iter().any(|r| r.contains('█') || r.contains('▄')), "half-block bars: {rows:#?}");
    // The bar is short of rows: the Y columns are there, and the settings left out are a click away.
    assert!(shows(&rows, "■ total") && shows(&rows, "□ city") && !shows(&rows, " Top "), "{rows:#?}");
    click_control(&mut app, &Command::ChartResult);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Top: ‹ All ›") && shows(&rows, "Sort: ‹ As Fetched ›"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    let rows = screen(&mut app, 100, 40);
    assert!(shows(&rows, " Top    ‹ All") && !shows(&rows, "More…"), "a taller bar holds them all: {rows:#?}");
    screen(&mut app, 100, 30);
    click_control(&mut app, &Command::ChartY(2));
    assert_eq!(app.sql.notice(), Some(sql_core::chart::NOT_NUMERIC));
    click_control(&mut app, &Command::ChartY(1));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Choose a Y column"), "the empty chart says why: {rows:#?}");
    click_control(&mut app, &Command::ChartY(1));
    click_control(&mut app, &Command::ChartSeries(Some(2)));
    let rows = screen(&mut app, 100, 36);
    assert!(shows(&rows, "■ Oslo") && shows(&rows, "■ Kyoto"), "the series' colours: {rows:#?}");
    click_control(&mut app, &Command::ChartSeries(None));
    choose_kind(&mut app, "line");
    keys(&mut app, &[KeyCode::Down, KeyCode::Up, KeyCode::Enter]);
    assert_eq!(settings(&app).series, None);
    // Dates grouped by month, and how: offered beside X's other settings, and named over the axis.
    {
        use sql_core::{chart::Measure, dates::Period, group::Aggregate};
        screen(&mut app, 100, 40);
        for period in [Period::Hour, Period::Day, Period::Week, Period::Month] {
            click_control(&mut app, &Command::ChartBy(Some(period)));
            screen(&mut app, 100, 40);
        }
        let rows = screen(&mut app, 100, 40);
        assert!(shows(&rows, "2026-01") && shows(&rows, "2026-02") && shows(&rows, "sum of total") && shows(&rows, "day by month") && shows(&rows, " Value  ‹ Auto (Sum)"), "{rows:#?}");
        click_control(&mut app, &Command::ChartValue(Measure::With(Aggregate::Max)));
        assert_eq!(app.sql.notice(), None);
        let rows = screen(&mut app, 100, 30);
        assert!(shows(&rows, "max of total"), "{rows:#?}");
        for &(w, h) in SIZES { screen(&mut app, w, h); }
        // A narrow pane keeps what is plotted, and leads to the rest.
        let rows = screen(&mut app, 50, 44);
        assert!(shows(&rows, "Series ‹ none ›") && shows(&rows, "■ total") && shows(&rows, "More…"), "{rows:#?}");
        screen(&mut app, 100, 30);
        app.sql.run(Command::ChartValue(Measure::Auto), &mut app.editor).unwrap();
        app.sql.run(Command::ChartBy(None), &mut app.editor).unwrap();
    }
    // The pointer over the plot reads its nearest values on the summary line.
    screen(&mut app, 100, 30);
    let Some(crate::chart::Hit::Across(at, _)) = app.plot_at else { panic!("a plot") };
    app.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: at.x + at.width / 2, row: at.y + 1, modifiers: KeyModifiers::NONE }));
    let rows = screen(&mut app, 100, 30);
    assert!(app.hover.is_some() && rows[28].contains("· total "), "{rows:#?}");
    // Enter lists the same settings for the keys; text as Y is refused there too.
    keys(&mut app, &[KeyCode::Enter]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Done") && shows(&rows, "[ ] Y: city — Not numeric"), "{rows:#?}");
    let before = app.sql.dialog().cloned();
    keys(&mut app, &[KeyCode::End, KeyCode::Up, KeyCode::Char(' ')]);
    assert_eq!(app.sql.notice(), Some(sql_core::chart::NOT_NUMERIC));
    keys(&mut app, &[KeyCode::Home]);
    assert_eq!(app.sql.dialog().cloned(), before);
    // Enter on the kind lists them all, and comes back.
    keys(&mut app, &[KeyCode::Enter, KeyCode::Char('d'), KeyCode::Char('o'), KeyCode::Char('n'), KeyCode::Enter]);
    assert_eq!((plot(&app).unwrap().kind, app.sql.dialog().cloned()), (sql_core::chart::Kind::Donut, before));
    keys(&mut app, &[KeyCode::Right, KeyCode::Right, KeyCode::Right]);
    assert_eq!(plot(&app).unwrap().kind, sql_core::chart::Kind::Scatter, "drawn at once, behind the list");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // A narrow pane puts the settings above the chart.
    let rows = screen(&mut app, 50, 30);
    assert!(rows.iter().any(|r| r.contains("Kind ‹ Scatter ›")), "{rows:#?}");
    // Back to the table by its segment, scrolled as it was; `c` toggles too.
    screen(&mut app, 100, 30);
    click_control(&mut app, &Command::ShowTable);
    let rows = screen(&mut app, 100, 30);
    assert_eq!(app.grid, scrolled);
    assert!(shows(&rows, "2026-03-01") && !shows(&rows, "plotted"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Char('c')]);
    assert_eq!(plot(&app).unwrap().kind, sql_core::chart::Kind::Scatter, "the chart as it was left");
    keys(&mut app, &[KeyCode::Char('c')]);
    // Export opens the export with CSV and its path chosen: Enter saves.
    screen(&mut app, 100, 30);
    click_control(&mut app, &Command::ExportResult);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Format: ‹ CSV ›") && shows(&rows, "console-1.csv"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), None);
    let written = std::fs::read_to_string(dir.path().join("console-1.csv")).unwrap();
    assert!(written.starts_with("day,total,city\r\n2026-01-01,0.0,Oslo\r\n"), "{written}");
    // Export: TSV by Right, a typed name, Enter on Export.
    keys(&mut app, &[KeyCode::Char('e'), KeyCode::Up, KeyCode::Up, KeyCode::Right, KeyCode::Backspace, KeyCode::Backspace, KeyCode::Backspace,
        KeyCode::Char('t'), KeyCode::Char('x'), KeyCode::Char('t'), KeyCode::Down, KeyCode::Down]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Format: ‹ TSV ›") && shows(&rows, "console-1.txt"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), None);
    let written = std::fs::read_to_string(dir.path().join("console-1.txt")).unwrap();
    assert!(written.starts_with("day\ttotal\tcity\n2026-01-01\t0.0\tOslo\n"), "{written}");
    assert_eq!(written.lines().count(), 61);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select day, total, city from d;", "the keys typed in the dialog reached no file");
}

/// A paste into Export's path joins it on one line, as Ctrl+V does in the window; it reaches no text.
#[test]
fn a_paste_into_exports_path_joins_it_on_one_line() {
    let (_dir, mut app, path) = console("select 1;");
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('e')]);
    let export = |app: &App| match app.sql.dialog() { Some(Dialog::Export(e)) => e.path.clone(), other => panic!("{other:?}") };
    let before = export(&app);
    app.handle(Event::Paste("-a\nb".into()));
    assert_eq!(export(&app), format!("{before}-ab"));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((app.sql.dialog(), active_text(&app)), (None, "select 1;".to_owned()));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

#[test]
fn a_postgres_form_steps_through_choices_masks_the_password_and_warns_of_plaintext() {
    let (dir, mut app, _) = console("select 1;\n");
    keys(&mut app, &menu_row(&Command::AddConnection));
    press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    keys(&mut app, &[KeyCode::Right, KeyCode::Right]);
    let form = |app: &App| match app.sql.dialog() { Some(Dialog::Form(f)) => f.clone(), other => panic!("{other:?}") };
    assert_eq!(form(&app).kind, sql_core::connections::Kind::Postgresql);
    // Name, Host, Port, Database, User, then the password's source.
    keys(&mut app, &[KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab]);
    assert_eq!(form(&app).focus, sql_core::Stop::Field(sql_core::Field::Secret));
    type_text(&mut app, "x");
    assert_eq!(form(&app).value(sql_core::Field::Secret), "keyring", "a field with choices takes no typing");
    keys(&mut app, &[KeyCode::Right, KeyCode::Tab]);
    type_text(&mut app, "hunter2");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 120, 40);
    assert!(shows(&rows, "‹ plaintext ›") && shows(&rows, "•••••••") && !shows(&rows, "hunter2"), "{rows:#?}");
    assert!(shows(&rows, "Stored unencrypted in secrets.toml"), "{rows:#?}");
    assert!(shows(&rows, "‹ verify-full ›"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Tab, KeyCode::Left]);
    assert_eq!(form(&app).value(sql_core::Field::Tls), "require");
    keys(&mut app, &[KeyCode::Esc]);
    assert!(!dir.path().join("config/lenz-sql/secrets.toml").exists(), "Cancel stores no password");
    // Redshift: port 5439, and its password only in the keyring or secrets.toml.
    keys(&mut app, &menu_row(&Command::AddConnection));
    press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    keys(&mut app, &[KeyCode::Right, KeyCode::Right, KeyCode::Right]);
    assert_eq!((form(&app).kind, form(&app).value(sql_core::Field::Port)), (sql_core::connections::Kind::Redshift, "5439"));
    keys(&mut app, &[KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Tab, KeyCode::Left]);
    assert_eq!(form(&app).value(sql_core::Field::Secret), "plaintext", "keyring steps back to plaintext, never none");
    keys(&mut app, &[KeyCode::Left]);
    assert_eq!(form(&app).value(sql_core::Field::Secret), "keyring");
    keys(&mut app, &[KeyCode::Esc]);
}

/// A DuckDB console through the terminal's keys, with the `duckdb` CLI on PATH (skipped without one): F9 runs, the
/// header shows DuckDB's types, Ctrl+F2 stops a long query and says the session restarted.
#[test]
fn a_duckdb_console_runs_and_stop_restarts_its_session() {
    let Ok(cli) = sql_core::duckdb::executable(None, Path::new("settings.json")) else { eprintln!("skipped: no duckdb CLI on PATH"); return };
    let dir = folder(None);
    let db = dir.path().join("e.duckdb");
    assert!(std::process::Command::new(cli).args(["-no-agent", "-init", "/dev/null"]).arg(&db)
        .arg("create table t(x int, label varchar, ok boolean); insert into t values (1, 'one', true), (2, '', null);").status().unwrap().success());
    std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Events\"\nkind = \"duckdb\"\npath = {:?}\n", db.display().to_string())).unwrap();
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Events/console.sql");
    let text = "select * from t order by x;\nselect sum(hash(i)) from range(100000000000) r(i);\n";
    std::fs::write(&path, text).unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, |app| app.editor.session().state().active().is_some_and(|t| t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    let rows = screen(&mut app, 120, 30);
    assert!(rows[0].contains("Events  DuckDB") && rows[0].contains("Read-only") && shows(&rows, "x INTEGER") && shows(&rows, "ok BOOLEAN") && shows(&rows, "true"), "{rows:#?}");
    caret(&mut app, text.find("sum(").unwrap());
    keys(&mut app, &[KeyCode::F(9)]);
    settle_until(&mut app, |app| states(app) == [State::Running]);
    std::thread::sleep(Duration::from_millis(200));
    press(&mut app, KeyCode::F(2), KeyModifiers::CONTROL);
    settle(&mut app);
    assert_eq!(states(&app), [State::Stopped]);
    assert!(app.sql.notice().is_some_and(|n| n.contains(sql_core::duckdb::RESTARTED)), "{:?}", app.sql.notice());
    caret(&mut app, 0);
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    assert_eq!(states(&app), [State::Done], "the restarted session runs");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn a_production_connection_asks_for_its_name_and_commit_and_rollback_stay_in_view() {
    let text = "update t set label = 'changed' where x = 1;";
    let (dir, mut app, path) = console(text);
    let list = dir.path().join("config/lenz-sql/connections.toml");
    std::fs::write(&list, std::fs::read_to_string(&list).unwrap() + "production = true\n").unwrap();
    keys(&mut app, &menu_row(&Command::Reload));
    settle(&mut app);
    let db = dir.path().join("a.db");
    let label = || -> String {
        rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
            .query_row("select label from t where x = 1", [], |r| r.get(0)).unwrap()
    };
    let before = std::fs::read(&db).unwrap();
    assert_eq!(app.sql.status(app.editor.session()), "Numbers · SQLite · Production · read-only");
    assert!(app.editor.session().state().host_warns_active());
    // The panel's connection row, the tab and the status item take the error colour.
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let error = Color::from_u32(app.editor.session().state().palette().error);
    let buffer = terminal.backend().buffer().clone();
    let at = |text: &str| (0..30).find_map(|y| { let row: String = (0..100).map(|x| buffer[(x, y)].symbol()).collect(); row.find(text).map(|x| (row[..x].chars().count() as u16, y)) }).unwrap();
    let y = (1..30).find(|&y| (70..100).map(|x| buffer[(x, y)].symbol()).collect::<String>().contains("Numbers")).unwrap();
    assert_eq!(buffer[(75, y)].fg, error, "the Production connection's row");
    let (x, y) = at("Production");
    assert_eq!((y, buffer[(x, y)].fg), (0, error), "and the top bar");
    keys(&mut app, &menu_row(&Command::AllowWrites));
    // The question holds every key: grid letters, Run, the panel's and Lenz Code's keys only type or do nothing.
    type_text(&mut app, "scef/");
    keys(&mut app, &[KeyCode::F(9), KeyCode::F(6), KeyCode::Tab]);
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(app.sql.dialog(), Some(&Dialog::AllowWrites { id: "Numbers".into(), name: "Numbers".into(), typed: "scef/".into() }));
    assert_eq!((active_text(&app), app.sql.area(), app.sql.panel().selected()), (text.to_owned(), Area::Editor, None));
    assert!(app.sql.results(app.editor.session()).is_none_or(|r| r.statements.is_empty()), "nothing ran under the question");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 20, 6);
    assert!(shows(&rows, "Name: scef/"), "a short box keeps the name in view: {rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.notice(), Some("The name does not match: Numbers stays read-only"));
    keys(&mut app, &menu_row(&Command::AllowWrites));
    type_text(&mut app, "x");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((app.sql.dialog(), app.sql.status(app.editor.session())), (None, "Numbers · SQLite · Production · read-only".to_owned()));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);

    keys(&mut app, &menu_row(&Command::AllowWrites));
    app.handle(Event::Paste("Num\nbers".into()));
    keys(&mut app, &[KeyCode::Enter]);
    settle_until(&mut app, |app| app.sql.status(app.editor.session()).ends_with("writes allowed"));
    keys(&mut app, &[KeyCode::F(9)]);
    // A statement that may write on Production asks first; Enter runs it.
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Run on Numbers?") && shows(&rows, "›Run‹"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    settle(&mut app);
    assert_eq!(states(&app), [State::Done]);
    assert_eq!(label(), "one");
    let rows = screen(&mut app, 100, 30);
    let bar = rows.iter().position(|r| r.contains("Transaction open on Numbers")).unwrap_or_else(|| panic!("{rows:#?}"));
    assert!(rows[bar].contains(" Commit   Rollback "));
    // A narrow terminal keeps Rollback, giving the bar's text what room is left.
    for width in [60, 40, 30] {
        let rows = screen(&mut app, width, 12);
        assert!(shows(&rows, " Rollback "), "{width} columns: {rows:#?}");
    }
    let rows = screen(&mut app, 100, 30);
    // A click on Rollback ends the transaction; the row is unchanged.
    let column = rows[bar].find(" Rollback ").map(|x| rows[bar][..x].chars().count() as u16 + 2).unwrap();
    click(&mut app, column, bar as u16);
    settle_until(&mut app, |app| app.sql.notice() == Some("Rolled back Numbers"));
    assert!(!shows(&screen(&mut app, 100, 30), "Transaction open"));
    assert_eq!(label(), "one");
    keys(&mut app, &[KeyCode::F(9), KeyCode::Enter]);
    settle(&mut app);
    keys(&mut app, &menu_row(&Command::Commit));
    settle_until(&mut app, |app| app.sql.notice() == Some("Committed Numbers"));
    assert_eq!(label(), "changed");
}

/// Compare Schemas through the terminal's keys and a paste: the connection with a folder of `.sql` files; the core
/// hands Lenz Diff's terminal app to the run loop, and the typing reached no file.
#[test]
fn compare_schemas_writes_the_connections_ddl_and_hands_over_lenz_diff() {
    let (dir, mut app, path) = console("select 1;");
    let dir = dir.path().to_owned();
    std::fs::create_dir_all(dir.join("snap/tables")).unwrap();
    let row = MENU.iter().position(|c| *c == Command::CompareSchemas).unwrap();
    press(&mut app, KeyCode::F(7), KeyModifiers::NONE);
    keys(&mut app, &[KeyCode::Down].repeat(row));
    keys(&mut app, &[KeyCode::Enter]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Compare(c)) if (c.left, c.right) == (0, 1)));
    keys(&mut app, &[KeyCode::Up, KeyCode::Char('s')]);
    app.handle(Event::Paste("nap\n".into()));
    assert!(matches!(app.sql.dialog(), Some(Dialog::Compare(c)) if c.folder == "snap"));
    let rows = screen(&mut app, 80, 24);
    assert!(shows(&rows, "Right: ‹ Folder of .sql files ›") && shows(&rows, "Folder: snap"), "{rows:#?}");
    // Without Lenz Diff the notice says where Lenz looked.
    keys(&mut app, &[KeyCode::Down, KeyCode::Enter]);
    settle_until(&mut app, |app| app.sql.notice().is_some_and(|n| n.contains("Lenz Diff")));
    assert!(app.sql.notice().unwrap().contains(&dir.join("bin/lenz-diff-tui").display().to_string()), "{:?}", app.sql.notice());
    // The status bar cuts the path short; the dialog shows it, wrapped.
    assert!(matches!(app.sql.dialog(), Some(Dialog::Value { text, .. }) if Some(text.as_str()) == app.sql.notice()));
    let rows = screen(&mut app, 80, 24);
    let flat: String = rows.iter().map(|r| r.replace('│', "").trim().to_owned()).collect();
    assert!(flat.contains(&dir.join("bin/lenz-diff-tui").display().to_string()), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.take_launch(), None);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/lenz-diff-tui"), "").unwrap();
    press(&mut app, KeyCode::F(7), KeyModifiers::NONE);
    keys(&mut app, &[KeyCode::Down].repeat(row));
    keys(&mut app, &[KeyCode::Enter]);
    keys(&mut app, &[KeyCode::Up, KeyCode::Char('s'), KeyCode::Char('n'), KeyCode::Char('a'), KeyCode::Char('p'), KeyCode::Down, KeyCode::Enter]);
    settle_until(&mut app, |app| app.sql.notice().is_some_and(|n| n.starts_with("Comparing")));
    let launch = app.sql.take_launch().expect("Lenz Diff's terminal app");
    assert_eq!(launch.program, dir.join("bin/lenz-diff-tui").display().to_string());
    assert_eq!(launch.args[2], dir.join("snap").display().to_string());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;", "the keys typed in the dialog reached no file");
}

const KEYED: &str = "create table k(id integer primary key, name text, doc text); insert into k values (1, 'a', '{\"n\":1}'), (2, 'b', null);";

/// The table view through the terminal's keys: F4 opens a panel table, Enter types in a cell, n stages NULL, Delete
/// marks a row (struck through), Ctrl+S applies once writes are allowed, and the heading offers Apply and Discard.
#[test]
fn a_table_opens_from_the_panel_and_its_cells_edit_and_apply_by_keys() {
    let dir = folder(Some(KEYED));
    let db = dir.path().join("a.db");
    let names = || rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .prepare("select coalesce(name, 'NULL') from k order by id").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>();
    let mut app = App::new(config(dir.path()));
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::Right, KeyCode::End, KeyCode::Right]);
    settle_until(&mut app, |app| app.sql.panel().rows().iter().any(|r| r.label == "k"));
    keys(&mut app, &[KeyCode::Down, KeyCode::F(4)]);
    settle_until(&mut app, |app| app.sql.results(app.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.edit.is_some()) && !app.sql.busy());
    assert_eq!(app.sql.area(), Area::Results);
    keys(&mut app, &[KeyCode::Right, KeyCode::Enter]);
    type_text(&mut app, "z");
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "az"), "the cell's field shows the typing: {rows:#?}");
    keys(&mut app, &[KeyCode::Enter, KeyCode::Down, KeyCode::Char('n'), KeyCode::Delete]);
    let shown = |app: &App| app.sql.results(app.editor.session()).and_then(|r| r.shown()).map(|s| (s.mark(0, 1), s.mark(1, 1), s.edits.count()));
    assert_eq!(shown(&app), Some((sql_core::table::Mark::Edited, sql_core::table::Mark::Deleted, 2)));
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer().clone();
    let text: Vec<String> = (0..30).map(|y| (0..100).map(|x| buffer[(x, y)].symbol()).collect()).collect();
    assert!(shows(&text, " Discard   Allow Writes… "), "read-only, the heading offers Allow Writes: {text:#?}");
    let (x, y) = app.cells_at.iter().find(|(_, c)| *c == crate::Cell::Value(1, 1)).map(|(r, _)| (r.x, r.y)).expect("the cell is drawn");
    assert!(buffer[(x, y)].modifier.contains(ratatui::style::Modifier::CROSSED_OUT), "the row to delete is struck through");
    keys(&mut app, &[KeyCode::Delete]);
    press(&mut app, KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(app.sql.notice(), Some("The connection is read-only: Allow Writes… first, then Apply"));
    keys(&mut app, &menu_row(&Command::AllowWrites));
    settle_until(&mut app, |app| app.sql.status(app.editor.session()).ends_with("writes allowed"));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, " Discard   Apply 2 "), "{rows:#?}");
    // F9 in the grid applies the edits.
    keys(&mut app, &[KeyCode::F(9)]);
    settle(&mut app);
    assert_eq!(names(), ["a", "b"], "applied in the transaction, not committed");
    keys(&mut app, &menu_row(&Command::Commit));
    settle_until(&mut app, |app| app.sql.notice() == Some("Committed Numbers"));
    assert_eq!(names(), ["az", "NULL"]);
    // The viewer: v opens the cursor's value as JSON when it reads as JSON; Tab steps to hex.
    keys(&mut app, &[KeyCode::Up, KeyCode::Right, KeyCode::Char('v')]);
    assert!(matches!(app.sql.dialog(), Some(Dialog::Value { title, cell: Some(_), .. }) if title == "doc · row 1 · JSON"));
    keys(&mut app, &[KeyCode::Tab]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "doc · row 1 · Hex") && shows(&rows, "00000000  7b 22"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

/// The list and form dialogs through the terminal: Find narrows by typing and Enter selects the column in the
/// panel; a bind parameter's value typed in its field runs the statement; a click on a row picks it.
#[test]
fn find_and_bind_parameters_take_typing_and_clicks() {
    let dir = folder(Some(KEYED));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select name from k where id = :id;").unwrap();
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::Right, KeyCode::End, KeyCode::Right]);
    settle_until(&mut app, |app| app.sql.panel().rows().iter().any(|r| r.label == "k"));
    keys(&mut app, &menu_row(&Command::FindObject));
    type_text(&mut app, "do");
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Find Table or Column") && shows(&rows, "k.doc  Numbers · TEXT column"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 30);
    let y = rows.iter().position(|r| r.contains("k.doc")).unwrap() as u16;
    let x = rows[usize::from(y)].find("k.doc").map(|x| rows[usize::from(y)][..x].chars().count() as u16).unwrap();
    click(&mut app, x, y);
    assert_eq!(app.sql.panel().selected_row().map(|r| r.id.as_str()), Some("Numbers/schema/k/doc"));
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, |app| app.editor.session().state().active().is_some_and(|t| t.loaded()));
    keys(&mut app, &[KeyCode::Esc, KeyCode::F(9)]);
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Bind Parameters") && shows(&rows, ":id") && shows(&rows, " Cancel   Run "), "{rows:#?}");
    type_text(&mut app, "2");
    keys(&mut app, &[KeyCode::Enter]);
    settle(&mut app);
    assert_eq!(sqls(&app), ["select name from k where id = 2"]);
}

fn panel_rows(app: &App) -> Vec<String> {
    app.sql.panel().rows().iter().map(|r| {
        let mark = match r.expanded { Some(true) => "▾ ", Some(false) => "▸ ", None => "" };
        format!("{}{mark}{}", "  ".repeat(r.depth), r.label)
    }).collect()
}

fn selected_id(app: &App) -> Option<String> { app.sql.panel().selected_row().map(|r| r.id.clone()) }

/// The panel's filter through the terminal's keys and pointer: typing in the panel, Ctrl+F or its title's / opens
/// it; the rows narrow to the matches with their nodes; a click selects a shown row; Up and Enter end the filter on a
/// row in the tree; Esc and × clear it; a click on its row from the text gives it the keys. The console stays as it
/// was, and every size draws.
#[test]
fn the_panel_filter_narrows_the_rows_by_keys_and_the_pointer() {
    let (_dir, mut app, path) = console("select 1;");
    // Numbers' schema read, then the connection collapsed.
    let at = |app: &App, label: &str| app.sql.panel().rows().iter().position(|r| r.label == label).unwrap();
    if !app.sql.panel().is_expanded("Numbers") { app.command(Command::PanelToggle(0)); }
    app.command(Command::PanelToggle(at(&app, "Schema")));
    settle_until(&mut app, |app| app.sql.panel().rows().iter().any(|r| r.label == "t"));
    app.command(Command::PanelToggle(0));
    app.command(Command::SwitchArea);
    assert_eq!((panel_rows(&app), app.sql.area()), (vec!["▸ Numbers".to_owned()], Area::Editor));
    let panel = |rows: &[String], n: usize| rows[n].chars().skip(70).collect::<String>();
    // Typing in the panel starts the filter with the letters typed; its row shows under the title.
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::Char('l'), KeyCode::Char('a'), KeyCode::Char('b')]);
    assert_eq!(app.sql.panel().filter(), Some("lab"));
    assert_eq!(panel_rows(&app), ["▾ Numbers", "  ▾ Schema", "    ▾ t", "      label"]);
    assert_eq!(selected_id(&app).as_deref(), Some("Numbers/schema/t/label"));
    let rows = screen(&mut app, 100, 30);
    assert!(panel(&rows, 1).contains("/ + ×") && panel(&rows, 2).starts_with(" lab") && panel(&rows, 2).trim_end().ends_with('×')
        && panel(&rows, 3).contains("Numbers") && panel(&rows, 6).contains("label"), "{rows:#?}");
    // Left and Backspace edit the field, not the tree; Esc clears it, the panel keeping the keys.
    keys(&mut app, &[KeyCode::Left, KeyCode::Backspace]);
    assert_eq!(app.sql.panel().filter(), Some("lb"));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((panel_rows(&app), app.sql.panel().filter(), app.sql.area()), (vec!["▸ Numbers".to_owned()], None, Area::Panel));
    // The title's / opens it empty, with its placeholder; a click on a shown row selects it, Up moves, and Enter ends
    // the filter on the row, shown in the tree.
    screen(&mut app, 100, 30);
    click(&mut app, 94, 1);
    assert_eq!(app.sql.panel().filter(), Some(""));
    let rows = screen(&mut app, 100, 30);
    assert!(panel(&rows, 2).contains(sql_core::panel::FILTER_PLACEHOLDER), "{rows:#?}");
    keys(&mut app, &[KeyCode::Char('x')]);
    assert_eq!(panel_rows(&app), ["▾ Numbers", "  ▾ Schema", "    ▾ t", "      x"]);
    screen(&mut app, 100, 30);
    click(&mut app, 85, 6);
    assert_eq!(selected_id(&app).as_deref(), Some("Numbers/schema/t/x"));
    keys(&mut app, &[KeyCode::Up, KeyCode::Enter]);
    assert_eq!((app.sql.panel().filter(), selected_id(&app).as_deref()), (None, Some("Numbers/schema/t")));
    assert!(panel_rows(&app).contains(&"    ▾ t".to_owned()), "{:?}", panel_rows(&app));
    // Ctrl+F opens it; a filter matching nothing says so; × clears it.
    press(&mut app, KeyCode::Char('f'), KeyModifiers::CONTROL);
    keys(&mut app, &[KeyCode::Char('z'), KeyCode::Char('z')]);
    assert_eq!(panel_rows(&app), [sql_core::panel::NO_MATCHES]);
    let rows = screen(&mut app, 100, 30);
    assert!(panel(&rows, 3).contains(sql_core::panel::NO_MATCHES), "{rows:#?}");
    click(&mut app, 98, 2);
    assert_eq!(app.sql.panel().filter(), None);
    // With the text holding the keys, a click on the open filter's row gives it the keys back.
    press(&mut app, KeyCode::Char('f'), KeyModifiers::CONTROL);
    keys(&mut app, &[KeyCode::Char('q')]);
    app.command(Command::SwitchArea);
    assert_eq!(app.sql.area(), Area::Editor);
    screen(&mut app, 100, 30);
    click(&mut app, 80, 2);
    keys(&mut app, &[KeyCode::End, KeyCode::Char('w')]);
    assert_eq!((app.sql.area(), app.sql.panel().filter()), (Area::Panel, Some("qw")));
    // Once it has the keys, a click in it places the caret.
    screen(&mut app, 100, 30);
    click(&mut app, 71, 2);
    keys(&mut app, &[KeyCode::Char('e')]);
    assert_eq!(app.sql.panel().filter(), Some("eqw"));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    assert_eq!(active_text(&app), "select 1;");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// F9 runs the statement and closes a completion list left open while typing, which would otherwise stay over the
/// text until Esc.
#[test]
fn f9_closes_an_open_completion_list() {
    let (_dir, mut app, _) = console("select * from ");
    caret(&mut app, 14);
    app.editor.0.dispatch(Code::Complete);
    settle_until(&mut app, |app| app.editor.session().state().completion().is_some());
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    assert!(app.editor.session().state().completion().is_none(), "the list closed");
    settle_until(&mut app, |app| !states(app).is_empty() && states(app).iter().all(|s| *s != State::Running));
}

/// A form value wider than its cells (a long database path) ends in an ellipsis until its field is focused, where it
/// scrolls to the caret as before.
#[test]
fn a_long_path_in_the_form_ends_in_an_ellipsis_until_focused() {
    let (_dir, mut app, _) = console("select 1;\n");
    keys(&mut app, &menu_row(&Command::AddConnection));
    let form = |app: &App| match app.sql.dialog() { Some(Dialog::Form(f)) => f.clone(), other => panic!("{other:?}") };
    while form(&app).focus != sql_core::Stop::Field(sql_core::Field::Path) { press(&mut app, KeyCode::Tab, KeyModifiers::NONE); }
    let path = format!("/srv/{}/warehouse-end.duckdb", "data/".repeat(30));
    type_text(&mut app, &path);
    let row = |rows: &[String]| rows.iter().find(|r| r.contains("Database fi")).cloned().unwrap_or_default();
    let focused = row(&screen(&mut app, 80, 24));
    assert!(focused.contains("warehouse-end.duckdb") && !focused.contains('…'), "{focused}");
    press(&mut app, KeyCode::Tab, KeyModifiers::NONE);
    let rows = screen(&mut app, 80, 24);
    let unfocused = row(&rows);
    assert!(unfocused.contains("/srv/data/") && unfocused.contains('…') && !unfocused.contains("warehouse-end"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

/// Places are marked on every kind of chart by the pointer, drawn at every size; the rows behind them are the table's.
#[test]
fn places_are_marked_by_the_pointer_and_show_their_rows() {
    use sql_core::chart::Kind;
    let dir = folder(Some(SALES));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select day, total, city from d;").unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    let p = path.clone();
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == p && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    caret(&mut app, 0);
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('c')]);
    let plot = |app: &App| app.sql.results(app.editor.session()).and_then(|r| r.shown()).and_then(|s| s.plot.clone());
    screen(&mut app, 100, 30);
    let Some(crate::chart::Hit::Across(at, _)) = app.plot_at else { panic!("a plot") };
    // A drag marks the days from one to another; what it leaves out fades, and its rows are a click away.
    let mouse = |app: &mut App, kind, column, row| app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    let left = MouseButton::Left;
    mouse(&mut app, MouseEventKind::Down(left), at.x + 2, at.y + 1);
    mouse(&mut app, MouseEventKind::Drag(left), at.x + at.width / 2, at.y + 2);
    mouse(&mut app, MouseEventKind::Up(left), at.x + at.width / 2, at.y + 2);
    mouse(&mut app, MouseEventKind::Drag(left), at.x + at.width - 2, at.y + 2);
    let marked = |app: &App| { let s = app.sql.results(app.editor.session()).unwrap().shown().unwrap(); (s.mark.as_ref().and_then(|m| m.0.span()), s.order.len()) };
    let (Some((from, to)), all) = marked(&app) else { panic!("a mark") };
    assert!(to - from > 5.0 && to < plot(&app).unwrap().x.1 - 5.0, "{from} to {to}");
    app.hover = None;
    let rows = screen(&mut app, 100, 30);
    assert!(rows[28].contains(" – ") && rows[28].contains("Show These Rows"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    screen(&mut app, 100, 30);
    click_control(&mut app, &Command::ShowTheseRows);
    assert!(plot(&app).is_none() && marked(&app).1 == (to - from) as usize + 1, "{:?} of {all}", marked(&app));
    keys(&mut app, &[KeyCode::Char('c')]);
    screen(&mut app, 100, 30);
    // A click where nothing is leaves no mark; Escape then goes to the editor.
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!((marked(&app), app.sql.area()), ((None, all), Area::Results));
    for command in [Command::ChartX(2), Command::ChartSeries(Some(2))] { app.sql.run(command, &mut app.editor).unwrap(); }
    for kind in Kind::ALL {
        app.sql.run(Command::ChartKind(kind), &mut app.editor).unwrap();
        for &(w, h) in SIZES.iter().chain(&[(100, 40), (50, 44)]) {
            screen(&mut app, w, h);
            let cells: Vec<(u16, u16)> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).collect();
            let pane = app.pane_at;
            let over: Vec<_> = cells.into_iter().filter(|(x, y)| *y > pane.y && plot(&app).is_some_and(|p| crate::chart::hovered(&p, app.plot_at, *x, *y).is_some())
                && !app.controls_at.iter().any(|(r, _)| r.contains((*x, *y).into()))).collect();
            let (Some(&a), Some(&b)) = (over.first(), over.last()) else { continue };
            mouse(&mut app, MouseEventKind::Down(left), a.0, a.1);
            mouse(&mut app, MouseEventKind::Drag(left), b.0, b.1);
            mouse(&mut app, MouseEventKind::Up(left), b.0, b.1);
            screen(&mut app, w, h);
            keys(&mut app, &[KeyCode::Char('r')]);
            assert!(plot(&app).is_none() && (1..=60).contains(&marked(&app).1), "{kind:?} at {w}×{h}: {:?}", marked_name(&app));
            keys(&mut app, &[KeyCode::Char('c'), KeyCode::Esc]);
            assert_eq!(marked_name(&app), None);
        }
    }
}

fn marked_name(app: &App) -> Option<String> { app.sql.results(app.editor.session())?.shown()?.mark.as_ref().map(|m| m.1.clone()) }

/// A chart is kept from the line under it, listed in the panel, and drawn again by a click there.
#[test]
fn a_chart_is_saved_from_its_line_and_opened_in_the_panel() {
    let dir = folder(Some(SALES));
    let mut app = App::new(config(dir.path()));
    let open = |app: &mut App, path: std::path::PathBuf| {
        app.editor.0.dispatch(Code::Open(path.clone()));
        settle_until(app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == path && t.loaded()) && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
        caret(app, 0);
    };
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select day, total, city from d;").unwrap();
    open(&mut app, path);
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('c')]);
    screen(&mut app, 100, 30);
    click_control(&mut app, &Command::ChartKind(sql_core::chart::Kind::Area));
    let rows = screen(&mut app, 100, 30);
    assert!(rows[28].contains(" Save Chart… "), "{rows:#?}");
    click_control(&mut app, &Command::SaveChart);
    type_text(&mut app, "Sales by day");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    press(&mut app, KeyCode::Enter, KeyModifiers::NONE);
    let file = app.sql.consoles().join("Numbers/charts/Sales by day.sql");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "-- chart: Sales by day\n-- area, x day, y total\nselect day, total, city from d;\n");
    settle_until(&mut app, |a| a.sql.panel().rows().iter().any(|r| r.label == "Sales by day"));
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Charts") && shows(&rows, "Sales by day"), "{rows:#?}");
    let y = rows.iter().position(|r| r.contains("Sales by day")).unwrap() as u16;
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] { app.handle(Event::Mouse(MouseEvent { kind, column: 85, row: y, modifiers: KeyModifiers::NONE })); }
    let p = file.clone();
    settle_until(&mut app, move |a| a.editor.session().state().active().is_some_and(|t| t.source() == p) && a.sql.results(a.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.plot.is_some()));
    // One whose column is gone shows its table, and why above it.
    std::fs::write(file.with_file_name("Gone.sql"), "-- chart: Gone\n-- bar, x region, y total\nselect day, total from d;\n").unwrap();
    open(&mut app, file.with_file_name("Gone.sql"));
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle_until(&mut app, |a| a.sql.results(a.editor.session()).and_then(|r| r.shown()).is_some_and(|s| s.strip().is_some()));
    let rows = screen(&mut app, 120, 30);
    assert!(shows(&rows, "There is no column `region`.") && shows(&rows, "2026-01-01"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}
