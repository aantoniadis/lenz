//! Sheet: the same canvas read from the top, its code beside the agent's notes. The order of "How an order is paid", with
//! cart and check in one declaration: cart, check, price, rate (data, in no file), total, charge (twelve lines).
use std::sync::Arc;

use lenz_agent::canvas::{Canvas, Checked};
use serde_json::json;

use super::super::chart::{Area, Chart, Columns, Face, Measure, Piece, Plate, Sheet, Sign, StopBox, Sure, Tone, sheet_look};
use super::super::{CanvasView, Snippet, Step, lines, marks};
use super::chart::Pixels;
use super::view::shop;

const CART: &str = "class Shop:
    def checkout(self, cart):
        \"\"\"Pay for what is in the cart.\"\"\"
        items = cart.items
        if not items:
            return None
        for item in items:
            if not item.sold:
                raise Refused(item)
            item.reserve()
            log(item)
        price = self.price(items)
        rate = self.rate()
        total = price * (1 + rate)
        return total
";

/// shop() with cart and check in `checkout`, and the ways price → total and total → charge found in the code.
fn paper() -> Canvas {
    let mut c = shop();
    for node in c.nodes.iter_mut().filter(|n| n.id == "cart" || n.id == "check") { node.at.as_mut().unwrap().name = Some("checkout".into()); }
    c.nodes.iter_mut().find(|n| n.id == "total").unwrap().at.as_mut().unwrap().lines = [14, 14];
    c
}

fn view_of(canvas: Canvas) -> CanvasView {
    let mut found = Checked::default();
    found.solid = vec![false, false, false, true, false, true, false];
    let (layout, marks) = (lines::layout(&canvas), marks(&canvas, &found));
    CanvasView::new(Arc::new(canvas), layout, marks)
}

fn row(v: &CanvasView, id: &str) -> usize { (0..v.rows()).find(|row| v.node(*row).is_some_and(|n| n.id == id)).unwrap() }

/// Every stop in a file gets the lines Lines shows when it is open.
fn filled(mut v: CanvasView) -> CanvasView {
    let file = |name: &str| -> Vec<String> {
        match name { "shop/cart.py" => CART.lines().map(str::to_owned).collect(), _ => (1..=40).map(|n| format!("    line_{n} = step({n})")).collect() }
    };
    let snippets = (0..v.rows()).filter_map(|row| {
        let (name, start, end) = v.place(row)?;
        let (first, last) = if start >= end { (start.saturating_sub(2).max(1), start + 2) } else { (start, end.min(start + 8)) };
        let lines = file(name);
        let lines: Vec<String> = lines.get(first as usize - 1..(last as usize).min(lines.len())).unwrap().to_vec();
        Some(Snippet::new(row, first, start..end + 1, &lines, &[]))
    }).collect();
    v.fill(snippets, Vec::new(), Vec::new());
    v
}

fn paid() -> CanvasView { filled(view_of(paper())) }

/// Two stops of `checkout` whose lines follow each other: a range, then the lines after it, where the user is.
fn twin(words: &str) -> CanvasView {
    filled(view_of(serde_json::from_value(json!({ "title": "Checkout", "asked": "check", "nodes": [
        { "id": "start", "title": "items", "at": { "file": "shop/cart.py", "lines": [2, 8], "name": "checkout" }, "text": words },
        { "id": "check", "title": "check(items)", "at": { "file": "shop/cart.py", "lines": [9, 12], "name": "checkout" }, "text": "Refuses what cannot be sold." }],
        "edges": [{ "from": "start", "to": "check" }] })).unwrap()))
}

fn sheet(v: &CanvasView, wide: f32, m: &dyn Measure) -> Chart { sheet_look(v, wide, &if m.width(Face::Code, "x") == 1. { Sheet::cells() } else { Sheet::window(1.) }, m) }

fn stop(c: &Chart, row: usize) -> &StopBox { c.stops.iter().find(|s| s.row == row).unwrap_or_else(|| panic!("no stop {row}")) }

/// Pieces as rows of text, each as its pieces say it: those with the same middle that follow each other, so the code and a
/// note beside it are two rows.
fn rows(pieces: &[Piece]) -> Vec<String> {
    let mut pieces: Vec<_> = pieces.iter().collect();
    pieces.sort_by(|a, b| (a.area.y, a.area.x).partial_cmp(&(b.area.y, b.area.x)).unwrap());
    let mut out: Vec<(f32, f32, String)> = vec![];
    for p in pieces {
        let middle = p.area.y + p.area.h / 2.;
        match out.iter_mut().rev().take(4).find(|(m, end, _)| (*m - middle).abs() < p.area.h / 2. && p.area.x >= *end - 0.01 && p.area.x - *end < 24.) {
            Some((_, end, row)) => { row.push_str(&p.text); *end = p.area.x + p.area.w; }
            None => out.push((middle, p.area.x + p.area.w, p.text.clone())),
        }
    }
    out.into_iter().map(|(.., row)| row.trim().to_owned()).collect()
}
/// What a stop says, its wrapped rows joined.
fn says(c: &Chart, row: usize) -> String { said(c, row).join(" ") }
fn said(c: &Chart, row: usize) -> Vec<String> { rows(&stop(c, row).pieces) }
fn all(c: &Chart) -> Vec<String> { c.stops.iter().flat_map(|s| rows(&s.pieces)).collect() }

/// The top of the code piece of line `n`, by its number.
fn line_top(stop: &StopBox, n: u32) -> f32 { stop.pieces.iter().find(|p| p.tone == Tone::Number && p.text == n.to_string()).unwrap_or_else(|| panic!("no line {n}")).area.y }
fn title_top(v: &CanvasView, stop: &StopBox) -> f32 { stop.pieces.iter().find(|p| p.text == v.title(stop.row) && p.face != Face::Code).expect("its title").area.y }

#[test]
fn sheet_notes_stand_beside_their_lines() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    for id in ["cart", "check", "price", "total", "charge"] {
        let (stop, start) = (stop(&c, row(&v, id)), v.place(row(&v, id)).unwrap().1);
        assert_eq!(title_top(&v, stop), line_top(stop, start), "{id}: its note starts beside its first line");
    }
    let narrow = sheet(&v, 640., &Pixels);
    for id in ["cart", "check", "charge"] {
        let (stop, start) = (stop(&narrow, row(&v, id)), v.place(row(&v, id)).unwrap().1);
        assert!(title_top(&v, stop) > line_top(stop, start), "{id}: narrow, its note comes under its code");
    }
}

#[test]
fn sheet_has_no_blank_lines_in_code() {
    let v = paid();
    for (wide, m) in [(1060., &Pixels as &dyn Measure), (640., &Pixels), (140., &Columns), (80., &Columns)] {
        let c = sheet(&v, wide, m);
        let (code, row) = if wide > 200. { (6., 20.) } else { (0., 1.) };
        assert!(!c.boxes.is_empty() && c.stops.iter().all(|s| s.plates.iter().all(|p| p.1 != Plate::Code)), "{wide}: the code's boxes are the page's");
        for a in &c.boxes {
            let mut ys: Vec<f32> = c.stops.iter().flat_map(|s| &s.pieces).filter(|p| p.face == Face::Code && p.area.y >= a.y && p.area.y < a.y + a.h && p.area.x >= a.x && p.area.x < a.x + a.w).map(|p| p.area.y).collect();
            ys.sort_by(f32::total_cmp);
            ys.dedup();
            assert!(ys.windows(2).all(|w| w[1] - w[0] == row), "{wide}: rows follow each other in a box: {ys:?}");
            assert_eq!(a.h, ys.len() as f32 * row + 2. * code, "{wide}: a box is as high as its rows");
        }
    }
}

#[test]
fn sheet_figures_share_a_function() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    let named: Vec<&Piece> = c.stops.iter().flat_map(|s| &s.pieces).filter(|p| p.face == Face::Name && p.text == "checkout").collect();
    assert_eq!(named.len(), 1, "cart and check are one figure");
    assert!(said(&c, row(&v, "cart")).iter().any(|r| r.contains("checkout") && r.contains("shop/cart.py")), "its name and its file");
    assert!(!said(&c, row(&v, "check")).iter().any(|r| r.contains("shop/cart.py")), "the second stop has no head of its own");
}

#[test]
fn sheet_figure_keeps_indentation() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    let indent = |text: &str| { let p = c.stops.iter().flat_map(|s| &s.pieces).find(|p| p.face == Face::Code && p.text.trim() == text).unwrap_or_else(|| panic!("no {text}")); p.text.len() - p.text.trim_start().len() };
    assert_eq!(indent("if not item.sold:"), indent("items = cart.items") + 4, "check's lines stand as deep as in the file");
}

#[test]
fn sheet_long_range_says_the_rest() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    assert!(said(&c, row(&v, "charge")).iter().any(|r| r == "and 3 more lines"), "{:?}", said(&c, row(&v, "charge")));
}

#[test]
fn sheet_fact_line() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    assert_eq!(said(&c, 0).first().map(String::as_str), Some("6 stops in 3 files. You asked about 6 charge(total). Lenz finds 2 of the 6 ways in the code."));
}

#[test]
fn sheet_ways_between_figures() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    let track = |sure: Sure| c.tracks.iter().filter(|t| t.sure == sure).count();
    assert_eq!((track(Sure::Confirmed), track(Sure::Said)), (1, 2), "total → charge is found; check → price and rate → total are not");
    assert!(said(&c, row(&v, "total")).iter().any(|r| r.contains("paid")), "the found way's words");
    assert!(said(&c, row(&v, "check")).iter().any(|r| r.contains("has items")));
    let key: Vec<Sign> = c.key.iter().map(|k| k.sign).collect();
    assert!(key.contains(&Sign::Track(Sure::Said)) && key.contains(&Sign::Track(Sure::Confirmed)), "{key:?}");
}

#[test]
fn sheet_also_rows_go_to_their_stop() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    let price = stop(&c, row(&v, "price"));
    assert!(says(&c, row(&v, "price")).contains("Also passed to 5 total"), "{}", says(&c, row(&v, "price")));
    assert!(price.back.iter().any(|b| b.1 == row(&v, "total")), "a press goes there");
    assert!(says(&c, row(&v, "cart")).contains("Also goes to 2 check(cart) (not confirmed)"), "{}", says(&c, row(&v, "cart")));
    let charge = stop(&c, row(&v, "charge"));
    assert!(says(&c, row(&v, "charge")).contains("back to stop 2 (check(cart))"), "a way back as Lines tells it: {}", says(&c, row(&v, "charge")));
    assert!(charge.back.iter().any(|b| b.1 == row(&v, "check")));
}

#[test]
fn sheet_key_explains_what_shows() {
    let v = paid();
    let c = sheet(&v, 1060., &Pixels);
    let words: Vec<&str> = c.key.iter().map(|k| k.text.text.as_str()).collect();
    assert_eq!(c.key.first().map(|k| k.sign), Some(Sign::Number));
    assert!(words.contains(&"A stop: the same number on its code and its note"), "{words:?}");
    assert!(words.iter().any(|w| w.starts_with("Data: a table, file or service")), "rate is data: {words:?}");
    assert!(words.contains(&"e.g.: from the agent, not seen in a run"));
    assert!(!words.iter().any(|w| w.starts_with("Changed since")), "nothing changed");
}

#[test]
fn sheet_values_are_whole_and_nothing_past_the_width() {
    let mut canvas = paper();
    canvas.nodes.iter_mut().find(|n| n.id == "cart").unwrap().value = Some(format!("tea, {}", "mug and cup, ".repeat(25)));
    let mut v = view_of(canvas);
    let long = format!("        items = [{}]", "item, ".repeat(33));
    let mut snippets = filled(view_of(paper())).snippets().to_vec();
    snippets[0] = Snippet::new(snippets[0].row, 2, 4..5, &["    def checkout(self, cart):".into(), "        x = 1".into(), long.clone()], &[]);
    v.fill(snippets, Vec::new(), Vec::new());
    for (wide, m) in [(40., &Columns as &dyn Measure), (320., &Pixels), (1060., &Pixels)] {
        let c = sheet(&v, wide, m);
        let cut: Vec<&str> = c.stops.iter().flat_map(|s| &s.pieces).chain(c.key.iter().map(|k| &k.text)).map(|p| p.text.as_str()).filter(|t| t.contains('…')).collect();
        assert!(cut.is_empty(), "{wide}: nothing is cut: {cut:?}");
        let areas = c.stops.iter().flat_map(|s| s.pieces.iter().map(|p| p.area).chain(s.plates.iter().map(|p| p.0))).chain(c.key.iter().map(|k| k.text.area)).chain(c.boxes.iter().copied());
        for a in areas { assert!(a.x >= 0. && a.x + a.w <= wide + 0.01, "{wide}: {a:?} runs over"); }
        let cart: String = rows(&stop(&c, row(&v, "cart")).pieces).concat();
        assert_eq!(cart.matches("mug").count(), 25, "{wide}: the value is whole");
    }
}

#[test]
fn sheet_without_code_yet() {
    let v = view_of(paper());
    let c = sheet(&v, 1060., &Pixels);
    assert!(c.boxes.is_empty() && c.stops.iter().all(|s| s.plates.iter().all(|p| p.1 != Plate::Code)), "no empty boxes");
    for s in &c.stops { title_top(&v, s); }
    assert_ne!(c, sheet(&paid(), 1060., &Pixels), "the code comes in");
}

#[test]
fn sheet_skips_hidden_stops() {
    let mut v = paid();
    let price = row(&v, "price");
    assert!(v.select(price));
    v.hide();
    let c = sheet(&v, 1060., &Pixels);
    assert!(c.stops.iter().all(|s| s.row != price));
    assert_eq!(c.tracks.len(), 2, "rate → total and total → charge; nothing goes to price");
    assert!(!all(&c).iter().any(|r| r.contains(" 3 price")), "no way leads to it: {:?}", all(&c));
}

#[test]
fn sheet_empty_and_one_stop() {
    let none = sheet(&view_of(Canvas::default()), 80., &Columns);
    assert!(none.sheet && none.stops.is_empty());
    let one: Canvas = serde_json::from_value(json!({ "title": "One", "nodes": [{ "id": "a", "title": "a", "at": { "file": "a.py", "lines": [3, 3] } }] })).unwrap();
    let c = sheet(&filled(view_of(one)), 80., &Columns);
    assert_eq!((c.stops.len(), c.tracks.len()), (1, 0));
}

#[test]
fn sheet_marks_where_you_are() {
    let mut v = paid();
    let (charge, cart) = (row(&v, "charge"), row(&v, "cart"));
    assert_eq!(v.at(), charge);
    let c = sheet(&v, 1060., &Pixels);
    let number = |s: &StopBox, n: &str| s.pieces.iter().filter(|p| p.face == Face::Tag && p.text == n).map(|p| p.tone).collect::<Vec<_>>();
    let on = |s: &StopBox, p: &Piece, plate: Plate| s.plates.iter().any(|(a, k)| *k == plate && a.x <= p.area.x && p.area.x + p.area.w <= a.x + a.w + 0.01 && a.y <= p.area.y);
    let here = stop(&c, charge);
    assert_eq!(number(here, "6"), [Tone::Ground, Tone::Ground], "filled, beside its code and before its note");
    assert!(here.pieces.iter().filter(|p| p.text == "6").all(|p| on(here, p, Plate::Asked)));
    assert!(here.controls.iter().any(|c| c.1 == "Go to Code"));
    let other = stop(&c, cart);
    assert_eq!(number(other, "1"), [Tone::Ink, Tone::Ink], "hollow");
    assert!(other.controls.is_empty());
    assert!(v.step(Step::First));
    assert_eq!(number(stop(&sheet(&v, 1060., &Pixels), cart), "1"), [Tone::Ground, Tone::Ground]);
}


#[test]
fn sheet_keeps_a_function_in_one_box_while_its_notes_fit() {
    for (wide, m) in [(1060., &Pixels as &dyn Measure), (170., &Columns)] {
        let lines = |c: &Chart| -> Vec<Area> { c.stops.iter().flat_map(|s| &s.pieces).filter(|p| p.face == Face::Code && p.tone == Tone::Number).map(|p| p.area).collect() };
        let holding = |c: &Chart, a: &Area| c.boxes.iter().position(|b| b.y <= a.y && a.y + a.h <= b.y + b.h);
        let c = sheet(&twin("Takes the items."), wide, m);
        let boxes: Vec<_> = lines(&c).iter().map(|a| holding(&c, a)).collect();
        assert!(boxes.len() == 11 && boxes.iter().all(|b| *b == Some(0)) && c.boxes.len() == 1, "{wide}: lines 2 to 12 in one box: {boxes:?} {:?}", c.boxes);
        assert!(stop(&c, 0).top + stop(&c, 0).high <= line_top(stop(&c, 1), 9) + 0.01, "{wide}: each stop has its own lines");
        // A note longer than its code ends the box there; the code goes on under it.
        let c = sheet(&twin(&"Takes the items, one by one. ".repeat(12)), wide, m);
        assert_eq!(c.boxes.len(), 2, "{wide}: {:?}", c.boxes);
        assert!(stop(&c, 0).pieces.iter().all(|p| p.area.y + p.area.h <= line_top(stop(&c, 1), 9)), "{wide}: the code goes on under the note");
    }
    // Lines that do not follow each other stay apart, and narrow each note is under its code.
    let v = paid();
    for c in [sheet(&v, 1060., &Pixels), sheet(&v, 640., &Pixels)] {
        let (cart, check) = (stop(&c, row(&v, "cart")), stop(&c, row(&v, "check")));
        let top = |s: &StopBox, n: u32| c.boxes.iter().position(|b| b.y <= line_top(s, n) && line_top(s, n) < b.y + b.h);
        assert_ne!(top(cart, 4), top(check, 8));
    }
    let narrow = sheet(&twin("Takes the items."), 640., &Pixels);
    assert_eq!(narrow.boxes.len(), 2);
}

#[test]
fn sheet_steps_move_nothing() {
    for (wide, m) in [(1060., &Pixels as &dyn Measure), (170., &Columns), (900., &Pixels), (640., &Pixels), (80., &Columns), (40., &Columns)] {
        let mut v = paid();
        v.step(Step::First);
        let mut seen = None;
        loop {
            let c = sheet(&v, wide, m);
            let bands: Vec<(usize, f32, f32)> = c.stops.iter().map(|s| (s.row, s.top, s.high)).collect();
            if let Some(before) = &seen { assert_eq!(before, &(bands.clone(), c.boxes.clone()), "{wide}: a step to {} moves nothing", v.at()); }
            // Go to Code stands at the right of the first row of the note of the stop the user is on.
            let here = stop(&c, v.at());
            if let Some(go) = here.controls.iter().find(|c| c.1 == "Go to Code").map(|c| c.2) {
                let title = here.pieces.iter().find(|p| p.text == v.title(here.row) && p.face != Face::Code).expect("its title").area;
                let middle = |a: Area| a.y + a.h / 2.;
                assert!((middle(go) - middle(title)).abs() <= 1. && title.x + title.w < go.x && go.x + go.w <= c.text[1] + 0.01, "{wide}: {go:?} beside {title:?}");
                // Its whole label and icon: Sheet::window's icon and padding, or a cell each side.
                let cells = m.width(Face::Code, "x") == 1.;
                assert!(go.w >= m.width(Face::Button, "Go to Code") + if cells { 2. } else { 43. } && go.w == go.w.round() || !cells, "{wide}: {go:?} holds its label");
            }
            seen = Some((bands, c.boxes.clone()));
            if !v.step(Step::Next) { break; }
        }
    }
}

#[test]
fn sheet_stays_on_its_page_in_a_wide_pane() {
    let mut canvas = paper();
    canvas.nodes.iter_mut().find(|n| n.id == "rate").unwrap().text = Some("From the tax table of the country the order ships to. ".repeat(8));
    canvas.edges.iter_mut().find(|e| e.from == "check" && e.to == "price").unwrap().label = Some("has items that can be sold, ".repeat(9));
    let mut v = view_of(canvas);
    let snippets = filled(view_of(paper())).snippets().to_vec();
    v.fill(snippets, Vec::new(), Vec::new());
    for (wide, m) in [(1400., &Pixels as &dyn Measure), (2400., &Pixels), (80., &Columns), (200., &Columns)] {
        let c = sheet(&v, wide, m);
        let right = c.page.map_or(wide, |p| p.x + p.w);
        let areas = c.stops.iter().flat_map(|s| s.pieces.iter().map(|p| p.area).chain(s.plates.iter().map(|p| p.0)).chain(s.controls.iter().map(|c| c.2))).chain(c.boxes.iter().copied());
        for a in areas { assert!(a.x + a.w <= right + 0.01 && a.x + a.w <= wide + 0.01, "{wide}: {a:?} past the page's end {right}"); }
    }
}

#[test]
fn sheet_puts_a_planned_stops_code_under_its_note() {
    let mut v = view_of(paper());
    let rate = row(&v, "rate");
    let mut snippets = filled(view_of(paper())).snippets().to_vec();
    snippets.push(Snippet { drawn: true, ..Snippet::new(rate, 1, 0..0, &["rate = table[country]".into()], &[]) });
    v.fill(snippets, Vec::new(), Vec::new());
    for (wide, m) in [(1060., &Pixels as &dyn Measure), (640., &Pixels), (80., &Columns)] {
        let c = sheet(&v, wide, m);
        let s = stop(&c, rate);
        let code = s.pieces.iter().find(|p| p.face == Face::Code && p.text.contains("table[country]")).expect("its code").area;
        assert!(title_top(&v, s) < code.y, "{wide}: the code comes under the stop's name");
        let planned = s.pieces.iter().find(|p| p.text == "Not written yet").expect("its label").area;
        assert!(title_top(&v, s) < planned.y && planned.y < code.y, "{wide}");
    }
}

#[test]
fn sheet_keeps_one_box_beside_a_value_in_full() {
    let mut v = filled(view_of(serde_json::from_value(json!({ "title": "Checkout", "nodes": [
        { "id": "start", "title": "items", "at": { "file": "shop/pay.py", "lines": [2, 10], "name": "pay" } },
        { "id": "check", "title": "check(items)", "at": { "file": "shop/pay.py", "lines": [11, 14], "name": "pay" } }] })).unwrap()));
    let lines: Vec<String> = ["[\"tea\",", " \"mug\"]"].map(str::to_owned).to_vec();
    let snippets = v.snippets().to_vec();
    v.fill(snippets, vec![Snippet::new(0, 1, 0..0, &lines, &[])], Vec::new());
    let c = sheet(&v, 1060., &Pixels);
    assert!(stop(&c, 0).pieces.iter().any(|p| p.text.contains("tea")), "the value shows in full");
    let code = |a: &Area| a.x < 100.;
    assert_eq!(c.boxes.iter().filter(|a| code(a)).count(), 1, "one box of code: {:?}", c.boxes);
    for (a, b) in c.boxes.iter().zip(c.boxes.iter().skip(1)) { assert!(a.x != b.x || a.y + a.h <= b.y, "{a:?} and {b:?} overlap"); }
}
