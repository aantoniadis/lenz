//! What a canvas shows and how it answers the user, seen through its chart in the terminal's columns.
use std::sync::Arc;

use lenz_agent::anchor::Fresh;
use lenz_agent::canvas::{Canvas, Checked};
use serde_json::{Value as Json, json};

use super::super::chart::{Chart, Columns, Face, Plate, Sheet, StopBox, Sure, Tone, chart, sheet_look};
use super::chart::Pixels;
use super::super::{CanvasView, Drawn, Here, Snippet, Step, lines, marks};

#[test]
fn the_answer_names_five_doubts_at_most() {
    let (_d, code) = crate::agent::tests::project(&[("cart.rb", "class Cart\nend\n")]);
    let drawn = Drawn::take(lenz_agent::canvas::Drawing { id: "order".into(), canvas: shop() }, &code, &code).unwrap();
    let doubts = |n: usize| (0..n).map(|n| format!("way {n}")).collect::<Vec<_>>();
    let said = |n: usize| drawn.shown(&doubts(n)).lines().filter(|l| l.starts_with("- ")).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(said(0).len(), 0);
    assert_eq!(said(5), ["- way 0", "- way 1", "- way 2", "- way 3", "- way 4"]);
    assert_eq!(said(7), ["- way 0", "- way 1", "- way 2", "- way 3", "- way 4", "- and 2 more"]);
}

/// An order on its way: rows cart, check, price, rate, total, charge; an early end and a way back.
pub(super) fn shop() -> Canvas {
    serde_json::from_value(json!({ "title": "How an order is paid", "asked": "charge", "nodes": [
        { "id": "cart", "title": "cart", "at": { "file": "shop/cart.py", "lines": [4, 4] }, "value": "tea, mug", "text": "What the customer put in." },
        { "id": "check", "title": "check(cart)", "at": { "file": "shop/cart.py", "lines": [8, 12] }, "text": "Refuses what cannot be sold." },
        { "id": "empty", "kind": "note", "title": "Nothing to pay", "text": "The order stops here." },
        { "id": "price", "title": "price", "at": { "file": "shop/price.py", "lines": [3, 3] }, "value": "12" },
        { "id": "rate", "title": "rate", "kind": "data", "value": "0.2", "text": "From the tax table." },
        { "id": "total", "title": "total", "at": { "file": "shop/cart.py", "lines": [20, 20] }, "before": "0", "after": "14.4" },
        { "id": "charge", "title": "charge(total)", "at": { "file": "shop/pay.py", "lines": [20, 31] }, "value": "14.40", "text": "Asks the bank." }],
        "edges": [{ "from": "cart", "to": "check" }, { "from": "check", "to": "empty", "label": "empty" }, { "from": "check", "to": "price", "label": "has items" },
            { "from": "price", "to": "total", "kind": "passed" }, { "from": "rate", "to": "total", "kind": "merged" }, { "from": "total", "to": "charge", "label": "paid" }, { "from": "charge", "to": "check", "label": "declined" }] })).unwrap()
}

pub(super) fn view(canvas: Canvas) -> CanvasView { checked(canvas, &Checked::default()) }

fn checked(canvas: Canvas, checked: &Checked) -> CanvasView {
    let (layout, marks) = (lines::layout(&canvas), marks(&canvas, checked));
    CanvasView::new(Arc::new(canvas), layout, marks)
}

fn open(v: &CanvasView) -> Vec<usize> { (0..v.rows()).filter(|row| v.is_open(*row)).collect() }
fn shown(c: &Chart) -> Vec<usize> { c.stops.iter().map(|s| s.row).collect() }
fn ahead(v: &CanvasView) -> Vec<usize> { cells(v, 120).stops.iter().filter(|s| s.ahead).map(|s| s.row).collect() }
fn cells(v: &CanvasView, cols: usize) -> Chart { chart(v, cols as f32, &Sheet::cells(), &Columns) }

/// Pieces as rows of text.
fn rows(pieces: &[super::super::chart::Piece]) -> Vec<String> {
    let mut pieces: Vec<_> = pieces.iter().collect();
    pieces.sort_by(|a, b| (a.area.y, a.area.x).partial_cmp(&(b.area.y, b.area.x)).unwrap());
    let mut out: Vec<(f32, String)> = vec![];
    for p in pieces {
        match out.last_mut() { Some((y, row)) if *y == p.area.y => { while (lenz_content::wrap::width(row) as f32) < p.area.x { row.push(' '); } row.push_str(&p.text); } _ => out.push((p.area.y, format!("{}{}", " ".repeat(p.area.x as usize), p.text))) }
    }
    out.into_iter().map(|(_, row)| row.trim_start().to_owned()).collect()
}
fn stop(c: &Chart, row: usize) -> &StopBox { c.stops.iter().find(|s| s.row == row).unwrap() }
fn said(v: &CanvasView, row: usize) -> Vec<String> { rows(&stop(&cells(v, 120), row).pieces) }

#[test]
fn it_begins_on_the_asked_stop_which_alone_is_open() {
    let v = view(shop());
    assert_eq!((v.at(), open(&v), v.stepping(), v.hidden()), (5, vec![5], false, 0));
    let mut unasked = shop();
    unasked.asked = None;
    assert_eq!(view(unasked).at(), 0);
    let mut none = view(Canvas::default());
    assert!(!none.step(Step::Next) && !none.select(0) && none.so_far().is_empty() && none.place(0).is_none());
    none.toggle();
    none.hide();
    none.only_line();
    none.show_all();
    assert_eq!(cells(&none, 80), Chart { wide: 80., across: 80., ..Chart::default() });
}

#[test]
fn a_stop_opened_by_hand_stays_open_and_one_closed_by_hand_opens_again() {
    let mut v = view(shop());
    assert!(v.step(Step::Back));
    assert_eq!((v.at(), open(&v)), (4, vec![4]), "moving on closes the stop it leaves");
    v.toggle();
    assert_eq!(open(&v), [0; 0]);
    v.toggle();
    assert!(v.step(Step::Back));
    assert_eq!((v.at(), open(&v)), (3, vec![3, 4]), "the user opened 4");
    v.toggle();
    assert!(v.select(4) && v.select(3));
    assert_eq!(open(&v), [3, 4]);
    assert!(!v.select(3) && !v.select(99), "it is there already, or there is no such stop");
}

/// Their boxes do not touch, in either app.
#[test]
fn open_stops_stand_apart() {
    let mut v = view(shop());
    v.expand_all();
    for (wide, sheet) in [(80., Sheet::cells()), (800., Sheet::window(1.))] {
        let cards: Vec<_> = chart(&v, wide, &sheet, &Columns).stops.iter().map(|s| s.card.unwrap()).collect();
        assert!(cards.windows(2).all(|c| c[1].y > c[0].y + c[0].h), "{cards:?}");
    }
}

#[test]
fn all_stops_open_at_once_and_close_again() {
    let mut v = view(shop());
    assert!(v.step(Step::Back));
    assert_eq!((v.expand_label(), ahead(&v)), ("Expand All", vec![5]));
    v.expand_all();
    assert_eq!((open(&v), v.expand_label(), v.at()), (vec![0, 1, 2, 3, 4, 5], "Collapse All", 4));
    assert!(ahead(&v).is_empty() && v.wants_code(), "none is grey, and all get their code");
    assert!(v.step(Step::Back) && v.all_open(), "a step closes none of them");
    v.toggle();
    assert_eq!((open(&v), v.expand_label()), (vec![0, 1, 2, 4, 5], "Expand All"));
    v.expand_all();
    v.expand_all();
    assert_eq!((open(&v), v.expand_label()), (vec![], "Expand All"), "the one the user is on closes too");
    assert!(v.step(Step::Back));
    assert_eq!(open(&v), [2], "then a step opens its stop as ever");
    // A hidden stop is open when it shows again.
    v.hide();
    v.expand_all();
    assert!(v.all_open());
    v.show_all();
    assert!(v.all_open());
}

#[test]
fn nothing_recedes_before_the_first_step() {
    let mut canvas = shop();
    canvas.asked = None;
    let mut v = view(canvas);
    assert_eq!(ahead(&v), [0; 0]);
    assert!(v.select(2));
    assert!(!v.stepping() && ahead(&v).is_empty(), "a press on a stop is no step");
    let reached = |v: &CanvasView| cells(v, 120).key.iter().any(|k| k.sign == super::super::chart::Sign::Ahead && k.text.text == "Not reached yet");
    assert!(!reached(&v), "nothing recedes, so the key does not say why");
    assert!(v.step(Step::Next));
    assert_eq!((v.stepping(), ahead(&v)), (true, vec![4, 5]));
    assert!(reached(&v), "the key says why the stops ahead recede");
    assert!(v.select(1));
    assert_eq!(ahead(&v), [2, 3, 4, 5]);
    v.show_all();
    assert!(!v.stepping() && ahead(&v).is_empty());
    assert!(v.step(Step::Last) && !v.step(Step::Last) && !v.step(Step::Next) && v.step(Step::First) && !v.step(Step::Back));
}

#[test]
fn a_value_that_only_repeats_the_name_of_its_stop_is_not_told_again() {
    let mut canvas = shop();
    canvas.nodes[0].title = Some("[tea, mug]".into());
    canvas.nodes[0].value = Some("[tea,mug]".into());
    let mut v = view(canvas);
    assert!(v.select(0));
    assert!(v.so_far().is_empty());
    let chart = cells(&v, 80);
    assert!(chart.stops[0].plates.iter().all(|p| p.1 != Plate::Example), "{:?}", chart.stops[0].pieces);
    let file = v.node(0).unwrap().at.as_ref().unwrap().file.clone();
    assert!(v.chips(&file).iter().all(|c| c.row != 0), "nor at the end of its line");
    // An empty one is none.
    let mut canvas = shop();
    canvas.nodes[0].value = Some(" ".into());
    let mut v = view(canvas);
    assert!(v.select(0));
    assert!(v.so_far().is_empty() && v.value(0).is_none());
}

#[test]
fn so_far_lists_each_value_once_under_its_first_name() {
    let example = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let mut canvas = shop();
    canvas.nodes[6].value = Some("1_2".into());
    canvas.nodes[4].title = Some("the rate of the country the customer lives in".into());
    let mut v = view(canvas);
    assert_eq!(v.so_far(), [example("cart", "tea, mug"), example("price", "12"), example("total", "0 → 14.4")], "1_2 is 12 again, and a long name tells nothing");
    assert!(v.select(2));
    assert_eq!(v.so_far(), [example("cart", "tea, mug"), example("price", "12")]);
}

#[test]
fn so_far_has_a_row_for_each_name_with_its_latest_value() {
    let stops = |edges: Json| -> CanvasView { view(serde_json::from_value(json!({ "title": "Goods", "nodes": [
        { "id": "a", "title": "goods", "value": "0" }, { "id": "b", "title": "price", "value": "12" }, { "id": "c", "title": "goods", "value": "13.5" }], "edges": edges })).unwrap()) };
    let mut v = stops(json!([{ "from": "a", "to": "b" }, { "from": "b", "to": "c" }]));
    assert!(v.so_far().is_empty(), "the first stop's own value stands beside it already");
    assert!(v.select(2));
    assert_eq!(v.so_far(), [("goods".to_owned(), "13.5".to_owned()), ("price".to_owned(), "12".to_owned())]);
    let mut notes = stops(json!([]));
    assert!(notes.select(2) && notes.so_far().is_empty(), "separate findings are not one case");
}

#[test]
fn so_far_breaks_a_value_between_its_items_and_sets_names_as_they_are_written() {
    let mut v = view(serde_json::from_value(json!({ "title": "Parse", "nodes": [
        { "id": "a", "title": "basket", "value": "{'pen-3': 20, 'book-12': 1, 'mug-7': 2}" }, { "id": "b", "title": "sku, count", "value": "'book-12', 1" }],
        "edges": [{ "from": "a", "to": "b" }] })).unwrap());
    assert!(v.select(1));
    for wide in [26, 40, 120] {
        let c = cells(&v, wide);
        // Beside the stops where there is room for a column, else under the stop.
        let pieces = if c.side.is_empty() { &stop(&c, 1).pieces } else { &c.side };
        let from = pieces.iter().position(|p| p.text == "So far").unwrap() + 1;
        let known = &pieces[from..];
        for item in ["'pen-3': 20", "'book-12': 1", "'mug-7': 2"] { assert!(known.iter().any(|p| p.text.contains(item)), "{wide}: {item} in {known:?}"); }
        assert_eq!(known.iter().find(|p| p.text == "basket").map(|p| p.face), Some(Face::Value), "{wide}");
        assert_eq!(known.iter().find(|p| p.text == "sku, count").map(|p| p.face), Some(Face::Small), "{wide}: words, unless the code has them");
    }
}

#[test]
fn only_this_line_hides_the_stops_of_the_others() {
    let mut v = view(shop());
    v.only_line();
    let c = cells(&v, 120);
    assert_eq!((v.hidden(), shown(&c), v.is_hidden(3)), (1, vec![0, 1, 2, 4, 5], true));
    assert!(c.tracks.iter().all(|t| t.lane == 0), "a line with no stop left is not drawn");
    v.show_all();
    assert!(v.select(3));
    v.only_line();
    assert_eq!((v.hidden(), shown(&cells(&v, 120))), (5, vec![3]));
}

#[test]
fn it_says_which_stop_of_how_many_and_how_many_are_hidden() {
    let mut v = view(shop());
    assert_eq!((v.counted(), v.hides()), ("Stop 6 of 6".to_owned(), None));
    v.hide();
    assert_eq!((v.counted(), v.hides()), ("Stop 5 of 6".to_owned(), Some("1 hidden".to_owned())), "a row keeps its number");
    v.show_all();
    assert_eq!(v.hides(), None);
}

/// What the key says, without the signs.
fn key(c: &Chart) -> Vec<&'static str> { c.key.iter().map(|k| k.sign.words()).collect() }

#[test]
fn the_key_names_what_the_drawing_shows_and_nothing_else() {
    let mut c = Checked::default();
    c.solid = vec![true; 7];
    let stops = ["You are here", "Stop", "Starts here", "Changes a value", "Paths part or meet", "Ends early", "Goes back"];
    let says = |c: &Checked| { let drawn = cells(&checked(shop(), c), 120); key(&drawn) };
    let all = |ways: &[&'static str]| [&stops[..], ways, &["A colour for each path", "e.g.: from the agent, not seen in a run"]].concat();
    assert_eq!(says(&c), all(&["Call found in the code"]));
    c.solid[2] = false;
    assert_eq!(says(&c), all(&["Call found in the code", "No call found"]));
    assert_eq!(key(&cells(&view(shop()), 120)), all(&["No call found"]), "none of them confirmed");
    // A way that needs no call is thin and solid, never hollow.
    c.runs = vec![false; 7];
    c.runs[2] = true;
    assert_eq!(says(&c), all(&["Call found in the code", "Runs on in the same function"]));
    let drawn = cells(&checked(shop(), &c), 120);
    assert!(drawn.tracks.iter().any(|t| t.sure == Sure::Runs) && !drawn.tracks.iter().any(|t| t.sure == Sure::Said));
    c.runs[2] = false;
    // Every sign is as the drawing has it. Stepping adds why stops recede, and then a step on the way changes nothing of the key.
    let mut v = checked(shop(), &c);
    assert!(v.step(Step::Back));
    let before = cells(&v, 120).key;
    while v.step(Step::Back) { assert_eq!(cells(&v, 120).key, before, "at {}", v.at()); }
    let mut canvas = shop();
    let total = canvas.nodes.iter_mut().find(|n| n.id == "total").unwrap();
    (total.value, total.before) = (total.after.take(), None);
    assert!(!key(&cells(&view(canvas), 120)).contains(&"Changes a value"));
}

#[test]
fn separate_findings_need_no_key_for_their_stops() {
    let mut canvas = shop();
    canvas.edges.clear();
    for n in &mut canvas.nodes { (n.value, n.before, n.after) = (None, None, None); }
    let c = cells(&view(canvas), 120);
    assert_eq!((key(&c), c.key_high), (vec![], 0.));
    assert!(c.stops.iter().all(|s| !s.mark.dot), "a place that leads nowhere is no start");
}

#[test]
fn separate_findings_are_notes_as_in_the_walkthrough() {
    let mut canvas = shop();
    canvas.edges.clear();
    let mut v = view(canvas);
    v.select(1);
    assert_eq!(v.counted(), "Note 2 of 7");
    let c = cells(&v, 120);
    let words: Vec<_> = c.key.iter().map(|k| k.text.text.as_str()).collect();
    assert!(words.contains(&"Note") && !words.contains(&"Stop"), "{words:?}");
    assert!(c.side.iter().any(|p| p.text == "Note 2"), "the side column names it so too: {:?}", c.side);
    let sheet: Vec<_> = sheet_look(&v, 120., &Sheet::cells(), &Columns).key.into_iter().map(|k| k.text.text).collect();
    assert!(sheet.iter().any(|w| w.starts_with("A note:")) && !sheet.iter().any(|w| w.contains("stop")), "Sheet too: {sheet:?}");
}

#[test]
fn every_stop_has_its_number_beside_it() {
    let mut v = view(shop());
    v.select(2);
    let c = cells(&v, 120);
    // The way back from charge names the stop it goes to by the number beside that stop.
    let number = |s: &StopBox| { let title = s.pieces.iter().find(|p| matches!(p.face, Face::Title | Face::Name | Face::EndTitle)).unwrap(); s.pieces.iter().find(|p| p.area.x < title.area.x && p.area.y <= title.area.y + title.area.h).map(|p| (p.text.clone(), p.area, title.area)) };
    let back = rows(&stop(&c, 5).pieces).into_iter().find(|r| r.contains("back to stop")).unwrap();
    assert!(back.contains("back to stop 2") && number(stop(&c, 1)).is_some_and(|n| n.0 == "2"), "{back}");
    for chart in [c, chart(&v, 1100., &Sheet::window(1.), &Pixels)] {
        for s in &chart.stops {
            let (n, at, title) = number(s).unwrap_or_else(|| panic!("stop {} has its number", s.row));
            assert_eq!(n, v.number(s.row).to_string());
            assert!(at.x > s.mark.area.x + s.mark.area.w && at.x + at.w < title.x, "between its circle and its name: {at:?} {:?} {title:?}", s.mark.area);
            assert!(s.card.is_none_or(|card| at.x + at.w <= card.x), "before the open stop's card: {at:?} {:?}", s.card);
        }
    }
}

#[test]
fn the_parts_of_the_key_stand_side_by_side_and_flow_where_the_pane_is_narrow() {
    for (sheet, wide, row) in [(Sheet::cells(), 120., 1.), (Sheet::cells(), 30., 1.), (Sheet::window(1.), 1100., 18.), (Sheet::window(1.), 340., 18.)] {
        let c = chart(&view(shop()), wide, &sheet, &Columns);
        for (a, b) in c.key.iter().zip(c.key.iter().skip(1)) {
            assert!(b.text.area.y > a.text.area.y && b.at.x == c.key[0].at.x || b.text.area.y == a.text.area.y && b.at.x > a.text.area.x + a.text.area.w, "{a:?} {b:?}");
        }
        assert!(c.key.iter().all(|k| k.text.area.x + k.text.area.w <= wide && k.text.area.y + row <= c.key_high), "{:?} in {wide}", c.key);
    }
}

#[test]
fn a_line_runs_through_a_hidden_stop_hollow_when_one_of_its_ways_is() {
    let mut c = Checked::default();
    c.solid = vec![true, false, true, false, true, true, true];
    let mut v = checked(shop(), &c);
    let main = |v: &CanvasView| cells(v, 120).tracks.iter().filter(|t| t.lane == 0).map(|t| t.sure == Sure::Confirmed).collect::<Vec<_>>();
    assert_eq!(main(&v), [true, true, false, true]);
    assert!(v.select(2));
    v.hide();
    assert_eq!((main(&v), v.at()), (vec![true, false, true], 3), "check to total by way of price");
}

#[test]
fn steps_pass_over_hidden_stops_and_the_last_one_stays() {
    let mut v = view(shop());
    assert!(v.select(4));
    v.hide();
    assert_eq!((v.at(), v.hidden(), v.stepping()), (5, 1, false));
    assert!(v.step(Step::Back) && v.at() == 3 && !v.select(4));
    for _ in 0..9 { v.hide(); }
    assert_eq!((v.hidden(), v.at(), shown(&cells(&v, 120))), (5, 0, vec![0]), "down while there is one, then up; the last stays");
}

#[test]
fn an_open_stop_shows_its_text_and_its_ends_in_full() {
    let mut v = view(shop());
    assert_eq!(said(&v, 1), ["2 check(cart)", "shop/cart.py:8–12", "empty: Nothing to pay"]);
    assert_eq!(said(&v, 5), ["6 charge(total)  e.g. 14.40   You asked here", "when paid · shop/pay.py:20–31", "declined: back to stop 2 (check(cart))"], "its text stands at the right");
    assert_eq!(stop(&cells(&v, 120), 5).controls.iter().map(|c| c.1).collect::<Vec<_>>(), ["Go to Code"]);
    assert!(v.select(1));
    v.toggle();
    v.toggle();
    assert!(v.select(0));
    assert_eq!(said(&v, 1), ["2 check(cart)", "shop/cart.py:8–12", "empty: Nothing to pay", "The order stops here.", "Refuses what cannot be sold."]);
    assert_eq!(rows(&cells(&v, 120).side), ["Stop 1", "What the customer put in."], "no So far for the first stop's own value");
    let c = cells(&v, 120);
    assert_eq!(stop(&c, 5).back.iter().map(|(_, row)| *row).collect::<Vec<_>>(), [1], "a press on the way back goes there");
    assert!(stop(&c, 1).card.is_some() && stop(&c, 2).card.is_none());
}

#[test]
fn a_value_from_a_run_says_so() {
    let mut canvas = shop();
    for id in ["total", "empty"] { canvas.nodes.iter_mut().find(|n| n.id == id).unwrap().from_run = true; }
    let mut c = Checked::default();
    c.solid = vec![true; 7];
    let key = |canvas: Canvas| key(&cells(&checked(canvas, &c), 120)).into_iter().filter(|words| words.contains(':')).collect::<Vec<_>>();
    let v = view(canvas.clone());
    assert_eq!((said(&v, 4)[0].as_str(), said(&v, 2)[0].as_str()), ("5 total  in a run: 0 → 14.4", "3 price  e.g. 12"));
    assert_eq!(v.chips("shop/cart.py").iter().map(|c| (c.row, c.from_run)).collect::<Vec<_>>(), [(0, false), (4, true)]);
    assert_eq!(key(canvas), ["e.g.: from the agent, not seen in a run", "in a run: seen when the agent ran it"]);
    assert_eq!(key(shop()), ["e.g.: from the agent, not seen in a run"]);
}

/// A line has room for a few hundred columns: the rest of a long value costs no frame anything. It still opens in full.
#[test]
fn a_long_value_is_cut_at_the_end_of_its_line() {
    let long = "é".repeat(5000);
    let mut canvas = shop();
    canvas.nodes.iter_mut().find(|n| n.id == "price").unwrap().value = Some(long.clone());
    let v = view(canvas);
    let chip = v.chips("shop/price.py").into_iter().find(|c| c.line == 3).unwrap();
    assert_eq!((chip.text.chars().count(), chip.text.ends_with("é…")), ("price = ".len() + 1001, true));
    assert!(v.told("shop/price.py", 3).unwrap().contains(&long));
}

#[test]
fn an_open_stop_lays_its_value_out() {
    let mut canvas = shop();
    let long = r#"[{"sku": "tea", "price": 4.5}, {"sku": "cup", "price": 12}]"#;
    canvas.nodes.iter_mut().find(|n| n.id == "price").unwrap().value = Some(long.into());
    let mut v = view(canvas);
    assert_eq!((v.spread(0), v.in_full(0)), (None, Some("tea, mug".into())), "a short one needs no lines");
    assert!(v.select(2));
    assert_eq!(said(&v, 2)[0], format!("3 price  e.g. {long}"), "until its lines are there");
    let lines: Vec<String> = v.spread(2).unwrap().lines().map(str::to_owned).collect();
    v.fill(Vec::new(), vec![Snippet::new(2, 1, 0..0, &lines, &[])], Vec::new());
    assert_eq!(said(&v, 2)[..6], ["3 price", "shop/price.py:3", "e.g.", "[", "{\"sku\": \"tea\", \"price\": 4.5},", "{\"sku\": \"cup\", \"price\": 12}"]);
    assert!(stop(&cells(&v, 120), 2).pieces.iter().any(|p| p.text == lines[1]), "entries stand in");
    // It stays in its pane where that is narrow, and a closed stop keeps to its row.
    let narrow = cells(&v, 30);
    assert!(stop(&narrow, 2).pieces.iter().all(|p| p.area.x + p.area.w <= 30.), "{:?}", stop(&narrow, 2).pieces);
    v.toggle();
    assert!(said(&v, 2)[0].starts_with("3 price  e.g. [{\"sku\"") && said(&v, 2).iter().all(|row| row != "["));
}

#[test]
fn a_stop_says_when_only_where_the_way_parts() {
    let v = view(shop());
    assert_eq!(said(&v, 2), ["3 price  e.g. 12", "shop/price.py:3"], "the other way only ends: the label says nothing more");
    assert_eq!(said(&v, 0), ["1 cart  e.g. tea, mug", "starts here · shop/cart.py:4"]);
    assert_eq!(said(&v, 4), ["5 total  e.g. 0 → 14.4", "passed, merged · shop/cart.py:20"]);
    let fork: Canvas = serde_json::from_value(json!({ "title": "Fork", "nodes": [{ "id": "a", "title": "a" }, { "id": "b", "title": "b" }, { "id": "c", "title": "c" }, { "id": "d", "title": "d" }],
        "edges": [{ "from": "a", "to": "b", "label": "yes" }, { "from": "a", "to": "c", "label": "no" }, { "from": "b", "to": "d", "label": "done" }, { "from": "a", "to": "d", "label": "never" }, { "from": "b", "to": "d", "label": "tired" }] })).unwrap();
    let v = view(fork);
    let told: Vec<String> = (0..4).map(|row| said(&v, row).join(" / ")).collect();
    assert!(told.contains(&"2 b / when yes".into()) && told.contains(&"3 c / when no".into()), "{told:?}");
    assert!(told.iter().any(|t| t.starts_with("4 d / ") && t.contains("when done or tired, or when never")), "a way given twice says both labels: {told:?}");
    // Every condition reads after "when", unless it says when itself; a way in without one means the stop comes whatever holds.
    let ways = |edges: Json| { let c: Canvas = serde_json::from_value(json!({ "title": "Ways", "nodes": [{ "id": "a", "title": "a" }, { "id": "b", "title": "b" }, { "id": "c", "title": "c" }], "edges": edges })).unwrap();
        said(&view(c), 2).join(" / ") };
    assert_eq!(ways(json!([{ "from": "a", "to": "b" }, { "from": "b", "to": "c", "label": "3 or fewer left" }])), "3 c / when 3 or fewer left");
    assert_eq!(ways(json!([{ "from": "a", "to": "b" }, { "from": "a", "to": "c", "label": "After the event is handled" }])), "3 c / After the event is handled");
    assert_eq!(ways(json!([{ "from": "a", "to": "b" }, { "from": "b", "to": "c", "label": "book-12" }, { "from": "a", "to": "c" }])), "3 c", "another way comes in without one");
}

#[test]
fn a_drawn_value_is_always_an_example_and_the_code_behind_a_stop_is_watched() {
    let mut c = Checked::default();
    let canvas = shop();
    c.fresh = canvas.nodes.iter().enumerate().map(|(i, n)| n.at.as_ref().map(|_| match i { 0 => Fresh::Moved { start: 9, end: 9 }, 1 => Fresh::Stale, _ => Fresh::Current })).collect();
    let m = marks(&canvas, &c);
    assert_eq!(m.stops.iter().map(|s| s.here).collect::<Vec<_>>(), [Here::Moved(9, 9), Here::Changed, Here::Nowhere, Here::Same, Here::Nowhere, Here::Same, Here::Same]);
    assert!(m.stops[5].changes && !m.stops[0].changes);
    assert_eq!((m.solid.len(), m.solid.contains(&true)), (7, false), "what was not checked is not confirmed");
    let mut v = CanvasView::new(Arc::new(canvas.clone()), lines::layout(&canvas), m.clone());
    assert_eq!((v.place(0), v.place(3)), (Some(("shop/cart.py", 9, 9)), None));
    assert_eq!(said(&v, 0)[1], "starts here · shop/cart.py:9");
    assert_eq!(said(&v, 1)[1], "shop/cart.py:13–17 · Changed since", "beside the stop above it, which moved by five lines");
    let mut gone = m;
    gone.stops[6].here = Here::Gone;
    v.redraw(Arc::new(canvas.clone()), lines::layout(&canvas), gone);
    assert_eq!((v.place(5), said(&v, 5)), (None, vec!["6 charge(total)  e.g. 14.40   You asked here".into(), "when paid · shop/pay.py:20–31 · Not found".into(), "declined: back to stop 2 (check(cart))".into()]));
}

#[test]
fn a_narrow_canvas_says_it_all_in_the_open_stops_card() {
    let mut v = view(shop());
    assert!(v.select(1));
    v.fill(vec![Snippet::new(1, 8, 8..13, &["    if not cart:".into(), "        stop()".into()], &[])], Vec::new(), Vec::new());
    let c = cells(&v, 60);
    assert!(c.side.is_empty());
    assert_eq!(rows(&stop(&c, 1).pieces), ["2 check(cart)", "shop/cart.py:8–12", "empty: Nothing to pay", "The order stops here.", "Refuses what cannot be sold.", " 8 if not cart:", " 9     stop()", "So far                    what is known at this stop", "cart tea, mug"]
        .map(|r| r.trim_start().to_owned()));
    assert!(!cells(&v, 100).side.is_empty());
    assert!(stop(&cells(&v, 100), 1).high < stop(&c, 1).high);
}

#[test]
fn a_snippet_drops_shared_indentation_and_hides_nothing() {
    use lenz_content::highlight::Capture;
    let s = Snippet::new(0, 7, 8..9, &["\tif x:".into(), String::new(), "\t\ty\u{202e}z".into()], &[vec![(1..3, Capture::Keyword)], vec![], vec![(2..3, Capture::Variable)]]);
    assert_eq!(s.lines, ["if x:", "", "    y\u{fffd}z"]);
    assert_eq!(s.spans, [vec![(0..2, Capture::Keyword)], vec![], vec![(4..5, Capture::Variable)]]);
}

#[test]
fn a_redraw_keeps_what_the_user_did_by_id() {
    let chain = |ids: &[&str]| -> Canvas {
        let ways: Vec<_> = ids.windows(2).map(|w| json!({ "from": w[0], "to": w[1] })).collect();
        serde_json::from_value(json!({ "title": "Chain", "nodes": ids.iter().map(|id| json!({ "id": id, "title": id })).collect::<Vec<_>>(), "edges": ways })).unwrap()
    };
    let mut v = view(chain(&["a", "b", "c", "d", "e"]));
    v.toggle();
    v.toggle();
    for row in [2, 1] { assert!(v.select(row)); if row == 2 { v.toggle(); v.toggle(); } else { v.hide(); } }
    assert!(v.step(Step::Last));
    assert_eq!((open(&v), v.hidden(), v.at()), (vec![0, 2, 4], 1, 4));
    let before = v.generation();
    let next = chain(&["new", "b", "c", "a"]);
    v.redraw(Arc::new(next.clone()), lines::layout(&next), marks(&next, &Checked::default()));
    assert_eq!((open(&v), v.is_hidden(1), v.at(), v.stepping()), (vec![2, 3], true, 2, true), "a and c stay open, b hidden; e is gone and d, so c is the nearest");
    assert!(v.generation() > before && v.snippets().is_empty());
    // What is left may all have been hidden.
    let last = chain(&["b"]);
    v.redraw(Arc::new(last.clone()), lines::layout(&last), marks(&last, &Checked::default()));
    assert_eq!((v.at(), v.hidden(), shown(&cells(&v, 80))), (0, 0, vec![0]));
    v.redraw(Arc::new(Canvas::default()), Default::default(), Default::default());
    assert_eq!((v.at(), v.rows()), (0, 0));
}

/// An order's total is split: `tax` goes, `Cart#price` is new, `Cart#add` changes and from then on can fail.
pub(super) fn split() -> Drawn {
    let canvas = serde_json::from_value(json!({ "title": "Split Cart#add", "asked": "add", "states": [{ "id": "now", "label": "Now" }, { "id": "after", "label": "After" }], "nodes": [
        { "id": "create", "title": "Orders#create", "at": { "file": "orders.rb", "lines": [1, 1] }, "text": "Where an order starts." },
        { "id": "tax", "title": "tax", "kind": "data", "at": { "file": "cart.rb", "lines": [2, 2] }, "states": ["now"] },
        { "id": "add", "title": "Cart#add", "at": { "file": "cart.rb", "lines": [1, 3] }, "in": { "after": { "code": { "language": "ruby", "text": "price(qty)" } } } },
        { "id": "full", "kind": "note", "title": "The cart is full", "states": ["after"] },
        { "id": "price", "title": "Cart#price", "states": ["after"], "code": { "language": "ruby", "text": "count * 2" } }],
        "edges": [{ "from": "create", "to": "tax" }, { "from": "tax", "to": "add" }, { "from": "create", "to": "add", "states": ["after"] }, { "from": "add", "to": "full", "label": "too many", "states": ["after"] }, { "from": "add", "to": "price" }] })).unwrap();
    let (_d, code) = crate::agent::tests::project(&[("cart.rb", "def add\n  tax\nend\n"), ("orders.rb", "create\n")]);
    Drawn::take(lenz_agent::canvas::Drawing { id: "split".into(), canvas }, &code, &code).unwrap()
}

#[test]
fn a_stop_says_what_becomes_of_it() {
    let mut d = split();
    let told = |v: &CanvasView, sheet: &Sheet, wide: f32| chart(v, wide, sheet, &Columns).stops.iter().map(|s| {
        let tags: Vec<_> = s.pieces.iter().filter(|p| p.face == Face::Tag && p.tone == Tone::Ink).collect();
        let plates: Vec<_> = s.plates.iter().filter(|p| p.1 == Plate::Tag).map(|p| p.0).collect();
        assert!(tags.len() == plates.len() && tags.iter().zip(&plates).all(|(t, p)| p.x <= t.area.x && p.x + p.w >= t.area.x + t.area.w), "each on its plate: {tags:?} on {plates:?} in {wide}");
        assert!(s.pieces.iter().all(|p| p.area.x + p.area.w <= wide), "in its pane: {:?}", s.pieces);
        (v.node(s.row).unwrap().id.clone(), tags.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join("|"))
    }).collect::<Vec<_>>();
    let is = |all: &[(&str, &str)]| all.iter().map(|(id, tag)| ((*id).to_owned(), (*tag).to_owned())).collect::<Vec<_>>();
    for after in [false, true] {
        if after { assert!(d.show(1)); }
        for (sheet, wide) in [(Sheet::cells(), 120.), (Sheet::cells(), 26.), (Sheet::window(1.), 900.)] {
            assert_eq!(told(&d.view, &sheet, wide), if after { is(&[("create", ""), ("add", "Changes"), ("price", "New")]) } else { is(&[("create", ""), ("tax", "Goes away"), ("add", "")]) });
        }
    }
    assert_eq!(said(&d.view, 1)[0], "2 Cart#add   Changes    You asked here");
    assert!(said(&d.view, 1).contains(&"too many: The cart is full · New".to_owned()), "{:?}", said(&d.view, 1));
    assert!(said(&view(shop()), 0).iter().all(|row| !row.contains("New") && !row.contains("Changes")), "nothing of it without states");
}

#[test]
fn a_planned_way_is_neither_confirmed_nor_told_as_fact() {
    let runs = "Runs on in the same function";
    let key = |c: &Chart| key(c).into_iter().filter(|w| ["Call found in the code", runs, "No call found", "Planned"].contains(w)).collect::<Vec<_>>();
    let sure = |c: &Chart| c.tracks.iter().map(|t| t.sure).collect::<Vec<_>>();
    let (says, planned) = ("No call found", "Planned");
    let mut d = split();
    let now = cells(&d.view, 120);
    assert_eq!((sure(&now), key(&now)), (vec![Sure::Said, Sure::Runs], vec![runs, says]), "the way back to the function that called needs no call");
    assert!(d.show(1));
    let after = cells(&d.view, 120);
    assert_eq!((sure(&after), key(&after)), (vec![Sure::Planned; 2], vec![planned]), "add to price is there only once price is");
    // Through a hidden stop a line is as sure as the least sure of its ways.
    let mut c = Checked::default();
    c.solid = vec![true; 7];
    let mut m = marks(&shop(), &c);
    m.planned[2] = true;
    m.solid[2] = false;
    let canvas = shop();
    let mut v = CanvasView::new(Arc::new(canvas.clone()), lines::layout(&canvas), m);
    let main = |v: &CanvasView| cells(v, 120).tracks.iter().filter(|t| t.lane == 0).map(|t| t.sure).collect::<Vec<_>>();
    assert_eq!(main(&v), [Sure::Confirmed, Sure::Planned, Sure::Confirmed, Sure::Confirmed]);
    assert!(v.select(2));
    v.hide();
    assert_eq!(main(&v), [Sure::Confirmed, Sure::Planned, Sure::Confirmed]);
}

#[test]
fn a_changed_stop_shows_its_lines_and_then_the_new_ones() {
    let mut d = split();
    assert!(d.show(1));
    let fill = |v: &mut CanvasView| v.fill(vec![Snippet::new(1, 1, 1..4, &["def add".into(), "  tax".into(), "end".into()], &[]), Snippet { drawn: true, ..Snippet::new(1, 1, 0..0, &["price(qty)".into()], &[]) },
        Snippet { drawn: true, ..Snippet::new(2, 1, 0..0, &["count * 2".into()], &[]) }], Vec::new(), Vec::new());
    d.view.expand_all();
    fill(&mut d.view);
    let rows = |v: &CanvasView, row: usize| said(v, row).into_iter().skip_while(|r| !r.starts_with(['1', 'N'])).collect::<Vec<_>>();
    assert_eq!(rows(&d.view, 1), ["1 def add", "2   tax", "3 end", "Not written yet", "1 price(qty)"]);
    assert_eq!(rows(&d.view, 2), ["Not written yet", "1 count * 2"]);
    // Once its lines read differently the plan may be what they say.
    let (_d, code) = crate::agent::tests::project(&[("cart.rb", "def add\n  price(qty)\nend\n"), ("orders.rb", "create\n")]);
    assert!(d.check(&|file| file == "cart.rb", &code));
    d.view.expand_all();
    d.view.expand_all();
    fill(&mut d.view);
    assert_eq!(rows(&d.view, 1)[3], "Planned");
    assert_eq!(rows(&d.view, 2)[0], "Not written yet");
}
