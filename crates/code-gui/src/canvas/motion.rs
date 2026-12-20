//! The way of a canvas from one of its states to the other: what goes away fades into the ground, then what is new comes out of
//! it, and the stops that are in both move to their places over it. An input ends it, and its end is the still canvas.
use super::*;
use std::collections::HashSet;
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_millis(180);
/// The part of that after which what goes away is gone, and what is new begins to show.
const GONE: f32 = 0.4;

/// A canvas as it shows where it is at rest. `ids` are its stops' by their rows.
struct Still { state: usize, ids: Vec<String>, chart: Rc<Chart>, placed: Placed }

/// What the window keeps of a canvas with states: how it shows, and from where and since when it is on its way there.
#[derive(Default)]
pub(crate) struct Motion { still: Option<Rc<Still>>, from: Option<(Rc<Still>, Instant)> }

/// A canvas on its way. Its parts count through the stops of a chart, then through its cards.
pub(crate) struct Moving {
    from: Rc<Still>,
    done: f32,
    /// From where each part of the chart comes; none for a new one.
    come: Vec<Option<(f32, f32)>>,
    /// The parts of the chart before that are in this one too.
    stay: HashSet<usize>,
}

/// Each part of a chart with its name and where it shows.
fn parts<'a>(ids: &'a [String], chart: &'a Chart, placed: &'a Placed) -> impl Iterator<Item = ((bool, &'a str), (f32, f32))> {
    chart.stops.iter().map(|s| (false, s)).chain(chart.cards.iter().map(|s| (true, s))).map(move |(card, stop)| {
        let a = stop.mark.area;
        let (x, y) = if a.w > 0. { (a.x + a.w / 2., a.y + a.h / 2.) } else { (0., stop.top) };
        ((card, ids.get(stop.row).map_or("", String::as_str)), (x - if stop.side.is_some() { placed.across } else { 0. }, y - placed.scroll))
    })
}

impl Motion {
    /// Notes how `l` shows `view`, and says where it is on its way there. Without a time nothing moves.
    pub fn step(&mut self, l: &CanvasLayout, view: &CanvasView, now: Option<Instant>) -> Option<Moving> {
        if !self.still.as_ref().is_some_and(|s| s.state == view.state() && Rc::ptr_eq(&s.chart, &l.chart) && s.placed == l.placed) {
            let ids = (0..view.rows()).map(|row| view.node(row).map_or_else(String::new, |n| n.id.clone())).collect();
            let was = self.still.replace(Rc::new(Still { state: view.state(), ids, chart: l.chart.clone(), placed: l.placed }));
            if let Some(was) = was.filter(|was| was.state != view.state()) { self.from = now.map(|now| (was, now)); }
        }
        let (from, since) = self.from.as_ref()?;
        let done = now.map_or(1., |now| now.saturating_duration_since(*since).as_secs_f32() / LONG.as_secs_f32());
        if done >= 1. { self.from = None; return None; }
        let to = self.still.as_ref()?;
        let was: HashMap<_, _> = parts(&from.ids, &from.chart, &from.placed).enumerate().map(|(n, (name, at))| (name, (n, at))).collect();
        let (mut stay, high) = (HashSet::new(), f32::from(l.body.size.height));
        let come = parts(&to.ids, &to.chart, &to.placed).map(|(name, at)| was.get(&name).map(|(n, was)| {
            stay.insert(*n);
            // What was far out of sight comes from the edge.
            (was.0 - at.0, (was.1 - at.1).clamp(-high, high))
        })).collect();
        Some(Moving { from: from.clone(), done, come, stay })
    }

    /// An input ends it.
    pub fn rest(&mut self) { self.from = None; }
}

impl Moving {
    #[cfg(test)]
    pub fn done(&self) -> f32 { self.done }

    /// How far part `n` still is from its place; none for a new one, which is there.
    pub fn from(&self, n: usize) -> Option<(f32, f32)> {
        let left = (1. - self.done).powi(3);
        self.come.get(n).copied().flatten().map(|(x, y)| (x * left, y * left))
    }

    /// The chart whose ways show now, the parts of it that do not move, and how much of the ground covers them.
    pub fn under<'a>(&'a self, l: &'a CanvasLayout) -> (&'a Chart, &'a Placed, impl Fn(usize) -> bool + 'a, f32) {
        let goes = self.done < GONE;
        let (chart, placed) = if goes { (&*self.from.chart, &self.from.placed) } else { (&*l.chart, &l.placed) };
        let cover = if goes { self.done / GONE } else { (1. - self.done) / (1. - GONE) };
        (chart, placed, move |n| if goes { !self.stay.contains(&n) } else { self.come.get(n).is_some_and(Option::is_none) }, cover)
    }
}
