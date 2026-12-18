//! The Lineage as cards from top to bottom, the way the value travels: a step under the steps it comes from, steps of
//! the same depth side by side while they fit. A card is as high as its text, so no name and no value is cut; what is
//! too long for the pane scrolls. Columns and half rows, which the adapter that draws cards turns into its own units.
use lenz_content::wrap::width;

use super::{edge_label, panel::Badge, LineageView, Support};
use crate::agent::chat::rows::wrapped;
use crate::chrome::ellipsize;

/// The padding beside a card's text, both sides together, and the gap between two cards, in columns.
pub const PAD: usize = 4;
pub const GAP: usize = 3;
/// The text's columns in the narrowest card that stands beside another, and in the widest.
const NARROW: usize = 22;
const WIDE: usize = 72;
/// Half rows above and below a card's text together, and from a card to the one under it.
pub const AIR: usize = 2;
pub const BELOW: usize = 3;
/// A value's rows at most: a whole file as a value stays readable in the strip above, and the next step in reach.
const VALUE_ROWS: usize = 12;
/// The lanes beside the cards that hand-offs past other cards take, at most, and a lane's columns.
const LANES: usize = 4;
pub const LANE: usize = 2;

/// One step's card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub node: usize,
    /// Its left edge in columns and its top in half rows, and its size, padding included.
    pub left: usize,
    pub top: usize,
    pub cols: usize,
    pub high: usize,
    /// What the step is, then where, at the right edge of the same row.
    pub what: String,
    pub place: String,
    pub name: Vec<String>,
    /// The value's rows; it starts beside the name when both fit on one row.
    pub value: Vec<String>,
    pub beside: bool,
    /// The value needs a look (see [`LineageView::value`]).
    pub odd: bool,
    pub badge: Badge,
}

/// A hand-off between two cards, by their index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wire {
    pub from: usize,
    pub to: usize,
    /// It passes other cards, in this lane at the right of them all; none: it goes straight down to the next card.
    pub lane: Option<usize>,
    pub verified: bool,
    pub label: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chart {
    pub cards: Vec<Card>,
    pub wires: Vec<Wire>,
    /// The cards' right edge in columns, where the lanes start, and the whole height in half rows.
    pub right: usize,
    pub high: usize,
}

fn rows_of(text: &str, cols: usize, most: usize) -> Vec<String> {
    let all = wrapped(text, cols);
    all.iter().take(most).enumerate().map(|(n, at)| match n + 1 == most && all.len() > most {
        true => ellipsize(text.get(at.start..).unwrap_or_default(), cols),
        false => text.get(at.clone()).unwrap_or_default().trim_end().to_owned(),
    }).collect()
}

/// A place in `cols` columns: cut from its front, where the folders are.
fn short(place: &str, cols: usize) -> String {
    if width(place) <= cols { return place.to_owned(); }
    let name = place.rsplit('/').next().unwrap_or(place);
    if width(name) + 2 <= cols { format!("…/{name}") } else if width(name) <= cols { name.to_owned() } else { String::new() }
}

impl LineageView {
    /// The cards in `cols` columns. Empty without an answer, or in fewer columns than one card takes.
    pub fn chart(&self, cols: usize) -> Chart {
        let Some(graph) = &self.graph else { return Chart::default() };
        let depths = self.columns();
        let depth = |node: usize| depths.get(node).copied().unwrap_or(0);
        // The lines of cards: each depth's steps in Replay's order, as many beside each other as fit.
        let (mut levels, deepest) = (Vec::new(), depths.iter().copied().max().unwrap_or(0));
        for level in 0..=deepest { levels.push(graph.steps.iter().copied().filter(|&n| depth(n) == level).collect::<Vec<_>>()); }
        // A hand-off passes cards when its two are not on lines next to each other.
        let lines = |room: usize| {
            let most = ((room + GAP) / (NARROW + PAD + GAP)).max(1);
            levels.iter().flat_map(|level| level.chunks(most).map(<[usize]>::to_vec)).collect::<Vec<_>>()
        };
        let line_of = |lines: &[Vec<usize>], node: usize| lines.iter().position(|l| l.contains(&node)).unwrap_or(0);
        let passing = |lines: &[Vec<usize>]| graph.edges.iter().filter(|e| line_of(lines, e.to) > line_of(lines, e.from) + 1).count().min(LANES);
        let lanes = passing(&lines(cols)) * LANE;
        let room = cols.saturating_sub(lanes);
        if room < NARROW + PAD { return Chart::default(); }
        let lines = lines(room);

        let place = |node: usize| self.lines(node).map_or_else(String::new, |(file, line, _)| format!("{file}:{line}"));
        let what = |node: usize| { let badge = self.badge(node); if badge == Badge::Verified { self.what(node) } else { format!("{} · {}", self.what(node), badge.label().to_lowercase()) } };
        // One width for the whole chain: what its widest card needs on one row each.
        let natural = |node: usize| {
            let value = self.value(node).map_or(0, |(v, _)| width(&v) + 4);
            (width(&what(node)) + 2 + width(&place(node))).max(width(&self.name(node)) + value)
        };
        let widest = graph.steps.iter().map(|&n| natural(n)).max().unwrap_or(0).clamp(NARROW, WIDE);
        let (mut cards, mut top) = (Vec::new(), 0);
        for line in &lines {
            let each = ((room + GAP) / line.len().max(1)).saturating_sub(GAP + PAD).min(widest);
            let whole = line.len() * (each + PAD + GAP) - GAP;
            let mut left = (room - whole.min(room)) / 2;
            let start = cards.len();
            for &node in line {
                let (what, name) = (ellipsize(&what(node), each), self.name(node));
                let place = short(&place(node), each.saturating_sub(width(&what) + 2));
                let (value, odd) = self.value(node).unwrap_or_default();
                let beside = value.is_empty() || width(&name) + 4 + width(&value) <= each;
                let name = rows_of(&name, each, usize::MAX);
                // A value on rows of its own keeps a column of its ground at each end.
                let value = if value.is_empty() { Vec::new() } else if beside { vec![value] } else { rows_of(&value, each.saturating_sub(2).max(1), VALUE_ROWS) };
                let rows = 1 + name.len() + if beside { 0 } else { value.len() };
                cards.push(Card { node, left, top, cols: each + PAD, high: 2 * rows + AIR, what, place, name, value, beside, odd, badge: self.badge(node) });
                left += each + PAD + GAP;
            }
            top += cards.iter().skip(start).map(|c| c.high).max().unwrap_or(0) + BELOW;
        }
        let at = |node: usize| cards.iter().position(|c| c.node == node);
        let mut lane = 0;
        let wires = graph.edges.iter().filter_map(|e| {
            let (from, to) = (at(e.from)?, at(e.to)?);
            let past = line_of(&lines, e.to) > line_of(&lines, e.from) + 1;
            let wire = Wire { from, to, lane: past.then_some(lane % LANES), verified: e.support == Support::Verified, label: edge_label(e.kind) };
            lane += usize::from(past);
            Some(wire)
        }).collect();
        let right = cards.iter().map(|c| c.left + c.cols).max().unwrap_or(0);
        Chart { cards, wires, right, high: top.saturating_sub(BELOW) }
    }
}
