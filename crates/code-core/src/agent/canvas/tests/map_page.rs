//! A map in the window: nothing is lost, lies on another or runs over, what an open stop says stands under it, and the page
//! follows the user to both sides.
use std::sync::Arc;

use lenz_agent::canvas::{Canvas, Checked, Drawing, Edge, Kind, Line, Node, Shape};
use serde_json::Value;

use super::super::chart::{Area, Chart, Face, Measure, Plate, Sheet, Sign, StopBox, Sure, Tone, chart, shorten};
use super::super::page::{Act, Hit, Page, Placed};
use super::super::{CanvasView, Drawn, Layout, Snippet, marks};
use super::chart::{Pixels, bare, glued, over};
use super::document;
use super::map::{MAPS, dense, map};
use crate::session::canvas_demo::{CART, ORDERS, checkout};
use crate::session::{CanvasCommand, CommandId};

/// The plan of the approved picture, as it is now.
pub(super) fn plan() -> Drawn {
    let (_d, code) = crate::agent::tests::project(&[("cart.rb", CART), ("orders.rb", ORDERS)]);
    let canvas = serde_json::from_value(checkout()["canvas"].clone()).unwrap();
    Drawn::take(Drawing { id: "checkout".into(), canvas }, &code, &code).unwrap()
}

pub(super) fn view(canvas: &Canvas) -> CanvasView { CanvasView::new(Arc::new(canvas.clone()), Layout::of(canvas), marks(canvas, &Checked::default())) }
fn laid(v: &CanvasView, wide: f32) -> Chart { chart(v, wide, &Sheet::window(1.), &Pixels) }
pub(super) fn row(v: &CanvasView, id: &str) -> usize { (0..v.rows()).find(|row| v.node(*row).unwrap().id == id).unwrap_or_else(|| panic!("no {id}")) }
fn stop<'a>(c: &'a Chart, v: &CanvasView, id: &str) -> &'a StopBox { let row = row(v, id); c.stops.iter().find(|s| s.row == row).unwrap() }
fn middle(a: &Area) -> (f32, f32) { (a.x + a.w / 2., a.y + a.h / 2.) }
fn names(v: &CanvasView, c: &Chart) -> Vec<String> { c.stops.iter().map(|s| v.node(s.row).unwrap().id.clone()).collect() }
/// The rows of an open stop's ways: `from `, the stop's name and what the way says.
pub(super) fn ways(card: &StopBox) -> Vec<String> { card.back.iter().map(|(at, _)| card.pieces.iter().filter(|p| p.face == Face::End && p.area.y >= at.y && p.area.y < at.y + at.h).map(|p| p.text.as_str()).collect()).collect() }

/// A name that is far too long is cut without measuring it again for every letter it loses.
#[test]
fn a_long_name_costs_no_more_than_what_shows_of_it() {
    struct Counted(std::cell::Cell<usize>);
    impl Measure for Counted {
        fn width(&self, face: Face, text: &str) -> f32 { self.0.set(self.0.get() + text.len()); Pixels.width(face, text) }
        fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<std::ops::Range<usize>> { Pixels.wrap(face, text, room) }
    }
    let mut canvas = plan().view.canvas().as_ref().clone();
    canvas.nodes[0].title = Some(format!("{}.b", "a".repeat(5000)));
    let (m, v) = (Counted(Default::default()), view(&canvas));
    let c = chart(&v, 900., &Sheet::window(1.), &m);
    assert!(c.stops[0].pieces[0].text.starts_with("aaaa") && c.stops[0].pieces[0].text.ends_with("a…"), "{:?}", c.stops[0].pieces);
    assert!(m.0.get() < 200_000, "{} letters measured", m.0.get());
    for (text, room, shown) in [("abcdef", 4, "abc…"), ("abcdef", 7, "abcdef…"), ("abcdef", 0, "…"), ("äöüß", 3, "äö…"), ("漢字漢字", 5, "漢字…"), ("", 5, "…")] {
        assert_eq!(shorten(&Pixels, Face::Small, text, room as f32 * 7.5), shown, "{text} in {room}");
    }
}

/// What must hold for any map in any width.
fn sound(v: &CanvasView, wide: f32, zoom: f32, name: &str) -> Chart {
    let name = format!("{name}, {wide} px, {zoom}");
    let c = chart(v, wide, &Sheet::window(zoom), &Pixels);
    assert_eq!((c.wide, c.across >= wide), (wide, true), "{name}");
    let grounds: Vec<Area> = c.stops.iter().map(|s| c.ground(s)).collect();
    let inside = |a: &Area, b: &Area| a.x + 0.01 >= b.x && a.x + a.w <= b.x + b.w + 0.01 && a.y + 0.01 >= b.y && a.y + a.h <= b.y + b.h + 0.01;
    let mut end: f32 = 0.;
    for (n, (stop, ground)) in c.stops.iter().zip(&grounds).enumerate() {
        let title = v.title(stop.row);
        assert!(ground.x >= 0. && ground.x + ground.w <= c.across + 0.01, "{name}: {title:.30} at {ground:?} leaves the map, {} wide", c.across);
        assert!(inside(&stop.mark.area, ground), "{name}: {:?} in {ground:?}", stop.mark.area);
        if let Some(other) = grounds[..n].iter().position(|g| over(g, ground)) { panic!("{name}: {title:.30} lies on {:.30}", v.title(c.stops[other].row)); }
        for (k, p) in stop.pieces.iter().enumerate() {
            assert!((Pixels.width(p.face, &p.text) - p.area.w).abs() < 0.01, "{name}: {p:?}");
            if p.face == Face::Small && p.text == "On no line here" { continue; }
            assert!(inside(&p.area, ground) && !over(&p.area, &stop.mark.area), "{name}: {p:?} in {ground:?}");
            assert!(!stop.pieces[..k].iter().any(|o| over(&o.area, &p.area)), "{name}: {p:?} lies on another");
        }
        let said: String = stop.pieces.iter().filter(|p| matches!(p.face, Face::Stop | Face::Small)).map(|p| bare(&p.text)).collect();
        let whole: String = bare(&title).chars().filter(|c| !"#.:".contains(*c)).collect();
        assert!(said.ends_with('…') || said.replace(['#', '.', ':'], "").contains(&whole), "{name}: {title:?} in {said:?}");
        end = end.max(ground.y + ground.h);
    }
    // A way touches the marks of its own two stops, and nothing that is written.
    let half = 5. * zoom;
    for route in &c.routes {
        let ends = [route.points[0], route.points[route.points.len() - 1]];
        let own = |m: &Area| ends.iter().any(|(x, y)| *x >= m.x && *x <= m.x + m.w && *y >= m.y && *y <= m.y + m.h);
        assert!(v.hidden() > 0 || ends.iter().all(|(x, y)| c.stops.iter().any(|s| { let m = s.mark.area; *x >= m.x && *x <= m.x + m.w && *y >= m.y && *y <= m.y + m.h })), "{name}: {route:?} reaches both its stops");
        for pair in route.points.windows(2) {
            let [(a, b), (x, y)] = [pair[0], pair[1]];
            assert!((a == x) != (b == y), "{name}: {route:?} goes straight across, up or down");
            let line = Area { x: a.min(x) - half, y: b.min(y) - half, w: (a - x).abs() + 2. * half, h: (b - y).abs() + 2. * half };
            for stop in &c.stops {
                assert!(own(&stop.mark.area) || !over(&line, &stop.mark.area), "{name}: {route:?} runs through {:.30}", v.title(stop.row));
                if let Some(p) = stop.pieces.iter().find(|p| over(&line, &p.area)) { panic!("{name}: {route:?} runs over {p:?}"); }
            }
        }
        end = end.max(ends.iter().fold(0., |end, (_, y)| end.max(*y)));
    }
    // Two lines may cross, but never run in one place.
    let flat = |r: &super::super::chart::Route| r.points.windows(2).map(|p| (p[0].0.min(p[1].0), p[0].1.min(p[1].1), (p[0].0 - p[1].0).abs(), (p[0].1 - p[1].1).abs())).collect::<Vec<_>>();
    for (n, a) in c.routes.iter().enumerate().filter(|(_, r)| r.hue.is_some()) {
        for b in c.routes[..n].iter().filter(|b| b.hue.is_some() && (b.hue, b.again) != (a.hue, a.again)) {
            for (x, y, w, h) in flat(a) { for (p, q, u, v) in flat(b) {
                let across = h == 0. && v == 0. && (y - q).abs() < 2. * half && x + 0.01 < p + u && p + 0.01 < x + w;
                let down = w == 0. && u == 0. && (x - p).abs() < 2. * half && y + 0.01 < q + v && q + 0.01 < y + h;
                assert!(!across && !down, "{name}: {a:?} and {b:?} run in one place");
            } }
        }
    }
    for card in &c.cards {
        let (title, node) = (v.title(card.row), v.node(card.row).unwrap());
        assert!(card.top >= end - 0.01, "{name}: {title:.30} is under what comes before it");
        end = card.top + card.high;
        for (k, p) in card.pieces.iter().enumerate() {
            let a = p.area;
            assert!(a.x >= 0. && a.x + a.w <= wide + 0.01 && a.y >= card.top && a.y + a.h <= end + 0.01, "{name}: {p:?} leaves its card");
            if let Some(other) = card.pieces[..k].iter().find(|o| over(&o.area, &a)) { panic!("{name}: {p:?} lies on {other:?}"); }
        }
        let said = glued(&card.pieces);
        for text in [Some(&title), node.text.as_ref()].into_iter().flatten().map(|text| text.replace('`', "")) { assert!(said.contains(&bare(&text)), "{name}: {text:?} in {said:?}"); }
    }
    assert!(c.high + 0.01 >= end, "{name}");
    assert_eq!(c.cards.iter().map(|card| card.row).collect::<std::collections::HashSet<_>>(), c.stops.iter().map(|s| s.row).filter(|row| v.is_open(*row)).collect(), "{name}: what is open has its card");
    c
}

#[test]
fn nothing_is_lost_overlaps_or_runs_over_on_any_map() {
    let mut maps: Vec<(String, Canvas)> = MAPS.lines().step_by(3).map(|l| { let golden: Value = serde_json::from_str(l).unwrap(); (golden["name"].to_string(), Canvas { shape: Shape::Map, ..document(&golden) }) }).collect();
    maps.push(("dense".into(), dense(30, 60, 7)));
    for (_, canvas) in &mut maps {
        for (i, node) in canvas.nodes.iter_mut().enumerate() {
            if i % 2 == 0 { (node.value, node.text) = (Some(format!("\"value {i}\"")), Some("It says in a few words what happens here.\nAnd then some more.".into())); }
            if i % 3 == 0 { node.title = Some(format!("ShippingCosts.forEveryOrder{i}")); }
            if i % 5 == 0 { (node.kind, node.title) = (Kind::Data, Some("a title of so many words that it takes more rows than there is room for under a mark, and then some".into())); }
        }
        for (i, edge) in canvas.edges.iter_mut().enumerate() { if i % 3 == 0 { edge.label = Some("there is one".into()); } }
    }
    let mut odd = maps[0].1.clone();
    let texts = ["x".repeat(400), "日本語の長い名前".repeat(12), "🧑‍🚀 in\torbit".into(), "left\u{202e}right\u{7}".into(), "a\r\nb".into()];
    for (i, node) in odd.nodes.iter_mut().enumerate() { let text = &texts[i % texts.len()]; (node.title, node.value, node.text) = (Some(text.clone()), Some(format!("value {text}")), Some(format!("text {text}\n\n{text}"))); }
    for edge in &mut odd.edges { edge.label = Some(texts[0].clone()); }
    maps.push(("odd text".into(), odd));
    for (name, canvas) in &maps {
        let mut v = view(canvas);
        for wide in [360., 839., 840., 1600.] { sound(&v, wide, 1., name); }
        v.expand_all();
        v.fill((0..v.rows()).step_by(2).map(|row| Snippet::new(row, 98, 99..100, &["fn a() {".into(), "\tlet long = \"a line that is longer than any narrow pane could hold\";".into(), "}".into()], &[])).collect(), Vec::new(), Vec::new());
        for wide in [360., 1060.] { for zoom in [1., 1.5] { sound(&v, wide, zoom, &format!("{name}, all open")); } }
    }
}

#[test]
fn a_map_stands_as_approved() {
    let d = plan();
    let c = sound(&d.view, 1060., 1., "now");
    let apart = (1060. - 190.) / 7.;
    let spot = |id: &str| middle(&stop(&c, &d.view, id).mark.area);
    let near = |a: (f32, f32), b: (f32, f32)| assert!((a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01, "{a:?} and {b:?}");
    for (n, id) in ["route", "create", "check", "price"].iter().enumerate() { near(spot(id), (95. + n as f32 * apart, 54.)); }
    // A stop on two lines reaches across both, and a way leads down to the row below from its own place there.
    let (charge, send) = (stop(&c, &d.view, "charge").mark, stop(&c, &d.view, "send").mark);
    assert_eq!((charge.area.w, charge.area.h, send.area.h), (22., 22. + 14., 22. + 28.));
    near(spot("stripe"), (95. + 5. * apart, 54. + 14. + 128.));
    let money: Vec<_> = c.routes.iter().filter(|r| r.hue == Some(1)).collect();
    let (from, to) = (95. + 4. * apart, 95. + 5. * apart);
    assert_eq!(money[0].points.len(), 4);
    for (point, at) in money[0].points.iter().zip([(from, 68.), ((from + to) / 2., 68.), ((from + to) / 2., 196.), (to, 196.)]) { near(*point, at); }
    assert!(stop(&c, &d.view, "stripe").mark.square && !charge.square, "data has corners");
    let place = stop(&c, &d.view, "create");
    let text: Vec<_> = place.pieces.iter().map(|p| (p.text.as_str(), p.face, p.tone)).collect();
    assert_eq!(text, [("Orders", Face::Small, Tone::Soft), ("create", Face::Stop, Tone::Ink)], "whose it is stands over its name");
    assert!(place.pieces.iter().all(|p| (middle(&p.area).0 - spot("create").0).abs() < 0.01), "in the middle under the mark");
    let tag = stop(&c, &d.view, "price");
    assert!(tag.pieces.last().unwrap().text == "Goes away" && tag.plates[0].1 == Plate::Tag);
    // A pane that holds it has nothing to scroll, whatever its width comes to when that is shared out.
    for wide in 1060..1300 { assert_eq!(laid(&d.view, wide as f32).across, wide as f32); }
    // The first line lies over the others.
    assert_eq!(c.routes.last().unwrap().hue, Some(0));
    let big = chart(&d.view, 2120., &Sheet::window(2.), &super::chart::Wide);
    assert_eq!((big.stops[0].mark.area.w, big.across, big.high), (44., 2120., 2. * laid(&d.view, 1060.).high), "it grows with the font");
}

#[test]
fn what_is_planned_is_told_by_the_ways_and_the_names() {
    let mut d = plan();
    assert!(d.show(1));
    let c = sound(&d.view, 1060., 1., "after");
    let sure = |sure: Sure| c.routes.iter().filter(|r| r.sure == sure).count();
    assert_eq!((sure(Sure::Planned), c.routes.len()), (9, 10), "the way that was there is no plan");
    for (id, tag) in [("quote", Some("New")), ("create", Some("Changes")), ("route", None)] {
        let said = stop(&c, &d.view, id).pieces.iter().find(|p| p.face == Face::Tag).map(|p| p.text.as_str());
        assert_eq!(said, tag, "{id}");
    }
}

#[test]
fn an_open_stop_says_under_the_map_what_it_does_and_where_it_leads() {
    let mut d = plan();
    let at = row(&d.view, "charge");
    assert!(d.view.select(at));
    let of = |view: &CanvasView, wide: f32| { let c = sound(view, wide, 1., "open"); (c.cards.len(), c.cards[0].clone()) };
    let (count, card) = of(&d.view, 1060.);
    assert_eq!((count, card.row), (1, at));
    assert_eq!(ways(&card), ["from add up the price", "to send the receipt", "to Stripe: the total"]);
    assert_eq!(card.lines.iter().map(|l| l.hue).collect::<Vec<_>>(), [Some(0), Some(0), Some(1)], "each in the colour of its line");
    assert_eq!(card.back.iter().map(|b| b.1).collect::<Vec<_>>(), ["price", "send", "stripe"].map(|id| row(&d.view, id)), "a press goes there");
    // One with code has that at the left where the page is wide, and its words beside it.
    let create = row(&d.view, "create");
    assert!(d.view.select(create));
    d.view.fill(vec![Snippet::new(create, 1, 2..6, &ORDERS.lines().map(String::from).collect::<Vec<_>>(), &[])], Vec::new(), Vec::new());
    let (_, card) = of(&d.view, 1060.);
    let (code, words) = (card.plates.iter().find(|p| p.1 == Plate::Code).unwrap().0, card.pieces.iter().find(|p| p.face == Face::Reading).unwrap().area);
    assert!(words.x > code.x + code.w && card.card.unwrap().w < words.x, "{words:?} beside {code:?}");
    assert!(card.pieces.iter().any(|p| p.text.contains("orders.rb:2")) && card.controls.iter().any(|c| c.0 == CommandId::OpenCanvasCode));
    let (_, narrow) = of(&d.view, 700.);
    let (code, words) = (narrow.plates.iter().find(|p| p.1 == Plate::Code).unwrap().0, narrow.pieces.iter().find(|p| p.face == Face::Reading).unwrap().area);
    assert!(words.y < code.y, "over it where it is narrow");
    // Closed, it says nothing; with all open, the one the user is on comes first.
    d.view.toggle();
    assert!(laid(&d.view, 1060.).cards.is_empty());
    d.view.expand_all();
    let all = laid(&d.view, 1060.);
    assert_eq!((all.cards.len(), all.cards[0].row, all.cards[1].row), (d.view.rows(), create, 0));
}

#[test]
fn a_way_back_is_told_where_it_starts_and_not_drawn() {
    let mut canvas = map(3, 1, &[(0, 1, 0), (1, 2, 0), (2, 0, 0)]);
    canvas.edges[2].label = Some("once more".into());
    let mut v = view(&canvas);
    assert!(v.select(2));
    let c = sound(&v, 900., 1., "a loop");
    assert_eq!((c.routes.len(), ways(&c.cards[0])), (2, vec!["from stop 1".into(), "back to stop 0: once more".into()]));
    assert_eq!(c.cards[0].signs.len(), 1, "with its own sign");
}

#[test]
fn the_key_names_the_lines_and_the_signs_that_are_there() {
    let mut d = plan();
    let key = |v: &CanvasView| laid(v, 1060.).key.iter().map(|k| k.text.text.clone()).collect::<Vec<_>>();
    assert_eq!(key(&d.view), ["Order", "Money", "Receipt", "You are here", "Stop", "Data", "Lines meet", "Lenz could not confirm it"]);
    assert!(d.show(1));
    assert_eq!(key(&d.view)[3..], ["You are here", "Stop", "Data", "Lines meet", "Lenz could not confirm it", "Planned"]);
    let c = laid(&d.view, 1060.);
    assert_eq!(c.key.iter().take(3).map(|k| k.sign).collect::<Vec<_>>(), [0, 1, 2].map(|hue| Sign::Line { hue: Some(hue), again: false }));
    // A way on none of the named lines is another colour, and more lines than there are colours look different again.
    let mut many = map(8, 7, &(0..7).map(|i| (i, i + 1, i)).chain([(0, 2, 7)]).collect::<Vec<_>>());
    many.lines[0].label = Some("First".into());
    let v = view(&many);
    assert_eq!(key(&v)[..8], ["First", "l1", "l2", "l3", "l4", "l5", "l6", "On no named line"]);
    let c = laid(&v, 1060.);
    assert_eq!([0, 5, 7].map(|n| c.key[n].sign), [Sign::Line { hue: Some(0), again: false }, Sign::Line { hue: Some(0), again: true }, Sign::Line { hue: None, again: false }]);
    // Without named lines one thing travels, in the first colour, and that needs no word.
    let one = laid(&view(&map(3, 0, &[(0, 1, 0), (1, 2, 0)])), 900.);
    assert!(one.routes.iter().all(|r| r.hue == Some(0)) && one.key.iter().all(|k| !matches!(k.sign, Sign::Line { .. })));
    let long = Canvas { lines: vec![Line { id: "l0".into(), label: Some("a label that goes on ".repeat(20)) }], ..map(2, 1, &[(0, 1, 0)]) };
    for part in &laid(&view(&long), 360.).key { let a = part.text.area; assert!(a.x + a.w <= 360. && (Pixels.width(Face::Small, &part.text.text) - a.w).abs() < 0.01, "{part:?}"); }
}

#[test]
fn stops_on_no_way_stand_under_the_map() {
    let mut canvas = map(6, 1, &[(0, 1, 0), (1, 2, 0)]);
    canvas.nodes[4].text = Some("Nobody calls it.".into());
    let mut v = view(&canvas);
    for wide in [300., 900.] {
        let c = sound(&v, wide, 1., "three alone");
        assert_eq!(c.stops.len(), 6);
        let on: f32 = ["n0", "n1", "n2"].iter().map(|id| { let s = stop(&c, &v, id); s.top + s.high }).fold(0., f32::max);
        for id in ["n3", "n4", "n5"] { let s = stop(&c, &v, id); assert!(s.top > on && s.mark.area.w > 0., "{id}"); }
        assert_eq!(c.stops.iter().flat_map(|s| &s.pieces).filter(|p| p.text == "On no line here").count(), 1);
    }
    let four = row(&v, "n4");
    assert!(v.select(four));
    assert!(glued(&laid(&v, 900.).cards[0].pieces).contains("Nobodycallsit."));
    // Nothing but such stops, one, and none at all.
    for stops in [0, 1, 4] { let c = sound(&view(&map(stops, 0, &[])), 700., 1., "no ways"); assert_eq!((c.stops.len(), c.routes.len()), (stops, 0)); assert!(c.stops.iter().all(|s| s.pieces.iter().all(|p| p.text != "On no line here")), "there is no line to be on"); }
}

#[test]
fn a_hidden_stop_takes_the_ways_along_that_lead_nowhere_else_and_moves_nothing() {
    let d = plan();
    let mut v = view(d.view.canvas());
    let at = |v: &CanvasView| { let c = laid(v, 1060.); c.stops.iter().map(|s| (s.row, middle(&s.mark.area))).collect::<std::collections::HashMap<_, _>>() };
    let all = at(&v);
    for id in ["stripe", "check"] { let row = row(&v, id); assert!(v.select(row)); v.hide(); }
    let (c, left) = (sound(&v, 1060., 1., "two hidden"), at(&v));
    assert_eq!(left.len(), all.len() - 2);
    assert!(left.iter().all(|(row, spot)| all[row] == *spot));
    assert!(c.routes.iter().all(|r| r.hue != Some(1)), "nobody is left whom the money goes to");
    assert_eq!(c.routes.iter().filter(|r| r.hue == Some(0)).count(), 7, "the order still goes through the cart's check");
    v.show_all();
    let mail = row(&v, "mail");
    assert!(v.select(mail));
    v.only_line();
    assert_eq!(names(&v, &laid(&v, 1060.)), ["send", "mail"]);
    assert!(laid(&v, 1060.).routes.iter().all(|r| r.hue == Some(2)));
}

/// The page in a body `wide` and `high`, and its chart.
fn placed(page: &mut Page, v: &CanvasView, wide: f32, high: f32) -> (Placed, std::rc::Rc<Chart>) {
    let chart = page.chart(v, [wide, 1., 1.], false, || laid(v, wide));
    (page.place(v, &chart, high, 30.), chart)
}

#[test]
fn a_wide_map_follows_the_user_to_both_sides_and_keeps_to_its_ends() {
    let mut v = view(&map(14, 1, &(0..13).map(|i| (i, i + 1, 0)).collect::<Vec<_>>()));
    let mut page = Page::default();
    let (at, chart) = placed(&mut page, &v, 600., 500.);
    assert_eq!((at.across, at.most_across), (0., chart.across - 600.));
    assert!(at.most_across > 900., "thirteen times at least 116");
    for row in (0..14).chain((0..14).rev()) {
        v.select(row);
        let (at, chart) = placed(&mut page, &v, 600., 500.);
        let [left, right] = chart.stops[row].side.unwrap();
        assert!(left >= at.across && right <= at.across + 600., "{row}: {left} to {right} in {at:?}");
    }
    // By hand to its ends, where it stays; and not at all where all of it shows.
    assert!(page.scroll_across(1e6, at.most_across) && !page.scroll_across(5., at.most_across));
    assert_eq!(placed(&mut page, &v, 600., 500.).0.across, at.most_across);
    let (wide, _) = placed(&mut page, &v, 3000., 500.);
    assert_eq!((wide.across, wide.most_across), (0., 0.), "a wider pane has nothing to scroll");
    assert!(!page.scroll_across(-5., wide.most_across));
}

#[test]
fn a_press_on_each_stop_of_a_map_selects_it_wherever_it_is_scrolled_to() {
    let mut v = view(&map(14, 1, &(0..13).map(|i| (i, i + 1, 0)).collect::<Vec<_>>()));
    let mut page = Page::default();
    let (first, _) = placed(&mut page, &v, 600., 900.);
    for across in [0., 300., first.most_across] {
        page.scroll_across(-1e6, first.most_across);
        page.scroll_across(across, first.most_across);
        let (at, chart) = placed(&mut page, &v, 600., 900.);
        let mut seen = 0;
        for stop in &chart.stops {
            for spot in [stop.mark.area, stop.pieces[0].area] {
                let (x, y) = (middle(&spot).0 - at.across, middle(&spot).1);
                if !(0. ..600.).contains(&x) { continue; }
                let (area, hit) = chart.hit(x, y, at.across, v.at()).unwrap();
                assert!(hit == Hit::Stop(stop.row) && x >= area.x && x < area.x + area.w, "{hit:?} at {x}");
                seen += 1;
            }
        }
        assert!(seen >= 8, "{seen} in sight");
        assert_eq!(chart.hit(300., 5., at.across, v.at()), None, "nothing over them");
    }
    // In what it says a press does nothing, but for the ways there; a press on the mark closes it again.
    v.select(3);
    let (at, chart) = placed(&mut page, &v, 600., 900.);
    let way = chart.cards[0].back[1].0;
    assert_eq!(chart.hit(middle(&way).0, middle(&way).1, at.across, 3).map(|h| h.1), Some(Hit::Back(4)));
    let mark = middle(&chart.stops[3].mark.area);
    let hit = chart.hit(mark.0 - at.across, mark.1, at.across, 3).map(|h| h.1);
    assert_eq!(page.press(hit, 1, &v, &chart), [Act::Do(CanvasCommand::Toggle)]);
}

#[test]
fn a_map_stays_where_it_is_while_the_user_goes_from_stop_to_stop() {
    let mut d = plan();
    let mut page = Page::default();
    // In a pane with room for the map and the beginning of what a stop says.
    let mut went = Vec::new();
    for row in 0..d.view.rows() { d.view.select(row); let (at, _) = placed(&mut page, &d.view, 1060., 620.); went.push((at.scroll, at.across)); }
    went.dedup();
    assert_eq!(went.len(), 1, "{went:?}");
    // In a low one the stop itself shows, and then as much of what it says as there is room for.
    for row in 0..d.view.rows() {
        d.view.select(row);
        let (at, chart) = placed(&mut page, &d.view, 1060., 180.);
        let stop = &chart.stops[row];
        assert!(stop.top >= at.scroll - 0.01 && stop.mark.area.y + 22. <= at.scroll + at.high, "{row}: {} in {at:?}", stop.top);
    }
    // A map that shows from its top goes on doing so in the other state, where the stop the user is on is further down.
    let (mut page, create) = (Page::default(), row(&d.view, "create"));
    d.view.select(create);
    for state in [0, 1, 0] {
        d.show(state);
        let (at, chart) = placed(&mut page, &d.view, 1060., 640.);
        assert_eq!((at.scroll, d.view.node(d.view.at()).unwrap().id.as_str(), at.most > 0. || state != 1), (0., "create", true), "{state}: {}", stop(&chart, &d.view, "create").top);
    }
    // One that is scrolled has that stop in the same place of the pane.
    let mut page = Page::default();
    placed(&mut page, &d.view, 500., 300.);
    page.scroll(60., 1e6);
    let spot = |page: &mut Page, v: &CanvasView| { let (at, chart) = placed(page, v, 500., 300.); let s = stop(&chart, v, "create"); (s.side.unwrap()[0] - at.across, s.top - at.scroll, at) };
    let (x, y, _) = spot(&mut page, &d.view);
    assert!(d.show(1));
    let (to_x, to_y, at) = spot(&mut page, &d.view);
    assert!((x - to_x).abs() < 0.01 || at.across == 0. || at.across == at.most_across, "{x} and {to_x} in {at:?}");
    assert!((y - to_y).abs() < 0.01 || at.scroll == 0. || at.scroll == at.most, "{y} and {to_y} in {at:?}");
}

#[test]
fn a_name_goes_over_rows_and_what_is_cut_is_whole_under_the_map() {
    let node = |id: &str, title: &str| Node { id: id.into(), title: Some(title.into()), ..Node::default() };
    let long = "every discount the customer has a right to on this day and in this shop, the best one first";
    let canvas = Canvas { shape: Shape::Map, nodes: vec![node("a", "Subscriptions::applyTheBestDiscountThereIsForThisOrder()"), node("b", long), node("c", "1.5")],
        edges: vec![Edge { from: "a".into(), to: "b".into(), ..Edge::default() }, Edge { from: "b".into(), to: "c".into(), ..Edge::default() }], ..Canvas::default() };
    let mut v = view(&canvas);
    assert!(v.select(1));
    let c = sound(&v, 420., 1., "long names");
    let names = |id: &str| stop(&c, &v, id).pieces.iter().map(|p| p.text.clone()).collect::<Vec<_>>();
    assert_eq!(names("a")[0], "Subscriptions");
    assert!(names("b").len() == 4 && names("b")[3].ends_with('…'), "{:?}", names("b"));
    assert_eq!(names("c"), ["1.5"], "a number has no owner");
    let a = stop(&c, &v, "a").pieces.iter().map(|p| p.area.w).fold(0., f32::max);
    assert!(a > 116. - 34. && a <= 226., "a long word widens its column, up to a point: {a}");
}
