use std::collections::HashSet;

use lenz_agent::canvas::{Canvas, Edge, EdgeKind, Kind, Line, Node};
use serde_json::Value;

use super::lines::{Layout, layout};

mod chart;
mod map;
mod map_list;
mod map_page;
mod page;
mod sheet;
mod view;

/// The layouts of the approved pictures, as their script worked them out: real traces and drawings of Lenz's own code, and
/// generated graphs. Stops are numbers; nothing of what they said is kept.
const STEPS: &str = include_str!("goldens/steps.jsonl");

fn number(v: &Value) -> Option<usize> { v.as_u64().map(|n| n as usize) }
fn numbers(v: &Value) -> Vec<Option<usize>> { v.as_array().unwrap().iter().map(number).collect() }

/// The document of one golden, its stops named by their numbers.
pub(crate) fn document(golden: &Value) -> Canvas {
    let notes = golden["notes"].as_array().map_or_else(Vec::new, |_| numbers(&golden["notes"]));
    Canvas {
        version: 1, asked: number(&golden["asked"]).map(|i| format!("n{i}")),
        lines: (0..number(&golden["named"]).unwrap()).map(|i| Line { id: format!("l{i}"), label: None }).collect(),
        nodes: (0..number(&golden["stops"]).unwrap()).map(|i| Node { id: format!("n{i}"), title: Some(format!("stop {i}")), kind: if notes.contains(&Some(i)) { Kind::Note } else { Kind::Step }, ..Node::default() }).collect(),
        edges: golden["ways"].as_array().unwrap().iter().map(|w| Edge { from: format!("n{}", w[0]), to: format!("n{}", w[1]), line: number(&w[2]).map(|i| format!("l{i}")),
            kind: (w[3] == true).then_some(EdgeKind::Merged), ..Edge::default() }).collect(),
        ..Canvas::default()
    }
}

/// Stops by number and the ways between them.
fn graph(stops: usize, ways: &[(usize, usize)]) -> Canvas {
    Canvas {
        nodes: (0..stops).map(|i| Node { id: format!("n{i}"), title: Some(format!("stop {i}")), ..Node::default() }).collect(),
        edges: ways.iter().map(|(a, b)| Edge { from: format!("n{a}"), to: format!("n{b}"), ..Edge::default() }).collect(), ..Canvas::default()
    }
}

/// What must hold for any canvas: each stop shows once, each way goes down on a line or is a mark, and no two lines share a place.
fn whole(canvas: &Canvas, name: &str) -> Layout {
    let l = layout(canvas);
    let at = |id: &str| canvas.nodes.iter().position(|n| n.id == id).unwrap();
    let mut shown: Vec<usize> = l.order.iter().copied().chain(l.ends.iter().filter(|e| e.back.is_none()).map(|e| at(&canvas.edges[e.edge].to))).collect();
    shown.sort_unstable();
    assert_eq!(shown, (0..canvas.nodes.len()).collect::<Vec<_>>(), "{name}: every stop once");
    let mut seen = HashSet::new();
    for w in &l.ways {
        let edge = &canvas.edges[w.edge];
        assert!(w.from < w.to && l.order[w.from] == at(&edge.from) && l.order[w.to] == at(&edge.to), "{name}: {edge:?} goes down");
        assert!(seen.insert((edge.from.as_str(), edge.to.as_str())), "{name}: {edge:?} twice");
    }
    for e in &l.ends {
        let edge = &canvas.edges[e.edge];
        assert_eq!(l.order[e.at], at(&edge.from), "{name}: under the stop it parts from");
        if let Some(back) = e.back { assert!(l.order[back] == at(&edge.to) && back < e.at, "{name}: {edge:?} goes back"); }
        seen.insert((edge.from.as_str(), edge.to.as_str()));
    }
    assert!(canvas.edges.iter().all(|e| seen.contains(&(e.from.as_str(), e.to.as_str()))), "{name}: every way is somewhere");
    let mut on: Vec<(usize, usize)> = l.lines.iter().flat_map(|line| { let all: Vec<usize> = line.from.into_iter().chain(line.stops.iter().copied()).chain(line.to).collect(); all.windows(2).map(|w| (w[0], w[1])).collect::<Vec<_>>() }).collect();
    let mut ways: Vec<(usize, usize)> = l.ways.iter().map(|w| (w.from, w.to)).collect();
    on.sort_unstable();
    ways.sort_unstable();
    assert_eq!(on, ways, "{name}: every way is on one line");
    for (row, of) in l.of.iter().enumerate() { assert!(l.lines[*of].stops.contains(&row), "{name}"); }
    for (i, a) in l.lines.iter().enumerate() {
        assert!(a.lane < l.wide);
        for b in l.lines[..i].iter().filter(|b| b.lane == a.lane) { assert!(a.top >= b.end || b.top >= a.end, "{name}: two lines in one place: {a:?} {b:?}"); }
    }
    assert_eq!(l, layout(canvas), "{name}: one document, one layout");
    l
}

#[test]
fn the_layout_is_the_spikes() {
    let goldens: Vec<Value> = STEPS.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(goldens.len(), 210);
    for golden in &goldens {
        let (name, canvas) = (&golden["name"], document(golden));
        let l = whole(&canvas, &name.to_string());
        assert_eq!(l.order.iter().map(|i| Some(*i)).collect::<Vec<_>>(), numbers(&golden["order"]), "{name}: order");
        assert_eq!(l.lines.iter().map(|l| serde_json::json!([l.from, l.stops, l.to])).collect::<Vec<_>>(), *golden["lines"].as_array().unwrap(), "{name}: lines");
        assert_eq!(l.lines.iter().map(|l| Some(l.lane)).collect::<Vec<_>>(), numbers(&golden["lanes"]), "{name}: lanes");
        assert_eq!(l.lines.iter().map(|l| l.hue.map(usize::from)).collect::<Vec<_>>(), numbers(&golden["hues"]), "{name}: hues");
        assert_eq!(Some(l.crossings), number(&golden["crossings"]), "{name}: crossings");
        let back: Vec<Value> = l.ends.iter().filter_map(|e| Some(serde_json::json!([e.at, e.back?]))).collect();
        assert_eq!(back, *golden["back"].as_array().unwrap(), "{name}: ways back");
    }
}

#[test]
fn every_stop_shows_once_and_every_way_goes_down() {
    assert_eq!(layout(&Canvas::default()), Layout::default());
    let one = whole(&graph(1, &[]), "one stop");
    assert_eq!((one.wide, one.lines.len()), (1, 1));
    let apart = whole(&graph(4, &[]), "no ways");
    assert_eq!((apart.order, apart.crossings, apart.wide), (vec![0, 1, 2, 3], 0, 1), "separate findings stand in one column");
    let round = whole(&graph(3, &[(0, 1), (1, 2), (2, 0)]), "a loop of three");
    assert_eq!((round.order, round.ends.len(), round.ends[0].back), (vec![0, 1, 2], 1, Some(0)));
    let pieces = whole(&graph(5, &[(0, 1), (2, 3), (3, 4)]), "two pieces");
    assert_eq!(pieces.ways.len(), 3);
    let twice = whole(&graph(3, &[(0, 1), (0, 1), (1, 2), (0, 2), (0, 2)]), "ways given twice");
    assert_eq!(twice.ways.iter().map(|w| w.edge).collect::<Vec<_>>(), [0, 2, 3]);
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed * 48271 % 2147483647; seed as usize % n };
    for k in 0..300 {
        let stops = 1 + next(120);
        let mut ways = vec![];
        if stops > 1 { for _ in 0..next(241) { let (a, b) = (next(stops), next(stops)); if a != b { ways.push((a, b)); } } }
        let mut canvas = graph(stops, &ways);
        for node in &mut canvas.nodes { if next(3) == 0 { node.kind = Kind::Note; } }
        if next(2) == 0 { canvas.asked = Some(format!("n{}", next(stops))); }
        whole(&canvas, &format!("generated {k}"));
    }
}

#[test]
fn stops_keep_the_order_the_agent_gives_them() {
    // After an event, three listeners; the last says all of them ran.
    let listeners = whole(&graph(5, &[(0, 1), (1, 2), (1, 3), (1, 4)]), "listeners");
    assert_eq!(listeners.order, [0, 1, 2, 3, 4]);
    // A check whose way on comes after what its event sets off.
    let after = whole(&graph(6, &[(0, 1), (1, 2), (2, 3), (3, 4), (0, 5)]), "after the event");
    assert_eq!(after.order, [0, 1, 2, 3, 4, 5]);
    // Where the agent lists a side line first, it still comes right below where it parts.
    let first = whole(&graph(4, &[(0, 1), (0, 2), (2, 3)]), "side line first");
    assert_eq!(first.order, [0, 1, 2, 3]);
}

#[test]
fn an_early_end_is_folded_under_its_check() {
    let mut canvas = graph(5, &[(0, 1), (1, 2), (0, 3), (1, 4)]);
    (canvas.nodes[3].kind, canvas.nodes[4].kind) = (Kind::Note, Kind::Note);
    let l = whole(&canvas, "two early ends");
    assert_eq!((l.order.clone(), l.wide), (vec![0, 1, 2], 1), "an end takes no row and no lane");
    assert_eq!(l.ends.iter().map(|e| (e.at, e.edge, e.back)).collect::<Vec<_>>(), [(0, 2, None), (1, 3, None)]);
    canvas.asked = Some("n4".into());
    assert_eq!(whole(&canvas, "the asked one").order.len(), 4, "the stop the question is about is a stop");
    canvas.edges.push(Edge { from: "n2".into(), to: "n3".into(), ..Edge::default() });
    assert_eq!(whole(&canvas, "two ways in").order.len(), 5, "an end that two ways lead to is a stop");
}

#[test]
fn a_way_back_is_a_mark_and_takes_no_lane() {
    let l = whole(&graph(4, &[(0, 1), (1, 2), (2, 1), (2, 3)]), "round again");
    assert_eq!((l.order.clone(), l.wide, l.ways.len()), (vec![0, 1, 2, 3], 1, 3));
    assert_eq!(l.ends.iter().map(|e| (e.at, e.edge, e.back)).collect::<Vec<_>>(), [(2, 2, Some(1))]);
}

#[test]
fn a_sixth_line_takes_the_hue_that_rested_longest() {
    let trunk: Vec<(usize, usize)> = (0..13).map(|i| (i, i + 1)).collect();
    let sides = (0..6).flat_map(|k| [(2 * k, 14 + k), (14 + k, 2 * k + 2)]);
    let l = whole(&graph(20, &trunk.into_iter().chain(sides).collect::<Vec<_>>()), "six side lines");
    let mut by_top: Vec<&super::lines::Lane> = l.lines.iter().skip(1).collect();
    by_top.sort_by_key(|l| l.top);
    assert_eq!(by_top.iter().map(|l| (l.hue, l.again)).collect::<Vec<_>>(), [(Some(1), false), (Some(2), false), (Some(3), false), (Some(4), false), (Some(1), true), (Some(2), true)]);
}

/// The slowest layouts there are: side lines that never share a row, where the search has the most to try; and graphs like
/// the goldens' at 12 and 15 stops and at the limits.
#[test]
#[ignore = "release-mode performance probe"]
fn canvas_layout_perf() {
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed * 48271 % 2147483647; seed as usize % n };
    let mut tangle = |stops: usize, ways: usize| {
        let mut all: Vec<(usize, usize)> = (1..stops).map(|b| (next(b), b)).collect();
        while all.len() < ways { let b = 1 + next(stops - 1); all.push((next(b), b)); }
        graph(stops, &all)
    };
    let mut sides = graph(37, &(0..27).map(|i| (i, i + 1)).chain((0..9).flat_map(|k| [(3 * k, 28 + k), (28 + k, 3 * k + 2)])).collect::<Vec<_>>());
    sides.lines = vec![Line { id: "main".into(), label: None }];
    for edge in &mut sides.edges[..27] { edge.line = Some("main".into()); }
    let cases: Vec<(&str, Vec<Canvas>)> = vec![("nine side lines", vec![sides]), ("12 stops, 15 ways", (0..400).map(|_| tangle(12, 15)).collect()),
        ("15 stops, 18 ways", (0..400).map(|_| tangle(15, 18)).collect()), ("120 stops, 240 ways", (0..10).map(|_| tangle(120, 240)).collect())];
    for (name, canvas) in [("20 stops, 40 ways", map::dense(20, 40, 4)), ("40 stops, 80 ways", map::dense(40, 80, 8)), ("40 stops, 240 ways", map::dense(40, 240, 8))] {
        let slowest = (0..5).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(super::map::layout(&canvas)); t.elapsed() }).min().unwrap();
        println!("canvas_map {name}: {:.3} ms", slowest.as_secs_f64() * 1e3);
    }
    for (name, canvases) in cases {
        let slowest = canvases.iter().map(|c| (0..3).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(layout(c)); t.elapsed() }).min().unwrap()).max().unwrap();
        println!("canvas_layout {name}: slowest {:.3} ms", slowest.as_secs_f64() * 1e3);
        let views: Vec<_> = canvases.into_iter().map(|c| { let (layout, marks) = (layout(&c), super::marks(&c, &Default::default())); super::CanvasView::new(c.into(), layout, marks) }).collect();
        let slowest = views.iter().map(|v| (0..3).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(super::chart::chart(v, 120., &super::chart::Sheet::cells(), &super::chart::Columns)); t.elapsed() }).min().unwrap()).max().unwrap();
        println!("canvas_chart {name}: slowest {:.3} ms", slowest.as_secs_f64() * 1e3);
    }
}

/// What is read of a Walkthrough stands out from its ground in every theme, light and dark: in the window on the editor's, in
/// the terminal on that of the line numbers too.
#[test]
fn a_walkthroughs_colours_read_in_every_theme() {
    use super::hues::{Inks, Look};
    use lenz_content::theme::{builtin_entries, contrast};
    for (name, p) in builtin_entries().into_iter().map(|e| (e.label, e.palette)) {
        let l = Look::new(&Inks::new(&p));
        for (what, color, ground) in [("text", l.ink, p.bg), ("quiet text", l.soft, p.bg), ("a button after a line", l.accent, p.bg), ("the step", l.on_accent, l.accent), ("changed", l.yellow, p.bg),
            ("a note's title", l.note, p.bg), ("the card's text", l.card_ink, l.card), ("changed on the card", l.card_yellow, l.card)] {
            assert!(contrast(color, ground) >= 4.5, "{name}: {what}, {color:06x} on {ground:06x}");
        }
        for color in [l.ink, l.soft, l.accent, l.yellow] { assert!(contrast(Look::on(color, p.gutter_bg), p.gutter_bg) >= 4.5, "{name}: {color:06x} beside the line numbers"); }
        for ground in [p.sidebar_bg, p.selected_bg, p.fold_bg] { assert!(contrast(l.count(ground), ground) >= 4.5, "{name}: the explorer's count on {ground:06x}"); }
    }
}

/// The colours of the approved look, worked out by its script from each theme, and from three made up to be hard.
#[test]
fn the_colours_are_the_spikes() {
    use lenz_content::theme::{DARCULA, LIGHT, Palette, builtin, builtin_entries, contrast};
    let channels = |c: u32| [16, 8, 0].map(|shift| i64::from(c >> shift & 255));
    let washed: [u32; 16] = std::array::from_fn(|i| if i % 2 == 1 { 0xDCE8E0 } else { 0xE8DCC8 });
    let mut seen = 0;
    for line in include_str!("goldens/hues.txt").lines().filter(|l| !l.starts_with('#')) {
        let (name, colours) = line.rsplit_once(": ").unwrap();
        let p = match name {
            "made up: all grey" => Palette { bg: 0x101010, sel_bg: 0x333333, terminal: [0x8A8A8A; 16], ..DARCULA },
            "made up: all green" => Palette { bg: 0x020A02, sel_bg: 0x0B3B0B, terminal: [0x22C55E; 16], ..DARCULA },
            "made up: washed out" => Palette { terminal: washed, ..LIGHT },
            id => *builtin(id).unwrap(),
        };
        let h = super::hues::hues(&p);
        let ours = [h.ground, h.ink, h.raised, h.edge, h.soft].into_iter().chain(h.line);
        for (n, (ours, spikes)) in ours.zip(colours.split(' ')).enumerate() {
            let spikes = u32::from_str_radix(spikes, 16).unwrap();
            assert!(channels(ours).iter().zip(channels(spikes)).all(|(a, b)| (a - b).abs() <= 1), "{name}, colour {n}: {ours:06x} is not {spikes:06x}");
        }
        for text in [h.ink, h.soft, h.yellow] { for ground in [h.ground, h.raised] { assert!(contrast(text, ground) >= 4.5, "{name}: {text:06x} on {ground:06x}"); } }
        for hue in h.line { assert!(contrast(hue, h.ground) >= 3., "{name}: a line of {hue:06x}"); }
        assert!(contrast(h.lit, p.bg) >= 1.1, "{name}: the stop's own line shows");
        seen += 1;
    }
    assert_eq!(seen, builtin_entries().len() + 3, "every theme");
}
