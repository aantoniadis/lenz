//! A comparison of two results in the terminal: its counts, its cells and its dialogs by the pointer and the keys.
use super::*;
use sql_core::diff::{Sign, Step};

const DATA: &str = "create table old(id integer, city text, total integer);
    with recursive k(i) as (select 1 union all select i + 1 from k where i < 300) insert into old select i, 'city ' || (i % 7), i * 10 from k;
    create table new as select id, city, case when id % 30 = 0 then total + 5 else total end total from old where id > 2 union all select 999, null, 1;";

fn shown(app: &App) -> &sql_core::Statement { app.sql.results(app.editor.session()).and_then(|r| r.shown()).unwrap() }
fn counts(app: &App) -> [usize; 4] { Sign::ALL.map(|n| shown(app).diff.as_ref().expect("a comparison").count(n)) }

fn opened() -> (tempfile::TempDir, App) {
    let dir = folder(Some(DATA));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select * from old;\nselect * from new;").unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == path && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    app.command(Command::RunFile);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('d')]);
    assert!(shows(&screen(&mut app, 150, 40), "Compare With"));
    keys(&mut app, &[KeyCode::Enter]);
    settle(&mut app);
    (dir, app)
}

#[test]
fn a_comparison_shows_its_kinds_by_clicks_and_keys_and_matches_as_asked() {
    let (_dir, mut app) = opened();
    let rows = screen(&mut app, 150, 60);
    for said in [" 10 changed   1 new   2 gone   288 the same   Matched by id   Every difference counts", "~ changed", "300 → 305", "+ new", "− gone", "± old → new"] { assert!(shows(&rows, said), "no {said}: {rows:#?}"); }
    assert_eq!((counts(&app), shown(&app).order.len()), ([10, 1, 2, 288], 13));
    let gone = Command::Diff(Step::Show(Some(Sign::Gone)));
    click_control(&mut app, &gone);
    assert_eq!(shown(&app).order.len(), 2);
    screen(&mut app, 150, 40);
    click_control(&mut app, &gone);
    assert_eq!(shown(&app).order.len(), 13);
    keys(&mut app, &[KeyCode::Char('d')]);
    assert_eq!(shown(&app).order.len(), 10);
    // Match Rows By holds the keys: its boxes change nothing until its last row is chosen.
    keys(&mut app, &[KeyCode::Char('m')]);
    let rows = screen(&mut app, 150, 40);
    for said in ["Match Rows By", "[x] id", "[ ] city", "Match by id"] { assert!(shows(&rows, said), "no {said}: {rows:#?}"); }
    keys(&mut app, &[KeyCode::Char(' '), KeyCode::Char('d')]);
    assert!(shows(&screen(&mut app, 150, 40), "Match whole rows"));
    assert_eq!((counts(&app), shown(&app).order.len()), ([10, 1, 2, 288], 10));
    keys(&mut app, &[KeyCode::End, KeyCode::Enter]);
    settle(&mut app);
    assert_eq!((app.sql.dialog(), counts(&app)), (None, [0, 11, 12, 288]));
}

#[test]
fn a_comparison_draws_at_any_size_and_its_last_row_is_reached() {
    let (_dir, mut app) = opened();
    for _ in 0..4 { keys(&mut app, &[KeyCode::Char('d')]); }
    assert_eq!(shown(&app).order.len(), 288);
    for (w, h) in SIZES.iter().copied().chain([(39, 30), (60, 13), (79, 40), (150, 40)]) {
        screen(&mut app, w, h);
        press(&mut app, KeyCode::End, KeyModifiers::CONTROL);
        let rows = screen(&mut app, w, h);
        if h >= 24 && w >= 39 { assert!(shows(&rows, "288"), "the last row at {w}×{h}: {rows:#?}"); }
        press(&mut app, KeyCode::Up, KeyModifiers::NONE);
        press(&mut app, KeyCode::Home, KeyModifiers::CONTROL);
        screen(&mut app, w, h);
    }
    // A narrow pane has the counts on two lines.
    let rows = screen(&mut app, 82, 40);
    assert!(shows(&rows, "10 changed") && shows(&rows, "Matched by id") && !rows.iter().any(|r| r.contains("10 changed") && r.contains("Matched by")), "{rows:#?}");
}
