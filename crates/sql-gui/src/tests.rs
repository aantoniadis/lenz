use std::path::Path;

use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle, point, px, size};
use sql_core::{Config, Dialog, State};

use crate::{SqlWindow, open_window};
use sql_core::Area;

pub(crate) const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";

struct Fixture {
    dir: tempfile::TempDir,
    window: WindowHandle<SqlWindow>,
    v: VisualTestContext,
}

fn config(dir: &Path, dark: bool) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    Config::under(Some(config.join("lenz-sql")), Some(state.join("lenz-sql")), Some(dir.join("cache/lenz-sql")),
        lenz_content::theme::ThemePaths::shared_under(&config, &state), Default::default(), dark)
}

/// The production window on notebook `text` (none: untitled), with a connection to a database built by `setup`.
fn fixture(cx: &mut TestAppContext, text: Option<&str>, setup: Option<&str>) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    if let Some(setup) = setup {
        let db = dir.path().join("a.db");
        rusqlite::Connection::open(&db).unwrap().execute_batch(setup).unwrap();
        std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"sqlite\"\npath = {:?}\n", db.display().to_string())).unwrap();
    }
    let path = text.map(|t| { let p = dir.path().join("notes.sql"); std::fs::write(&p, t).unwrap(); p });
    let base = dir.path().to_owned();
    let window = cx.update(|cx| open_window(cx, move |dark| config(&base, dark), Default::default(), path)).unwrap();
    let mut v = VisualTestContext::from_window(window.into(), cx);
    v.simulate_resize(size(px(900.0), px(700.0)));
    draw(&mut v);
    Fixture { dir, window, v }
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
fn notice(f: &mut Fixture) -> Option<String> { read(f, |w, _| w.sql.notice().map(str::to_owned)) }
fn text(f: &mut Fixture, i: usize) -> String { read(f, |w, cx| w.sql.cell_text(i, w.session(cx)).to_string()) }

/// Applies replies until nothing is in flight.
fn settle(f: &mut Fixture) {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        f.v.run_until_parked();
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        if !read(f, |w, _| w.sql.busy()) { break; }
        assert!(std::time::Instant::now() < until, "still busy: {:?}", read(f, |w, _| w.sql.status()));
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(&mut f.v);
}

fn click(f: &mut Fixture, selector: &str) {
    draw(&mut f.v);
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    let bounds = f.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    f.v.simulate_click(bounds.center(), Modifiers::none());
}

/// Connects through the header's Connect button and the connection list's first row.
fn connect(f: &mut Fixture) {
    click(f, "Connect");
    assert_eq!(dialog(f), Some(Dialog::Connections { selected: 0 }));
    click(f, "connection-0");
    settle(f);
    assert_eq!(read(f, |w, _| w.sql.connection().map(|(n, o)| (n.to_owned(), o))), Some(("Numbers".into(), false)));
}

#[gpui::test]
fn the_empty_window_draws_at_any_size_and_says_why_commands_wait(cx: &mut TestAppContext) {
    let mut f = fixture(cx, None, None);
    for (w, h) in [(800.0, 600.0), (240.0, 160.0), (80.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    f.v.simulate_keystrokes("f5");
    assert_eq!(notice(&mut f).as_deref(), Some("Connect to a database first (Connect…)"));
    f.v.simulate_keystrokes("f10");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
    // The menu holds the notebook's keys: F5 and typing reach neither the core nor the editor.
    f.v.simulate_keystrokes("f5 x enter");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
    assert_eq!(text(&mut f, 0), "");
    f.v.simulate_keystrokes("end up enter");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_keystrokes("ctrl-q");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()), "an unchanged notebook quits at once");
}

#[gpui::test]
fn about_scrolls_in_a_narrow_window_and_closes_from_a_scrolled_position(cx: &mut TestAppContext) {
    let mut f = fixture(cx, None, None);
    f.v.simulate_resize(size(px(220.0), px(120.0)));
    f.v.simulate_keystrokes("f10 end up enter");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    draw(&mut f.v);
    let top = |f: &mut Fixture| read(f, |w, _| f32::from(w.about.offset().y));
    assert_eq!(top(&mut f), 0.0);
    f.v.simulate_keystrokes("end");
    draw(&mut f.v);
    let end = top(&mut f);
    assert!(end < 0.0, "End scrolls About in a short window");
    f.v.simulate_keystrokes("end up");
    draw(&mut f.v);
    assert!(top(&mut f) > end, "Up after End moves at once");
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_resize(size(px(800.0), px(600.0)));
    draw(&mut f.v);
    click(&mut f, "Commands");
    draw(&mut f.v);
    // Beside the box, not on it.
    f.v.simulate_click(point(px(2.0), px(590.0)), Modifiers::none());
    assert_eq!(dialog(&mut f), None);
}

#[gpui::test]
fn typed_sql_runs_with_ctrl_enter_and_f5_and_the_grid_selects_sorts_and_opens_values(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(""), Some(NUMBERS));
    connect(&mut f);
    f.v.simulate_input("select x, label from t order by x;\nselect nope;\nselect 3");
    assert_eq!(text(&mut f, 0), "select x, label from t order by x;\nselect nope;\nselect 3");
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f);
    let states: Vec<State> = read(&mut f, |w, _| w.sql.book().cells()[0].results.iter().map(|s| s.state.clone()).collect());
    assert!(matches!(&states[..], [State::Done, State::Failed(_), State::Skipped]), "{states:?}");
    // A click on a value selects it in the grid; Enter opens it; a header click sorts.
    click(&mut f, "value-0-2-1");
    assert_eq!(read(&mut f, |w, _| (w.sql.area(), w.sql.book().cells()[0].results[0].cursor)), (Area::Results, (2, 1)));
    f.v.simulate_keystrokes("enter");
    assert_eq!(dialog(&mut f), Some(Dialog::Value { title: "label · row 3".into(), text: "NULL".into() }));
    f.v.simulate_keystrokes("escape");
    click(&mut f, "head-0-0");
    click(&mut f, "head-0-0");
    assert_eq!(read(&mut f, |w, _| w.sql.book().cells()[0].results[0].view.sort), Some((0, false)));
    click(&mut f, "result-0-1");
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| w.sql.book().cells()[0].shown), 1);
    // Escape returns the keys to the editor: F5 runs the cell again, typing edits it.
    f.v.simulate_keystrokes("escape f5");
    settle(&mut f);
    assert!(notice(&mut f).unwrap().starts_with("Ran 2 statements in"));
    f.v.simulate_keystrokes("ctrl-s");
    assert_eq!(std::fs::read_to_string(f.dir.path().join("notes.sql")).unwrap(), "select x, label from t order by x;\nselect nope;\nselect 3");
}

#[gpui::test]
fn run_all_shows_the_running_cell_and_ctrl_f2_stops_it(cx: &mut TestAppContext) {
    let long = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";
    let mut f = fixture(cx, Some(&format!("-- %%\nselect 1;\n-- %%\n{long};\n-- %%\nselect 3;\n")), Some(NUMBERS));
    connect(&mut f);
    f.v.simulate_keystrokes("shift-f5");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while read(&mut f, |w, _| w.sql.running().is_none_or(|(cell, _)| cell != w.sql.book().cells()[1].id)) {
        f.window.update(&mut f.v, |w, _, cx| w.poll(cx)).unwrap();
        assert!(std::time::Instant::now() < until);
    }
    draw(&mut f.v);
    assert!(read(&mut f, |w, _| w.sql.status()).unwrap().starts_with("Cell 2 · Running statement 1 of 1 · "));
    f.v.simulate_keystrokes("ctrl-f2");
    settle(&mut f);
    let states: Vec<Vec<State>> = read(&mut f, |w, _| w.sql.book().cells().iter().map(|c| c.results.iter().map(|s| s.state.clone()).collect()).collect());
    assert_eq!(states, [vec![State::Done], vec![State::Stopped], vec![]]);
}

#[gpui::test]
fn cells_take_focus_by_click_and_edge_keys_and_quit_asks_about_unsaved_cells(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some("-- %%\nselect 1;\n-- %% md\n# Notes\n"), None);
    click(&mut f, "cell-1");
    assert_eq!(read(&mut f, |w, _| w.sql.book().focused()), 1);
    f.v.simulate_keystrokes("up");
    assert_eq!(read(&mut f, |w, _| w.sql.book().focused()), 0, "Up on the first line moves to the cell above");
    f.v.simulate_keystrokes("alt-down");
    assert_eq!(read(&mut f, |w, _| w.sql.book().focused()), 1);
    f.v.simulate_input("x");
    assert_eq!(text(&mut f, 1), "x# Notes");
    f.v.simulate_keystrokes("ctrl-q");
    assert_eq!(dialog(&mut f), Some(Dialog::Unsaved));
    f.v.simulate_input("z");
    assert_eq!(text(&mut f, 1), "x# Notes", "the question holds typing");
    click(&mut f, "Cancel");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_keystrokes("ctrl-q");
    click(&mut f, "DiscardAndQuit");
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    assert_eq!(std::fs::read_to_string(f.dir.path().join("notes.sql")).unwrap(), "-- %%\nselect 1;\n-- %% md\n# Notes\n");
}

#[gpui::test]
fn completion_is_painted_over_the_notebook_and_enter_takes_it(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some("-- %%\n\n-- %%\nselect 2;\n"), Some(NUMBERS));
    connect(&mut f);
    f.v.simulate_input("select * from t");
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while read(&mut f, |w, cx| w.session(cx).state().completion().is_none_or(|c| c.rows().next().is_none())) {
        settle(&mut f);
        assert!(std::time::Instant::now() < until, "no suggestions");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    draw(&mut f.v);
    let bounds = read(&mut f, |w, cx| w.editor.read(cx).completion_bounds());
    assert!(bounds.is_some_and(|b| f32::from(b.size.height) > 0.0), "the list is laid out: {bounds:?}");
    f.v.simulate_keystrokes("enter");
    assert!(read(&mut f, |w, cx| w.session(cx).state().completion().is_none()));
    assert_eq!(text(&mut f, 0), "select * from t");
    // A dialog over the list holds the keys.
    f.v.simulate_keystrokes("f10");
    draw(&mut f.v);
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0 }));
}

#[gpui::test]
fn a_crlf_cell_keeps_its_highlights_and_running_mark(cx: &mut TestAppContext) {
    use lenz_content::highlight::Capture;
    let mut f = fixture(cx, None, None);
    let palette = read(&mut f, |w, _| w.sql.palette());
    let text = "select 1;\r\nselect 2;\r\n";
    let spans = vec![vec![(0..6, Capture::Keyword)], vec![(0..6, Capture::Keyword)], vec![]];
    // The second statement, as bytes of the file's text.
    let (shown, highlights) = crate::cell_highlights(text, &spans, Some(11..20), &palette);
    assert_eq!(shown.as_ref(), "select 1;\nselect 2;\n");
    let marks: Vec<_> = highlights.iter().map(|(r, h)| (r.clone(), h.color.is_some(), h.background_color.is_some())).collect();
    assert_eq!(marks, [(0..6, true, false), (10..16, true, true), (16..19, false, true)]);
}

#[gpui::test]
fn the_grid_filter_and_history_take_typing_and_leave_the_file_alone(cx: &mut TestAppContext) {
    let notes = "select x, label from t order by x;";
    let mut f = fixture(cx, Some(notes), Some(NUMBERS));
    connect(&mut f);
    f.v.simulate_keystrokes("f5");
    settle(&mut f);
    f.v.simulate_keystrokes("f6 /");
    f.v.simulate_input("on");
    assert_eq!(read(&mut f, |w, _| w.sql.filtering().map(str::to_owned)), Some("on".into()));
    f.v.simulate_keystrokes("enter");
    assert_eq!(read(&mut f, |w, _| (w.sql.filtering().is_none(), w.sql.book().cells()[0].results[0].order.clone())), (true, vec![0]));
    draw(&mut f.v);
    // History from the command menu: typing filters the list, never the cell.
    click(&mut f, "Commands");
    let at = sql_core::MENU.iter().position(|c| *c == sql_core::Command::History).unwrap();
    click(&mut f, &format!("command-{at}"));
    draw(&mut f.v);
    f.v.simulate_input("label");
    assert_eq!(dialog(&mut f), Some(Dialog::History { selected: 0, filter: "label".into() }));
    assert_eq!(read(&mut f, |w, _| w.sql.history_rows().len()), 1);
    f.v.simulate_keystrokes("escape escape");
    assert_eq!(dialog(&mut f), None);
    assert_eq!(text(&mut f, 0), notes);
    assert_eq!(std::fs::read_to_string(f.dir.path().join("notes.sql")).unwrap(), notes);
}

#[gpui::test]
fn the_wheel_scrolls_a_long_cells_editor(cx: &mut TestAppContext) {
    let long: String = (0..200).map(|i| format!("select {i};\n")).collect();
    let mut f = fixture(cx, Some(&long), None);
    draw(&mut f.v);
    let at = f.v.debug_bounds("editor").expect("the editor is drawn").center();
    let top = |f: &mut Fixture| read(f, |w, cx| w.session(cx).state().active().map(|t| t.top_line()));
    assert_eq!(top(&mut f), Some(0));
    f.v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() });
    draw(&mut f.v);
    assert!(top(&mut f).is_some_and(|t| t > 0), "{:?}", top(&mut f));
}
