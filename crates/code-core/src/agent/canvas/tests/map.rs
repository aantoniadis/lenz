//! Where a map puts its stops and ways.
use std::collections::HashSet;

use lenz_agent::canvas::{Canvas, Drawing, Edge, Line, Shape};
use serde_json::{Value, json};

use super::super::map::{MAX_STOPS, Map, Spot, layout};
use super::super::{Drawn, Layout};
use super::{document, graph, number, numbers};

/// The layouts of the approved pictures as their script worked them out, and of generated maps.
pub(super) const MAPS: &str = include_str!("../goldens/maps.jsonl");

pub(super) fn map(stops: usize, lines: usize, ways: &[(usize, usize, usize)]) -> Canvas {
    let mut canvas = graph(stops, &ways.iter().map(|w| (w.0, w.1)).collect::<Vec<_>>());
    for (edge, way) in canvas.edges.iter_mut().zip(ways) { edge.line = (way.2 < lines).then(|| format!("l{}", way.2)); }
    (canvas.shape, canvas.lines) = (Shape::Map, (0..lines).map(|i| Line { id: format!("l{i}"), label: None }).collect());
    canvas
}

/// A map with so many ways that the search for the best rows does not come to its end.
pub(super) fn dense(stops: usize, ways: usize, lines: usize) -> Canvas {
    let mut seed = 5u64;
    let mut next = |n: usize| { seed = seed * 48271 % 2147483647; seed as usize % n };
    let mut all: Vec<(usize, usize, usize)> = (1..stops).map(|b| (next(b), b, next(lines))).collect();
    while all.len() < ways { let b = 1 + next(stops - 1); all.push((next(b), b, next(lines))); }
    map(stops, lines, &all)
}

/// What must hold for any map: no two stops in one place, each way once and from its one stop to its other, always to the right.
fn whole(canvas: &Canvas, name: &str) -> (Layout, Map) {
    let l = layout(canvas);
    let m = l.map.clone().unwrap();
    let mut stops = l.order.clone();
    stops.sort_unstable();
    assert_eq!(stops, (0..canvas.nodes.len()).collect::<Vec<_>>(), "{name}: every stop once");
    let mut taken = HashSet::new();
    for spot in m.spots.iter().flatten() { assert!(spot.col < m.cols && spot.row < m.rows && taken.insert((spot.col, spot.row)), "{name}: {spot:?} is free"); }
    for (k, way) in l.ways.iter().enumerate() {
        let legs: Vec<_> = m.legs.iter().filter(|leg| leg.way == k).collect();
        let ends = |row: usize| m.spots[row].unwrap_or_else(|| panic!("{name}: {way:?} has both its stops"));
        assert_eq!(ends(way.from), Spot { col: legs[0].col, row: legs[0].from }, "{name}: {way:?} starts at its stop");
        assert_eq!(ends(way.to), Spot { col: legs[legs.len() - 1].col + 1, row: legs[legs.len() - 1].to }, "{name}: {way:?} reaches its stop");
        assert!(legs.windows(2).all(|w| w[0].col + 1 == w[1].col && w[0].to == w[1].from), "{name}: {way:?} is whole");
        for leg in &legs[1..] { assert!(taken.insert((leg.col, leg.from)), "{name}: {way:?} has its own place in column {}", leg.col); }
        for leg in legs { assert_eq!(leg.turn.is_some(), leg.from != leg.to, "{name}"); assert!(leg.turn.is_none_or(|turn| turn < m.turns[leg.col]), "{name}"); }
    }
    let there: HashSet<usize> = l.ways.iter().map(|w| w.edge).chain(l.ends.iter().map(|e| e.edge)).collect();
    for e in &l.ends { assert!(e.back.is_some_and(|back| back < e.at), "{name}: only a way back is none on the map"); }
    let way = |i: &usize| { let e = &canvas.edges[*i]; (e.from.as_str(), e.to.as_str(), e.line.as_deref()) };
    let drawn: HashSet<_> = there.iter().map(way).collect();
    assert!((0..canvas.edges.len()).all(|i| drawn.contains(&way(&i))), "{name}: every way is somewhere");
    (l, m)
}

#[test]
fn a_map_is_laid_out_as_the_spike_did() {
    let goldens: Vec<Value> = MAPS.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(goldens.len(), 124);
    for golden in &goldens {
        let name = &golden["name"];
        let canvas = Canvas { shape: Shape::Map, ..document(golden) };
        let (l, m) = whole(&canvas, &name.to_string());
        let mut spots = vec![Value::Null; canvas.nodes.len()];
        for (stop, spot) in l.order.iter().zip(&m.spots) { if let Some(spot) = spot { spots[*stop] = json!([spot.col, spot.row]); } }
        assert_eq!(spots, *golden["at"].as_array().unwrap(), "{name}: places");
        assert_eq!([Some(m.cols), Some(m.rows), Some(l.crossings)], ["cols", "tall", "crossings"].map(|k| number(&golden[k])), "{name}: columns, rows, crossings");
        assert_eq!(json!(m.off), golden["off"], "{name}: lines at a stop");
        for (k, (way, was)) in l.ways.iter().zip(golden["legs"].as_array().unwrap()).enumerate() {
            assert_eq!(Some(way.edge), number(&was["n"]), "{name}: ways");
            let legs: Vec<Value> = m.legs.iter().filter(|leg| leg.way == k).map(|leg| match leg.turn { Some(turn) => json!([leg.from, leg.to, turn, m.turns[leg.col]]), None => json!([leg.from, leg.to]) }).collect();
            assert_eq!(legs, *was["legs"].as_array().unwrap(), "{name}: way {}", way.edge);
        }
        assert_eq!(l.ways.len(), golden["legs"].as_array().unwrap().len(), "{name}");
        if l.ways.len() < 30 { assert_eq!(l, layout(&canvas), "{name}: one document, one layout"); }
        let (mut back, mut was) = (l.ends.iter().map(|e| Some(e.edge)).collect::<Vec<_>>(), numbers(&golden["back"]));
        back.sort_unstable();
        was.sort_unstable();
        assert_eq!(back, was, "{name}: ways back");
    }
}

#[test]
fn any_map_is_whole() {
    let (none, m) = whole(&map(0, 0, &[]), "nothing");
    assert_eq!((none.order.len(), m.cols, m.rows), (0, 0, 0));
    let (_, m) = whole(&map(3, 0, &[]), "no ways");
    assert_eq!((m.spots, m.cols), (vec![None; 3], 0), "they are named under the map");
    let (l, m) = whole(&map(3, 1, &[(0, 1, 0), (1, 2, 0), (2, 0, 0)]), "a loop of three");
    assert_eq!((m.cols, m.rows, l.ends.len(), l.ends[0].back), (3, 1, 1, Some(0)));
    let (l, _) = whole(&map(2, 2, &[(0, 1, 0), (0, 1, 1), (0, 1, 0)]), "two things on one way");
    assert_eq!(l.ways.iter().map(|w| w.edge).collect::<Vec<_>>(), [0, 1], "each thing once");
    let mut seed = 7u64;
    let mut next = |n: usize| { seed = seed * 48271 % 2147483647; seed as usize % n };
    for k in 0..60 {
        let (stops, lines) = (1 + next(MAX_STOPS), next(9));
        let ways: Vec<_> = (0..next(if k % 10 == 0 { 240 } else { 60 })).map(|_| (next(stops), next(stops), next(lines + 1))).filter(|w| w.0 != w.1).collect();
        whole(&map(stops, lines, &ways), &format!("generated {k}"));
    }
}

/// The work has a bound, and what is found within it is a whole map.
#[test]
fn the_densest_maps_there_can_be_are_drawn() {
    for lines in [1, 5, 40] { whole(&dense(40, 240, lines), &format!("240 ways on {lines} lines")); }
    // Ways that pass every column but their own.
    let chain = (0..39).map(|i| (i, i + 1, 0)).chain((0..201).map(|i| (0, 39, i + 1))).collect::<Vec<_>>();
    whole(&map(40, 202, &chain), "as many ways beside a chain as a canvas holds");
}

#[test]
fn a_map_holds_so_many_stops_in_each_of_its_states() {
    let (_d, code) = crate::agent::tests::project(&[("cart.rb", "class Cart\nend\n")]);
    let chain = |stops: usize| map(stops, 0, &(1..stops).map(|i| (i - 1, i, 0)).collect::<Vec<_>>());
    let take = |canvas: Canvas| Drawn::take(Drawing { id: "map".into(), canvas }, &code, &code).map(|d| d.steps());
    assert_eq!(take(chain(MAX_STOPS)), Ok("40 stops".into()));
    assert_eq!(take(chain(47)), Err("it has 47 stops, and a map holds at most 40; draw what belongs together as one stop, or two canvases".into()));
    let mut plan = chain(41);
    plan.states = serde_json::from_value(json!([{ "id": "now" }, { "id": "after" }])).unwrap();
    plan.nodes[40].states = vec!["after".into()];
    plan.edges.push(Edge { from: "n0".into(), to: "n40".into(), ..Edge::default() });
    assert_eq!(take(plan), Err("it has 41 stops in after, and a map holds at most 40; draw what belongs together as one stop, or two canvases".into()));
}
