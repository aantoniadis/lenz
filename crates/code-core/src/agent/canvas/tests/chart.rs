//! The chart of any canvas, in columns and in pixels: nothing is lost, overlaps or runs over.
use std::ops::Range;
use std::sync::Arc;

use lenz_agent::canvas::{Canvas, Checked, Kind};
use lenz_content::wrap::width;
use serde_json::Value;

use super::super::chart::{Area, Chart, Columns, Face, Measure, Piece, Plate, Sheet, Tone, chart};
use super::super::{CanvasView, Drawn, Snippet, lines, marks, visible};
use super::{STEPS, document};

/// A window whose every column is 7.5 wide.
pub(super) struct Pixels;
impl Measure for Pixels {
    fn width(&self, _: Face, text: &str) -> f32 { width(text) as f32 * 7.5 }
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<Range<usize>> { Columns.wrap(face, text, (room / 7.5).floor()) }
}

/// The same window with its letters twice as large.
pub(super) struct Wide;
impl Measure for Wide {
    fn width(&self, face: Face, text: &str) -> f32 { 2. * Pixels.width(face, text) }
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<Range<usize>> { Pixels.wrap(face, text, room / 2.) }
}

/// What a reader sees of `text`, without the spaces that a wrapped row may lose.
pub(super) fn bare(text: &str) -> String { visible(text).chars().filter(|c| !c.is_whitespace()).collect() }
pub(super) fn glued(pieces: &[Piece]) -> String { pieces.iter().map(|p| bare(&p.text)).collect() }
pub(super) fn over(a: &Area, b: &Area) -> bool { a.x + 0.01 < b.x + b.w && b.x + 0.01 < a.x + a.w && a.y + 0.01 < b.y + b.h && b.y + 0.01 < a.y + a.h }

fn sound(v: &CanvasView, canvas: &Canvas, wide: f32, sheet: &Sheet, m: &dyn Measure, name: &str) -> Chart {
    let c = chart(v, wide, sheet, m);
    let mut floor = 0.;
    for (n, stop) in c.stops.iter().enumerate() {
        assert_eq!(stop.row, n, "{name}");
        assert!(stop.top >= floor, "{name}: stop {n} starts above the end of the one before");
        floor = stop.top + stop.high;
        for (k, p) in stop.pieces.iter().enumerate() {
            let a = p.area;
            assert!(a.x >= 0. && a.x + a.w <= wide + 0.01, "{name}: {p:?} is wider than {wide}");
            assert!(a.y + 0.01 >= stop.top && a.y + a.h <= floor + 0.01, "{name}: {p:?} leaves its stop, {} to {floor}", stop.top);
            assert!((m.width(p.face, &p.text) - a.w).abs() < 0.01 && !p.text.is_empty(), "{name}: {p:?}");
            assert_eq!(visible(&p.text), p.text, "{name}");
            if let Some(other) = stop.pieces[..k].iter().find(|o| over(&o.area, &a)) { panic!("{name}: {p:?} lies on {other:?}"); }
        }
        assert!(stop.mark.area.x + stop.mark.area.w <= stop.pieces.iter().map(|p| p.area.x).fold(f32::MAX, f32::min), "{name}: the marks stand left of the text");
        let node = &canvas.nodes[v.order()[n]];
        let said = glued(&stop.pieces);
        assert!(said.contains(&bare(node.title.as_deref().unwrap())), "{name}: the title of {n} in {said}");
        if v.is_open(n) {
            for text in node.value.iter() { assert!(said.contains(&bare(text)), "{name}: {text:?} of {n} in {said}"); }
            let beside = glued(&c.side);
            for text in node.text.iter().map(|text| text.replace('`', "")) { let text = text.as_str(); assert!(said.contains(&bare(text)) || n == v.at() && beside.contains(&bare(text)), "{name}: {text:?} of {n} in {said}"); }
        }
    }
    assert!(c.high + 0.01 >= floor, "{name}");
    for (k, p) in c.side.iter().enumerate() { assert!(!c.side[..k].iter().any(|o| over(&o.area, &p.area)), "{name}: {p:?} lies on another at the side"); }
    for p in &c.side { assert!(p.area.x >= 0. && p.area.x + p.area.w <= wide + 0.01, "{name}: {p:?} at the side"); }
    let centre = |row: usize| { let a = c.stops[row].mark.area; a.y + a.h / 2. };
    for way in v.ways() {
        let reaches = |row: usize, x: f32| { let a = c.stops[row].mark.area; a.x <= x && x <= a.x + a.w };
        assert!(c.tracks.iter().any(|t| (t.top - centre(way.from)).abs() < 0.01 && (t.end - centre(way.to)).abs() < 0.01 && reaches(way.from, t.x) && reaches(way.to, t.x)), "{name}: {way:?} reaches both its stops");
    }
    assert_eq!(c, chart(v, wide, sheet, m), "{name}: the same view gives the same chart");
    c
}

fn view(canvas: &Canvas, open: bool) -> CanvasView {
    let mut v = CanvasView::new(Arc::new(canvas.clone()), lines::layout(canvas), marks(canvas, &Checked::default()));
    if open {
        let at = v.at();
        for row in 0..v.rows() { v.select(row); v.toggle(); v.toggle(); }
        v.select(at);
        v.fill((0..v.rows()).map(|row| Snippet::new(row, 98, 99..100, &["fn a() {".into(), "\tlet long = \"a line that is longer than any narrow pane could hold\";".into(), "}".into()], &[])).collect(), Vec::new(), Vec::new());
    }
    v
}

#[test]
fn nothing_is_lost_overlaps_or_runs_over_on_any_canvas() {
    let mut canvases: Vec<(String, Canvas)> = STEPS.lines().map(|l| { let golden: Value = serde_json::from_str(l).unwrap(); (golden["name"].to_string(), document(&golden)) }).collect();
    for (_, canvas) in &mut canvases {
        for (i, node) in canvas.nodes.iter_mut().enumerate() { if i % 2 == 0 { (node.value, node.text) = (Some(format!("\"value {i}\"")), Some("It says in a few words what happens here.\nAnd then some more.".into())); } }
        for (i, edge) in canvas.edges.iter_mut().enumerate() { if i % 3 == 0 { edge.label = Some("there is one".into()); } }
    }
    // What nobody planned for: no spaces, wide letters, an emoji, a tab, what reorders text.
    let (_, mut odd) = canvases[0].clone();
    let texts = ["x".repeat(400), "日本語の長い名前".repeat(12), "🧑‍🚀 in\torbit".into(), "left\u{202e}right\u{7}".into(), "a\r\nb".into()];
    for (i, node) in odd.nodes.iter_mut().enumerate() { let text = &texts[i % texts.len()]; (node.title, node.value, node.text) = (Some(text.clone()), Some(format!("value {text}")), Some(format!("text {text}\n\n{text}"))); if node.kind == Kind::Note { node.value = None; } }
    for edge in &mut odd.edges { edge.label = Some(texts[0].clone()); }
    canvases.push(("odd text".into(), odd));
    for (name, canvas) in &canvases {
        for open in [false, true] {
            let v = view(canvas, open);
            for cols in [20, 40, 80, 100, 160] { sound(&v, canvas, cols as f32, &Sheet::cells(), &Columns, &format!("{name}, open {open}, {cols} columns")); }
            for wide in [420, 839, 840, 1600] { sound(&v, canvas, wide as f32, &Sheet::window(1.), &Pixels, &format!("{name}, open {open}, {wide} px")); }
        }
    }
}

#[test]
fn the_window_stands_as_approved_and_grows_with_the_font() {
    let golden: Value = serde_json::from_str(STEPS.lines().find(|l| l.contains("\"mockup\"")).unwrap()).unwrap();
    let canvas = document(&golden);
    let v = view(&canvas, false);
    let c = chart(&v, 1060., &Sheet::window(1.), &Pixels);
    // The page's left padding, then a lane every 32; a stop is 18 wide, one that spans lanes as much wider as they are apart.
    let (first, asked) = (&c.stops[0], &c.stops[v.at()]);
    assert_eq!((first.mark.area.x, first.mark.area.w, first.mark.dot), (60. - 11., 22., true));
    assert_eq!((asked.mark.area.h, asked.mark.ring, asked.mark.filled), (24., true, true));
    assert!(c.stops.iter().any(|s| s.mark.area.w > 40.), "a stop where lines meet spans them");
    assert_eq!(c.text, [first.pieces[0].area.x, 1060. - 32. - 320. - 40.], "up to the column at the right");
    assert!(c.stops.iter().filter(|s| !v.is_open(s.row)).all(|s| s.high == if s.pieces.len() == 2 { 44. } else { 52. }), "a title and its number take one row");
    let big = chart(&v, 2120., &Sheet::window(2.), &Pixels);
    assert_eq!((big.stops[0].mark.area.w, big.stops[0].high, big.tracks[0].x), (44., 2. * first.high, 120.));
}

#[test]
fn code_stays_clear_of_the_border_of_its_box() {
    let canvas = document(&serde_json::from_str(STEPS.lines().next().unwrap()).unwrap());
    for wide in [560., 1060.] {
        let mut v = view(&canvas, true);
        v.fill((0..v.rows()).map(|row| Snippet::new(row, 98, 99..100, &["a".repeat(300)], &[])).collect(), Vec::new(), Vec::new());
        let c = chart(&v, wide, &Sheet::window(1.), &Pixels);
        for stop in &c.stops {
            for (plate, _) in stop.plates.iter().filter(|p| p.1 == Plate::Code) {
                let ends = stop.pieces.iter().filter(|p| p.tone == Tone::Code).map(|p| p.area.x + p.area.w).fold(0., f32::max);
                assert!(ends > plate.x && ends <= plate.x + plate.w - 10., "{wide}: {ends} in {plate:?}");
            }
        }
    }
}

#[test]
fn a_long_line_of_code_goes_on_further_in() {
    let canvas = document(&serde_json::from_str(STEPS.lines().next().unwrap()).unwrap());
    let mut v = view(&canvas, true);
    let line = format!("    total = {}", ["price(item)"; 12].join(" + "));
    v.fill(vec![Snippet::new(0, 98, 99..100, &[line.clone(), "end".into()], &[])], Vec::new(), Vec::new());
    let c = chart(&v, 560., &Sheet::window(1.), &Pixels);
    let code: Vec<_> = c.stops.iter().flat_map(|s| &s.pieces).filter(|p| p.face == Face::Code && p.tone == Tone::Code).collect();
    let (first, rest) = (code[0], &code[1..code.len() - 1]);
    let further = first.area.x + Pixels.width(Face::Code, "      ");
    assert!(!rest.is_empty() && rest.iter().all(|p| (p.area.x - further).abs() < 0.5 && p.area.y > first.area.y), "two spaces past its own indent: {code:?}");
    assert_eq!(code.last().map(|p| (p.text.as_str(), p.area.x)), Some(("end", first.area.x)), "the next line starts where lines start");
    assert_eq!(code.iter().map(|p| p.text.trim()).collect::<Vec<_>>().join(" "), format!("{} end", line.trim()), "nothing is lost");
}

#[test]
fn a_long_line_of_code_goes_on_in_whole_cells_in_a_terminal() {
    let canvas = document(&serde_json::from_str(STEPS.lines().next().unwrap()).unwrap());
    for cols in (20..=60).map(|c| c as f32) {
        let mut v = view(&canvas, true);
        let line = format!("{}total = {}", " ".repeat(40), ["price(item)"; 6].join(" + "));
        v.fill(vec![Snippet::new(0, 98, 99..100, &[line], &[])], Vec::new(), Vec::new());
        let c = chart(&v, cols, &Sheet::cells(), &Columns);
        let stop = c.stops.iter().find(|s| s.pieces.iter().any(|p| p.tone == Tone::Code)).unwrap();
        let (code, plate) = (stop.pieces.iter().filter(|p| p.face == Face::Code && p.tone == Tone::Code).collect::<Vec<_>>(), stop.plates.iter().find(|p| p.1 == Plate::Code).unwrap().0);
        assert!(code.len() > 1 && code.iter().all(|p| p.area.x.fract() == 0. && p.area.x >= plate.x && p.area.x + p.area.w <= plate.x + plate.w), "{cols}: {code:?} in {plate:?}");
    }
}

#[test]
fn what_is_known_so_far_stands_apart_from_its_head() {
    let mut canvas = document(&serde_json::from_str(STEPS.lines().next().unwrap()).unwrap());
    (canvas.nodes[0].value, canvas.nodes[1].value) = (Some("12".into()), Some("13".into()));
    let mut v = view(&canvas, false);
    v.select([0, 1].map(|n| v.order().iter().position(|node| *node == n).unwrap()).into_iter().max().unwrap());
    let c = chart(&v, 560., &Sheet::window(1.), &Pixels);
    let pieces: Vec<_> = c.stops.iter().flat_map(|s| &s.pieces).collect();
    let head = pieces.iter().position(|p| p.text == "So far").expect("below the code in a narrow window");
    let told = pieces.iter().find(|p| p.text == "what is known at this stop").expect("it says what So far is, as the side column does");
    assert!(told.area.y < pieces[head].area.y + pieces[head].area.h && told.area.x > pieces[head].area.x, "beside its heading: {told:?}");
    let first = pieces[head + 1..].iter().find(|p| p.text != told.text).unwrap();
    assert_eq!(first.area.y - pieces[head].area.y - pieces[head].area.h, 6.);
    // In a terminal too, where it fits beside the heading.
    for cols in [60.] {
        let c = chart(&v, cols, &Sheet::cells(), &Columns);
        let pieces: Vec<_> = c.stops.iter().flat_map(|s| &s.pieces).collect();
        let head = pieces.iter().find(|p| p.text == "So far").expect("So far");
        let told = pieces.iter().find(|p| p.text == "what is known at this stop").unwrap_or_else(|| panic!("{cols} columns: {pieces:?}"));
        assert!(told.area.x + told.area.w <= head.area.x + cols && told.area.y == head.area.y, "{cols} columns: {told:?}");
    }
}

/// The most lines side by side fit a narrow pane, and a drawing with one more is refused.
#[test]
fn a_canvas_of_many_lines_stays_inside_its_pane() {
    let many = |sources: usize| -> Canvas {
        let nodes: Vec<Value> = (0..=sources).map(|n| serde_json::json!({"id": format!("n{n}"), "title": format!("value{n}")})).collect();
        let edges: Vec<Value> = (0..sources).map(|n| serde_json::json!({"from": format!("n{n}"), "to": format!("n{sources}")})).collect();
        serde_json::from_value(serde_json::json!({"shape": "steps", "title": "Where did it come from?", "nodes": nodes, "edges": edges})).unwrap()
    };
    let canvas = many(lines::MAX_LANES);
    assert_eq!(lines::layout(&canvas).wide, lines::MAX_LANES);
    for wide in [20., 24., 40., 100.] { sound(&view(&canvas, true), &canvas, wide, &Sheet::cells(), &Columns, &format!("{wide} columns")); }
    for wide in [280., 560., 1180.] { sound(&view(&canvas, true), &canvas, wide, &Sheet::window(1.), &Pixels, &format!("{wide} pixels")); }

    let (_d, code) = crate::agent::tests::project(&[("cart.rb", "class Cart\nend\n")]);
    let refused = Drawn::take(lenz_agent::canvas::Drawing { id: "many".into(), canvas: many(lines::MAX_LANES + 1) }, &code, &code).unwrap_err();
    assert!(refused.contains("13 lines side by side") && refused.contains("draw two canvases"), "{refused}");
}

/// Claude writes names in backticks, which are marks and not words.
#[test]
fn the_backticks_around_names_in_a_text_are_not_shown() {
    let canvas: Canvas = serde_json::from_value(serde_json::json!({"shape": "steps", "title": "Cart", "nodes": [{"id": "a", "title": "`total` in a template", "text": "`limits(&agent)` builds the `Limits`."}]})).unwrap();
    let v = view(&canvas, true);
    for (wide, sheet, m) in [(1180., Sheet::window(1.), &Pixels as &dyn Measure), (60., Sheet::cells(), &Columns)] {
        let c = chart(&v, wide, &sheet, m);
        let said: Vec<&str> = c.stops[0].pieces.iter().chain(&c.side).map(|p| p.text.trim()).collect();
        assert!(said.contains(&"limits(&agent) builds the Limits.") && said.contains(&"`total` in a template"), "{said:?}");
    }
}

#[test]
fn many_lanes_move_together_before_the_text_gets_too_narrow() {
    let canvases: Vec<Canvas> = STEPS.lines().map(|l| document(&serde_json::from_str(l).unwrap())).collect();
    let canvas = canvases.iter().max_by_key(|c| lines::layout(c).wide).unwrap();
    let v = view(canvas, false);
    let left = |cols: usize| chart(&v, cols as f32, &Sheet::cells(), &Columns).stops[0].pieces[0].area.x;
    let lanes = lines::layout(canvas).wide as f32;
    assert!(lanes >= 5., "{lanes}");
    // The number column: as wide as the most digits and one more.
    let gutter = v.rows().to_string().len() as f32 + 1.;
    assert_eq!((left(90), left(20)), (1. + 2. * (lanes - 1.) + 2. + gutter, 1. + (lanes - 1.) + 2. + gutter));
    let px = chart(&v, 420., &Sheet::window(1.), &Pixels);
    assert!(px.stops[0].pieces[0].area.x < 60. + 32. * (lanes - 1.) + 40.);
}
