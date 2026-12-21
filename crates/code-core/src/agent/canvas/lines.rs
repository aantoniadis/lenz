//! Where a canvas of `steps` puts its stops and lines: the order of the stops from top to bottom, the lines that run
//! through them, and the lane of each. It depends on the document alone: a stop that opens or is hidden moves no line.
use std::collections::{BTreeSet, HashMap, HashSet};

use lenz_agent::canvas::{Canvas, EdgeKind, Kind, Shape};

/// The most lines side by side that a reader can follow.
pub const MAX_LANES: usize = 12;
/// Colours there are for lines.
pub const HUES: usize = 5;
/// The most placings of lines in lanes that are tried for the one with the fewest crossings.
const PLACINGS: f64 = 4e5;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// By row, the stop's index in the document.
    pub order: Vec<usize>,
    /// What is a mark under a stop and has no row of its own.
    pub ends: Vec<End>,
    /// The main line first.
    pub lines: Vec<Lane>,
    /// By row, the line its stop is on.
    pub of: Vec<usize>,
    pub ways: Vec<Way>,
    /// Lanes in use.
    pub wide: usize,
    pub crossings: usize,
    /// Where they are when the canvas is a map, which has no lanes.
    pub map: Option<super::map::Map>,
}

impl Layout {
    pub fn of(canvas: &Canvas) -> Layout {
        match canvas.shape { Shape::Map => super::map::layout(canvas), Shape::Steps | Shape::Code => layout(canvas) }
    }

    /// Where a row comes on the way through all of them: a map is gone through line by line, each to its end, and then come the
    /// stops on no line.
    pub fn turn(&self, row: usize) -> (usize, usize) { (self.map.as_ref().map_or(0, |map| map.on.get(row).and_then(|on| on.first()).copied().unwrap_or(usize::MAX)), row) }

    /// Whether two stops, by their rows, are on one line.
    pub fn together(&self, a: usize, b: usize) -> bool {
        match &self.map { Some(map) => a == b || map.on.get(a).zip(map.on.get(b)).is_some_and(|(a, b)| a.iter().any(|line| b.contains(line))), None => self.of.get(a) == self.of.get(b) }
    }
}

/// A way between two rows, always down; `edge` is its index in the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Way { pub edge: usize, pub from: usize, pub to: usize }

/// Under row `at`: a check that ends it early, or with `back` a way back to that row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct End { pub at: usize, pub edge: usize, pub back: Option<usize> }

/// A line from the stop it parts from, through its own stops, to the one it joins, all as rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lane {
    pub from: Option<usize>,
    pub stops: Vec<usize>,
    pub to: Option<usize>,
    pub top: usize,
    pub end: usize,
    pub lane: usize,
    /// Which of the [`HUES`]; None for an end of its own.
    pub hue: Option<u8>,
    /// The hue is in use a second time.
    pub again: bool,
}

/// Stops by row and the ways between rows, no way twice and each one down.
pub(super) struct Graph { pub order: Vec<usize>, pub ways: Vec<Way>, pub loops: Vec<usize> }

struct Run { from: Option<usize>, stops: Vec<usize>, to: Option<usize> }

impl Run {
    fn top(&self) -> usize { self.from.or(self.stops.first().copied()).unwrap_or_default() }
    fn end(&self) -> usize { self.to.or(self.stops.last().copied()).unwrap_or_default() }
}

pub fn layout(canvas: &Canvas) -> Layout {
    let at: HashMap<&str, usize> = canvas.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let ways: Vec<Way> = canvas.edges.iter().enumerate().filter_map(|(edge, e)| Some(Way { edge, from: *at.get(e.from.as_str())?, to: *at.get(e.to.as_str())? })).filter(|w| w.from != w.to).collect();
    let asked = canvas.asked.as_deref().and_then(|id| at.get(id).copied());

    // A note that one way leads to and none leaves is where a check ends early: a mark under that check.
    let (mut into, mut out) = (vec![0; canvas.nodes.len()], vec![0; canvas.nodes.len()]);
    for w in &ways { out[w.from] += 1; into[w.to] += 1; }
    let ended = |i: usize| canvas.nodes[i].kind == Kind::Note && out[i] == 0 && into[i] == 1 && asked != Some(i);
    let (early, ways): (Vec<Way>, Vec<Way>) = ways.into_iter().partition(|w| ended(w.to));
    let graph = Graph::new((0..canvas.nodes.len()).filter(|i| !ended(*i)).collect(), ways, &|_| 0);

    // The line the document names first is the main one; between two ways of equal length, the one that is not merged in goes on.
    let main = canvas.lines.first().map(|l| l.id.as_str());
    let weight = |edge: usize| { let e = &canvas.edges[edge]; if main.is_some() && e.line.as_deref() == main { 100. } else if e.kind == Some(EdgeKind::Merged) { 0.99 } else { 1. } };
    let row = |graph: &Graph| asked.and_then(|asked| graph.order.iter().position(|i| *i == asked));
    let from = row(&graph);
    let graph = graph.tidy(from, &weight);
    let (of, runs) = graph.runs(row(&graph), &weight);
    let mut lane = lanes(&runs);
    let wide = lane.iter().max().map_or(0, |l| l + 1);
    if let Some(better) = fewest(&runs, &of, wide.max(runs.len().min(5))) { lane = better; }
    // Separate findings: no line leads anywhere, so all stand in one column.
    if graph.ways.is_empty() { lane.fill(0); }

    let rows: HashMap<usize, usize> = graph.order.iter().enumerate().map(|(row, i)| (*i, row)).collect();
    let ends = early.iter().map(|w| End { at: rows[&w.from], edge: w.edge, back: None })
        .chain(graph.loops.iter().map(|edge| { let e = &canvas.edges[*edge]; End { at: rows[&at[e.from.as_str()]], edge: *edge, back: Some(rows[&at[e.to.as_str()]]) } })).collect();
    let crossings = crossings(&runs, &of, &lane);
    let own_end = |run: &Run| run.to.is_none() && matches!(run.stops[..], [only] if canvas.nodes[graph.order[only]].kind == Kind::Note);
    let hues = hues(&runs, &own_end);
    let lines = runs.into_iter().zip(&lane).zip(hues).map(|((run, lane), (hue, again))| Lane { top: run.top(), end: run.end(), from: run.from, stops: run.stops, to: run.to, lane: *lane, hue, again }).collect();
    Layout { order: graph.order, ends, lines, of, ways: graph.ways, wide: lane.iter().max().map_or(0, |l| l + 1), crossings, map: None }
}

impl Graph {
    /// `stops` in an order in which each follows those it comes from, the document's order where that leaves a choice.
    /// A way back to a stop it came through is left out, as a loop. Of two ways between the same stops on one `line`, the first stays.
    pub fn new(stops: Vec<usize>, mut ways: Vec<Way>, line: &dyn Fn(usize) -> usize) -> Graph {
        let place: HashMap<usize, usize> = stops.iter().enumerate().map(|(k, i)| (*i, k)).collect();
        for w in &mut ways { (w.from, w.to) = (place[&w.from], place[&w.to]); }
        let mut into = vec![0usize; stops.len()];
        for w in &ways { into[w.to] += 1; }
        let mut walk = Walk { ways: &ways, state: vec![Seen::Not; stops.len()], loops: vec![] };
        for i in (0..stops.len()).filter(|i| into[*i] == 0).chain(0..stops.len()) { walk.from(i); }
        let loops = walk.loops;
        ways.retain(|w| { let back = loops.contains(&w.edge); if back { into[w.to] -= 1; } !back });
        let (mut left, mut order): (BTreeSet<usize>, Vec<usize>) = ((0..stops.len()).collect(), vec![]);
        while let Some(next) = left.iter().copied().find(|i| into[*i] == 0) {
            left.remove(&next);
            order.push(next);
            for w in ways.iter().filter(|w| w.from == next) { into[w.to] -= 1; }
        }
        let mut seen = HashSet::new();
        ways.retain(|w| seen.insert((w.from, w.to, line(w.edge))));
        Graph { order: stops, ways, loops }.sorted(&order)
    }

    /// The same graph with its rows in this order.
    fn sorted(self, rows: &[usize]) -> Graph {
        let mut row = vec![0; rows.len()];
        for (r, i) in rows.iter().enumerate() { row[*i] = r; }
        Graph { order: rows.iter().map(|i| self.order[*i]).collect(), ways: self.ways.into_iter().map(|w| Way { edge: w.edge, from: row[w.from], to: row[w.to] }).collect(), loops: self.loops }
    }

    /// The main line is the longest way through the asked stop, or of all; what is left falls into lines, the longest first, each
    /// from where it parts or starts to where it joins or ends. With them, by row, the line its stop is on.
    fn runs(&self, asked: Option<usize>, weight: &dyn Fn(usize) -> f64) -> (Vec<usize>, Vec<Run>) {
        const NONE: usize = usize::MAX;
        let n = self.order.len();
        let (mut of, mut runs) = (vec![NONE; n], vec![]);
        if n == 0 { return (of, runs); }
        let (mut into, mut out): (Vec<Vec<usize>>, Vec<Vec<usize>>) = (vec![vec![]; n], vec![vec![]; n]);
        for (k, w) in self.ways.iter().enumerate() { into[w.to].push(k); out[w.from].push(k); }
        // The longest way that leads to each stop and the longest that leaves it.
        let (mut to, mut from) = (vec![(0., None); n], vec![(0., None); n]);
        for i in 0..n { for k in &into[i] { let w = &self.ways[*k]; let long = to[w.from].0 + weight(w.edge); if long > to[i].0 { to[i] = (long, Some(w.from)); } } }
        for i in (0..n).rev() { for k in &out[i] { let w = &self.ways[*k]; let long = from[w.to].0 + weight(w.edge); if long > from[i].0 { from[i] = (long, Some(w.to)); } } }
        let mid = asked.unwrap_or_else(|| (1..n).fold(0, |m, i| if to[i].0 + from[i].0 > to[m].0 + from[m].0 { i } else { m }));
        let mut trunk: Vec<usize> = std::iter::successors(Some(mid), |i| to[*i].1).collect();
        trunk.reverse();
        trunk.extend(std::iter::successors(from[mid].1, |i| from[*i].1));

        let mut left = vec![true; self.ways.len()];
        let take = |left: &mut Vec<bool>, path: &[usize]| for pair in path.windows(2) { for k in &out[pair[0]] { if self.ways[*k].to == pair[1] { left[*k] = false; } } };
        take(&mut left, &trunk);
        for s in &trunk { of[*s] = 0; }
        runs.push(Run { from: None, stops: trunk, to: None });
        loop {
            // For each stop on no line yet, the longest way to it over such stops: its length, the stop before, and where it parts.
            let mut best: Vec<(usize, Option<usize>, Option<usize>)> = vec![(0, None, None); n];
            for i in (0..n).filter(|i| of[*i] == NONE) {
                let mut b = (1, None, None);
                for k in into[i].iter().filter(|k| left[**k]) {
                    let a = self.ways[*k].from;
                    if of[a] == NONE { if best[a].0 + 1 > b.0 { b = (best[a].0 + 1, Some(a), best[a].2); } } else if b.2.is_none() && b.0 == 1 { b.2 = Some(a); }
                }
                best[i] = b;
            }
            let longest = (0..n).fold(None, |m: Option<usize>, i| if best[i].0 > m.map_or(0, |m| best[m].0) { Some(i) } else { m });
            let run = if let Some(last) = longest {
                let mut stops: Vec<usize> = std::iter::successors(Some(last), |i| best[*i].1).collect();
                stops.reverse();
                let joins = out[last].iter().filter(|k| left[**k] && of[self.ways[**k].to] != NONE).map(|k| self.ways[*k].to).min();
                Run { from: best[last].2, stops, to: joins }
            } else if let Some(k) = left.iter().position(|l| *l) {
                Run { from: Some(self.ways[k].from), stops: vec![], to: Some(self.ways[k].to) }
            } else { break };
            take(&mut left, &run.from.into_iter().chain(run.stops.iter().copied()).chain(run.to).collect::<Vec<_>>());
            for s in &run.stops { of[*s] = runs.len(); }
            runs.push(run);
        }
        (of, runs)
    }

    /// The order that keeps a side line together: right above the stop it joins, and an end of its own right below the stop it
    /// parts from.
    fn tidy(self, asked: Option<usize>, weight: &dyn Fn(usize) -> f64) -> Graph {
        let (of, runs) = self.runs(asked, weight);
        let mut t = Tidy { graph: &self, of: &of, runs: &runs, seen: vec![false; of.len()], put: vec![false; of.len()], order: vec![], waits: vec![] };
        if let Some(trunk) = runs.first() { for s in &trunk.stops { t.emit(*s); } }
        for i in 0..of.len() { t.emit(i); }
        let order = t.order;
        self.sorted(&order)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Seen { Not, On, Done }

/// Follows the ways from a stop, the document's first stop first. A way to a stop it is still on goes back: the way it walked
/// between the two stays, so the loop goes up in every order of the stops.
struct Walk<'a> { ways: &'a [Way], state: Vec<Seen>, loops: Vec<usize> }

impl Walk<'_> {
    fn from(&mut self, i: usize) {
        if self.state[i] != Seen::Not { return; }
        self.state[i] = Seen::On;
        let mut next: Vec<(usize, usize)> = self.ways.iter().filter(|w| w.from == i).map(|w| (w.to, w.edge)).collect();
        next.sort_unstable();
        for (to, edge) in next { if self.state[to] == Seen::On { self.loops.push(edge); } else { self.from(to); } }
        self.state[i] = Seen::Done;
    }
}

/// `waits`: the side lines that come after a stop the document lists before them, which is not placed yet.
struct Tidy<'a> { graph: &'a Graph, of: &'a [usize], runs: &'a [Run], seen: Vec<bool>, put: Vec<bool>, order: Vec<usize>, waits: Vec<usize> }

impl Tidy<'_> {
    fn emit(&mut self, i: usize) {
        if std::mem::replace(&mut self.seen[i], true) { return; }
        let mut before: Vec<usize> = self.graph.ways.iter().filter(|w| w.to == i).map(|w| w.from).collect();
        before.sort_by_key(|a| (self.of[*a] != self.of[i], *a));
        for a in before { self.emit(a); }
        self.order.push(i);
        self.put[i] = true;
        let runs = self.runs;
        let waited = std::mem::take(&mut self.waits);
        for (k, run) in runs.iter().enumerate().skip(1).filter(|(_, r)| r.to.is_none()) {
            let after = match run.stops.iter().position(|s| *s == i) {
                Some(k) => k + 1,
                None if run.from == Some(i) => 0,
                None if waited.contains(&k) => run.stops.iter().position(|s| !self.put[*s]).unwrap_or(run.stops.len()),
                None => continue,
            };
            for s in &run.stops[after..] {
                // It goes on only while every stop that leads into it is placed; what waits comes with the rest.
                if !self.graph.ways.iter().all(|w| w.to != *s || self.put[w.from]) { break; }
                // A stop the document lists before it comes first.
                let at = self.graph.order[*s];
                if (0..self.put.len()).any(|p| !self.put[p] && self.graph.order[p] < at && !run.stops.contains(&p)) { self.waits.push(k); break; }
                self.emit(*s);
            }
        }
        for k in waited { if !self.waits.contains(&k) && self.runs[k].stops.iter().any(|s| !self.put[*s]) && !self.seen_all(k) { self.waits.push(k); } }
    }

    /// Every stop of the side line `k` is on its way to its row.
    fn seen_all(&self, k: usize) -> bool { self.runs[k].stops.iter().all(|s| self.seen[*s]) }
}

fn meet(x: &Run, y: &Run) -> bool {
    let (a, b, c, d) = (x.top(), x.end(), y.top(), y.end());
    a < d && c < b || a == b && c <= a && a <= d || c == d && a <= c && c <= b
}

/// How often a join or a parting of the lines that have a lane runs over a line that has nothing to do with it.
fn crossings(runs: &[Run], of: &[usize], lane: &[usize]) -> usize {
    let mut n = 0;
    for (i, run) in runs.iter().enumerate().take(lane.len()) {
        for s in run.from.into_iter().chain(run.to).filter(|s| of[*s] < lane.len()) {
            let (p, q) = (lane[of[s]].min(lane[i]), lane[of[s]].max(lane[i]));
            n += runs.iter().zip(lane).enumerate().filter(|(j, (m, l))| *j != i && *j != of[s] && **l > p && **l < q && m.top() < s && s < m.end()).count();
        }
    }
    n
}

/// The main line at the left, then the shortest lines first, each in the nearest free lane.
fn lanes(runs: &[Run]) -> Vec<usize> {
    let mut lane = vec![None; runs.len()];
    let mut rest: Vec<usize> = (1..runs.len()).collect();
    rest.sort_by_key(|i| (runs[*i].end() - runs[*i].top(), runs[*i].top()));
    if let Some(trunk) = lane.first_mut() { *trunk = Some(0); }
    for i in rest {
        let free = (1..).find(|k| !runs.iter().zip(&lane).any(|(m, l)| *l == Some(*k) && meet(&runs[i], m)));
        lane[i] = free;
    }
    lane.into_iter().map(Option::unwrap_or_default).collect()
}

/// The placing in at most `max` lanes with the fewest crossings, and of those the narrowest with the shortest joins; None when
/// there are too many to try.
fn fewest(runs: &[Run], of: &[usize], max: usize) -> Option<Vec<usize>> {
    if runs.is_empty() || (max.saturating_sub(1) as f64).powi(runs.len() as i32 - 1) > PLACINGS { return None; }
    let mut search = Search { runs, of, max, lane: vec![0], best: None };
    search.go();
    search.best.map(|(_, lane)| lane)
}

struct Search<'a> { runs: &'a [Run], of: &'a [usize], max: usize, lane: Vec<usize>, best: Option<((usize, usize), Vec<usize>)> }

impl Search<'_> {
    /// Crossings, then lanes, then how far the joins reach.
    fn cost(&self) -> (usize, usize) {
        let lane = &self.lane;
        let far: usize = self.runs.iter().zip(lane).map(|(run, l)| run.from.into_iter().chain(run.to).filter(|s| self.of[*s] < lane.len()).map(|s| lane[self.of[s]].abs_diff(*l)).sum::<usize>()).sum();
        (crossings(self.runs, self.of, lane), lane.iter().max().map_or(0, |l| l * 1000) + far)
    }

    /// The lines placed so far never cost less again: a branch that is no better than the best already is left.
    fn go(&mut self) {
        let cost = self.cost();
        if self.best.as_ref().is_some_and(|(best, _)| cost >= *best) { return; }
        let i = self.lane.len();
        if i == self.runs.len() { self.best = Some((cost, self.lane.clone())); return; }
        for k in 1..self.max {
            if self.runs[..i].iter().zip(&self.lane).skip(1).any(|(m, l)| *l == k && meet(&self.runs[i], m)) { continue; }
            self.lane.push(k);
            self.go();
            self.lane.pop();
        }
    }
}

/// The lines take the hues in the order they come, then the hue that has rested longest; an end of its own takes none.
fn hues(runs: &[Run], own_end: &dyn Fn(&Run) -> bool) -> Vec<(Option<u8>, bool)> {
    let mut used: [Option<usize>; HUES] = [None; HUES];
    let mut hue = vec![(None, false); runs.len()];
    let mut order: Vec<usize> = (0..runs.len()).collect();
    order.sort_by_key(|i| (*i != 0, runs[*i].top()));
    for i in order {
        if i != 0 && own_end(&runs[i]) { continue; }
        let Some(k) = (0..HUES).min_by_key(|k| used[*k]) else { continue };
        hue[i] = (Some(k as u8), used[k].is_some());
        used[k] = Some(runs[i].end());
    }
    hue
}
