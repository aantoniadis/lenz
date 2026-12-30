//! Lenz SQL's window through GPUI's test platform: Lenz Code's whole view over the consoles folder with real SQLite
//! databases, keys and clicks reaching the core only as commands, and files on disk unchanged unless saved.
use lenz_gpui::testing::PressTimes as _;
use std::path::{Path, PathBuf};

use code_core::session::{Command as Code, Selection};
use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, WindowHandle, point, px, size};
use sql_core::{Area, Command, Config, Dialog, MENU, Results, State};

use crate::{SqlWindow, open_window};

mod chart_bench;
#[cfg(all(feature = "ai", unix))]
mod agent;
mod dash;
mod diagram;
mod diff;
mod extras;
mod fields;
mod pivot;
mod plan;
mod resize;

const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";
const ENDLESS: &str = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";

struct Fixture {
    _dir: tempfile::TempDir,
    window: WindowHandle<SqlWindow>,
    v: VisualTestContext,
}

fn config(dir: &Path, dark: bool) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    let mut c = Config::under(Some(config.join("lenz-sql")), Some(state.join("lenz-sql")), Some(dir.join("cache/lenz-sql")), Some(dir.join("data/lenz-sql")),
        lenz_content::theme::ThemePaths::shared_under(&config, &state), Default::default(), dark);
    c.exports = Some(dir.to_owned());
    // Lenz Diff is looked for beside this.
    c.exe = Some(dir.join("bin/lenz-sql"));
    c
}

/// The production window, with a connection "Numbers" to a database built by `setup` (none: no connection).
fn fixture(cx: &mut TestAppContext, setup: Option<&str>) -> Fixture { launch(cx, setup, None) }

/// As [`fixture`], started on `file` (name, text) outside the consoles folder, as `lenz-sql FILE.sql` is.
fn launch(cx: &mut TestAppContext, setup: Option<&str>, file: Option<(&str, &str)>) -> Fixture { made(cx, setup, file, config) }

fn made(cx: &mut TestAppContext, setup: Option<&str>, file: Option<(&str, &str)>, config: fn(&Path, bool) -> Config) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = file.map(|(name, text)| { let p = dir.path().join(name); std::fs::write(&p, text).unwrap(); p });
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    if let Some(setup) = setup {
        let db = dir.path().join("a.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch(setup).unwrap();
        std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"sqlite\"\npath = {:?}\n", db.display().to_string())).unwrap();
    }
    let base = dir.path().to_owned();
    let window = lenz_gpui::testing::opened(cx, |cx| open_window(cx, move |dark| config(&base, dark), Default::default(), path));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut f = Fixture { _dir: dir, window, v };
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    settle(&mut f, |w, cx| w.sql.connections().is_empty() || w.session(cx).state().tree_rows().next().is_some());
    f
}

fn draw(v: &mut VisualTestContext) {
    v.update(|w, cx| {
        let _ = w.draw(cx);
    });
}

fn read<R>(f: &mut Fixture, read: impl FnOnce(&SqlWindow, &gpui::App) -> R) -> R {
    f.window.read_with(&f.v, |w, cx| read(w, cx)).unwrap()
}

fn dialog(f: &mut Fixture) -> Option<Dialog> { read(f, |w, _| w.sql.dialog().cloned()) }
fn states(f: &mut Fixture) -> Vec<State> { read(f, |w, cx| w.sql.results(w.session(cx)).map_or(Vec::new(), |r| r.statements.iter().map(|s| s.state.clone()).collect())) }
fn text_of(f: &mut Fixture) -> String {
    read(f, |w, cx| { let s = w.session(cx).state(); s.active().and_then(|t| s.view(t.id())).and_then(|v| { let snap = v.snapshot(); snap.copy_range(0..snap.len_bytes()) }).unwrap_or_default() })
}

/// Applies replies and editor work until nothing is in flight and `done` holds.
fn settle(f: &mut Fixture, done: impl Fn(&SqlWindow, &gpui::App) -> bool) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        f.v.run_until_parked();
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        if read(f, |w, cx| !w.sql.busy() && done(w, cx)) { break; }
        assert!(std::time::Instant::now() < until, "not settled: {:?}", read(f, |w, cx| w.sql.status(w.session(cx))));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(&mut f.v);
}

fn editor(f: &mut Fixture, command: Code) {
    f.window.update(&mut f.v, |w, _, cx| w.editor.update(cx, |v, cx| v.host_dispatch(command, cx))).unwrap();
}

/// Opens the connection's console with `text` in Lenz Code's view, once connected, with the caret at `caret`.
fn console(f: &mut Fixture, text: &str, caret: usize) -> PathBuf {
    let path = read(f, |w, _| w.sql.consoles().join(&w.sql.connections()[0].id).join(sql_core::consoles::CONSOLE));
    std::fs::write(&path, text).unwrap();
    editor(f, Code::Open(path.clone()));
    let open = path.clone();
    settle(f, move |w, cx| w.session(cx).state().active().is_some_and(|t| t.source() == open && t.loaded()));
    editor(f, Code::Select(Selection { anchor: caret, head: caret }));
    settle(f, |_, _| true);
    path
}

fn click(f: &mut Fixture, selector: &str) {
    draw(&mut f.v);
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    let bounds = f.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    f.v.simulate_click(bounds.center(), Modifiers::none());
}

/// Lenz Code's view draws no bar of its own: the window's top bar and status bar are Lenz SQL's.
fn assert_host_chrome(f: &mut Fixture) {
    draw(&mut f.v);
    assert_eq!(read(f, |w, cx| w.editor.read(cx).commands_button_for_test()), None);
    for id in ["app-menu", "nav-back", "command-field", "panel-switch"] { assert!(f.v.debug_bounds(id).is_some(), "{id} is drawn"); }
}

#[gpui::test]
fn the_window_draws_empty_and_connected_at_any_size_with_only_lenz_sqls_chrome(cx: &mut TestAppContext) {
    let mut f = fixture(cx, None);
    for (w, h) in [(800.0, 600.0), (240.0, 160.0), (80.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    assert!(f.v.debug_bounds("start").is_some(), "the start screen offers a connection");
    assert!(read(&mut f, |w, _| w.sql.connections_hint()).contains("Add Connection"));
    f.v.simulate_keystrokes("ctrl-enter");
    assert!(read(&mut f, |w, _| w.sql.notice().is_some()), "Run without a file says why");
    assert_host_chrome(&mut f);

    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;", 0);
    assert_eq!(read(&mut f, |w, cx| w.sql.status(w.session(cx))), "Numbers · SQLite · read-only");
    assert!(f.v.debug_bounds("results-hint").is_some());
    assert_host_chrome(&mut f);
    // Lenz Code's view is between the top bar and the pane, and the status bar under both.
    let (top, pane, status) = (f.v.debug_bounds("app-menu").unwrap(), f.v.debug_bounds("pane").unwrap(), f.v.debug_bounds("panel-switch").unwrap());
    let run = f.v.debug_bounds("Run").expect("Run beside the console's tabs");
    assert!(top.bottom() <= run.top() && run.bottom() <= pane.top() && pane.bottom() <= status.top(), "{top:?} {run:?} {pane:?} {status:?}");
    for (w, h) in [(240.0, 160.0), (80.0, 40.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    // In a narrow window the message ends, shortened, before the caret's place: it never runs under it.
    f.v.simulate_resize(size(px(360.0), px(480.0)));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, _| !w.sql.busy());
    let (message, position) = (f.v.debug_bounds("status-message").expect("the outcome"), f.v.debug_bounds("status-position").expect("the caret's place"));
    assert!(message.right() <= position.left() && position.right() <= px(360.0), "{message:?} {position:?}");
}

#[gpui::test]
fn ctrl_enter_runs_only_the_statement_at_the_caret_and_the_pane_shows_its_tab(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let text = "select 1;\nselect x, label from t order by x;\nselect 3;";
    let path = console(&mut f, text, 15);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done]);
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().statements[0].sql.clone()), "select x, label from t order by x");
    assert!(f.v.debug_bounds("result-0").is_some() && f.v.debug_bounds("result-1").is_none(), "one tab");
    assert!(f.v.debug_bounds("value-2-1").is_some(), "the grid shows the rows");
    assert!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().statements[0].summary()).starts_with("3 rows"));
    // A click on a value selects it; Enter opens it; Escape returns the keys to Lenz Code's view.
    click(&mut f, "value-2-1");
    assert_eq!(read(&mut f, |w, cx| (w.sql.area(), w.sql.results(w.session(cx)).unwrap().statements[0].cursor)), (Area::Results, (2, 1)));
    f.v.simulate_keystrokes("enter");
    assert!(matches!(dialog(&mut f), Some(Dialog::Value { title, text, cell: Some(_) }) if title == "label · row 3 · Text" && text == "NULL"), "a table without a key: Enter views the value");
    f.v.simulate_keystrokes("escape escape");
    assert_eq!((dialog(&mut f), read(&mut f, |w, _| w.sql.area())), (None, Area::Editor));
    // The pane's button runs again and leaves the keys with Lenz Code's view, as a click on its background does.
    let editor_focused = |f: &mut Fixture| { let focus = read(f, |w, cx| w.editor.read(cx).focus_handle()); f.v.update(|window, _| focus.is_focused(window)) };
    click(&mut f, "Run");
    settle(&mut f, |_, _| true);
    assert!(editor_focused(&mut f));
    click(&mut f, "summary");
    assert!(editor_focused(&mut f));
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

#[gpui::test]
fn run_file_marks_the_running_statement_and_ctrl_f2_stops_it(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let text = format!("select 1;\n{ENDLESS};\nselect 3;");
    console(&mut f, &text, 0);
    f.v.simulate_keystrokes("ctrl-shift-enter");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while read(&mut f, |w, _| w.sql.running().is_none_or(|(_, r)| r.start == 0)) {
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(&mut f.v);
    let (range, mark, running) = read(&mut f, |w, cx| {
        let view = w.editor.read(cx);
        let state = view.session().state();
        (w.sql.running().unwrap().1, state.host_mark(state.active().unwrap()), w.sql.running_status())
    });
    assert_eq!(&text[range.clone()], ENDLESS);
    assert_eq!(mark, Some(range), "the running statement is marked in the frame's state");
    assert!(running.as_deref().is_some_and(|t| t.starts_with("Running statement 2 of 3")), "{running:?}");
    assert!(f.v.debug_bounds("status-run").is_some());
    f.v.simulate_keystrokes("ctrl-f2");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done, State::Stopped, State::Skipped]);
    assert!(f.v.debug_bounds("result-2").is_some(), "a tab per statement");
    assert_eq!(read(&mut f, |w, cx| { let s = w.session(cx).state(); s.host_mark(s.active().unwrap()) }), None, "the mark goes with the run");
}

#[gpui::test]
fn the_grid_sorts_by_header_clicks_and_pages_by_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "with recursive n(i) as (select 1 union all select i + 1 from n where i < 100000) select i from n", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    let rows = |f: &mut Fixture| read(f, |w, cx| { let s = &w.sql.results(w.session(cx)).unwrap().statements[0]; (s.rows.len(), s.cursor.0) });
    assert_eq!(rows(&mut f), (sql_core::result::PAGE, 0));
    assert!(f.v.debug_bounds("FetchMore").is_some(), "more rows can be fetched");
    click(&mut f, "value-0-0");
    let page = read(&mut f, |w, cx| w.rows_shown(cx));
    f.v.simulate_keystrokes("pagedown");
    assert_eq!(rows(&mut f).1, page);
    draw(&mut f.v);
    assert!(f.v.debug_bounds(Box::leak(format!("value-{page}-0").into_boxed_str())).is_some(), "the grid follows the selection");
    f.v.simulate_keystrokes("end f");
    settle(&mut f, |_, _| true);
    assert_eq!(rows(&mut f).0, 2 * sql_core::result::PAGE);
    click(&mut f, "head-0");
    click(&mut f, "head-0");
    let (sort, first) = read(&mut f, |w, cx| { let s = &w.sql.results(w.session(cx)).unwrap().statements[0]; (s.view.sort, s.order[0]) });
    assert_eq!((sort, first), (Some((0, false)), 2 * sql_core::result::PAGE - 1), "descending");
}

#[gpui::test]
fn the_grid_is_a_table_whose_selection_copies_and_survives_the_wheel(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "with recursive n(i) as (select 1 union all select i + 1 from n where i < 300) select i, 'row ' || i as label from n", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    let clipboard = |f: &mut Fixture| f.v.read_from_clipboard().and_then(|item| item.text());
    click(&mut f, "value-0-0");
    draw(&mut f.v);
    let to = f.v.debug_bounds("value-2-1").unwrap().center();
    f.v.simulate_click(to, Modifiers::shift());
    f.v.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(&mut f).as_deref(), Some("1\trow 1\n2\trow 2\n3\trow 3"));
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)).as_deref(), Some("Copied 3 × 2 values"));
    f.v.simulate_keystrokes("ctrl-shift-c");
    assert_eq!(clipboard(&mut f).as_deref(), Some("i\tlabel\n1\trow 1\n2\trow 2\n3\trow 3"));
    // Shift+arrows extend from the cursor; Ctrl+C in the grid never reaches Lenz Code's text.
    f.v.simulate_keystrokes("shift-down");
    f.v.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(&mut f).unwrap().lines().count(), 4);
    // The wheel scrolls the rows and keeps the selection.
    draw(&mut f.v);
    let grid = f.v.debug_bounds("value-0-0").unwrap().center();
    f.v.simulate_event(gpui::ScrollEvent { position: grid, delta: gpui::ScrollDelta::Lines(point(0.0, -5.0)), ..Default::default() });
    draw(&mut f.v);
    assert!(f.v.debug_bounds("value-0-0").is_none(), "the rows scrolled");
    f.v.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(&mut f).unwrap().lines().count(), 4, "the selection stayed");
    // A row number selects its row.
    f.v.simulate_event(gpui::ScrollEvent { position: grid, delta: gpui::ScrollDelta::Lines(point(0.0, 50.0)), ..Default::default() });
    click(&mut f, "row-1");
    f.v.simulate_keystrokes("ctrl-c");
    assert_eq!(clipboard(&mut f).as_deref(), Some("2\trow 2"));
    // A header's edge resizes its column.
    draw(&mut f.v);
    let before = f.v.debug_bounds("head-1").unwrap().size.width;
    let edge = f.v.debug_bounds("edge-1").unwrap().center();
    f.v.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(point(edge.x + px(60.0), edge.y), Some(MouseButton::Left), Modifiers::none());
    f.v.simulate_mouse_up(point(edge.x + px(60.0), edge.y), MouseButton::Left, Modifiers::none());
    draw(&mut f.v);
    assert!(f.v.debug_bounds("head-1").unwrap().size.width > before + px(50.0));
}

/// Forty wide text columns over 300 rows, the cursor on the first value.
fn wide(f: &mut Fixture) {
    let columns: Vec<String> = (0..40).map(|c| format!("'value number {c}' as column_{c}")).collect();
    let sql = format!("with recursive n(i) as (select 1 union all select i + 1 from n where i < 300) select {} from n", columns.join(", "));
    console(f, &sql, 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(f, |_, _| true);
    click(f, "value-0-0");
    draw(&mut f.v);
}

/// The grid scrolls sideways to keep the cursor's column in view, as it scrolls its rows for the cursor's row.
#[gpui::test]
fn the_grid_follows_the_cursor_to_a_column_past_its_right_edge_and_back(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    wide(&mut f);
    let pane = f.v.debug_bounds("pane").expect("the pane");
    for _ in 0..39 { f.v.simulate_keystrokes("right"); }
    draw(&mut f.v);
    let cell = f.v.debug_bounds("value-0-39").expect("the last column's value");
    assert!(cell.left() >= pane.left() && cell.right() <= pane.right() + px(1.0), "{cell:?} inside {pane:?}");
    f.v.simulate_keystrokes("home");
    for _ in 0..39 { f.v.simulate_keystrokes("left"); }
    draw(&mut f.v);
    let cell = f.v.debug_bounds("value-0-0").expect("the first column's value");
    assert!(cell.left() >= pane.left() && cell.right() <= pane.right() + px(1.0), "{cell:?} inside {pane:?}");
    let number = f.v.debug_bounds("row-0").expect("the first row's number");
    assert!(number.left() >= pane.left(), "the row numbers back in view: {number:?} in {pane:?}");
    // Down the rows the cursor's stays inside the pane.
    f.v.press_times("down", 40);
    draw(&mut f.v);
    let cell = f.v.debug_bounds("value-40-0").expect("the cursor's row");
    assert!(cell.bottom() <= pane.bottom() + px(1.0), "{cell:?} below the pane {pane:?}");
}

/// A paste with the Database panel holding the keys reaches neither the console nor the panel's search, as in the
/// terminal.
#[gpui::test]
fn a_paste_with_the_panel_holding_the_keys_leaves_the_console_unchanged(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    f.v.simulate_keystrokes("alt-1");
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Panel);
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string("xyz".into()));
    f.v.simulate_keystrokes("ctrl-v");
    assert_eq!(text_of(&mut f), "select 1;");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().filter().map(str::to_owned)), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// A vertical wheel scrolls the grid's rows alone; a horizontal one slides its columns.
#[gpui::test]
fn the_vertical_wheel_scrolls_rows_and_leaves_the_columns_in_place(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    wide(&mut f);
    // The row numbers' column scrolls sideways with the values: its left edge shows where the columns are.
    let x = f.v.debug_bounds("row-0").unwrap().origin.x;
    let at = f.v.debug_bounds("value-0-0").unwrap().center();
    f.v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(point(0.0, -5.0)), ..Default::default() });
    draw(&mut f.v);
    assert!(f.v.debug_bounds("value-0-0").is_none(), "the rows scrolled");
    assert_eq!(f.v.debug_bounds("row-5").map(|b| b.origin.x), Some(x), "the columns stayed");
    f.v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(point(-5.0, 0.0)), ..Default::default() });
    draw(&mut f.v);
    assert!(f.v.debug_bounds("row-5").unwrap().origin.x < x, "a horizontal wheel slides the columns");
}

#[gpui::test]
fn the_menu_lists_lenz_sqls_commands_and_a_dialog_holds_the_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    f.v.simulate_keystrokes("f7");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0, filter: String::new() }));
    draw(&mut f.v);
    for (i, command) in MENU.iter().enumerate() { assert!(f.v.debug_bounds(Box::leak(format!("command-{i}").into_boxed_str())).is_some(), "{command:?} is listed"); }
    // Typing narrows the menu; Lenz SQL's keys and Lenz Code's reach neither the core nor the file under it.
    f.v.simulate_keystrokes("x ctrl-enter ctrl-s f6 down");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 1, filter: "x".into() }));
    draw(&mut f.v);
    let rows = read(&mut f, |w, cx| w.sql.menu(w.session(cx)).into_iter().map(|(c, _)| c.label()).collect::<Vec<_>>());
    assert!(rows.contains(&"Explain Plan") && rows.iter().all(|l| l.to_lowercase().contains('x')), "{rows:?}");
    assert!(f.v.debug_bounds(Box::leak(format!("command-{}", rows.len() - 1).into_boxed_str())).is_some() && f.v.debug_bounds(Box::leak(format!("command-{}", rows.len()).into_boxed_str())).is_none());
    f.v.simulate_keystrokes("backspace");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0, filter: String::new() }));
    assert_eq!((text_of(&mut f), states(&mut f)), ("select 1;".to_owned(), Vec::new()));
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    // About scrolls in a short window and closes from a scrolled place.
    f.v.simulate_resize(size(px(260.0), px(160.0)));
    let about = MENU.iter().position(|c| *c == Command::About).unwrap();
    f.v.simulate_keystrokes("f7");
    f.v.press_times("down", about);
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    draw(&mut f.v);
    f.v.simulate_keystrokes("end");
    draw(&mut f.v);
    let end = read(&mut f, |w, _| f32::from(w.about.offset().y));
    assert!(end < 0.0, "End scrolls About");
    f.v.simulate_keystrokes("up");
    assert!(read(&mut f, |w, _| f32::from(w.about.offset().y)) > end, "Up after End moves at once");
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    // A click beside a dialog closes it.
    f.v.simulate_resize(size(px(800.0), px(600.0)));
    click(&mut f, "command-field");
    draw(&mut f.v);
    f.v.simulate_click(point(px(2.0), px(590.0)), Modifiers::none());
    assert_eq!(dialog(&mut f), None);
    assert_eq!(std::fs::read_to_string(path).unwrap(), "select 1;");
}

#[gpui::test]
fn quit_asks_lenz_code_about_unsaved_files_before_the_window_goes(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    editor(&mut f, Code::InsertText { text: "-- ".into(), kind: code_core::text::EditKind::Typing });
    let quit = MENU.iter().position(|c| *c == Command::Quit).unwrap();
    // Page Down scrolls the menu to Quit, its last row.
    f.v.simulate_keystrokes("f7 pagedown");
    click(&mut f, &format!("command-{quit}"));
    cx.run_until_parked();
    assert!(read(&mut f, |w, cx| w.editor.read(cx).modal.is_some()), "Lenz Code asks about the unsaved file");
    // Its question holds the keys: Lenz SQL's menu does not open over it.
    f.v.simulate_keystrokes("f7");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_keystrokes("escape");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
    assert!(!cx.update(|cx| cx.windows().is_empty()), "cancelled");
    // Saved, Quit closes at once.
    let tab = read(&mut f, |w, cx| w.session(cx).state().active().unwrap().id());
    editor(&mut f, Code::Save { tab });
    settle(&mut f, |w, cx| w.session(cx).state().active().is_some_and(|t| !w.session(cx).state().tab_dirty(t.id())));
    f.v.simulate_keystrokes("f7 pagedown");
    click(&mut f, &format!("command-{quit}"));
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()), "an unchanged workspace quits");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "-- select 1;");
}

#[gpui::test]
fn the_windows_own_close_button_asks_about_an_unsaved_file_whatever_is_open(cx: &mut TestAppContext) {
    // Nothing, Lenz SQL's menu, the results, a list of Lenz Code's, and the schema diagram.
    for keys in ["", "f7", "f6", "ctrl-shift-a", "diagram"] {
        let mut f = fixture(cx, Some(NUMBERS));
        let path = console(&mut f, "select 1;", 0);
        editor(&mut f, Code::InsertText { text: "-- ".into(), kind: code_core::text::EditKind::Typing });
        if keys == "diagram" {
            f.window.update(&mut f.v, |w, window, cx| w.command(Command::SchemaDiagram, window, cx)).unwrap();
            settle(&mut f, |w, _| w.sql.diagram().is_some());
        } else if !keys.is_empty() { f.v.simulate_keystrokes(keys); }
        draw(&mut f.v);
        assert!(!f.v.simulate_close());
        f.v.run_until_parked();
        assert!(read(&mut f, |w, cx| w.session(cx).close_prompt().is_some()), "it asks, after {keys:?}");
        draw(&mut f.v);
        f.v.simulate_keystrokes("d");
        cx.run_until_parked();
        assert!(cx.update(|cx| cx.windows().is_empty()), "discarded, the window goes, after {keys:?}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "select 1;");
    }
}

/// Shift, tapped twice.
fn shift_twice(f: &mut Fixture) {
    for _ in 0..2 { f.v.simulate_modifiers_change(Modifiers::shift()); f.v.simulate_modifiers_change(Modifiers::none()); }
    settle(f, |w, cx| w.session(cx).state().navigation().is_none_or(|n| !n.pending));
}

#[gpui::test]
fn shift_twice_opens_the_search_from_the_results_and_the_panel_and_runs_lenz_sqls_commands(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select x from t;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    for area in [Area::Results, Area::Panel] {
        f.v.simulate_keystrokes(if area == Area::Results { "f6" } else { "alt-1" });
        assert_eq!(read(&mut f, |w, _| w.sql.area()), area);
        // A key between the taps makes them two single ones.
        f.v.simulate_modifiers_change(Modifiers::shift());
        f.v.simulate_modifiers_change(Modifiers::none());
        f.v.simulate_keystrokes("down");
        f.v.simulate_modifiers_change(Modifiers::shift());
        f.v.simulate_modifiers_change(Modifiers::none());
        f.v.run_until_parked();
        assert!(read(&mut f, |w, cx| w.session(cx).state().navigation().is_none()), "one tap each side of a key, in {area:?}");
        f.v.simulate_keystrokes("down");
        shift_twice(&mut f);
        assert!(read(&mut f, |w, cx| w.session(cx).state().navigation().is_some()), "it opens from {area:?}");
        f.v.simulate_keystrokes("escape");
        f.v.run_until_parked();
    }
    // The schema diagram gives way to the search.
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::SchemaDiagram, window, cx)).unwrap();
    settle(&mut f, |w, _| w.sql.diagram().is_some());
    shift_twice(&mut f);
    assert!(read(&mut f, |w, cx| w.sql.diagram().is_none() && w.session(cx).state().navigation().is_some()));
    f.v.simulate_input("add connection");
    settle(&mut f, |w, cx| w.session(cx).state().navigation().is_some_and(|n| !n.pending && n.rows.first().is_some_and(|r| r.label == Command::AddConnection.label())));
    f.v.simulate_keystrokes("enter");
    f.v.run_until_parked();
    assert!(dialog(&mut f).is_some() && read(&mut f, |w, cx| w.session(cx).state().navigation().is_none()), "the command ran: {:?}", dialog(&mut f));
}

#[gpui::test]
fn a_dialog_holds_the_pointer_over_lenz_codes_view_and_a_question_of_lenz_codes_holds_the_pane(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let long: String = (0..200).map(|i| format!("select {i};\n")).collect();
    let path = console(&mut f, &long, 0);
    let place = |f: &mut Fixture| read(f, |w, cx| { let s = w.session(cx).state(); s.active().map(|t| (t.id(), t.top_line(), t.selection())) });
    let before = place(&mut f);
    f.v.simulate_keystrokes("f7");
    draw(&mut f.v);
    // Over Lenz Code's text: the wheel scrolls nothing, a click only closes the menu.
    // Beside the menu, which is taller than this point is high.
    let over = point(px(800.0), px(150.0));
    f.v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Lines(point(0.0, -3.0)), ..Default::default() });
    draw(&mut f.v);
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0, filter: String::new() }));
    f.v.simulate_click(over, Modifiers::none());
    assert_eq!((dialog(&mut f), place(&mut f)), (None, before));
    // Lenz Code's question about an unsaved file: the pane's buttons and grid wait, and the question keeps the keys.
    editor(&mut f, Code::InsertText { text: "-- ".into(), kind: code_core::text::EditKind::Typing });
    let quit = MENU.iter().position(|c| *c == Command::Quit).unwrap();
    // Page Down scrolls the menu to Quit, its last row.
    f.v.simulate_keystrokes("f7 pagedown");
    click(&mut f, &format!("command-{quit}"));
    f.v.run_until_parked();
    assert!(read(&mut f, |w, cx| w.session(cx).close_prompt().is_some()));
    click(&mut f, "Run");
    assert_eq!(states(&mut f), Vec::<State>::new(), "nothing runs under the question");
    f.v.simulate_keystrokes("escape");
    assert!(read(&mut f, |w, cx| w.editor.read(cx).modal.is_none()), "Escape reached the question");
    // Quit again and discard: the window goes and the file stays as it was on disk.
    f.v.simulate_keystrokes("f7 pagedown");
    click(&mut f, &format!("command-{quit}"));
    f.v.run_until_parked();
    draw(&mut f.v);
    f.v.simulate_keystrokes("d");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()), "discarded, Quit closes the window");
    assert_eq!(std::fs::read_to_string(path).unwrap(), long);
}

#[gpui::test]
fn the_grid_filter_and_history_take_typing_and_history_inserts_into_the_file(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let text = "select x, label from t order by x;";
    let path = console(&mut f, text, 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    f.v.simulate_keystrokes("f6 /");
    f.v.simulate_input("onx");
    f.v.simulate_keystrokes("backspace");
    assert_eq!(read(&mut f, |w, cx| w.sql.filtering(w.session(cx)).map(str::to_owned)), Some("on".into()));
    f.v.simulate_keystrokes("enter");
    let (filtering, order) = read(&mut f, |w, cx| (w.sql.filtering(w.session(cx)).is_some(), w.sql.results(w.session(cx)).unwrap().statements[0].order.clone()));
    assert_eq!((filtering, order), (false, vec![0]));
    assert_eq!(text_of(&mut f), text, "typing the filter left the file alone");
    // History from the menu: typing filters the list, never the file; choosing an entry inserts it at the caret.
    f.v.simulate_keystrokes("escape");
    menu(&mut f, &Command::History);
    f.v.simulate_input("label");
    assert_eq!(dialog(&mut f), Some(Dialog::History { selected: 0, filter: "label".into() }));
    assert_eq!(read(&mut f, |w, cx| w.sql.history_rows(w.session(cx)).len()), 1);
    assert_eq!(text_of(&mut f), text);
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), None);
    assert_eq!(text_of(&mut f), format!("select x, label from t order by x{text}"), "the entry, at the caret");
    assert_eq!(std::fs::read_to_string(path).unwrap(), text, "inserted, not saved");
}

#[gpui::test]
fn a_file_outside_the_consoles_runs_on_the_connection_picked_for_it(cx: &mut TestAppContext) {
    let mut f = launch(cx, Some(NUMBERS), Some(("report.sql", "select count(*) from t;")));
    settle(&mut f, |w, cx| w.session(cx).state().active().is_some_and(|t| t.loaded()));
    assert_eq!(read(&mut f, |w, cx| w.sql.status(w.session(cx))), "No connection");
    f.v.simulate_keystrokes("ctrl-enter");
    let file = read(&mut f, |w, cx| w.session(cx).state().active().unwrap().source().to_path_buf());
    let picking = Some(Dialog::Connections { selected: 0, to: sql_core::Choose::File(file.clone()) });
    if dialog(&mut f) != picking {
        let at = MENU.iter().position(|c| *c == Command::ChooseConnection).unwrap();
        f.v.simulate_keystrokes("f7");
        click(&mut f, &format!("command-{at}"));
    }
    assert_eq!(dialog(&mut f), picking);
    click(&mut f, "connection-0");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| w.sql.connection_of(&file).map(|c| c.name.clone())), Some("Numbers".into()));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done]);
}

#[gpui::test]
fn the_pane_edge_drags_over_lenz_codes_view_and_leaves_it_alone(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;\nselect 2;\n", 3);
    let selection = |f: &mut Fixture| read(f, |w, cx| w.session(cx).state().active().map(|t| t.selection()));
    let before = (read(&mut f, |w, _| w.pane_h), selection(&mut f));
    let edge = f.v.debug_bounds("pane-edge").expect("the pane's edge is drawn").center();
    let to = point(edge.x, edge.y - px(120.0));
    f.v.simulate_mouse_down(edge, gpui::MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(to, gpui::MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_up(to, gpui::MouseButton::Left, Modifiers::none());
    draw(&mut f.v);
    let (h, resizing) = read(&mut f, |w, _| (w.pane_h, w.resizing.is_some()));
    assert!((h - before.0 - 120.0).abs() < 1.0, "{h} after {}", before.0);
    assert!(!resizing);
    assert_eq!(selection(&mut f), before.1, "the drag over the text selected nothing");
    // A short window keeps Lenz Code's view and three lines of pane.
    f.v.simulate_resize(size(px(300.0), px(200.0)));
    draw(&mut f.v);
    let line = read(&mut f, |w, _| w.line_h());
    assert!(read(&mut f, |w, _| w.pane_h) >= 3.0 * line - 0.5);
}

/// The run controls painted in Lenz Code's gutter: line and glyph.
fn gutter(f: &mut Fixture) -> Vec<(usize, char)> {
    draw(&mut f.v);
    read(f, |w, cx| w.editor.read(cx).run_controls().iter().map(|&(_, line, glyph, _)| (line, glyph)).collect())
}

fn click_gutter(f: &mut Fixture, line: usize) {
    draw(&mut f.v);
    let (x, y) = read(f, |w, cx| w.editor.read(cx).run_control_point(0, line)).expect("a run column");
    f.v.simulate_click(gpui::point(px(x), px(y)), Modifiers::none());
    settle(f, |_, _| true);
}

#[gpui::test]
fn a_click_on_a_statements_gutter_control_runs_it_and_an_outcome_shows_its_result(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let text = "select 1;\nselect nope;\nselect 3;";
    let path = console(&mut f, text, 0);
    assert_eq!(gutter(&mut f), [(0, '▶'), (1, '▶'), (2, '▶')]);
    click_gutter(&mut f, 1);
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().statements.iter().map(|s| s.sql.clone()).collect::<Vec<_>>()), ["select nope"]);
    assert_eq!(gutter(&mut f), [(0, '▶'), (1, '✗'), (2, '▶')]);
    click_gutter(&mut f, 2);
    assert_eq!(gutter(&mut f), [(0, '▶'), (1, '▶'), (2, '✓')], "only the last run's outcomes show");
    assert_eq!(read(&mut f, |w, cx| w.session(cx).state().selection().map(|s| s.head)), Some(0), "the caret stays");
    // Lenz Code's own test runs never started.
    assert!(!read(&mut f, |w, cx| w.session(cx).state().test_results().running()));
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

#[gpui::test]
fn the_gutter_marks_the_running_statement_and_an_outcome_click_shows_its_tab(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, &format!("select 1;\n{ENDLESS};\nselect 3;"), 0);
    f.v.simulate_keystrokes("ctrl-shift-enter");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while read(&mut f, |w, _| w.sql.running().is_none_or(|(_, r)| r.start == 0)) {
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(gutter(&mut f), [(0, '✓'), (1, '●'), (2, '▶')]);
    f.v.simulate_keystrokes("ctrl-f2");
    settle(&mut f, |_, _| true);
    assert_eq!(gutter(&mut f), [(0, '✓'), (1, '○'), (2, '○')]);
    click_gutter(&mut f, 0);
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown), 0);
    click_gutter(&mut f, 2);
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown), 2);
    assert_eq!(states(&mut f), [State::Done, State::Stopped, State::Skipped], "an outcome's click runs nothing");
}

/// Picks `command` in the menu by a click, the keys first bringing its row into view.
fn menu(f: &mut Fixture, command: &Command) {
    let n = MENU.iter().position(|c| c == command).unwrap();
    f.v.simulate_keystrokes(format!("f7 {}", "down ".repeat(n)).trim_end());
    click(f, &format!("command-{n}"));
}

fn form(f: &mut Fixture) -> sql_core::Form {
    match dialog(f) { Some(Dialog::Form(form)) => form, other => panic!("no form: {other:?}") }
}

#[gpui::test]
fn the_connection_form_adds_tests_edits_and_deletes_through_clicks_and_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;", 0);
    let config = f._dir.path().join("config/lenz-sql");
    let list = config.join("connections.toml");
    rusqlite::Connection::open(config.join("b.db")).unwrap().execute_batch(NUMBERS).unwrap();
    let before = std::fs::read_to_string(&list).unwrap();
    menu(&mut f, &Command::AddConnection);
    // Save with nothing typed: refused with the field's reason, no bytes written.
    click(&mut f, "form-save");
    assert_eq!(form(&mut f).error(sql_core::Field::Name), Some("Required"));
    assert_eq!(std::fs::read_to_string(&list).unwrap(), before);
    f.v.simulate_keystrokes("b e e tab");
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string("b.\ndb".into()));
    f.v.simulate_keystrokes("ctrl-v");
    assert_eq!(form(&mut f).value(sql_core::Field::Path), "b.db", "a paste on one line");
    click(&mut f, "form-test");
    settle(&mut f, |w, _| !matches!(w.sql.dialog(), Some(Dialog::Form(form)) if matches!(form.test, sql_core::Probe::Testing(_))));
    assert_eq!(form(&mut f).test, sql_core::Probe::Passed("Opened read-only: 1 table or view".into()));
    // A narrow window still draws the form and its buttons; Shift+Tab moves back.
    f.v.simulate_resize(size(px(240.0), px(160.0)));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("form-save").is_some());
    f.v.simulate_keystrokes("shift-tab");
    assert_eq!(form(&mut f).focus, sql_core::Stop::Field(sql_core::Field::Name));
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), None);
    assert_eq!(std::fs::read_to_string(&list).unwrap(), format!("{before}\n[[connection]]\nname = \"bee\"\nkind = \"sqlite\"\npath = \"b.db\"\n"));
    assert!(read(&mut f, |w, _| w.sql.consoles().join("bee/console.sql").exists()));
    // PostgreSQL: a click on a choice picks it, Left and Right step through them; the password shows as dots.
    menu(&mut f, &Command::AddConnection);
    click(&mut f, "kind-postgresql");
    assert!(f.v.debug_bounds("field-host").is_some());
    let tls = |f: &mut Fixture, choice: &str| { let i = form(f).choices(sql_core::Field::Tls).unwrap().iter().position(|c| *c == choice).unwrap(); click(f, &format!("choice-tls-{i}")); };
    tls(&mut f, "verify-full");
    f.v.simulate_keystrokes("x");
    assert_eq!(form(&mut f).value(sql_core::Field::Tls), "verify-full", "a field with choices takes no typing");
    tls(&mut f, "disable");
    assert_eq!(form(&mut f).value(sql_core::Field::Tls), "disable");
    f.v.simulate_keystrokes("left");
    assert_eq!(form(&mut f).value(sql_core::Field::Tls), "verify-full");
    click(&mut f, "field-password");
    f.v.simulate_keystrokes("p w");
    assert_eq!((form(&mut f).value(sql_core::Field::Password), form(&mut f).shown(sql_core::Field::Password)), ("pw", "••".into()));
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    assert!(!config.join("secrets.toml").exists(), "Cancel stores no password");
    // Redshift: port 5439; its password's source is the keyring or secrets.toml only.
    menu(&mut f, &Command::AddConnection);
    click(&mut f, "kind-redshift");
    assert_eq!(form(&mut f).value(sql_core::Field::Port), "5439");
    click(&mut f, "choice-secret-1");
    assert_eq!(form(&mut f).value(sql_core::Field::Secret), "plaintext");
    assert!(f.v.debug_bounds("choice-secret-2").is_none(), "never none");
    click(&mut f, "choice-secret-0");
    assert_eq!(form(&mut f).value(sql_core::Field::Secret), "keyring");
    f.v.simulate_keystrokes("escape");
    // Edit renames, keeping the folder by its id.
    menu(&mut f, &Command::EditConnection);
    click(&mut f, "connection-1");
    f.v.simulate_keystrokes("backspace backspace backspace b a r enter");
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)), Some("Saved bar".into()));
    assert!(std::fs::read_to_string(&list).unwrap().ends_with("name = \"bar\"\nkind = \"sqlite\"\npath = \"b.db\"\nid = \"bee\"\n"));
    assert_eq!(text_of(&mut f), "select 1;", "keys typed in the form never reached the console");
    // Delete, keeping the consoles folder.
    menu(&mut f, &Command::DeleteConnection);
    click(&mut f, "connection-1");
    click(&mut f, "choice-0");
    assert_eq!(std::fs::read_to_string(&list).unwrap(), before);
    assert!(read(&mut f, |w, _| w.sql.consoles().join("bee/console.sql").exists()));
}

/// The Database panel's labels and expansion, `▸`/`▾` before a node, two spaces a level, and a column's type.
fn panel_rows(f: &mut Fixture) -> Vec<String> {
    read(f, |w, _| w.sql.panel().rows().iter().map(|r| {
        let mark = match r.expanded { Some(true) => "▾ ", Some(false) => "▸ ", None => "" };
        let detail = if r.detail.is_empty() { String::new() } else { format!(" {}", r.detail) };
        format!("{}{mark}{}{detail}", "  ".repeat(r.depth), r.label)
    }).collect())
}

/// The point of the panel's row `i` (as shown from its top), at `x` across the rows (0 to 1).
fn row_point(f: &mut Fixture, i: usize, x: f32) -> gpui::Point<gpui::Pixels> {
    draw(&mut f.v);
    let rows = f.v.debug_bounds("panel-rows").expect("the panel's rows are drawn");
    let (line, top) = read(f, |w, _| (w.tree_h(), w.panel_top));
    point(rows.origin.x + rows.size.width * x, rows.origin.y + px(line * ((i - top) as f32 + 0.5)))
}

/// A click on the panel's row `i` (as shown from its top), past its label, clear of its end marks.
fn click_row(f: &mut Fixture, i: usize) {
    let at = row_point(f, i, 0.6);
    f.v.simulate_click(at, Modifiers::none());
    settle(f, |_, _| true);
}

#[gpui::test]
fn each_connection_kind_shows_its_logo_and_hiding_the_panel_releases_them(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    // A connection of every other kind; none needs to connect to show its row.
    let list = f._dir.path().join("config/lenz-sql/connections.toml");
    let mut text = std::fs::read_to_string(&list).unwrap();
    text += "[[connection]]\nname = \"Ducks\"\nkind = \"duckdb\"\npath = \"ducks.duckdb\"\n";
    for (name, kind) in [("Warehouse", "postgresql"), ("Lake", "redshift")] {
        text += &format!("[[connection]]\nname = \"{name}\"\nkind = \"{kind}\"\nhost = \"127.0.0.1\"\nport = 9\ndatabase = \"x\"\nuser = \"x\"\nsecret = \"plaintext\"\n");
    }
    std::fs::write(&list, text).unwrap();
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::Reload, window, cx)).unwrap();
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| w.sql.connections().len()), 4, "{:?}", panel_rows(&mut f));
    assert_eq!(*read(&mut f, |w, _| w.painted_logos.borrow().clone()), ["sqlite-icon", "duckdb-icon", "postgresql", "aws-redshift"]);
    assert_eq!(read(&mut f, |w, _| w.logos.len()), 4, "one texture per kind shown");
    // Hidden, the panel paints nothing and its textures leave the atlas.
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::TogglePanel, window, cx)).unwrap();
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| (w.logos.len(), w.logo_uploads.len())), (0, 0));
}

#[gpui::test]
fn the_database_panel_opens_a_console_reads_the_schema_and_hides_by_clicks_and_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    assert_host_chrome(&mut f);
    // The panel is docked on the right, under the top bar.
    let panel = f.v.debug_bounds("db-panel").expect("the panel is drawn");
    assert!(f.v.debug_bounds("app-menu").is_some_and(|b| b.bottom() <= panel.top()));
    assert_eq!(panel.right(), px(900.0), "the panel ends at the window's right edge");
    assert_eq!(panel_rows(&mut f), ["▸ Numbers"]);
    click_row(&mut f, 0);
    click_row(&mut f, 1);
    assert_eq!(panel_rows(&mut f), ["▾ Numbers", "  ▾ Consoles", "    console.sql", "  ▸ Schema"]);
    click_row(&mut f, 2);
    let console = read(&mut f, |w, _| w.sql.consoles().join("Numbers/console.sql"));
    settle(&mut f, |w, cx| w.session(cx).state().active().is_some_and(|t| t.source() == console && t.loaded()));
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor, "the opened console has the keys");
    // Keys: Alt+1 to the panel, End to Schema, Right reads it; speed search finds a column; Esc twice back to the text.
    f.v.simulate_keystrokes("alt-1 end right");
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "t"));
    f.v.simulate_keystrokes("down enter");
    settle(&mut f, |_, _| true);
    assert_eq!(&panel_rows(&mut f)[4..], ["    ▾ t", "      x INTEGER", "      label TEXT"]);
    f.v.simulate_keystrokes("l a");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().selected_row().map(|r| r.label.clone())), Some("label".into()));
    f.v.simulate_keystrokes("escape escape");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor);
    f.v.simulate_keystrokes("x");
    assert_eq!(std::fs::read_to_string(&console).unwrap(), "", "typing went to the text, unsaved");
    assert_eq!(text_of(&mut f), "x");
    // Its edge, on its left, drags its width: leftwards widens it; the status bar's switch hides it and gives
    // Lenz Code's view the room; Alt+1 shows it with the keys.
    let (edge, width) = (f.v.debug_bounds("panel-edge").expect("the edge is drawn").center(), read(&mut f, |w, _| w.sql.panel().width));
    assert!(edge.x < panel.origin.x, "the edge is the panel's left side");
    let cell = lenz_gpui::cell_w(read(&mut f, |w, _| w.font_size));
    let to = point(edge.x - px(10.0 * cell), edge.y);
    f.v.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    assert_eq!(read(&mut f, |w, _| w.sql.panel().width), width + 10);
    draw(&mut f.v);
    let width = |f: &mut Fixture| f.v.debug_bounds("pane").expect("the pane").size.width;
    let before = width(&mut f);
    click(&mut f, "panel-switch");
    draw(&mut f.v);
    assert!(f.v.debug_bounds("db-panel").is_none());
    assert!(width(&mut f) > before + px(50.0), "the view took the width");
    assert_eq!(text_of(&mut f), "x", "hiding changed no document");
    f.v.simulate_keystrokes("alt-1");
    draw(&mut f.v);
    assert!(f.v.debug_bounds("db-panel").is_some());
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Panel);
    for (w, h) in [(240.0, 160.0), (80.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    f.v.simulate_keystrokes("end up home pagedown");
    // The + in its title opens the connection form.
    click(&mut f, "panel-add");
    assert!(matches!(dialog(&mut f), Some(Dialog::Form(_))));
}

/// A connection's row: a right-click opens its menu at the pointer, the Edit mark (shown under the pointer) and F2
/// open its form, Shift+F10 its menu under the row; each acts on that row's connection, and no key reaches the
/// console under them.
#[gpui::test]
fn a_connections_row_menu_and_edit_mark_open_its_form_by_clicks_and_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    let name = |f: &mut Fixture| match dialog(f) { Some(Dialog::Form(form)) => form.value(sql_core::Field::Name).to_owned(), other => panic!("no form: {other:?}") };
    // A right-click opens the menu where it was clicked, with the row selected and the panel holding the keys.
    let at = row_point(&mut f, 0, 0.5);
    f.v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    f.v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    draw(&mut f.v);
    assert_eq!(dialog(&mut f), Some(Dialog::RowMenu { selected: 0 }));
    let menu = f.v.debug_bounds("row-menu").expect("the row menu is drawn");
    // At the pointer, pushed left to stay inside the window.
    assert!(menu.origin.x <= at.x && menu.right() <= px(900.0) && (menu.origin.y - at.y).abs() < px(2.0), "{menu:?} {at:?}");
    assert_eq!(read(&mut f, |w, _| (w.sql.area(), w.sql.panel().selected())), (Area::Panel, Some(0)));
    // Keys move in it; Esc closes it; a click beside it closes it too.
    f.v.simulate_keystrokes("down x");
    assert_eq!(dialog(&mut f), Some(Dialog::RowMenu { selected: 1 }));
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    f.v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    click(&mut f, "menu-backdrop");
    assert_eq!(dialog(&mut f), None);
    // Its Edit Connection… opens the form for that connection, without the chooser.
    f.v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    f.v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
    click(&mut f, "row-menu-0");
    assert_eq!(name(&mut f), "Numbers");
    f.v.simulate_keystrokes("escape");
    // The Edit mark shows under the pointer and a click on it opens the form.
    let mark = read(&mut f, |w, _| w.panel_x + w.edit_mark_x(false) + lenz_gpui::cell_w(w.font_size) * 0.5);
    let on_mark = point(px(mark), at.y);
    f.v.simulate_mouse_move(on_mark, None, Modifiers::none());
    assert_eq!(read(&mut f, |w, _| w.panel_hover), Some(0));
    f.v.simulate_click(on_mark, Modifiers::none());
    assert_eq!(name(&mut f), "Numbers");
    f.v.simulate_keystrokes("escape");
    // F2 edits the selected connection; Shift+F10 opens its menu.
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Panel, "the panel kept the keys through the form");
    f.v.simulate_keystrokes("home f2");
    assert_eq!(name(&mut f), "Numbers");
    f.v.simulate_keystrokes("escape home shift-f10");
    assert_eq!(dialog(&mut f), Some(Dialog::RowMenu { selected: 0 }));
    assert!(f.v.debug_bounds("row-menu").is_some(), "drawn under the row");
    // The Menu key too (GPUI's "menu" on X11 and Windows).
    f.v.simulate_keystrokes("escape home menu");
    assert_eq!(dialog(&mut f), Some(Dialog::RowMenu { selected: 0 }));
    // A tiny window still draws it inside.
    f.v.simulate_resize(size(px(120.0), px(90.0)));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("row-menu").is_some());
    f.v.simulate_keystrokes("escape");
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
    assert_eq!(text_of(&mut f), "select 1;", "no key in the menu or the form reached the console");
}

pub(crate) const SALES: &str = "create table d(day text, total real, city text); with recursive n(i) as (select 0 union all select i + 1 from n where i < 59) \
    insert into d select date('2026-01-01', '+' || i || ' days'), i * 1.5, case i % 2 when 0 then 'Oslo' else 'Kyoto' end from n;";

#[gpui::test]
fn a_result_charts_and_exports_through_keys_and_clicks(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SALES));
    let path = console(&mut f, "select day, total, city from d;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    click(&mut f, "value-0-0");
    f.v.simulate_keystrokes("end");
    draw(&mut f.v);
    let scrolled = read(&mut f, |w, _| w.grid);
    assert!(scrolled.1 > 0, "the grid scrolled to its last row");
    let plot = |f: &mut Fixture| read(f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.plot.clone()));
    let chart = |f: &mut Fixture| read(f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.chart.clone())).expect("chart settings");
    let notice = |f: &mut Fixture| read(f, |w, _| w.sql.notice().map(str::to_owned));
    // The heading's Chart segment draws the chart at once, the side bar beside it; Table is the shown segment.
    click(&mut f, "view-table");
    assert!(plot(&mut f).is_none(), "the shown segment does nothing");
    click(&mut f, "view-chart");
    draw(&mut f.v);
    assert_eq!(dialog(&mut f), None);
    let p = plot(&mut f).expect("a chart");
    assert_eq!((p.kind, p.series.len(), p.plotted), (sql_core::chart::Kind::Line, 1, 60));
    assert!(f.v.debug_bounds("chart").is_some() && f.v.debug_bounds("value-59-0").is_none(), "the chart replaces the table");
    let (canvas, bar) = (f.v.debug_bounds("chart").unwrap(), f.v.debug_bounds("chart-bar").unwrap());
    assert!(bar.origin.x >= canvas.origin.x + canvas.size.width, "the side bar is right of the chart");
    // The side bar changes the chart at once: a kind, a Y column ticked off and on, text refused as Y with its reason.
    click(&mut f, "chart-kind-bar");
    assert_eq!(plot(&mut f).unwrap().kind, sql_core::chart::Kind::Bar);
    click(&mut f, "chart-y-2");
    assert_eq!(notice(&mut f).as_deref(), Some(sql_core::chart::NOT_NUMERIC));
    assert_eq!(chart(&mut f).ys, [1]);
    click(&mut f, "chart-y-1");
    assert_eq!(plot(&mut f).unwrap().problem, Some("Choose a Y column"));
    click(&mut f, "chart-y-1");
    click(&mut f, "chart-series-next");
    assert_eq!(chart(&mut f).series, Some(0));
    click(&mut f, "chart-series-back");
    assert_eq!(chart(&mut f).series, None);
    click(&mut f, "chart-kind-line");
    // Dates by month through the picker, and back; a taller window shows the settings under the Y columns.
    f.v.simulate_resize(size(px(900.0), px(1100.0)));
    draw(&mut f.v);
    for _ in 0..4 { click(&mut f, "chart-by-next"); }
    let p = plot(&mut f).unwrap();
    assert_eq!((p.period, p.value, p.titles.0.as_str()), (Some(sql_core::dates::Period::Month), Some(sql_core::group::Aggregate::Sum), "sum of total"));
    click(&mut f, "chart-value-back");
    assert_eq!(plot(&mut f).unwrap().titles.0, "max of total");
    click(&mut f, "chart-value-next");
    for _ in 0..4 { click(&mut f, "chart-by-back"); }
    assert_eq!(plot(&mut f).unwrap().period, None);
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    draw(&mut f.v);
    // The pointer over the plot snaps to the nearest day; it leaves no value behind when it goes.
    let canvas = f.v.debug_bounds("chart").unwrap();
    f.v.simulate_mouse_move(canvas.center(), None, Modifiers::none());
    draw(&mut f.v);
    let hovered = read(&mut f, |w, _| w.chart_hover).expect("a hovered day");
    let p = plot(&mut f).unwrap();
    assert!(p.series[0].points.iter().any(|q| sql_core::chart::Spot::X(q.0) == hovered), "snapped to a point");
    let away = f.v.debug_bounds("view-table").unwrap().center();
    f.v.simulate_mouse_move(away, None, Modifiers::none());
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| w.chart_hover), None);
    // Enter lists the same settings for the keys, changing the chart behind it.
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), Some(Dialog::Chart { selected: 0 }));
    f.v.simulate_keystrokes("right");
    assert_eq!(plot(&mut f).unwrap().kind, sql_core::chart::Kind::Area);
    // Enter on the kind lists them all, and comes back.
    f.v.simulate_keystrokes("enter s c a t enter");
    assert_eq!(dialog(&mut f), Some(Dialog::Chart { selected: 0 }));
    assert_eq!(plot(&mut f).unwrap().kind, sql_core::chart::Kind::Scatter);
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    // A narrow pane puts the side bar above the chart.
    f.v.simulate_resize(size(px(420.0), px(700.0)));
    draw(&mut f.v);
    let (canvas, bar) = (f.v.debug_bounds("chart").unwrap(), f.v.debug_bounds("chart-bar").unwrap());
    assert!(bar.origin.y + bar.size.height <= canvas.origin.y + px(1.0), "the side bar is above the chart");
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    // Back to the table by its segment, scrolled as it was; `c` toggles too.
    click(&mut f, "view-table");
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| w.grid), scrolled);
    assert!(f.v.debug_bounds("value-59-0").is_some() && f.v.debug_bounds("chart").is_none());
    f.v.simulate_keystrokes("c");
    assert_eq!(plot(&mut f).unwrap().kind, sql_core::chart::Kind::Scatter, "the chart as it was left");
    f.v.simulate_keystrokes("c");
    assert!(plot(&mut f).is_none());
    // The Export button opens the export with CSV chosen and its path given: Enter saves.
    click(&mut f, "export");
    let dir = read(&mut f, |w, _| w.sql.consoles().to_owned()).ancestors().nth(3).unwrap().to_owned();
    let Some(Dialog::Export(e)) = dialog(&mut f) else { panic!("the export dialog") };
    assert_eq!((e.format, e.path.clone()), (sql_core::export::Format::Csv, dir.join("console-1.csv").display().to_string()));
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), None);
    let written = std::fs::read_to_string(dir.join("console-1.csv")).unwrap();
    assert!(written.starts_with("day,total,city\r\n2026-01-01,0.0,Oslo\r\n"), "{written}");
    assert_eq!(written.lines().count(), 61);
    // Export: TSV by Right, a typed name, a click on Export.
    f.v.simulate_keystrokes("e up up right backspace backspace backspace t x t");
    let Some(Dialog::Export(e)) = dialog(&mut f) else { panic!("the export dialog") };
    assert_eq!((e.format, e.path), (sql_core::export::Format::Tsv, dir.join("console-1.txt").display().to_string()));
    click(&mut f, "choice-3");
    assert_eq!(dialog(&mut f), None);
    let written = std::fs::read_to_string(dir.join("console-1.txt")).unwrap();
    assert!(written.starts_with("day\ttotal\tcity\n2026-01-01\t0.0\tOslo\n"), "{written}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select day, total, city from d;", "the keys typed in the dialog reached no file");
}

/// Every kind from its icon in the side bar, drawn wide and narrow; what each draws is under the pointer, and a chart
/// read down scrolls by the wheel and the keys.
#[gpui::test]
fn every_kind_of_chart_draws_and_is_pointed_at(cx: &mut TestAppContext) {
    use sql_core::chart::{Kind, Spot};
    let mut f = fixture(cx, Some(SALES));
    console(&mut f, "select total, city, cast(total as integer) % 7 as step, day from d;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    f.v.simulate_resize(size(px(1000.0), px(1100.0)));
    click(&mut f, "view-chart");
    draw(&mut f.v);
    let plot = |f: &mut Fixture| read(f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.plot.clone())).unwrap();
    let run = |f: &mut Fixture, command: Command| { f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap(); draw(&mut f.v); };
    for command in [Command::ChartX(1), Command::ChartSeries(Some(2))] { run(&mut f, command); }
    let ys = read(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.chart.clone())).unwrap().ys;
    for y in [0, 2].into_iter().filter(|y| !ys.contains(y)) { run(&mut f, Command::ChartY(y)); }
    for kind in Kind::ALL {
        f.v.simulate_resize(size(px(1000.0), px(1100.0)));
        draw(&mut f.v);
        click(&mut f, &format!("chart-kind-{}", kind.label().to_lowercase().replace(' ', "-")));
        // A kind of one Y column keeps the first.
        draw(&mut f.v);
        let p = plot(&mut f);
        assert_eq!((p.kind, p.problem), (kind, None));
        for (w, h) in [(1000.0, 1100.0), (420.0, 700.0), (300.0, 260.0)] {
            f.v.simulate_resize(size(px(w), px(h)));
            draw(&mut f.v);
            let Some(canvas) = f.v.debug_bounds("chart") else { continue };
            let mut seen = Vec::new();
            for n in 1..20 {
                let at = canvas.origin + gpui::point(canvas.size.width * (n % 7) as f32 / 7.0, canvas.size.height * n as f32 / 20.0);
                // The window draws itself when what the pointer is on changes.
                f.v.simulate_mouse_move(at, None, Modifiers::none());
                seen.extend(read(&mut f, |w, _| w.chart_hover));
            }
            if w > 900.0 {
                let right = match kind {
                    Kind::Number => seen.is_empty(),
                    Kind::Pie | Kind::Donut => seen.iter().any(|s| matches!(s, Spot::Slice(_))),
                    Kind::Heatmap | Kind::Pivot => seen.iter().any(|s| matches!(s, Spot::Cell(..))),
                    _ => seen.iter().any(|s| matches!(s, Spot::X(_))),
                };
                assert!(right, "{kind:?}: {seen:?}");
            }
        }
    }
    // A category for each day, more than there is room for.
    f.v.simulate_resize(size(px(1000.0), px(700.0)));
    for command in [Command::ChartKind(Kind::HorizontalBar), Command::ChartSeries(None), Command::ChartX(3)] { run(&mut f, command); }
    let first = |f: &mut Fixture| read(f, |w, _| w.chart_frame.first.get());
    let canvas = f.v.debug_bounds("chart").unwrap();
    f.v.simulate_event(gpui::ScrollEvent { position: canvas.center(), delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -4.0)), ..Default::default() });
    draw(&mut f.v);
    assert_eq!(first(&mut f), 4.0);
    f.v.simulate_keystrokes("f6 end");
    draw(&mut f.v);
    let last = first(&mut f);
    assert!(last > 4.0 && last < 60.0, "kept where lines are left: {last}");
    f.v.simulate_keystrokes("pageup");
    draw(&mut f.v);
    assert!(first(&mut f) < last);
    f.v.simulate_keystrokes("home");
    assert_eq!(first(&mut f), 0.0);
    // The arrows mark a category, and the chart scrolls as far as it takes to see it.
    f.v.simulate_keystrokes("up");
    draw(&mut f.v);
    assert_eq!(first(&mut f), last, "the last one");
    f.v.simulate_keystrokes("up shift-up");
    draw(&mut f.v);
    assert_eq!(first(&mut f), last, "still in view");
    assert_eq!(read(&mut f, |w, cx| w.shown_mark(cx)).and_then(|m| m.span()), Some((57.0, 58.0)));
    f.v.simulate_keystrokes("escape");
    // In every kind, a click marks what is under it and a drag from there to elsewhere, and what is marked has rows.
    for kind in Kind::ALL {
        f.v.simulate_resize(size(px(1000.0), px(1100.0)));
        for command in [Command::ChartX(1), Command::ChartSeries(Some(2)), Command::ChartKind(kind)] { run(&mut f, command); }
        for (w, h) in [(1000.0, 1100.0), (420.0, 700.0)] {
            f.v.simulate_resize(size(px(w), px(h)));
            draw(&mut f.v);
            let canvas = f.v.debug_bounds("chart").unwrap();
            let at = |x: f32, y: f32| canvas.origin + gpui::point(canvas.size.width * x, canvas.size.height * y);
            let places: Vec<_> = (0..400).map(|n| at((n % 20) as f32 / 20.0, (n / 20) as f32 / 20.0)).collect();
            let mut spots = Vec::new();
            for p in places {
                f.v.simulate_mouse_move(p, None, Modifiers::none());
                if let Some(spot) = read(&mut f, |w, _| w.chart_hover) && spots.iter().all(|(s, _)| *s != spot) { spots.push((spot, p)); }
            }
            if kind == Kind::Number { assert!(spots.is_empty()); continue; }
            let (&(from, a), &(to, b)) = (spots.first().unwrap(), spots.last().unwrap());
            f.v.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
            f.v.simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::none());
            f.v.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
            draw(&mut f.v);
            let mark = read(&mut f, |w, cx| w.shown_mark(cx)).unwrap_or_else(|| panic!("{kind:?}: a mark"));
            assert_eq!(mark.from, from, "{kind:?}");
            assert!(spots.len() == 1 || mark.to != from, "{kind:?}: dragged to {to:?}");
            f.v.simulate_mouse_move(a, None, Modifiers::none());
            assert_eq!(read(&mut f, |w, cx| w.shown_mark(cx)), Some(mark), "{kind:?}: the drag is over");
            if w > 900.0 {
                click(&mut f, "show-these-rows");
                draw(&mut f.v);
                let shown = read(&mut f, |w, cx| { let s = w.sql.results(w.session(cx)).unwrap().shown().unwrap(); (s.plot.is_none(), s.order.len()) });
                assert!(shown.0 && shown.1 > 0 && shown.1 <= 60, "{kind:?}: {shown:?}");
                click(&mut f, "back-to-chart");
                draw(&mut f.v);
                assert_eq!(read(&mut f, |w, cx| w.shown_mark(cx)), Some(mark), "{kind:?}: back with its mark");
            }
            f.v.simulate_keystrokes("escape");
            assert_eq!(read(&mut f, |w, cx| (w.shown_mark(cx), w.sql.area())), (None, sql_core::Area::Results), "{kind:?}");
        }
    }
}

/// A result of text alone: the Chart segment is drawn disabled and a click says why; the Export button still works.
#[gpui::test]
fn the_chart_segment_says_why_a_result_of_text_has_no_chart(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SALES));
    console(&mut f, "select city from d;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    click(&mut f, "view-chart");
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)).as_deref(), Some(sql_core::chart::NO_NUMBERS));
    assert!(f.v.debug_bounds("chart").is_none());
    click(&mut f, "export");
    assert!(matches!(dialog(&mut f), Some(Dialog::Export(_))));
}

/// A DuckDB console through the window's keys, with the `duckdb` CLI on PATH (skipped without one): Ctrl+Enter runs
/// it with DuckDB's types, Ctrl+F2 stops a long query and the notice says the session restarted.
#[gpui::test]
fn a_duckdb_console_runs_and_stop_restarts_its_session(cx: &mut TestAppContext) {
    let Ok(cli) = sql_core::duckdb::executable(None, Path::new("settings.json")) else { eprintln!("skipped: no duckdb CLI on PATH"); return };
    let mut f = fixture(cx, None);
    let dir = f._dir.path().to_owned();
    let db = dir.join("e.duckdb");
    assert!(std::process::Command::new(cli).args(["-no-agent", "-init", "/dev/null"]).arg(&db)
        .arg("create table t(x int, ok boolean); insert into t values (1, true), (2, null);").status().unwrap().success());
    std::fs::write(dir.join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Events\"\nkind = \"duckdb\"\npath = {:?}\n", db.display().to_string())).unwrap();
    f.v.simulate_keystrokes("f7");
    let reload = sql_core::MENU.iter().position(|c| *c == sql_core::Command::Reload).unwrap();
    f.v.simulate_keystrokes(&format!("{}enter", "down ".repeat(reload)));
    settle(&mut f, |w, _| w.sql.connections().len() == 1);
    let text = "select * from t order by x;\nselect sum(hash(i)) from range(100000000000) r(i);\n";
    console(&mut f, text, 0);
    settle(&mut f, |w, cx| w.sql.ready(&sql_core::Command::Run, w.session(cx)) != Err("Still connecting"));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some());
    let (columns, rows) = read(&mut f, |w, cx| {
        let s = w.sql.results(w.session(cx)).unwrap().shown().unwrap();
        ((0..2).map(|i| s.rows.type_label(i).into_owned()).collect::<Vec<_>>(), s.rows.rows().to_vec())
    });
    assert_eq!(columns, ["INTEGER", "BOOLEAN"]);
    assert_eq!(rows, [vec![sql_core::result::Value::Integer(1), sql_core::result::Value::Boolean(true)], vec![sql_core::result::Value::Integer(2), sql_core::result::Value::Null]]);
    editor(&mut f, Code::Select(Selection { anchor: text.find("sum(").unwrap(), head: text.find("sum(").unwrap() }));
    f.v.simulate_keystrokes("ctrl-enter");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while states(&mut f) != [State::Running] {
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    std::thread::sleep(std::time::Duration::from_millis(200));
    f.v.simulate_keystrokes("ctrl-f2");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Stopped]);
    assert!(read(&mut f, |w, _| w.sql.notice().is_some_and(|n| n.contains(sql_core::duckdb::RESTARTED))));
    assert_eq!(text_of(&mut f), text, "running changes no file bytes");
}

/// Compare Schemas through the window's keys and a click: the connection with a folder of `.sql` files, Lenz Diff
/// started on its written folder and the typed one; the typing reached no file.
#[gpui::test]
fn compare_schemas_writes_the_connections_ddl_and_starts_lenz_diff(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let dir = f._dir.path().to_owned();
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    std::fs::write(dir.join("bin/lenz-diff"), "").unwrap();
    std::fs::create_dir_all(dir.join("snap/tables")).unwrap();
    let path = console(&mut f, "select 1;", 0);
    f.v.simulate_keystrokes("f7");
    let row = MENU.iter().position(|c| *c == Command::CompareSchemas).unwrap();
    f.v.simulate_keystrokes(&format!("{}enter", "down ".repeat(row)));
    let Some(Dialog::Compare(c)) = dialog(&mut f) else { panic!("the compare dialog") };
    // One connection: the folder is on the right, its path still to type.
    assert_eq!((c.left, c.right, c.selected), (0, 1, 3));
    // Right on the right side picks the connection again, which is refused on Compare; again, the folder.
    f.v.simulate_keystrokes("up up right");
    let reason = read(&mut f, |w, cx| w.sql.choices(w.session(cx)).unwrap().1[3].1);
    assert_eq!(reason, Err("Pick two different sides"));
    f.v.simulate_keystrokes("right down s n a p x backspace");
    let Some(Dialog::Compare(c)) = dialog(&mut f) else { panic!("the compare dialog") };
    assert_eq!((c.right, c.folder.as_str()), (1, "snap"));
    click(&mut f, "choice-3");
    settle(&mut f, |w, _| !w.launched.is_empty());
    let launched = read(&mut f, |w, _| w.launched.clone());
    let written = dir.join("cache/lenz-sql/compare/Numbers");
    assert_eq!((launched[0].program.as_str(), launched[0].args.clone()), (dir.join("bin/lenz-diff").to_str().unwrap(),
        vec!["--no-index".to_owned(), written.display().to_string(), dir.join("snap").display().to_string()]));
    assert_eq!(std::fs::read_to_string(written.join("tables/t.sql")).unwrap(), "CREATE TABLE t (\n  x INTEGER,\n  label TEXT\n);\n");
    assert_eq!(dialog(&mut f), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;", "the keys typed in the dialog reached no file");
}

/// What another program reads in the fixture's database: row 1's label.
fn label(f: &Fixture) -> String {
    rusqlite::Connection::open_with_flags(f._dir.path().join("a.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .query_row("select label from t where x = 1", [], |r| r.get(0)).unwrap()
}

/// An open transaction's Commit and Rollback row takes a line of the pane: the cursor moved down the grid stays above
/// the summary.
#[gpui::test]
fn the_grid_leaves_room_for_the_transaction_row_and_keeps_the_cursor_above_the_summary(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let list = f._dir.path().join("config/lenz-sql/connections.toml");
    std::fs::write(&list, std::fs::read_to_string(&list).unwrap() + "production = true\n").unwrap();
    menu(&mut f, &Command::Reload);
    console(&mut f, "update t set label = 'changed' where x = 1;\nwith recursive n(i) as (select 1 union all select i + 1 from n where i < 300) select i from n;", 0);
    menu(&mut f, &Command::AllowWrites);
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string("Numbers".into()));
    f.v.simulate_keystrokes("ctrl-v");
    click(&mut f, "writes-allow");
    settle(&mut f, |w, cx| w.sql.status(w.session(cx)).ends_with("writes allowed"));
    menu(&mut f, &Command::RunFile);
    // Statements that may write on Production ask first: its button runs them.
    assert!(matches!(dialog(&mut f), Some(Dialog::Prompt(_))));
    click(&mut f, "prompt-submit");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done, State::Done]);
    assert!(f.v.debug_bounds("transaction").is_some(), "the transaction's row shows");
    f.v.simulate_keystrokes("f6 ]");
    click(&mut f, "value-0-0");
    f.v.press_times("down", 40);
    draw(&mut f.v);
    let cell = f.v.debug_bounds("value-40-0").expect("the cursor's row is drawn");
    let pane = f.v.debug_bounds("pane").expect("the pane");
    assert!(cell.bottom() <= pane.bottom() + px(1.0), "{cell:?} below the pane {pane:?}");
}

#[gpui::test]
fn a_production_connection_asks_for_its_name_and_commit_and_rollback_stay_in_view(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let list = f._dir.path().join("config/lenz-sql/connections.toml");
    std::fs::write(&list, std::fs::read_to_string(&list).unwrap() + "production = true\n").unwrap();
    menu(&mut f, &Command::Reload);
    let path = console(&mut f, "update t set label = 'changed' where x = 1;", 0);
    let db = f._dir.path().join("a.db");
    let before = std::fs::read(&db).unwrap();
    let status = |f: &mut Fixture| read(f, |w, cx| w.sql.status(w.session(cx)));
    assert_eq!(status(&mut f), "Numbers · SQLite · Production · read-only");
    assert!(read(&mut f, |w, cx| w.session(cx).state().host_warns_active()), "the tab and status item take the error colour");
    menu(&mut f, &Command::AllowWrites);
    // The question holds every key: grid letters, Run, the panel's and Lenz Code's keys only type or do nothing.
    f.v.simulate_keystrokes("s c e f / ctrl-enter f6 alt-1 ctrl-s");
    assert_eq!(dialog(&mut f), Some(Dialog::AllowWrites { id: "Numbers".into(), name: "Numbers".into(), typed: "scef/".into() }));
    assert_eq!((text_of(&mut f), states(&mut f), read(&mut f, |w, _| (w.sql.area(), w.sql.panel().selected()))),
        ("update t set label = 'changed' where x = 1;".to_owned(), Vec::new(), (Area::Editor, None)));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("writes-name").is_some());
    f.v.simulate_keystrokes("enter");
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)), Some("The name does not match: Numbers stays read-only".into()));
    menu(&mut f, &Command::AllowWrites);
    f.v.simulate_keystrokes("x escape");
    assert_eq!((dialog(&mut f), status(&mut f)), (None, "Numbers · SQLite · Production · read-only".to_owned()));
    assert_eq!(std::fs::read(&db).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "update t set label = 'changed' where x = 1;");

    menu(&mut f, &Command::AllowWrites);
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string("Num\nbers".into()));
    f.v.simulate_keystrokes("ctrl-v");
    click(&mut f, "writes-allow");
    settle(&mut f, |w, cx| w.sql.status(w.session(cx)).ends_with("writes allowed"));
    // A statement that may write on Production asks first; Enter runs it.
    f.v.simulate_keystrokes("ctrl-enter enter");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done]);
    assert!(f.v.debug_bounds("transaction").is_some(), "the transaction shows with Commit and Rollback");
    // A narrow window keeps Rollback inside it.
    for (w, h) in [(420.0, 300.0), (240.0, 160.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        let rollback = f.v.debug_bounds("Rollback").unwrap_or_else(|| panic!("Rollback is drawn at {w}"));
        assert!(rollback.right() <= px(w) && rollback.left() >= px(0.0), "Rollback {rollback:?} inside {w}");
    }
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    assert_eq!(label(&f), "one");
    // Another file, without results: Commit and Rollback stay.
    menu(&mut f, &Command::NewConsole);
    settle(&mut f, |_, _| true);
    assert!(f.v.debug_bounds("Rollback").is_some());
    click(&mut f, "Rollback");
    settle(&mut f, |w, _| w.sql.notice() == Some("Rolled back Numbers"));
    assert!(f.v.debug_bounds("transaction").is_none());
    assert_eq!(label(&f), "one");
    editor(&mut f, Code::Open(path.clone()));
    settle(&mut f, move |w, cx| w.session(cx).state().active().is_some_and(|t| t.source() == path && t.loaded()));
    f.v.simulate_keystrokes("ctrl-enter enter");
    settle(&mut f, |_, _| true);
    click(&mut f, "Commit");
    settle(&mut f, |w, _| w.sql.notice() == Some("Committed Numbers"));
    assert_eq!(label(&f), "changed");
}

const KEYED: &str = "create table k(id integer primary key, name text, doc text); insert into k values (1, 'a', '{\"n\":1}'), (2, 'b', null);";

fn shown<R>(f: &mut Fixture, read_it: impl FnOnce(&sql_core::Statement) -> R) -> R {
    read(f, |w, cx| read_it(w.sql.results(w.session(cx)).and_then(Results::shown).expect("a shown result")))
}

/// The table view through the window's keys and pointer: F4 opens a panel table, Enter types in a cell, n stages
/// NULL, Delete marks a row, Ctrl+S applies once writes are allowed; the toolbar's Apply and Discard show while
/// edits wait. The value viewer's Tab steps its mode.
#[gpui::test]
fn a_table_opens_from_the_panel_and_its_cells_edit_and_apply_by_keys(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(KEYED));
    let db = f._dir.path().join("a.db");
    let names = || rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .prepare("select coalesce(name, 'NULL') from k order by id").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>();
    // A click on its row gives the panel the keys.
    click_row(&mut f, 0);
    f.v.simulate_keystrokes("end right");
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "k"));
    f.v.simulate_keystrokes("down f4");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.edit.is_some()) && !w.sql.busy());
    assert!(read(&mut f, |w, cx| w.session(cx).state().active().map(|t| t.source().to_path_buf())).is_some_and(|p| p.ends_with(".tables/k.sql")));
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Results, "the grid has the keys");
    // Enter types in the cell, at the end of its text; Enter keeps it.
    f.v.simulate_keystrokes("right enter");
    assert!(f.v.debug_bounds("text-cell").is_some(), "the cell holds a field");
    f.v.simulate_input("z");
    f.v.simulate_keystrokes("enter");
    assert!(f.v.debug_bounds("text-cell").is_none());
    assert_eq!(shown(&mut f, |s| (s.shown_value(0, 1).cloned(), s.mark(0, 1))), (Some(sql_core::result::Value::Text("az".into())), sql_core::table::Mark::Edited));
    f.v.simulate_keystrokes("down n");
    f.v.simulate_keystrokes("delete");
    assert_eq!(shown(&mut f, |s| (s.mark(1, 1), s.edits.count())), (sql_core::table::Mark::Deleted, 2));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("allow-writes").is_some() && f.v.debug_bounds("preview").is_some() && f.v.debug_bounds("discard").is_some(),
        "read-only, the toolbar offers Allow Writes where Apply goes, Preview and Discard");
    // Delete again unmarks the row; its NULL stays staged.
    f.v.simulate_keystrokes("delete");
    assert_eq!(shown(&mut f, |s| (s.mark(1, 1), s.edits.count())), (sql_core::table::Mark::Edited, 2));
    f.v.simulate_keystrokes("ctrl-s");
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)).as_deref(), Some("The connection is read-only: Allow Writes… first, then Apply"));
    menu(&mut f, &Command::AllowWrites);
    settle(&mut f, |w, cx| w.sql.status(w.session(cx)).ends_with("writes allowed"));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("apply").is_some() && f.v.debug_bounds("allow-writes").is_none(), "writes allowed, Apply");
    f.v.simulate_keystrokes("ctrl-s");
    settle(&mut f, |w, _| !w.sql.busy());
    assert_eq!(names(), ["a", "b"], "applied in the transaction, not committed");
    menu(&mut f, &Command::Commit);
    settle(&mut f, |w, _| w.sql.notice() == Some("Committed Numbers"));
    assert_eq!(names(), ["az", "NULL"]);
    // The viewer: v opens the cursor's value as JSON when it reads as JSON; Tab steps to hex.
    f.v.simulate_keystrokes("up right v");
    assert!(matches!(dialog(&mut f), Some(Dialog::Value { title, cell: Some(_), .. }) if title == "doc · row 1 · JSON"));
    click(&mut f, "value-mode");
    assert!(matches!(dialog(&mut f), Some(Dialog::Value { title, text, .. }) if title == "doc · row 1 · Hex" && text.starts_with("00000000  7b 22")));
    f.v.simulate_keystrokes("escape");
}

/// The list and form dialogs through the window: Find narrows by typing and a click selects the column in the
/// panel; a bind parameter's value typed in its field runs the statement.
#[gpui::test]
fn find_and_bind_parameters_take_typing_and_clicks(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(KEYED));
    console(&mut f, "select name from k where id = :id;", 0);
    // A click on its row gives the panel the keys.
    click_row(&mut f, 0);
    f.v.simulate_keystrokes("end right");
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "k"));
    menu(&mut f, &Command::FindObject);
    f.v.simulate_input("do");
    let rows = read(&mut f, |w, cx| w.sql.pick(w.session(cx)).map(|(_, rows, _)| rows.into_iter().map(|r| r.label).collect::<Vec<_>>()));
    assert_eq!(rows, Some(vec!["k.doc".to_owned()]));
    click(&mut f, "pick-0");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().selected_row().map(|r| r.id.clone())).as_deref(), Some("Numbers/schema/k/doc"));
    let console_file = read(&mut f, |w, _| w.sql.consoles().join("Numbers/console.sql"));
    editor(&mut f, Code::Open(console_file));
    settle(&mut f, |_, _| true);
    f.v.simulate_keystrokes("ctrl-enter");
    assert!(matches!(dialog(&mut f), Some(Dialog::Prompt(p)) if p.title == "Bind Parameters"));
    assert!(f.v.debug_bounds("text-prompt-0").is_some());
    f.v.simulate_input("2");
    click(&mut f, "prompt-submit");
    settle(&mut f, |w, _| !w.sql.busy());
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).map(|r| r.statements[0].sql.clone())).as_deref(), Some("select name from k where id = 2"));
}

fn command(f: &mut Fixture, command: Command) {
    f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap();
    settle(f, |_, _| true);
}

fn panel_row(f: &mut Fixture, label: &str) -> usize {
    read(f, |w, _| w.sql.panel().rows().iter().position(|r| r.label == label)).unwrap_or_else(|| panic!("no row {label}: {:?}", panel_rows(f)))
}

fn selected_id(f: &mut Fixture) -> Option<String> { read(f, |w, _| w.sql.panel().selected_row().map(|r| r.id.clone())) }

/// The panel's filter through the window's keys and pointer: typing in the panel, Ctrl+F or its button opens it; the
/// rows narrow to the matches with their nodes; a click selects a shown row; Up and Enter end the filter on a row in
/// the tree; Esc and × clear it; a click in its field from the text gives it the keys. The console and its file stay
/// as they were.
#[gpui::test]
fn the_panel_filter_narrows_the_rows_by_keys_and_clicks(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    // Numbers' schema read, then the connection collapsed.
    let numbers = panel_row(&mut f, "Numbers");
    if !read(&mut f, |w, _| w.sql.panel().is_expanded("Numbers")) { command(&mut f, Command::PanelToggle(numbers)); }
    let schema = panel_row(&mut f, "Schema");
    command(&mut f, Command::PanelToggle(schema));
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "t"));
    command(&mut f, Command::PanelToggle(0));
    assert_eq!(panel_rows(&mut f), ["▸ Numbers"]);
    assert!(f.v.debug_bounds("panel-filter-row").is_none(), "no filter row until it opens");
    // Typing in the panel starts the filter with the letters typed.
    // Back to the text, then Alt+1 to the panel.
    command(&mut f, Command::SwitchArea);
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor);
    f.v.simulate_keystrokes("alt-1 l");
    f.v.simulate_keystrokes("a b");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| w.sql.panel().filter().map(str::to_owned)), Some("lab".into()));
    assert_eq!(panel_rows(&mut f), ["▾ Numbers", "  ▾ Schema", "    ▾ t", "      label TEXT"]);
    assert_eq!(selected_id(&mut f).as_deref(), Some("Numbers/schema/t/label"));
    assert!(f.v.debug_bounds("text-panel-filter").is_some(), "its field is drawn");
    // Left and Backspace edit the field, not the tree.
    f.v.simulate_keystrokes("left backspace");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().filter().map(str::to_owned)), Some("lb".into()));
    f.v.simulate_keystrokes("escape");
    settle(&mut f, |_, _| true);
    assert_eq!((panel_rows(&mut f), read(&mut f, |w, _| (w.sql.panel().filter().is_none(), w.sql.area()))), (vec!["▸ Numbers".to_owned()], (true, Area::Panel)));
    // The header's button opens it empty, the tree as it is; a click on a shown row selects it, Up moves, and Enter
    // ends the filter on the row, shown in the tree.
    click(&mut f, "panel-filter");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| (w.sql.panel().filter().map(str::to_owned), w.sql.area())), (Some(String::new()), Area::Panel));
    f.v.simulate_keystrokes("x");
    settle(&mut f, |_, _| true);
    assert_eq!(panel_rows(&mut f), ["▾ Numbers", "  ▾ Schema", "    ▾ t", "      x INTEGER"]);
    click_row(&mut f, 3);
    assert_eq!(selected_id(&mut f).as_deref(), Some("Numbers/schema/t/x"));
    f.v.simulate_keystrokes("up enter");
    settle(&mut f, |_, _| true);
    assert!(read(&mut f, |w, _| w.sql.panel().filter().is_none()));
    assert_eq!(selected_id(&mut f).as_deref(), Some("Numbers/schema/t"));
    assert!(panel_rows(&mut f).contains(&"    ▾ t".to_owned()), "{:?}", panel_rows(&mut f));
    // Ctrl+F opens it; a filter matching nothing says so; × clears it.
    f.v.simulate_keystrokes("ctrl-f z z");
    settle(&mut f, |_, _| true);
    assert_eq!(panel_rows(&mut f), [sql_core::panel::NO_MATCHES]);
    click(&mut f, "panel-filter-clear");
    settle(&mut f, |_, _| true);
    assert!(read(&mut f, |w, _| w.sql.panel().filter().is_none()));
    // With the text holding the keys, a click in the open filter's field gives it the keys back.
    f.v.simulate_keystrokes("ctrl-f q");
    command(&mut f, Command::SwitchArea);
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor);
    click(&mut f, "text-panel-filter");
    f.v.simulate_keystrokes("w");
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| (w.sql.area(), w.sql.panel().filter().map(str::to_owned))), (Area::Panel, Some("qw".into())));
    // A tiny window draws the open filter without a row to show.
    for (w, h) in [(200.0, 120.0), (90.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    assert_eq!(text_of(&mut f), "select 1;");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}

/// Ctrl+Enter runs the statement and closes a completion list left open while typing.
#[gpui::test]
fn running_closes_an_open_completion_list(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select * from ", 14);
    editor(&mut f, Code::Complete);
    settle(&mut f, |w, cx| w.session(cx).state().completion().is_some());
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some_and(|r| !r.statements.is_empty()));
    assert!(read(&mut f, |w, cx| w.session(cx).state().completion().is_none()), "the list closed");
}

/// A form value wider than its box ends in an ellipsis when its field is not focused, and hovering it shows the whole
/// value.
#[gpui::test]
fn a_long_path_shows_whole_in_its_fields_tooltip(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;", 0);
    menu(&mut f, &Command::AddConnection);
    let path = format!("/srv/{}/warehouse-end.duckdb", "data/".repeat(30));
    f.v.simulate_keystrokes("b tab");
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string(path.clone()));
    f.v.simulate_keystrokes("ctrl-v shift-tab");
    assert_eq!(form(&mut f).value(sql_core::Field::Path), path);
    draw(&mut f.v);
    let field = f.v.debug_bounds("text-path").expect("the path field is drawn");
    f.v.simulate_mouse_move(field.center(), None, Modifiers::none());
    f.v.executor().advance_clock(std::time::Duration::from_secs(2));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("tip").is_some(), "the whole path on hover");
    for (w, h) in [(240.0, 160.0), (80.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
}

/// The results heading's buttons show their labels alone, so the result tabs keep their room; hovering one shows its
/// key in a tooltip.
#[gpui::test]
fn a_heading_button_names_its_key_in_its_tooltip(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;", 0);
    draw(&mut f.v);
    let run = f.v.debug_bounds("Run").expect("the Run button is drawn");
    assert!(f.v.debug_bounds("tip").is_none());
    f.v.simulate_mouse_move(run.center(), None, Modifiers::none());
    f.v.executor().advance_clock(std::time::Duration::from_secs(2));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("tip").is_some(), "the key on hover");
}

/// A connection that did not open: a click on the reason under its row shows it in full, and its row menu's Connect
/// opens it once fixed; Disconnect closes it again.
#[gpui::test]
fn a_failed_connections_reason_connect_and_disconnect_by_clicks(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let (db, aside) = (f._dir.path().join("a.db"), f._dir.path().join("aside"));
    std::fs::rename(&db, &aside).unwrap();
    console(&mut f, "select 1;", 0);
    assert_eq!(read(&mut f, |w, _| w.sql.panel().rows()[1].item.clone()), sql_core::panel::Item::Problem, "under the connection's row");
    let at = row_point(&mut f, 1, 0.5);
    f.v.simulate_click(at, Modifiers::none());
    draw(&mut f.v);
    assert!(matches!(dialog(&mut f), Some(Dialog::Value { title, .. }) if title == "Numbers is not connected"));
    f.v.simulate_keystrokes("escape");
    std::fs::rename(&aside, &db).unwrap();
    for (command, open) in [(Command::Connect, true), (Command::Disconnect, false)] {
        let at = row_point(&mut f, 0, 0.5);
        f.v.simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
        f.v.simulate_mouse_up(at, MouseButton::Right, Modifiers::none());
        let n = sql_core::PANEL_MENU.iter().position(|c| *c == command).unwrap();
        f.v.simulate_keystrokes(&format!("{}enter", "down ".repeat(n)));
        settle(&mut f, |_, _| true);
        assert_eq!(read(&mut f, |w, cx| w.sql.place(w.session(cx)).unwrap().waits), if open { None } else { Some("Not connected") });
        assert!(read(&mut f, |w, _| w.sql.panel().rows().iter().all(|r| r.item != sql_core::panel::Item::Problem)));
    }
}

/// A chart is kept from the results' heading, listed in the panel, and drawn again by a click there.
#[gpui::test]
fn a_chart_is_saved_from_its_heading_and_opened_in_the_panel(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SALES));
    console(&mut f, "select day, total, city from d;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    assert!({ draw(&mut f.v); f.v.debug_bounds("save-chart").is_none() }, "a table has no chart to save");
    click(&mut f, "view-chart");
    click(&mut f, "chart-kind-bar");
    click(&mut f, "save-chart");
    assert!(matches!(dialog(&mut f), Some(Dialog::Prompt(p)) if matches!(p.kind, sql_core::PromptKind::SaveChart { .. })));
    f.v.simulate_input("Sales by day");
    f.v.simulate_keystrokes("enter");
    let file = read(&mut f, |w, _| w.sql.consoles().join("Numbers/charts/Sales by day.sql"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "-- chart: Sales by day\n-- bar, x day, y total\nselect day, total, city from d;\n");
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "Sales by day"));
    let at = panel_row(&mut f, "Sales by day");
    click_row(&mut f, at);
    let p = file.clone();
    settle(&mut f, move |w, cx| w.session(cx).state().active().is_some_and(|t| t.source() == p) && w.sql.results(w.session(cx)).and_then(|r| r.shown()).is_some_and(|s| s.plot.is_some()));
    draw(&mut f.v);
    assert!(f.v.debug_bounds("chart").is_some() && f.v.debug_bounds("answer").is_none());
    // One whose column is gone shows its table, and why above it; the line opens nothing.
    std::fs::write(file.with_file_name("Gone.sql"), "-- chart: Gone\n-- bar, x region, y total\nselect day, total from d;\n").unwrap();
    editor(&mut f, Code::Open(file.with_file_name("Gone.sql")));
    let p = file.with_file_name("Gone.sql");
    settle(&mut f, move |w, cx| w.session(cx).state().active().is_some_and(|t| t.source() == p && t.loaded()));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).is_some_and(|s| s.strip().is_some()));
    click(&mut f, "answer");
    assert!(dialog(&mut f).is_none() && f.v.debug_bounds("value-0-0").is_some());
}
