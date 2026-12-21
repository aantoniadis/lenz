//! What both apps do with a page: when it is laid out again, how it follows the user, what is at a point, what a press does.
use super::super::chart::{Area, Chart, Columns, Sheet, chart, sheet_look};
use super::super::page::{Act, Hit, KEY, Page};
use super::view::{shop, view};
use crate::agent::canvas::{CanvasView, Snippet, Step};
use crate::session::{CanvasCommand, CommandId};

const WIDE: f32 = 80.;

/// The page in a body of `high` rows.
fn placed(page: &mut Page, v: &CanvasView, high: f32) -> super::super::page::Placed {
    let chart = page.chart(v, [WIDE, 1., 1.], false, || chart(v, WIDE, &Sheet::cells(), &Columns));
    page.place(v, &chart, high, 0.)
}

fn middle(a: &Area) -> (f32, f32) { (a.x + a.w / 2., a.y + 0.5) }

#[test]
fn a_page_is_laid_out_again_only_when_its_canvas_or_its_size_changes() {
    let (mut v, mut page) = (view(shop()), Page::default());
    let laid = std::cell::Cell::new(0);
    let mut show = |v: &CanvasView, wide: f32| { page.chart(v, [wide, 1., 1.], false, || { laid.set(laid.get() + 1); chart(v, wide, &Sheet::cells(), &Columns) }); laid.get() };
    assert_eq!((show(&v, 80.), show(&v, 80.)), (1, 1));
    assert!(v.select(1));
    assert_eq!((show(&v, 80.), show(&v, 80.), show(&v, 60.)), (2, 2, 3));
    // Another canvas that has come as far is another one.
    let mut other = view(shop());
    assert!(other.select(1));
    assert_eq!(show(&other, 60.), 4);
}

#[test]
fn a_page_follows_the_stop_the_user_goes_to_and_keeps_to_its_ends() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    let first = placed(&mut page, &v, 6.);
    assert!(first.scroll == 0. && first.most > 0.);
    assert!(page.scroll(4., first.most) && !page.scroll(0., first.most));
    assert_eq!(placed(&mut page, &v, 6.).scroll, 4., "it stays where the user scrolled it");
    let last = v.rows() - 1;
    v.select(last);
    let at = placed(&mut page, &v, 6.);
    let chart = page.chart(&v, [WIDE, 1., 1.], false, || unreachable!());
    let stop = chart.stops.last().unwrap();
    assert!(at.scroll <= stop.top && stop.top < at.scroll + 6., "{} in {at:?}", stop.top);
    page.scroll(1e6, at.most);
    assert_eq!(placed(&mut page, &v, 6.).scroll, at.most);
    let all = placed(&mut page, &v, 1e4);
    assert_eq!((all.scroll, all.most, all.side), (0., 0., 0.), "where all of it shows nothing scrolls");
}

#[test]
fn the_key_stays_in_sight_and_comes_after_the_last_stop_where_the_pane_is_low() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    const WIDE: f32 = 140.;
    let placed = |page: &mut Page, v: &CanvasView, high: f32| { let chart = page.chart(v, [WIDE, 1., 1.], false, || chart(v, WIDE, &Sheet::cells(), &Columns)); page.place(v, &chart, high, 0.) };
    let key = chart(&v, WIDE, &Sheet::cells(), &Columns).key_high;
    assert!(key >= 2., "a free row above it");
    let high = (key / KEY).ceil();
    let at = placed(&mut page, &v, high);
    assert_eq!((at.high, at.key), (high - key, high - key), "at the foot of the pane");
    page.scroll(1e6, at.most);
    let end = placed(&mut page, &v, high);
    let chart = page.chart(&v, [WIDE, 1., 1.], false, || unreachable!());
    assert_eq!((end.key, end.scroll + end.high), (high - key, chart.high), "the last stop ends above it");
    // It may take that part of the pane and no more.
    let low = placed(&mut page, &v, high - 1.);
    assert_eq!((low.high, low.key), (high - 1., chart.high - low.scroll));
    page.scroll(1e6, low.most);
    let low = placed(&mut page, &v, high - 1.);
    assert_eq!(low.key + key, high - 1., "scrolled to the end the key shows whole");
}

#[test]
fn what_is_at_a_point_of_a_page() {
    let mut v = view(shop());
    v.select(0);
    let c = chart(&v, WIDE, &Sheet::cells(), &Columns);
    let at = |a: &Area| { let (x, y) = middle(a); c.hit(x, y, 0., v.at()).map(|h| h.1) };
    for stop in &c.stops { assert_eq!(at(&stop.mark.area), Some(Hit::Stop(stop.row)), "on the lines"); }
    let open = &c.stops[0];
    assert_eq!(at(&open.pieces[0].area), Some(Hit::Stop(0)), "its title");
    assert_eq!(at(&open.controls[0].2), Some(Hit::Control(CommandId::OpenCanvasCode)));
    for stop in &c.stops { for (area, to) in &stop.back { assert_eq!(at(area), Some(Hit::Back(*to))); } }
    assert!(c.hit(c.text[1] + 5., 0.5, 0., 0).is_none() && c.hit(3., c.high + 5., 0., 0).is_none());
}

#[test]
fn a_press_goes_to_a_stop_then_closes_it_and_a_second_one_at_once_opens_its_code() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    placed(&mut page, &v, 8.);
    let press = |page: &mut Page, v: &CanvasView, hit, clicks| { let chart = page.chart(v, [WIDE, 1., 1.], false, || unreachable!()); page.press(hit, clicks, v, &chart) };
    let code = Act::Run(CommandId::OpenCanvasCode);
    assert_eq!(press(&mut page, &v, Some(Hit::Stop(2)), 1), [Act::Do(CanvasCommand::Select(2))]);
    assert_eq!(press(&mut page, &v, Some(Hit::Stop(0)), 1), [Act::Do(CanvasCommand::Toggle)]);
    assert_eq!(press(&mut page, &v, Some(Hit::Inside(0)), 1), [], "a press in its text does nothing");
    assert_eq!(press(&mut page, &v, Some(Hit::Back(1)), 1), [Act::Do(CanvasCommand::Select(1))]);
    assert_eq!(press(&mut page, &v, Some(Hit::Control(CommandId::OpenCanvasCode)), 1), [code]);
    assert_eq!(press(&mut page, &v, None, 1), []);
    // The first press opened the stop, which may have moved the page: the second is for the same one, wherever it lands.
    press(&mut page, &v, Some(Hit::Stop(2)), 1);
    assert_eq!(press(&mut page, &v, None, 2), [Act::Do(CanvasCommand::Select(2)), code]);
    assert_eq!(press(&mut page, &v, None, 3), []);
    // It stays open, also when the first press closed it.
    v.toggle();
    placed(&mut page, &v, 8.);
    press(&mut page, &v, Some(Hit::Stop(0)), 1);
    assert_eq!(press(&mut page, &v, Some(Hit::Stop(0)), 2), [Act::Do(CanvasCommand::Toggle), code]);
}

#[test]
fn a_pressed_stop_stays_under_the_pointer() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    let before = placed(&mut page, &v, 7.);
    let laid = page.chart(&v, [WIDE, 1., 1.], false, || unreachable!());
    let top = laid.stops[1].top - before.scroll;
    page.press(Some(Hit::Stop(1)), 1, &v, &laid);
    v.select(1);
    let after = placed(&mut page, &v, 40.);
    let laid = page.chart(&v, [WIDE, 1., 1.], false, || unreachable!());
    // Where the page can scroll so far.
    assert_eq!(after.scroll, (laid.stops[1].top - top).clamp(0., after.most));
}

/// Its code comes a moment after a stop opens, and a narrower pane makes it longer.
#[test]
fn a_stop_that_grows_still_shows_whole_until_the_user_scrolls() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(v.rows() - 1);
    let show = |page: &mut Page, wide: f32| { let c = page.chart(&v, [wide, 1., 1.], false, || chart(&v, wide, &Sheet::cells(), &Columns)); let at = page.place(&v, &c, 22., 0.); let stop = c.stops.last().unwrap(); (at, stop.top + stop.high - at.scroll) };
    let (wide, end) = show(&mut page, WIDE);
    assert!(wide.scroll > 0. && end <= wide.high);
    let (narrow, end) = show(&mut page, 26.);
    assert!(narrow.scroll > wide.scroll && end <= narrow.high, "{end} in {narrow:?}");
    page.scroll(-5., narrow.most);
    assert_eq!(show(&mut page, WIDE).0.scroll, (narrow.scroll - 5.).min(wide.most), "then the page is where the user put it");
}

/// The code of every stop arrives a moment after they all opened.
#[test]
fn the_stop_the_user_is_on_stays_where_it_is_when_those_above_it_open() {
    let (mut v, mut page) = (view(shop()), Page::default());
    let top = |page: &mut Page, v: &CanvasView, row: usize| { let at = placed(page, v, 9.); page.chart(v, [WIDE, 1., 1.], false, || unreachable!()).stops[row].top - at.scroll };
    v.select(3);
    let before = top(&mut page, &v, 3);
    v.expand_all();
    assert_eq!(top(&mut page, &v, 3), before);
    let lines = ["one".to_owned(), "two".to_owned()];
    v.fill((0..3).map(|row| Snippet::new(row, 1, 0..0, &lines, &[])).collect(), Vec::new(), Vec::new());
    assert_eq!(top(&mut page, &v, 3), before);
    // One that is out of sight moves nothing: what the user reads stays.
    let at = placed(&mut page, &v, 9.);
    page.scroll(-1e6, at.most);
    assert_eq!(top(&mut page, &v, 0), v_top(&v));
    v.expand_all();
    v.expand_all();
    assert_eq!(top(&mut page, &v, 0), v_top(&v));
}

fn v_top(v: &CanvasView) -> f32 { chart(v, WIDE, &Sheet::cells(), &Columns).stops[0].top }

/// The stops above it are others in the other state, so it has another number and another place on the page.
#[test]
fn the_stop_the_user_is_on_stays_where_it_is_when_the_state_changes() {
    let (mut d, mut page) = (super::view::split(), Page::default());
    d.view.expand_all();
    let top = |page: &mut Page, v: &CanvasView, id: &str| {
        let at = placed(page, v, 5.);
        let c = page.chart(v, [WIDE, 1., 1.], false, || unreachable!());
        c.stops.iter().find(|s| v.node(s.row).unwrap().id == id).unwrap().top - at.scroll
    };
    assert_eq!(d.view.node(d.view.at()).unwrap().id, "add");
    let before = top(&mut page, &d.view, "add");
    for state in [1, 0, 1] {
        assert!(d.show(state));
        assert_eq!(top(&mut page, &d.view, "add"), before, "in state {state}");
    }
    // One the other state lacks: the page goes to the one the user is on instead.
    assert!(d.view.select(2));
    top(&mut page, &d.view, "price");
    assert!(d.show(0));
    let shown = top(&mut page, &d.view, "add");
    assert!((0.0..5.).contains(&shown), "{shown}");
}

#[test]
fn a_press_on_the_switch_shows_that_state() {
    let (d, mut page) = (super::view::split(), Page::default());
    placed(&mut page, &d.view, 8.);
    let chart = page.chart(&d.view, [WIDE, 1., 1.], false, || unreachable!());
    assert_eq!(page.press(Some(Hit::State(1)), 1, &d.view, &chart), [Act::Do(CanvasCommand::State(1))]);
    // A second press at once is for the switch too, not for a stop pressed before.
    page.press(Some(Hit::Stop(1)), 1, &d.view, &chart);
    assert_eq!(page.press(Some(Hit::State(0)), 1, &d.view, &chart), [Act::Do(CanvasCommand::State(0))]);
    assert_eq!(page.press(Some(Hit::State(0)), 2, &d.view, &chart), [Act::Do(CanvasCommand::State(0))]);
}

fn sheet_of(v: &CanvasView) -> Chart { sheet_look(v, WIDE, &Sheet::cells(), &Columns) }

#[test]
fn page_lays_out_again_for_the_other_look() {
    let (v, mut page) = (view(shop()), Page::default());
    let laid = std::cell::Cell::new(0);
    let mut show = |sheet: bool| { page.chart(&v, [WIDE, 1., 1.], sheet, || { laid.set(laid.get() + 1); if sheet { sheet_of(&v) } else { chart(&v, WIDE, &Sheet::cells(), &Columns) } }); laid.get() };
    assert_eq!((show(false), show(false), show(true), show(true), show(false)), (1, 1, 2, 2, 3));
}

#[test]
fn sheet_press_never_toggles() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    if v.is_open(0) { v.toggle(); }
    let c = page.chart(&v, [WIDE, 1., 1.], true, || sheet_of(&v));
    assert!(c.sheet);
    let first = &c.stops[0];
    assert_eq!(c.hit(3., first.top + 0.5, 0., 0).map(|h| h.1), Some(Hit::Inside(0)), "anywhere on the stop the user is on is in it");
    assert_eq!(c.hit(3., c.stops[2].top + 0.5, 0., 0).map(|h| h.1), Some(Hit::Stop(2)));
    let code = Act::Run(CommandId::OpenCanvasCode);
    assert_eq!(page.press(Some(Hit::Stop(0)), 1, &v, &c), [], "it does not close");
    assert_eq!(page.press(Some(Hit::Inside(0)), 1, &v, &c), []);
    assert_eq!(page.press(None, 2, &v, &c), [code], "a second press goes to its code without opening it");
    assert_eq!(page.press(Some(Hit::Stop(2)), 1, &v, &c), [Act::Do(CanvasCommand::Select(2))]);
    assert_eq!(page.press(None, 2, &v, &c), [Act::Do(CanvasCommand::Select(2)), code]);
}

#[test]
fn sheet_next_keeps_the_stop_in_sight() {
    let (mut v, mut page) = (view(shop()), Page::default());
    v.select(0);
    let high = 6.;
    let c = page.chart(&v, [WIDE, 1., 1.], true, || sheet_of(&v));
    page.place(&v, &c, high, 0.);
    while v.step(Step::Next) {
        let c = page.chart(&v, [WIDE, 1., 1.], true, || sheet_of(&v));
        let at = page.place(&v, &c, high, 0.);
        let stop = c.stops.iter().find(|s| s.row == v.at()).unwrap();
        assert!(at.scroll <= stop.top && stop.top < at.scroll + at.high, "stop {} at {} in {at:?}", stop.row, stop.top);
    }
}
