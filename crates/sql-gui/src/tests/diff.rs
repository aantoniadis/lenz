//! A comparison of two results in the window: its counts, its cells and its dialogs by the pointer and the keys.
use super::*;
use sql_core::diff::{Sign, Step};

const DATA: &str = "create table old(id integer, city text, total integer);
    with recursive k(i) as (select 1 union all select i + 1 from k where i < 300) insert into old select i, 'city ' || (i % 7), i * 10 from k;
    create table new as select id, city, case when id % 30 = 0 then total + 5 else total end total from old where id > 2 union all select 999, null, 1;";

fn counts(f: &mut Fixture) -> [usize; 4] {
    read(f, |w, cx| { let s = w.sql.results(w.session(cx)).and_then(|r| r.shown()).unwrap(); Sign::ALL.map(|n| s.diff.as_ref().expect("a comparison").count(n)) })
}
fn listed(f: &mut Fixture) -> usize { read(f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).unwrap().order.len()) }
fn dialog(f: &mut Fixture) -> Option<Dialog> { read(f, |w, _| w.sql.dialog().cloned()) }
fn keys(f: &mut Fixture, keys: &str) { f.v.simulate_keystrokes(keys); settle(f, |_, _| true); draw(&mut f.v); }

fn opened(cx: &mut TestAppContext) -> Fixture {
    let mut f = fixture(cx, Some(DATA));
    console(&mut f, "select * from old;\nselect * from new;", 0);
    f.v.simulate_resize(size(px(1200.0), px(900.0)));
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::RunFile, window, cx)).unwrap();
    settle(&mut f, |_, _| true);
    keys(&mut f, "f6 d");
    assert!(matches!(dialog(&mut f), Some(Dialog::Pick(_))), "the results to compare with");
    keys(&mut f, "enter");
    f
}

#[gpui::test]
fn a_comparison_shows_its_kinds_by_clicks_and_keys_and_matches_as_asked(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    assert_eq!((counts(&mut f), listed(&mut f), dialog(&mut f)), ([10, 1, 2, 288], 13, None));
    // Its own tab is in view, however little room the tabs have.
    f.v.simulate_resize(size(px(700.0), px(900.0)));
    draw(&mut f.v);
    draw(&mut f.v);
    let (strip, tab) = (f.v.debug_bounds("result-tabs").unwrap(), f.v.debug_bounds("result-2").unwrap());
    assert!(tab.left() >= strip.left() - px(1.0) && tab.left() < strip.right(), "{tab:?} in {strip:?}");
    f.v.simulate_resize(size(px(1200.0), px(900.0)));
    draw(&mut f.v);
    // The counts, "Matched by id" and "Every difference counts" are buttons; a count shows its rows, again all of them.
    let gone = read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().shown().unwrap().diff.as_ref().unwrap().chips().iter().position(|c| c.command == Some(Command::Diff(Step::Show(Some(Sign::Gone)))))).unwrap();
    let gone: &'static str = format!("diff-chip-{gone}").leak();
    click(&mut f, gone);
    assert_eq!(listed(&mut f), 2);
    click(&mut f, gone);
    assert_eq!(listed(&mut f), 13);
    keys(&mut f, "d");
    assert_eq!(listed(&mut f), 10);
    // Match Rows By holds the keys: its boxes change nothing until its last row is chosen.
    keys(&mut f, "m");
    assert!(matches!(dialog(&mut f), Some(Dialog::MatchBy { .. })));
    keys(&mut f, "space d");
    assert_eq!((counts(&mut f), listed(&mut f)), ([10, 1, 2, 288], 10));
    keys(&mut f, "end enter");
    assert_eq!((dialog(&mut f), counts(&mut f)), (None, [0, 11, 12, 288]));
    // At any size, with the wheel over its counts and cells.
    for (w, h) in [(120.0, 90.0), (320.0, 240.0), (700.0, 260.0), (420.0, 900.0), (2200.0, 500.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        for id in ["diff-chips", "value-1-1"] {
            let Some(at) = f.v.debug_bounds(id) else { continue };
            f.v.simulate_event(gpui::ScrollEvent { position: at.center(), delta: gpui::ScrollDelta::Lines(point(-30.0, -30.0)), ..Default::default() });
            draw(&mut f.v);
        }
    }
}

#[gpui::test]
fn the_last_row_of_a_comparison_is_in_view_under_its_counts(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    f.v.simulate_resize(size(px(900.0), px(420.0)));
    draw(&mut f.v);
    for _ in 0..4 { keys(&mut f, "d"); }
    assert_eq!(listed(&mut f), 288);
    keys(&mut f, "end");
    draw(&mut f.v);
    let last = f.v.debug_bounds("value-287-1").expect("the last row");
    let pane = f.v.debug_bounds("pane").unwrap();
    assert!(last.bottom() <= pane.bottom(), "{last:?} in {pane:?}");
}
