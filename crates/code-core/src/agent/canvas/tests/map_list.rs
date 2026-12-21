//! A map in the terminal: a block for each line with its stops one under the other, a stop on more lines in the first of them and
//! by its name in the others. Nothing is lost or said twice, and the keys go through it from the top down.
use lenz_agent::canvas::{Canvas, Edge, Kind, Line, Shape};
use serde_json::Value;

use super::super::chart::{Chart, Columns, Face, Measure, Plate, Sheet, Sign, StopBox, Sure, Tone, chart};
use super::super::page::{Act, Hit, Page};
use super::super::{CanvasView, Snippet, Step};
use super::chart::{bare, glued, over};
use super::document;
use super::map::{MAPS, dense, map};
use super::map_page::{plan, row, view, ways};
use crate::session::{CanvasCommand, CommandId};

fn listed(v: &CanvasView, wide: f32) -> Chart { chart(v, wide, &Sheet::cells(), &Columns) }
fn id(v: &CanvasView, row: usize) -> &str { &v.node(row).unwrap().id }

/// The stops the keys go through, from the first to the last.
fn walk(v: &CanvasView) -> Vec<usize> {
    let mut v = v.clone();
    v.step(Step::First);
    let mut all = vec![v.at()];
    while v.step(Step::Next) { all.push(v.at()); }
    assert!(v.leads(Step::Last).is_none());
    let mut back = vec![v.at()];
    while v.step(Step::Back) { back.push(v.at()); }
    back.reverse();
    assert_eq!(all, back, "the same way back");
    all
}

/// All there is from the top down, and whether it is a stop's own place.
fn boxes(c: &Chart) -> Vec<(&StopBox, bool)> {
    let mut all: Vec<_> = c.stops.iter().map(|s| (s, true)).chain(c.again.iter().map(|s| (s, false))).collect();
    all.sort_by(|a, b| a.0.top.total_cmp(&b.0.top));
    all
}

/// Each block by its heading, with its stops; one that has its place further up is in brackets.
fn blocks(v: &CanvasView, c: &Chart) -> Vec<(String, Vec<String>)> {
    let mut all: Vec<(String, Vec<String>)> = Vec::new();
    for (stop, own) in boxes(c) {
        if let Some(head) = &stop.head { all.push((head.text.text.clone(), Vec::new())); }
        if all.is_empty() { all.push((String::new(), Vec::new())); }
        let id = id(v, stop.row);
        all.last_mut().unwrap().1.push(if own { id.to_owned() } else { format!("({id})") });
    }
    all
}

/// What must hold for any map in any width.
fn sound(v: &CanvasView, wide: f32, name: &str) -> Chart {
    let name = format!("{name}, {wide} columns");
    let c = listed(v, wide);
    assert_eq!(c.stops.iter().map(|s| s.row).collect::<Vec<_>>(), if v.rows() == 0 { vec![] } else { walk(v) }, "{name}: the keys go from the top down");
    assert!(c.across == wide && c.routes.is_empty() && c.cards.is_empty() && c.side.is_empty(), "{name}");
    let (all, mut end) = (boxes(&c), 0.);
    for (stop, own) in &all {
        let title = v.title(stop.row);
        assert!(stop.top >= end, "{name}: {title:.30} lies on what is over it");
        end = stop.top + stop.high;
        let pieces: Vec<_> = stop.head.iter().map(|h| &h.text).chain(&stop.pieces).collect();
        for (k, p) in pieces.iter().enumerate() {
            let a = p.area;
            assert_eq!(Columns.width(p.face, &p.text), a.w, "{name}: {p:?}");
            assert!(a.x >= 0. && a.x + a.w <= wide && a.y >= stop.top && a.y + a.h <= end, "{name}: {p:?} leaves its place");
            assert!(!over(&a, &stop.mark.area) && pieces[..k].iter().all(|o| !over(&o.area, &a)), "{name}: {p:?} lies on another");
        }
        let said = glued(&stop.pieces);
        assert!(said.contains(&bare(&title)), "{name}: {title:?} in {said:?}");
        if *own && v.is_open(stop.row) && let Some(text) = &v.node(stop.row).unwrap().text { assert!(said.contains(&bare(text)), "{name}: {text:?} in {said:?}"); }
    }
    assert!(c.high >= end, "{name}");
    // A line runs down from one stop to the next one under it.
    let at = |y: f32| all.iter().position(|(s, _)| s.mark.area.y + 0.5 == y).unwrap_or_else(|| panic!("{name}: no stop at {y}"));
    for t in &c.tracks { assert_eq!(at(t.top) + 1, at(t.end), "{name}: {t:?}"); }
    c
}

/// With every stop closed and none hidden each way is there once: as a line from one stop to the next, or named under its stop.
fn once(v: &CanvasView, name: &str) {
    let (c, mut left) = (sound(v, 60., name), v.ways().iter().map(|w| (w.from, w.to)).chain(v.ends().iter().map(|e| (e.at, e.back.unwrap()))).collect::<Vec<_>>());
    let all = boxes(&c);
    let at = |y: f32| all.iter().find(|(s, _)| s.mark.area.y + 0.5 == y).unwrap().0.row;
    let named = all.iter().flat_map(|(s, own)| s.back.iter().map(|b| (s.row, b.1)).filter(move |way| *own || way.0 != way.1));
    for way in c.tracks.iter().map(|t| (at(t.top), at(t.end))).chain(named) { left.remove(left.iter().position(|w| *w == way).unwrap_or_else(|| panic!("{name}: {way:?} is there once too often"))); }
    assert!(left.is_empty(), "{name}: {left:?} are nowhere");
}

#[test]
fn nothing_is_lost_or_said_twice_in_any_list() {
    let mut maps: Vec<(String, Canvas)> = MAPS.lines().step_by(3).map(|l| { let golden: Value = serde_json::from_str(l).unwrap(); (golden["name"].to_string(), Canvas { shape: Shape::Map, ..document(&golden) }) }).collect();
    maps.push(("dense".into(), dense(30, 60, 7)));
    for (_, canvas) in &mut maps {
        for (i, node) in canvas.nodes.iter_mut().enumerate() {
            if i % 2 == 0 { (node.value, node.text) = (Some(format!("\"value {i}\"")), Some("It says in a few words what happens here.\nAnd then some more.".into())); }
            if i % 5 == 0 { (node.kind, node.title) = (Kind::Data, Some("a title of so many words that it takes more than one row of any terminal there is, and then some".into())); }
        }
        for (i, edge) in canvas.edges.iter_mut().enumerate() { if i % 3 == 0 { edge.label = Some("there is one".into()); } }
    }
    let mut odd = maps[0].1.clone();
    let texts = ["x".repeat(400), "日本語の長い名前".repeat(12), "🧑‍🚀 in\torbit".into(), "left\u{202e}right\u{7}".into(), "a\r\nb".into()];
    for (i, node) in odd.nodes.iter_mut().enumerate() { let text = &texts[i % texts.len()]; (node.title, node.value, node.text) = (Some(text.clone()), Some(format!("value {text}")), Some(format!("text {text}\n\n{text}"))); }
    for edge in &mut odd.edges { edge.label = Some(texts[0].clone()); }
    for line in &mut odd.lines { line.label = Some(texts[0].clone()); }
    maps.push(("odd text".into(), odd));
    for (name, canvas) in &maps {
        let mut v = view(canvas);
        for wide in [12., 37., 99., 220.] { sound(&v, wide, name); }
        v.toggle();
        once(&v, name);
        v.expand_all();
        v.fill((0..v.rows()).step_by(2).map(|row| Snippet::new(row, 98, 99..100, &["fn a() {".into(), "\tlet long = \"a line that is longer than any narrow pane could hold\";".into(), "}".into()], &[])).collect(), Vec::new(), Vec::new());
        for wide in [12., 60., 160.] { sound(&v, wide, &format!("{name}, all open")); }
    }
}

#[test]
fn a_block_for_each_line_with_its_stops_in_their_order() {
    let mut d = plan();
    let own = |line: &str, stops: &[&str]| (line.to_owned(), stops.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
    let c = sound(&d.view, 99., "now");
    assert_eq!(blocks(&d.view, &c), [own("Order", &["route", "create", "check", "price", "charge", "send", "save", "orders"]), own("Money", &["(charge)", "stripe"]), own("Receipt", &["(send)", "mail"])]);
    assert_eq!(boxes(&c)[8].0.head.as_ref().unwrap().sign, Sign::Line { hue: Some(1), again: false }, "a heading has its line's colour");
    assert!(c.tracks.iter().map(|t| t.hue).eq([0, 0, 0, 0, 0, 0, 0, 1, 2].map(Some)) && c.tracks.iter().all(|t| t.sure == Sure::Said));
    let of = |c: &Chart, v: &CanvasView, id: &str| { let row = row(v, id); c.stops.iter().find(|s| s.row == row).unwrap().clone() };
    let said = |stop: &StopBox| stop.pieces.iter().map(|p| p.text.clone()).collect::<Vec<_>>();
    assert_eq!(said(&of(&c, &d.view, "charge")), ["charge the card", "Goes away", "also on Money"]);
    assert_eq!(said(&of(&c, &d.view, "price")), ["add up the price", "Goes away", "e.g. ", "6", "cart.rb:2–5"]);
    assert_eq!(said(&of(&c, &d.view, "stripe")), ["Stripe", "the total"], "what the way into it says");
    assert!(of(&c, &d.view, "stripe").mark.square && !of(&c, &d.view, "charge").mark.square, "data has corners");
    let again = &c.again[0];
    assert!(said(again) == ["charge the card"] && again.pieces[0].tone == Tone::Soft && again.pieces[0].face == Face::Title && again.mark.hue == Some(1), "{again:?}");

    assert!(d.show(1));
    let c = sound(&d.view, 99., "after");
    assert_eq!(blocks(&d.view, &c), [own("Order", &["route", "create", "keep", "orders"]), own("Money", &["(create)", "quote", "best", "pay", "stripe"]), own("Receipt", &["(keep)", "event", "mailer", "mail"])]);
    assert_eq!((c.tracks.iter().filter(|t| t.sure == Sure::Planned).count(), c.tracks.len()), (9, 10));
}

#[test]
fn the_keys_go_along_each_line_to_its_end() {
    let mut d = plan();
    assert!(d.show(1));
    let ids = |v: &CanvasView| walk(v).into_iter().map(|row| id(v, row).to_owned()).collect::<Vec<_>>();
    assert_eq!(ids(&d.view), ["route", "create", "keep", "orders", "quote", "best", "pay", "stripe", "event", "mailer", "mail"]);
    // It counts as it goes, also past one that is hidden.
    let at = |v: &mut CanvasView, id: &str| { let row = row(v, id); v.select(row); v.counted() };
    assert_eq!(["route", "orders", "quote", "mail"].map(|id| at(&mut d.view, id)), ["Stop 1 of 11", "Stop 4 of 11", "Stop 5 of 11", "Stop 11 of 11"]);
    at(&mut d.view, "orders");
    d.view.hide();
    assert_eq!((id(&d.view, d.view.at()), d.view.counted().as_str()), ("quote", "Stop 5 of 11"));
    assert_eq!(d.view.leads(Step::Back), Some(row(&d.view, "keep")));
    // It begins with the first line, whichever stop the document names first; those on no line come last.
    let v = view(&map(5, 2, &[(0, 1, 1), (3, 4, 0), (4, 1, 1)]));
    assert_eq!((id(&v, v.at()), ids(&v)), ("n3", ["n3", "n4", "n0", "n1", "n2"].map(String::from).to_vec()));
}

#[test]
fn a_way_to_another_place_is_named_under_its_stop() {
    let mut canvas = map(6, 2, &[(0, 1, 0), (0, 2, 0), (1, 3, 0), (2, 3, 0), (0, 4, 1), (3, 0, 0), (0, 5, 1)]);
    canvas.edges[1].label = Some("when it is empty".into());
    canvas.edges[5].label = Some("once more".into());
    let mut v = view(&canvas);
    v.toggle();
    let c = sound(&v, 60., "a fork");
    assert_eq!(blocks(&v, &c), [("l0".to_owned(), ["n0", "n1", "n2", "n3"].map(String::from).to_vec()), ("l1".to_owned(), ["(n0)", "n4", "n5"].map(String::from).to_vec())]);
    assert_eq!((ways(&c.again[0])[0].as_str(), c.again[0].lines[0].hue), ("to stop 5", Some(1)), "the ways of a block's line are in that block");
    let at = |row: usize| c.stops.iter().find(|s| s.row == row).unwrap();
    assert_eq!([0, 1, 2, 3].map(|row| ways(at(row))), [vec!["to stop 2: when it is empty".to_owned()], vec!["to stop 3".into()], vec![], vec!["back to stop 0: once more".into()]]);
    assert_eq!((at(0).lines[0].hue, at(0).lines[0].sure, at(3).signs.len(), at(3).lines.len()), (Some(0), Sure::Said, 1, 0), "in its line's colour, and a way back with its own sign");
    assert_eq!(c.tracks.len(), 3, "0 to 1, 2 to 3, and 0 to 4 on the other line");
    // Open, a stop names all its ways, of every line and to both sides.
    assert!(v.select(3));
    let c = sound(&v, 60., "a fork, open");
    assert_eq!(ways(c.stops.iter().find(|s| s.row == 3).unwrap()), ["from stop 1", "from stop 2", "back to stop 0: once more"]);
    v.select(0);
    let open = sound(&v, 60., "its start, open");
    assert_eq!(ways(&open.stops[0]), ["from stop 3: once more", "to stop 1", "to stop 2: when it is empty", "to stop 4", "to stop 5"]);
    assert!(open.again[0].lines.is_empty(), "its second place says no more than its name");
}

#[test]
fn a_press_goes_to_the_stop_wherever_it_is_named() {
    let d = plan();
    let mut v = d.view.clone();
    let c = sound(&v, 70., "pressed");
    for stop in &c.stops { assert_eq!(c.hit(stop.mark.lane, stop.mark.area.y + 0.5, 0., v.at()).unwrap().1, Hit::Stop(stop.row)); }
    let mut page = Page::default();
    for again in &c.again {
        let hit = c.hit(again.pieces[0].area.x + 1.5, again.pieces[0].area.y + 0.5, 0., v.at()).map(|h| h.1);
        assert_eq!((hit, page.press(hit, 1, &v, &c)), (Some(Hit::Back(again.row)), vec![Act::Do(CanvasCommand::Select(again.row))]));
    }
    // The page follows to its own place, from wherever it is.
    let charge = row(&v, "charge");
    for (row, high) in [(charge, 9.), (row(&v, "mail"), 9.), (charge, 14.), (0, 9.)] {
        v.select(row);
        let c = listed(&v, 70.);
        let at = page.place(&v, &c, high, 0.);
        let stop = c.stops.iter().find(|s| s.row == row).unwrap();
        assert!(stop.mark.area.y >= at.scroll && stop.mark.area.y < at.scroll + at.high, "{row}: {} in {at:?}", stop.mark.area.y);
    }
}

#[test]
fn an_open_stop_says_in_its_block_what_it_does() {
    let mut d = plan();
    let create = row(&d.view, "create");
    assert!(d.view.select(create));
    d.view.fill(vec![Snippet::new(create, 1, 2..6, &crate::session::canvas_demo::ORDERS.lines().map(String::from).collect::<Vec<_>>(), &[])], Vec::new(), Vec::new());
    for wide in [40., 99., 180.] {
        let c = sound(&d.view, wide, "open");
        let stop = &c.stops[1];
        let y = |face: Face| stop.pieces.iter().find(|p| p.face == face).map(|p| p.area.y).unwrap();
        let (code, go) = (stop.plates.iter().find(|p| p.1 == Plate::Code).unwrap().0, stop.controls[0]);
        assert!(y(Face::Reading) < code.y && code.y + code.h <= go.2.y && go.0 == CommandId::OpenCanvasCode && go.2.y < y(Face::End), "words, code, button, ways");
        let card = stop.card.unwrap();
        assert!(card.y == stop.mark.area.y && card.y + card.h <= c.stops[2].top && card.x > stop.mark.lane, "its ground is beside the line: {card:?}");
        assert_eq!(c.hit(code.x + 1., code.y + 0.5, 0., create).unwrap().1, Hit::Inside(create), "a press in its code is none on the stop");
    }
    // The first one of a block has the heading over its ground.
    d.view.select(0);
    let c = sound(&d.view, 99., "the first");
    assert!(c.stops[0].card.unwrap().y > c.stops[0].head.as_ref().unwrap().text.area.y);
}

#[test]
fn a_line_goes_on_past_hidden_stops_and_one_with_nothing_left_is_gone() {
    let d = plan();
    let mut v = view(d.view.canvas());
    v.toggle();
    for id in ["check", "price", "stripe"] { let row = row(&v, id); v.select(row); v.hide(); }
    v.toggle();
    let c = sound(&v, 80., "three hidden");
    assert_eq!(blocks(&v, &c).iter().map(|b| (b.0.as_str(), b.1.len())).collect::<Vec<_>>(), [("Order", 6), ("Receipt", 2)]);
    assert_eq!(c.tracks.iter().filter(|t| t.hue == Some(0)).count(), 5, "from create on to charge");
    assert!(c.key.iter().all(|k| k.text.text != "Money"));
    // Past a hidden one to a stop that is not the next one.
    let mut v = view(&map(5, 1, &[(0, 1, 0), (0, 2, 0), (2, 3, 0), (1, 4, 0), (3, 4, 0)]));
    v.select(1);
    v.hide();
    v.toggle();
    v.select(0);
    v.toggle();
    let c = sound(&v, 60., "one hidden");
    assert_eq!((c.tracks.len(), ways(&c.stops[0])), (3, vec!["to stop 4".to_owned()]));
    v.only_line();
    v.show_all();
    once(&v, "all again");
}

#[test]
fn stops_on_no_line_come_last() {
    let mut v = view(&map(5, 1, &[(0, 1, 0)]));
    v.toggle();
    for wide in [24., 90.] {
        let c = sound(&v, wide, "three alone");
        let lead: Vec<_> = c.stops.iter().map(|s| s.pieces.iter().any(|p| p.text == "On no line here")).collect();
        assert_eq!((lead, c.tracks.len()), (vec![false, false, true, false, false], 1));
        assert!(c.stops[2].mark.area.y > c.stops[2].pieces[0].area.y, "its mark is beside its name");
    }
    // A way on none of the named lines has a block of its own; without named lines there is one, which needs no heading.
    let c = sound(&view(&map(4, 1, &[(0, 1, 0), (1, 2, 1), (2, 3, 1)])), 60., "another");
    assert_eq!(c.again[0].head.as_ref().map(|h| (h.sign, h.text.text.as_str())), Some((Sign::Line { hue: None, again: false }, "On no named line")));
    let c = sound(&view(&map(3, 0, &[(0, 1, 0), (1, 2, 0)])), 60., "one thing");
    assert!(c.stops.iter().all(|s| s.head.is_none()) && c.tracks.iter().all(|t| t.hue == Some(0)));
    for stops in [0, 1, 4] { let c = sound(&view(&map(stops, 0, &[])), 60., "no ways"); assert!(c.stops.len() == stops && c.stops.iter().all(|s| s.pieces.iter().all(|p| p.text != "On no line here"))); }
}

#[test]
fn the_key_of_a_list_names_its_lines_and_signs() {
    let mut d = plan();
    let key = |v: &CanvasView, wide: f32| sound(v, wide, "key").key.iter().map(|k| k.text.text.clone()).collect::<Vec<_>>();
    assert_eq!(key(&d.view, 99.), ["Order", "Money", "Receipt", "You are here", "Stop", "Data", "Lenz could not confirm it", "e.g.: from the agent, not seen in a run"]);
    assert!(d.show(1));
    assert_eq!(key(&d.view, 99.)[3..], ["You are here", "Stop", "Data", "Lenz could not confirm it", "Planned"]);
    let mut back = map(3, 1, &[(0, 1, 0), (1, 2, 0), (2, 0, 0)]);
    back.lines[0] = Line { id: "l0".into(), label: Some("a label that goes on ".repeat(20)) };
    let back = view(&back);
    assert_eq!(key(&back, 99.)[1..], ["You are here", "Stop", "Goes back", "Lenz could not confirm it"]);
    for part in &sound(&back, 30., "narrow").key { assert!(part.text.area.x + part.text.area.w <= 30., "{part:?}"); }
    let twice = Canvas { edges: vec![Edge { from: "n0".into(), to: "n1".into(), ..Edge::default() }], ..map(2, 0, &[]) };
    assert_eq!(key(&view(&twice), 99.), ["You are here", "Stop", "Lenz could not confirm it"]);
}
