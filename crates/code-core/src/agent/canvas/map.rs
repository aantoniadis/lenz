//! Where a canvas that is a `map` puts its stops and the ways between them: a stop's column is the longest way that leads to it,
//! its row one where few ways cross, and ways that go up or down between two columns stand side by side there. It depends on the
//! document alone: a stop that opens or is hidden moves nothing.
use std::collections::{HashMap, HashSet};

use lenz_agent::canvas::Canvas;

use super::lines::{End, Graph, Layout, Way};

/// The most stops a map has in one state.
pub const MAX_STOPS: usize = 40;
/// Orders of the lines the search for the rows begins from, and how often it goes over all stops from each.
const ORDERS: usize = 120;
const ROUNDS: usize = 60;
/// How many pairs of ways are compared for the rows, and then for the places side by side: the best found by then stays.
const WORK: usize = 40_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Map {
    /// By row of [`Layout::order`]; None for a stop that no way leads to or leaves.
    pub spots: Vec<Option<Spot>>,
    /// By row of [`Layout::order`], the lines the stop is on, by their number in the document; after the last one those of a way
    /// on no line.
    pub on: Vec<Vec<usize>>,
    /// By line, how far below the first one it runs at a stop.
    pub off: Vec<i32>,
    /// Each way in parts from one column to the next, in the order of [`Layout::ways`] and from left to right.
    pub legs: Vec<Leg>,
    pub cols: usize,
    pub rows: usize,
    /// By column, how many places the ways that go up or down after it have side by side.
    pub turns: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot { pub col: usize, pub row: usize }

/// A part of a way, from column `col` to the next one and from one row to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leg {
    /// Which of [`Layout::ways`].
    pub way: usize,
    pub col: usize,
    pub from: usize,
    pub to: usize,
    /// Which of [`Map::turns`] it goes up or down in.
    pub turn: Option<usize>,
}

/// A part of a way between two items; an item is a stop, or the place of a way in a column it passes.
#[derive(Clone, Copy)]
struct Part { way: usize, line: usize, a: usize, b: usize }

pub fn layout(canvas: &Canvas) -> Layout {
    let at: HashMap<&str, usize> = canvas.nodes.iter().enumerate().map(|(i, n)| (n.id.as_str(), i)).collect();
    let ways = canvas.edges.iter().enumerate().filter_map(|(edge, e)| Some(Way { edge, from: *at.get(e.from.as_str())?, to: *at.get(e.to.as_str())? })).filter(|w| w.from != w.to).collect();
    let line = |edge: usize| { let of = canvas.edges[edge].line.as_deref(); canvas.lines.iter().position(|l| Some(l.id.as_str()) == of).unwrap_or(canvas.lines.len()) };
    let Graph { order, ways, loops } = Graph::new((0..canvas.nodes.len()).collect(), ways, &line);

    // The longest way that leads to a stop. A start stands right before the first stop it leads to, not at the far left.
    let mut col = vec![0; order.len()];
    for i in 0..order.len() { col[i] = ways.iter().filter(|w| w.to == i).map(|w| col[w.from] + 1).max().unwrap_or(0); }
    for i in 0..order.len() { if !ways.iter().any(|w| w.to == i) && let Some(next) = ways.iter().filter(|w| w.from == i).map(|w| col[w.to]).min() { col[i] = next - 1; } }

    let mut on = vec![vec![]; order.len()];
    for w in &ways { for i in [w.from, w.to] { on[i].push(line(w.edge)); } }
    for lines in &mut on { lines.sort_unstable(); lines.dedup(); }
    // The column of each item: the stops first, then the places ways take in the columns they pass.
    let (mut item, mut items) = (vec![None; order.len()], vec![]);
    for i in (0..order.len()).filter(|i| !on[*i].is_empty()) { item[i] = Some(items.len()); items.push(col[i]); }
    let mut gaps: Vec<Vec<Part>> = vec![vec![]; col.iter().max().map_or(0, |last| last + 1)];
    for (k, w) in ways.iter().enumerate() {
        let (Some(mut a), Some(last)) = (item[w.from], item[w.to]) else { continue };
        for (c, gap) in gaps.iter_mut().enumerate().take(col[w.to]).skip(col[w.from]) {
            let b = if c + 1 == col[w.to] { last } else { items.push(c + 1); items.len() - 1 };
            gap.push(Part { way: k, line: line(w.edge), a, b });
            a = b;
        }
    }

    let row = Rows::of(&items, &gaps, canvas.lines.len()).search();
    let ((off, places), crossings) = Places { gaps: &gaps, row: &row, lines: canvas.lines.len(), left: WORK }.search();
    let mut legs: Vec<Leg> = gaps.iter().zip(&places).enumerate().flat_map(|(col, (gap, groups))| gap.iter().enumerate().map(move |(i, p)| (col, i, p, groups)))
        .map(|(col, i, p, groups)| Leg { way: p.way, col, from: row[p.a], to: row[p.b], turn: groups.iter().position(|g| g.contains(&i)) }).collect();
    legs.sort_by_key(|leg| (leg.way, leg.col));
    let spots = item.iter().enumerate().map(|(i, item)| Some(Spot { col: col[i], row: row[(*item)?] })).collect();
    let rows_of: HashMap<usize, usize> = order.iter().enumerate().map(|(row, i)| (*i, row)).collect();
    let ends = loops.iter().map(|edge| { let e = &canvas.edges[*edge]; End { at: rows_of[&at[e.from.as_str()]], edge: *edge, back: Some(rows_of[&at[e.to.as_str()]]) } }).collect();
    let map = Map { spots, on, off, legs, cols: if items.is_empty() { 0 } else { gaps.len() }, rows: row.iter().max().map_or(0, |r| r + 1), turns: places.iter().map(Vec::len).collect() };
    Layout { order, ends, ways, crossings, map: Some(map), ..Layout::default() }
}

/// The orders `n` things can have, the first `most` of them, beginning with the one they are in.
fn orders(n: usize, most: usize) -> Vec<Vec<usize>> {
    let mut all = vec![(0..n).collect::<Vec<usize>>()];
    while all.len() < most && let Some(mut next) = all.last().cloned() {
        let Some(i) = (1..n).rev().find(|i| next[i - 1] < next[*i]) else { break };
        let Some(j) = (i..n).rev().find(|j| next[*j] > next[i - 1]) else { break };
        next.swap(i - 1, j);
        next[i..].reverse();
        all.push(next);
    }
    all
}

/// The search for the row of each item: the fewest crossings, then the least way up and down, the first line's counting most.
struct Rows<'a> {
    gaps: &'a [Vec<Part>],
    /// By column, its items.
    cols: Vec<Vec<usize>>,
    /// By item, the first of the lines it is on.
    mine: Vec<usize>,
    rows: usize,
    left: usize,
}

impl Rows<'_> {
    fn of<'a>(items: &[usize], gaps: &'a [Vec<Part>], lines: usize) -> Rows<'a> {
        let mut cols = vec![vec![]; gaps.len()];
        for (k, col) in items.iter().enumerate() { cols[*col].push(k); }
        let mut mine = vec![usize::MAX; items.len()];
        for p in gaps.iter().flatten() { for k in [p.a, p.b] { mine[k] = mine[k].min(p.line); } }
        let widest = cols.iter().map(Vec::len).max().unwrap_or(0);
        Rows { gaps, rows: (widest.max(1) + 1).max(lines.min(5)), cols, mine, left: WORK }
    }

    /// What the parts between one column and the next cost, or some cost of `most` or more when it is that high: the rest is
    /// not counted then. The work is charged in full either way, so where the search ends does not depend on it.
    fn cost(&mut self, gap: usize, row: &[usize], most: usize) -> usize {
        let Some(parts) = self.gaps.get(gap) else { return 0 };
        self.left = self.left.saturating_sub(parts.len() * parts.len().div_ceil(2));
        let mut cost = 0;
        for (i, s) in parts.iter().enumerate() {
            if cost >= most { break; }
            let (a, b) = (row[s.a], row[s.b]);
            cost += a.abs_diff(b) * if s.line == 0 { 3 } else { 2 } + usize::from(a != b);
            for t in &parts[i + 1..] {
                let (c, d) = (row[t.a], row[t.b]);
                if (a < c && b > d) || (a > c && b < d) { cost += 100; }
            }
        }
        cost
    }

    /// Moves one item at a time, from the document's own order and from each order of the lines, for as long as that helps.
    fn search(mut self) -> Vec<usize> {
        let mut kinds = self.mine.clone();
        kinds.sort_unstable();
        kinds.dedup();
        let cols = std::mem::take(&mut self.cols);
        let begins = std::iter::once(None).chain(orders(kinds.len(), ORDERS).into_iter().map(Some));
        let mut best: Option<(usize, Vec<usize>)> = None;
        for begin in begins {
            if best.is_some() && self.left == 0 { break; }
            let mut row = vec![0; self.mine.len()];
            for col in &cols {
                let mut taken = HashSet::new();
                for (i, k) in col.iter().enumerate() {
                    let wants = begin.as_ref().map_or(i, |order| order.iter().position(|o| kinds[*o] == self.mine[*k]).unwrap_or(i));
                    let mut r = wants.min(self.rows - 1);
                    while !taken.insert(r) { r = (r + 1) % self.rows; }
                    row[*k] = r;
                }
            }
            for _ in 0..ROUNDS { if !self.round(&cols, &mut row) { break; } }
            let cost = (0..self.gaps.len()).map(|gap| self.cost(gap, &row, usize::MAX)).sum();
            if best.as_ref().is_none_or(|(least, _)| cost < *least) { best = Some((cost, row)); }
        }
        let mut row = best.map_or_else(Vec::new, |b| b.1);
        let top = row.iter().min().copied().unwrap_or(0);
        for r in &mut row { *r -= top; }
        row
    }

    /// Each item to the row that is best for it, in the place of the item that is there. False when none moved, or the work is
    /// done.
    fn round(&mut self, cols: &[Vec<usize>], row: &mut [usize]) -> bool {
        let mut moved = false;
        for (c, col) in cols.iter().enumerate() {
            // Only the ways at both sides of a column change with it.
            let here = |s: &mut Self, row: &[usize], most: usize| {
                let after = s.cost(c, row, most);
                after + if c > 0 { s.cost(c - 1, row, most.saturating_sub(after)) } else { 0 }
            };
            let mut cost = here(self, row, usize::MAX);
            for k in col {
                for r in 0..self.rows {
                    if self.left == 0 { return false; }
                    let old = row[*k];
                    if r == old { continue; }
                    let other = col.iter().find(|j| row[**j] == r);
                    row[*k] = r;
                    if let Some(other) = other { row[*other] = old; }
                    let now = here(self, row, cost);
                    if now < cost { (cost, moved) = (now, true); } else { row[*k] = old; if let Some(other) = other { row[*other] = r; } }
                }
            }
        }
        moved
    }
}

/// Parts that go up or down in one place, as one line: by their number between two columns.
type Group = Vec<usize>;

/// How far below the first line each one runs at a stop, and by column the places side by side after it.
type Placing = (Vec<i32>, Vec<Vec<Group>>);

/// The search for where each line runs at a stop and which place each way up or down has: the fewest crossings as drawn, then the
/// first line nearest to a stop's middle.
struct Places<'a> { gaps: &'a [Vec<Part>], row: &'a [usize], lines: usize, left: usize }

impl Places<'_> {
    fn search(mut self) -> (Placing, usize) {
        let gaps: Vec<Vec<Group>> = self.gaps.iter().map(|gap| self.groups(gap)).collect();
        let mut best: Option<((usize, u32), Placing)> = None;
        for order in orders(self.lines, if self.lines < 6 { ORDERS } else { 1 }) {
            if best.is_some() && self.left == 0 { break; }
            let place = |line: usize| order.iter().position(|l| *l == line).map_or(0, |i| i as i32);
            let off: Vec<i32> = (0..self.lines).map(|line| place(line) - place(0)).collect();
            let (mut crossings, mut places) = (0, vec![]);
            for (gap, groups) in gaps.iter().enumerate() {
                let (n, order) = self.order(gap, groups, &off);
                crossings += n;
                places.push(order.into_iter().map(|i| groups[i].clone()).collect());
                if best.as_ref().is_some_and(|b| crossings > b.0.0) { break; }
            }
            let lean = (off.iter().max().map_or(0, |m| *m.max(&0)) + off.iter().min().map_or(0, |m| *m.min(&0))).unsigned_abs();
            if best.as_ref().is_none_or(|b| (crossings, lean) < b.0) { best = Some(((crossings, lean), (off, places))); }
        }
        best.map_or_else(Default::default, |((crossings, _), placing)| (placing, crossings))
    }

    /// The ways of one line that share a stop go up and down as one.
    fn groups(&self, gap: &[Part]) -> Vec<Group> {
        let mut groups: Vec<Group> = vec![];
        for (i, s) in gap.iter().enumerate().filter(|(_, s)| self.row[s.a] != self.row[s.b]) {
            let (with, others) = groups.into_iter().partition(|g: &Group| g.iter().any(|t| { let t = &gap[*t]; t.line == s.line && (t.a == s.a || t.b == s.b) }));
            groups = others;
            groups.push(std::iter::once(i).chain(with.concat()).collect());
        }
        groups
    }

    /// The order of the groups with the fewest crossings, and how many those are.
    fn order(&mut self, gap: usize, groups: &[Group], off: &[i32]) -> (usize, Vec<usize>) {
        let mut best: Option<(usize, Vec<usize>)> = None;
        for order in orders(groups.len(), if groups.len() < 5 { ORDERS } else { 1 }) {
            if best.is_some() && self.left == 0 { break; }
            let n = self.crossings(gap, groups, &order, off);
            if best.as_ref().is_none_or(|b| n < b.0) { best = Some((n, order)); }
            if n == 0 { break; }
        }
        best.unwrap_or_default()
    }

    /// A way up or down crosses another line where that line's height, at this place between the columns, lies inside its span.
    fn crossings(&mut self, gap: usize, groups: &[Group], order: &[usize], off: &[i32]) -> usize {
        let parts = &self.gaps[gap];
        let mut place = vec![None; parts.len()];
        for (i, group) in order.iter().enumerate() { for s in &groups[*group] { place[*s] = Some(i); } }
        let y = |item: usize, line: usize| self.row[item] as i32 * 100 + off.get(line).copied().unwrap_or(0);
        let mut seen = HashSet::new();
        for (s, i) in parts.iter().zip(&place) {
            let Some(i) = *i else { continue };
            self.left = self.left.saturating_sub(parts.len());
            let (a, b) = (y(s.a, s.line), y(s.b, s.line));
            for (t, j) in parts.iter().zip(&place).filter(|(t, _)| t.line != s.line) {
                let h = y(if j.is_none_or(|j| i < j) { t.a } else { t.b }, t.line);
                if (h < a && h > b) || (h > a && h < b) { seen.insert((i, t.line, h)); }
            }
        }
        seen.len()
    }
}
