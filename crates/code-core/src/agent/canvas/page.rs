//! What both apps do with a canvas on screen: when its page is laid out again, how far it is scrolled, what is at a point of it
//! and what a press there does. In the units of the one who draws it, from the top left of the page as it is laid out.
use std::rc::Rc;
use std::sync::Arc;

use super::chart::{Area, Chart, Face, Plate, StopBox};
use super::{Canvas, CanvasView};
use crate::session::{CanvasCommand, CommandId};

/// What an app keeps of a canvas between frames, by its tab.
#[derive(Default)]
pub struct Page {
    scroll: f32,
    /// How far a map that is wider than the page is scrolled sideways.
    across: f32,
    /// The stop last shown, and whether that was open: the page follows when it is another one.
    seen: Option<(String, bool)>,
    /// How high that stop was with what it says, until the user scrolls: its code comes a moment after it opens.
    shown: Option<f32>,
    /// Where the pressed stop's top is on the page as it shows: there it stays when it opens.
    hold: Option<f32>,
    /// A stop in sight and its left and top on the page: the stop the user is on, else the first. It stays there when those
    /// above it grow or shrink, or are others. By its id, as another state of the canvas has other rows.
    still: Option<(String, [f32; 2])>,
    /// The stop the last press went to, for a second press on it.
    pressed: Option<usize>,
    kept: Option<(Kept, Rc<Chart>)>,
}

/// What a chart was laid out for: which canvas, as it was then, in which width and which sizes of the letters, and whether as
/// Sheet.
struct Kept { canvas: Arc<Canvas>, generation: u64, size: [f32; 3], sheet: bool }

/// How far the stops are scrolled, how far they can be, and how far the column at the right has moved with them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Placed {
    pub scroll: f32,
    pub most: f32,
    pub side: f32,
    /// The height the stops scroll in, and where the key starts below the top of that: at its foot, where it stays, or after
    /// the last stop.
    pub high: f32,
    pub key: f32,
    /// How far a map's stops and ways are scrolled sideways, and how far they can be.
    pub across: f32,
    pub most_across: f32,
}

/// The part of the pane the key may take for good.
pub(super) const KEY: f32 = 0.15;
/// The part of the pane where what a map's stop says begins to show; a map moves up for no more than that. And what shows
/// of the map beside the stop the user goes to.
const SAYS: f32 = 0.25;
const FREE: f32 = 95.;

/// What is at a point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Control(CommandId),
    /// That state, on the switch in the header.
    State(usize),
    /// Goes to the stop a way leads back to.
    Back(usize),
    Stop(usize),
    /// In the text or the code of the stop the user is on: only a second press does something.
    Inside(usize),
}

/// What a press does, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act { Run(CommandId), Do(CanvasCommand) }

impl Page {
    /// The chart of `view`, as Sheet or as Lines, from `lay` where the one there was is of something else.
    pub fn chart(&mut self, view: &CanvasView, size: [f32; 3], sheet: bool, lay: impl FnOnce() -> Chart) -> Rc<Chart> {
        if let Some((k, chart)) = &self.kept && Arc::ptr_eq(&k.canvas, view.canvas()) && k.generation == view.generation() && k.size == size && k.sheet == sheet { return chart.clone(); }
        // Another size or look has other places.
        if !self.kept.as_ref().is_some_and(|(k, _)| k.size == size && k.sheet == sheet) { self.still = None; }
        let chart = Rc::new(lay());
        self.kept = Some((Kept { canvas: view.canvas().clone(), generation: view.generation(), size, sheet }, chart.clone()));
        chart
    }

    /// Where the page is in a body `high`, with `below` left free under it. It follows the user to another stop.
    pub fn place(&mut self, view: &CanvasView, chart: &Chart, high: f32, below: f32) -> Placed {
        let (at, id) = (view.at(), |row: usize| view.node(row).map(|n| n.id.as_str()));
        let left = |stop: &StopBox| stop.side.map_or(0., |side| side[0]);
        let stays = chart.key_high <= high * KEY;
        let (high, after) = if stays { (high - chart.key_high, 0.) } else { (high, chart.key_high) };
        let most = ((chart.high + after).max(chart.side_high) + below - high).max(0.);
        let same = self.seen.as_ref().is_some_and(|(was, _)| Some(was.as_str()) == id(at));
        let seen = same && self.seen.as_ref().is_some_and(|(_, open)| *open == view.is_open(at));
        let held = self.hold.take();
        if same && let Some((still, [was, top])) = &self.still && let Some(stop) = chart.stops.iter().find(|s| id(s.row) == Some(still)) {
            self.across += left(stop) - was;
            // A map that shows from its top goes on doing so.
            if stop.side.is_none() || self.scroll > 0. { self.scroll += stop.top - top; }
        }
        let says = |stop: &StopBox| chart.cards.iter().find(|c| c.row == stop.row).map_or(stop.high, |card| card.top + card.high.min(high * SAYS) - stop.top);
        if let Some(stop) = chart.stops.iter().find(|s| s.row == at) && (!seen || self.shown.is_some_and(|high| high != says(stop))) {
            self.shown = Some(says(stop));
            if let Some(held) = held { self.scroll = stop.top - held; }
            // As little as it takes to show the stop, and its top where the body does not hold it.
            self.scroll = self.scroll.max(stop.top + says(stop) - high).min(stop.top - chart.lead);
            if let Some([left, right]) = stop.side { self.across = self.across.max(right + FREE - chart.wide).min(left - FREE); }
        }
        if !seen { self.seen = id(at).map(|id| (id.to_owned(), view.is_open(at))); }
        let most_across = (chart.across - chart.wide).max(0.);
        (self.scroll, self.across) = (self.scroll.clamp(0., most), self.across.clamp(0., most_across));
        let mut sight = chart.stops.iter().filter(|s| s.top < self.scroll + high && s.top + s.high > self.scroll);
        self.still = sight.clone().find(|s| s.row == at).or_else(|| sight.next()).and_then(|s| Some((id(s.row)?.to_owned(), [left(s), s.top])));
        Placed { scroll: self.scroll, most, side: self.scroll.min((chart.side_high + below - high).max(0.)), high, key: if stays { high } else { chart.high - self.scroll }, across: self.across, most_across }
    }

    /// Scrolls by so much, at most to `most`. Whether that moved it.
    pub fn scroll(&mut self, by: f32, most: f32) -> bool {
        let to = (self.scroll + by).clamp(0., most);
        self.shown = None;
        std::mem::replace(&mut self.scroll, to) != to
    }

    /// The same sideways, for a map.
    pub fn scroll_across(&mut self, by: f32, most: f32) -> bool {
        let to = (self.across + by).clamp(0., most);
        std::mem::replace(&mut self.across, to) != to
    }

    /// Keeps only how far it is scrolled, while it does not show.
    pub fn rest(&mut self) { self.kept = None; }

    /// What the `clicks`th press in a row does on what is there.
    pub fn press(&mut self, hit: Option<Hit>, clicks: usize, view: &CanvasView, chart: &Chart) -> Vec<Act> {
        let hold = |row: usize, scroll: f32| chart.stops.iter().find(|s| s.row == row).map(|s| s.top - scroll);
        // The page may have moved under the pointer since the first press.
        if clicks > 1 && let Some(row) = self.pressed {
            if clicks > 2 { return Vec::new(); }
            self.hold = hold(row, self.scroll);
            let on = row == view.at();
            // Sheet shows every stop whole.
            let open = !on || chart.sheet || view.is_open(row);
            let to = [(!on).then_some(Act::Do(CanvasCommand::Select(row))), (!open).then_some(Act::Do(CanvasCommand::Toggle)), Some(Act::Run(CommandId::OpenCanvasCode))];
            return to.into_iter().flatten().collect();
        }
        self.pressed = match hit { Some(Hit::Stop(row) | Hit::Inside(row)) => Some(row), _ => None };
        vec![match hit {
            Some(Hit::Control(id)) => Act::Run(id),
            Some(Hit::State(state)) => Act::Do(CanvasCommand::State(state)),
            Some(Hit::Back(row)) => Act::Do(CanvasCommand::Select(row)),
            Some(Hit::Stop(row)) if chart.sheet && row == view.at() => return Vec::new(),
            Some(Hit::Stop(row)) => {
                self.hold = hold(row, self.scroll);
                Act::Do(if row == view.at() { CanvasCommand::Toggle } else { CanvasCommand::Select(row) })
            }
            Some(Hit::Inside(_)) | None => return Vec::new(),
        }]
    }
}

impl Chart {
    /// The ground of a stop, from the lines to the end of its text's room, or on a map its mark and its name.
    pub fn ground(&self, stop: &StopBox) -> Area { let [left, right] = stop.side.unwrap_or(self.ground); Area { x: left, y: stop.top, w: right - left, h: stop.high } }

    /// What is at a point and where that is, while the user is on stop `at`. Of a map the stops are scrolled `across`, and what
    /// they say under it is not: the place is then the page's.
    pub fn hit(&self, x: f32, y: f32, across: f32, at: usize) -> Option<(Area, Hit)> {
        let over = |a: &Area| x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h;
        let ground = |stop: &StopBox| { let a = self.ground(stop); Area { x: a.x - if stop.side.is_some() { across } else { 0. }, ..a } };
        let stop = self.stops.iter().chain(&self.cards).chain(&self.again).find(|s| over(&ground(s)))?;
        let control = stop.controls.iter().find(|c| over(&c.2)).map(|c| (c.2, Hit::Control(c.0)));
        if let Some(hit) = control.or_else(|| stop.back.iter().find(|b| over(&b.0)).map(|b| (b.0, Hit::Back(b.1)))) { return Some(hit); }
        let code = stop.plates.iter().filter(|p| p.1 == Plate::Code).map(|p| p.0.y);
        let said = stop.pieces.iter().filter(|p| matches!(p.face, Face::Reading | Face::Head)).map(|p| p.area.y);
        let text = code.chain(said).chain(stop.controls.iter().map(|c| c.2.y)).fold(f32::MAX, f32::min);
        // On Sheet the stop the user is on opens nowhere: all of it is in it.
        Some((ground(stop), if stop.row == at && (self.sheet || y >= text) { Hit::Inside(stop.row) } else { Hit::Stop(stop.row) }))
    }
}
