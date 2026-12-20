//! The Walkthrough in the window: its header over the pane, its numbers and the ways between them beside the code, its notes in
//! a column right of the code or, where there is no room for one, over it, and the count in the explorer. What there is to show
//! comes from the core ([`code_core::agent_marks::FileWalk`]), and what a press does goes there. [`WalkLayout`] is worked out
//! once a frame, from the rows as they are painted; the painting, the pointer and the tests read the same one.
use super::*;
use super::canvas::{Brush, Letters, Set, rect, sign, stroke, track};
use code_core::agent::canvas::Step;
use code_core::agent::canvas::hues::{Inks, Look, far, legible};
use code_core::agent_marks::{FileWalk, Note, When, place_notes};
use code_core::session::{State, WalkCommand, WalkHead};
use gpui::{BorderStyle, PathBuilder, Point, point};
use lenz_content::theme::mix;
use lenz_gpui::markdown::{READING_SANS, outline, panel, register_reading_font, rounded};
use std::rc::Rc;

/// Every measure is that of an editor font of 14 pixels and grows with it. A text's size and the height of its row:
const TITLE: (f32, f32) = (16., 28.);
const COUNT: (f32, f32) = (13., 28.);
const LABEL: (f32, f32) = (13., 28.);
const NUMBER: f32 = 12.5;
const JUMP: (f32, f32) = (12.5, 20.);
const NOTE: f32 = 14.;
const HEADING: (f32, f32) = (15., 20.);
const READING: (f32, f32) = (15.5, 23.);
const SMALL: (f32, f32) = (12.5, 18.);
const BADGE: (f32, f32) = (12., 18.);
/// The rail between the line numbers and the fold marks, and a step's circle on it.
const RAIL: f32 = 40.;
const CIRCLE: f32 = 21.;
/// A button's padding beside its words, and its width with a sign alone.
const PAD: f32 = 11.;
const SIGN: f32 = 14.;
/// The notes' column: its least and greatest width, and the columns of code that must stay beside it.
const COLUMN: (f32, f32) = (300., 494.);
const CODE: f32 = 64.;
/// Between the open note and the others, and around its text.
const GAP: f32 = 6.;
const CARD: (f32, f32, f32) = (16., 13., 14.);
const CHANGED: &str = "Changed since";

fn zoom() -> f32 { font_size() / 14. }

/// A control of the Walkthrough: the header's, and Ask on a note.
pub(super) struct Button {
    pub at: Bounds<Pixels>,
    does: WalkCommand,
    /// Its words, or none for a sign.
    label: Option<String>,
    /// It can run now. A press on one that cannot says why.
    pub on: bool,
}

/// A step's number beside its line.
pub(super) struct Stop {
    pub at: Bounds<Pixels>,
    #[cfg(test)]
    pub label: String,
    pub when: When,
    changed: bool,
    row: usize,
    /// The label as it fits, and what it takes.
    shown: (String, f32),
}

/// The button after a line from which a way leads into another file.
pub(super) struct JumpButton { pub at: Bounds<Pixels>, row: usize, label: String }

/// A closed note: its title beside its line.
pub(super) struct Title { pub at: Bounds<Pixels>, row: usize, pub title: String, changed: bool }

/// The open note.
pub(super) struct Card {
    pub at: Bounds<Pixels>,
    titles: Vec<String>,
    changed: bool,
    text: Vec<String>,
    /// Where the text shows; it scrolls there.
    pub body: Bounds<Pixels>,
    pub scroll: f32,
    pub most: f32,
    /// It lies over the code: there is no room for a column.
    pub over: bool,
}

#[cfg(test)]
impl Card {
    pub fn title(&self) -> String { self.titles.join(" ") }
    pub fn text(&self) -> String { self.text.join(" ") }
    pub fn rows(&self) -> usize { self.text.len() }
    pub fn row(&self, n: usize) -> Bounds<Pixels> {
        let high = READING.1 * zoom();
        rect(f32::from(self.body.left()), f32::from(self.body.top()) + n as f32 * high - self.scroll, f32::from(self.body.size.width), high)
    }
}

/// A piece of the rail, from one height to another.
struct Way { top: f32, end: f32, past: bool, solid: bool }

/// The Walkthrough in its pane, in the view's coordinates.
pub(super) struct WalkLayout {
    pub pane: u8,
    zoom: f32,
    look: Look,
    inks: Rc<Inks>,
    /// The header, empty in a pane too low for one.
    head: Bounds<Pixels>,
    title: Option<(f32, String)>,
    count: Option<(f32, String)>,
    pub buttons: Vec<Button>,
    /// The button that has the keys.
    pub focused: Option<WalkCommand>,
    /// The text under the sticky lines, and the notes' column right of it.
    body: Bounds<Pixels>,
    column: Bounds<Pixels>,
    /// The middle of the rail.
    rail: f32,
    ways: Vec<Way>,
    exits: Vec<(f32, f32)>,
    pub stops: Vec<Stop>,
    pub jumps: Vec<JumpButton>,
    /// From a line's end to its note.
    leaders: Vec<[Point<Pixels>; 2]>,
    pub notes: Vec<Title>,
    pub card: Option<Card>,
    ask: Option<Button>,
    /// The rows of the step the user is on, whose ground goes on under the notes.
    lit: Vec<f32>,
    /// What the pointer raises.
    hot: Option<Bounds<Pixels>>,
}

/// What is under the pointer: a control and what it does, or a part of the Walkthrough that does nothing.
type Over = Option<(Bounds<Pixels>, WalkCommand)>;

impl WalkLayout {
    #[cfg(test)]
    pub fn title(&self) -> String { self.title.iter().map(|t| t.1.clone()).collect() }

    /// Its controls, in the order of the keys.
    fn controls(&self) -> impl Iterator<Item = &Button> { self.buttons.iter().chain(&self.ask) }
    #[cfg(test)]
    pub fn button(&self, does: WalkCommand) -> Option<&Button> { self.controls().find(|b| b.does == does) }

    /// The control after the focused one, or before it: the first or the last that can run where none is.
    fn after(&self, back: bool) -> Option<WalkCommand> {
        let all: Vec<&Button> = self.controls().collect();
        let at = self.focused.and_then(|f| all.iter().position(|b| b.does == f));
        let on = |b: &&&Button| b.on;
        if back { all.get(..at?)?.iter().rev().find(on) } else { all.get(at.map_or(0, |at| at + 1)..)?.iter().find(on) }.map(|b| b.does)
    }

    /// None where the Walkthrough has nothing.
    fn hit(&self, at: Point<Pixels>) -> Option<Over> {
        let control = |b: &Button| b.at.contains(&at).then_some((b.at, b.does));
        if self.head.contains(&at) { return Some(self.buttons.iter().find_map(control)); }
        if self.card.as_ref().is_some_and(|c| c.at.contains(&at)) { return Some(self.ask.as_ref().and_then(control)); }
        let goes = |b: Bounds<Pixels>, row: usize| b.contains(&at).then_some((b, WalkCommand::Select(row)));
        if self.column.contains(&at) { return Some(self.notes.iter().find_map(|n| goes(n.at, n.row))); }
        if !self.body.contains(&at) { return None; }
        self.jumps.iter().find_map(|j| goes(j.at, j.row)).or_else(|| self.stops.iter().find_map(|s| goes(s.at, s.row))).map(Some)
    }

    /// The title and how far the user is at the left, the buttons at the right. Where they do not fit, the count goes first, then
    /// the title is cut, then Previous and Next and at last Close are signs, and Show as Canvas is only in the menus.
    fn header(&mut self, m: &Letters, head: &WalkHead) {
        let (z, wide) = (m.zoom, f32::from(self.head.size.width));
        let (edge, gap) = if wide >= 620. * z { (20. * z, 12. * z) } else { (10. * z, 8. * z) };
        let title = m.wide(Set::Strong, TITLE.0, &head.title);
        let count = m.wide(Set::Sans, COUNT.0, &head.counted);
        let width = |label: &Option<String>| label.as_ref().map_or(LABEL.1 * z, |label| m.wide(Set::Strong, LABEL.0, label) + 2. * PAD * z);
        // What each step down leaves: the count, the words of Previous and Next, that of Close, Show as Canvas; the title's least.
        let shapes = [(true, true, true, true, f32::MAX), (false, true, true, true, 160.), (false, false, true, true, 90.), (false, false, false, true, 90.), (false, false, false, false, 0.)];
        let mut buttons = Vec::new();
        let mut counted = false;
        for (n, &(with, ways, close, canvas, least)) in shapes.iter().enumerate() {
            buttons = head.buttons().into_iter().filter(|b| canvas || b.0 != WalkCommand::ShowAsCanvas)
                .map(|(does, label, on)| { let words = match does { WalkCommand::Step(_) => ways, WalkCommand::Close => close, _ => true }; (does, words.then(|| label.to_owned()), on) }).collect::<Vec<_>>();
            let taken: f32 = buttons.iter().map(|b| width(&b.1) + gap).sum::<f32>() + 2. * edge + if with { count + gap } else { 0. };
            counted = with;
            if n + 1 == shapes.len() || taken + title.min(least * z) <= wide { break; }
        }
        for gone in [WalkCommand::Close, WalkCommand::Step(Step::Back)] {
            if buttons.iter().map(|b| width(&b.1) + gap).sum::<f32>() - gap + 2. * edge > wide { buttons.retain(|b| b.0 != gone); }
        }
        let (left, y) = (f32::from(self.head.left()), f32::from(self.head.top()) + (f32::from(self.head.size.height) - LABEL.1 * z) / 2.);
        let mut right = left + wide - edge;
        for (does, label, on) in buttons.into_iter().rev() {
            let w = width(&label);
            self.buttons.insert(0, Button { at: rect(right - w, y, w, LABEL.1 * z), does, label, on });
            right -= w + gap;
        }
        let x = left + edge;
        let room = right - x - if counted { count + gap } else { 0. };
        if room >= 24. * z {
            let shown = m.cut(Set::Strong, TITLE.0, &head.title, room);
            if counted { self.count = Some((x + m.wide(Set::Strong, TITLE.0, &shown) + gap, head.counted.clone())); }
            self.title = Some((x, shown));
        }
    }

    /// The open note in `w`, at most `high` high, at the origin: its text gives way first, then Ask, then its title's rows.
    fn open(&self, m: &Letters, note: &Note, (w, high): (f32, f32), ask: Option<(bool, &str)>, over: bool) -> (Card, Option<Button>) {
        let z = m.zoom;
        let (side, top, foot) = (CARD.0 * z, CARD.1 * z, CARD.2 * z);
        let room = (w - 2. * side).max(24. * z);
        let wrap = |set, size: f32, text: &str| -> Vec<String> { text.split('\n').flat_map(|text| m.rows(set, size, text, room).into_iter().map(move |at| text.get(at).unwrap_or_default().trim().to_owned())).collect() };
        let text = note.text.as_deref().map_or_else(Vec::new, |text| wrap(Set::Serif, READING.0, text));
        let whole = text.len() as f32 * READING.1 * z;
        let all = wrap(Set::Strong, HEADING.0, &note.title);
        let (mut titles, mut ask) = (all.len().min(3), ask.map(|(on, label)| (on, m.cut(Set::Strong, LABEL.0, label, room - 2. * PAD * z))).filter(|(_, label)| !label.is_empty()));
        // Everything but the text: above it and below.
        let around = |titles: usize, ask: bool| (
            top + titles as f32 * HEADING.1 * z + if note.changed { SMALL.1 * z } else { 0. } + if text.is_empty() { 0. } else { 6. * z },
            foot + if ask { (12. + LABEL.1) * z } else { 0. },
        );
        let least = whole.min(READING.1 * z);
        loop {
            let (above, below) = around(titles, ask.is_some());
            if above + below + least <= high { break; }
            if titles > 1 { titles -= 1; } else if ask.take().is_none() { break; }
        }
        let (above, below) = around(titles, ask.is_some());
        let tall = (above + whole + below).min(high);
        let shown = (tall - above - below).max(0.);
        let cut = all.len() > titles;
        let titles = all.iter().take(titles).enumerate().map(|(n, row)| if cut && n + 1 == titles { m.cut(Set::Strong, HEADING.0, &format!("{row}…"), room) } else { row.clone() }).collect();
        let ask = ask.map(|(on, label)| Button { at: rect(side, tall - foot - LABEL.1 * z, m.wide(Set::Strong, LABEL.0, &label) + 2. * PAD * z, LABEL.1 * z), does: WalkCommand::Ask, label: Some(label), on });
        (Card { at: rect(0., 0., w, tall), titles, changed: note.changed, text, body: rect(side, above, room, shown), scroll: 0., most: (whole - shown).max(0.), over }, ask)
    }
}

/// The rows of a pane's text as they are painted.
struct Rows<'a> { frame: &'a PaneFrame, window: &'a Window, metrics: Metrics<'a>, lines: Vec<usize>, band: f32 }

impl Rows<'_> {
    /// The middle of a line's first row, from the text's top; far above or below where that is not on screen.
    fn middle(&self, line: usize) -> f32 {
        let high = self.metrics.line_h;
        match self.frame.rows.iter().find(|r| r.number > 0 && r.number as usize - 1 == line) {
            Some(row) => (row.y + 0.5) * high,
            None if self.lines.first().is_none_or(|top| line <= *top) => -4. * high,
            None => f32::from(self.frame.geom.text.size.height) + 4. * high,
        }
    }

    fn shown(&self, middle: f32) -> bool { middle > self.band && middle < f32::from(self.frame.geom.text.size.height) }

    /// Where a line's text ends, with what is painted after it: from the text's left, and the middle of its last row on screen.
    fn end(&self, line: usize) -> Option<(f32, f32)> {
        let (f, m) = (self.frame, self.metrics);
        let (i, row) = f.rows.iter().enumerate().rev().find(|(_, row)| self.lines.get(row.y as usize) == Some(&line) && row.y * m.line_h >= self.band)?;
        let text = lenz_gpui::text_x(m, 0., f.hscroll) + native_x(self.window, m, row, f.row_parts.get(i).map_or(&[], Vec::as_slice), row.text.len());
        let after = f.inline.iter().filter(|a| !a.sticky && a.row == row.y).map(|a| inline_diagnostics::end(self.window, m, a));
        Some((after.fold(text, f32::max), (row.y + 0.5) * m.line_h))
    }
}

/// Whether a button at `x` at the pane's edge would lie over most of a line.
fn hides_most(x: f32, code: f32, wide: f32) -> bool { x < code + (wide - code) / 2. }

/// What the buttons after `line` need at the pane's edge: what stands after the line's text ends before them.
pub(super) fn buttons_room(window: &Window, g: &PaneGeom, mono: &Font, walk: &FileWalk, line: usize) -> f32 {
    let z = zoom();
    let all: f32 = walk.jumps.iter().filter(|j| j.line == line).map(|j| {
        register_reading_font(READING_SANS, window.text_system());
        let run = gpui::TextRun { len: j.label.len(), font: Set::Strong.font(mono), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
        f32::from(window.text_system().shape_line(j.label.clone().into(), px(JUMP.0 * z), &[run], None).width) + 24. * z
    }).sum();
    let wide = f32::from(g.text.size.width);
    if all == 0. || hides_most(wide + 4. * z - all, g.gutter() + 8., wide) { 0. } else { all + 8. * z }
}

/// The header takes two rows from a pane that keeps four.
pub(super) fn take_head(state: &State, g: &mut PaneGeom) {
    if g.rows < 6 || state.walk_head(g.pane).is_none() { return; }
    g.head = 2. * line_h();
    g.text.origin.y += px(g.head);
    g.text.size.height -= px(g.head);
    g.rows -= 2;
}

/// The rail in a file with steps, where the text keeps what the other columns leave it.
pub(super) fn take_rail(state: &State, tab: TabId, g: &mut PaneGeom) {
    if state.walk_head(g.pane).is_none() || f32::from(g.text.size.width) - RAIL * zoom() - num_w() - 16. < 40. { return; }
    if !state.agent_marks(tab).walk.is_empty() { g.rail = RAIL * zoom(); }
}

/// The notes' column beside a file with a rail, where the code keeps 64 columns.
pub(super) fn take_notes(g: &mut PaneGeom, char_w: f32) {
    let w = ((g.bar.1 - g.bar.0) / 3.).clamp(COLUMN.0 * zoom(), COLUMN.1 * zoom()).round();
    if g.rail == 0. || (f32::from(g.text.size.width) - g.gutter() - 16. - w) / char_w < CODE { return; }
    g.notes = w;
    g.text.size.width -= px(w);
}

impl ReaderView {
    /// The Walkthrough in the pane of `frame`; None in another, and without one.
    pub(super) fn walk_layout(&mut self, frame: &PaneFrame, window: &Window, cx: &App) -> Option<Rc<WalkLayout>> {
        let g = &frame.geom;
        let head = self.session.state().walk_head(g.pane)?;
        let palette = self.session.state().palette().clone();
        let inks = self.canvas_inks(&palette);
        let m = Letters::new(cx.text_system().clone(), self.font.clone(), self.char_w, zoom(), std::mem::take(&mut self.canvas_widths));
        let (z, text) = (m.zoom, g.text);
        let (left, top, wide, high) = (f32::from(text.left()), f32::from(text.top()), f32::from(text.size.width), f32::from(text.size.height));
        let band = frame.sticky.iter().map(|(row, _)| row.y + 1.).fold(0., f32::max) * line_h();
        let strip = if g.head > 0. { rect(g.bar.0, top - g.head, g.bar.1 - g.bar.0, g.head) } else { Bounds::default() };
        let mut l = WalkLayout {
            pane: g.pane, zoom: z, look: Look::new(&inks), inks, head: strip, title: None, count: None, buttons: Vec::new(), focused: None,
            body: rect(left, top + band, wide, high - band), column: rect(left + wide, top, g.notes, if g.notes > 0. { high } else { 0. }),
            rail: left + if g.rail > 0. { num_w() - fold_w() + g.rail / 2. } else { (num_w() - fold_w()) / 2. },
            ways: Vec::new(), exits: Vec::new(), stops: Vec::new(), jumps: Vec::new(), leaders: Vec::new(), notes: Vec::new(), card: None, ask: None,
            lit: frame.lit.iter().map(|y| y * line_h()).filter(|y| *y >= band).collect(), hot: self.agent_hover,
        };
        if g.head > 0. { l.header(&m, &head); }
        if !frame.agent.walk.is_empty() {
            let state = self.session.state();
            let lines = state.presentation_shown(g.pane).and_then(|t| Some(state.presentation_view(t.id())?.layout_rows(g.rows, state.wrap_cols(t)).rows.iter().map(|r| r.line).collect())).unwrap_or_default();
            let rows = Rows { frame, window, metrics: g.metrics(&self.font), lines, band };
            l.beside(&m, &frame.agent.walk, &rows);
            l.words(&m, &frame.agent.walk, &rows, self.session.walk_ask());
            // A note's text starts at its top, and stays as far down as there is text.
            let open = frame.agent.walk.notes.iter().find(|n| n.open).map(|n| (n.row, n.title.clone()));
            if self.walk_scroll.0 != open { self.walk_scroll = (open, 0.); }
            if let Some(card) = &mut l.card {
                self.walk_scroll.1 = self.walk_scroll.1.clamp(0., card.most);
                card.scroll = self.walk_scroll.1;
            }
        }
        if l.controls().all(|b| Some(b.does) != self.walk_focus) { self.walk_focus = None; }
        l.focused = self.walk_focus.filter(|_| self.crumb_focus.is_some());
        self.canvas_widths = m.into_widths();
        Some(Rc::new(l))
    }
}

impl WalkLayout {
    /// What stands beside the code: the numbers, the ways between them and the arrows to where a step ends.
    fn beside(&mut self, m: &Letters, walk: &FileWalk, rows: &Rows) {
        let (z, g) = (m.zoom, &rows.frame.geom);
        let top = f32::from(g.text.top());
        let room = if g.rail > 0. { g.rail - 2. * z } else { num_w() - fold_w() - 2. * z };
        let high = (CIRCLE * z).min(line_h() - 1.);
        for s in &walk.stops {
            let y = rows.middle(s.line);
            if !rows.shown(y) { continue; }
            let shown = m.cut(Set::Strong, NUMBER, &s.label, room - 8. * z);
            let label = m.wide(Set::Strong, NUMBER, &shown);
            let w = (label + 8. * z).clamp(high, room.max(high));
            let Some(&row) = s.rows.first() else { continue };
            self.stops.push(Stop { at: rect(self.rail - w / 2., top + y - high / 2., w, high), #[cfg(test)] label: s.label.clone(), when: s.when, changed: s.changed, row, shown: (shown, label) });
        }
        // On the line numbers there is no room for them.
        if g.rail == 0. { return; }
        for w in &walk.ways {
            let (a, b) = (rows.middle(w.from), rows.middle(w.to));
            self.ways.push(Way { top: top + a.min(b), end: top + a.max(b), past: w.past, solid: w.solid });
        }
        // Those the user has gone lie over the others.
        self.ways.sort_by_key(|w| w.past);
        self.exits.extend(walk.exits.iter().map(|e| (top + rows.middle(e.from), top + rows.middle(e.to))));
    }

    /// What says something: the buttons after the lines, the notes and the lines to them.
    fn words(&mut self, m: &Letters, walk: &FileWalk, rows: &Rows, ask: Option<(bool, &str)>) {
        let (z, g) = (m.zoom, &rows.frame.geom);
        let (left, top, wide, high) = (f32::from(g.text.left()), f32::from(g.text.top()), f32::from(g.text.size.width), f32::from(g.text.size.height));
        let code = g.gutter() + 8.;
        // Right of what stands at a line's end.
        let mut ends: std::collections::HashMap<usize, (f32, f32)> = Default::default();
        for at in walk.jumps.chunk_by(|a, b| a.line == b.line) {
            let Some((line, (end, y))) = at.first().and_then(|j| Some((j.line, rows.end(j.line)?))) else { continue };
            let tall = (JUMP.1 * z).min(line_h() - 1.);
            let shown: Vec<_> = at.iter().map(|j| { let label = m.cut(Set::Strong, JUMP.0, &j.label, (wide - code - 24. * z).max(0.)); (j.row, m.wide(Set::Strong, JUMP.0, &label) + 16. * z, label) }).collect();
            let all = shown.iter().map(|s| s.1 + 8. * z).sum::<f32>() - 8. * z;
            // Where the line goes on past the pane they stay at its edge, over the text, unless they would hide most of it: the
            // next step is there by the header too.
            let mut x = (end + 12. * z).min(wide - 4. * z - all);
            if hides_most(x, code, wide) && x < end { continue; }
            for (row, w, label) in shown {
                if x + w > wide { break; }
                self.jumps.push(JumpButton { at: rect(left + x, top + y - tall / 2., w, tall), row, label });
                x += w + 8. * z;
            }
            ends.insert(line, (x - 8. * z, y));
        }
        let open = walk.notes.iter().position(|n| n.open);
        let card = |l: &mut Self, (card, ask): (Card, Option<Button>), x: f32, y: f32| {
            let by = point(px(x), px(y));
            let moved = |b: Bounds<Pixels>| Bounds { origin: b.origin + by, size: b.size };
            l.ask = ask.map(|b| Button { at: moved(b.at), ..b });
            l.card = Some(Card { at: moved(card.at), body: moved(card.body), ..card });
        };
        if g.notes == 0. {
            let Some(note) = open.and_then(|at| walk.notes.get(at)) else { return };
            let (y, band) = (rows.middle(note.line), rows.band);
            if !rows.shown(y) { return; }
            // Under its line, or above it where there is more room.
            let (last, half) = (rows.end(note.line).map_or(y, |e| e.1), line_h() / 2.);
            let (under, over) = (high - last - half - 6. * z, y - half - band - 6. * z);
            let w = (COLUMN.1 * z).min(wide - 16. * z);
            let made = self.open(m, note, (w, under.max(over)), ask, true);
            let tall = f32::from(made.0.at.size.height);
            if made.0.titles.is_empty() || tall < (CARD.1 + HEADING.1) * z { return; }
            let y = if tall <= under || under >= over { last + half + 2. * z } else { y - half - 2. * z - tall };
            return card(self, made, left + code.min(wide - 8. * z - w).max(8. * z), top + y);
        }
        // The column: each note beside its line, or as near to it as the others leave it. A closed one is as high as a line, so
        // that those of neighbouring lines stay beside them.
        let mut made = open.and_then(|at| walk.notes.get(at)).map(|note| self.open(m, note, (g.notes - 12. * z, high - 2. * GAP * z), ask, false));
        let tall = made.as_ref().map_or(0., |c| f32::from(c.0.at.size.height));
        let middle = |note: &Note| Some(rows.middle(note.line)).filter(|y| rows.shown(*y));
        let wanted: Vec<(f32, f32)> = walk.notes.iter().map(|n| {
            let y = match middle(n) { Some(y) => y, None if rows.middle(n.line) < high / 2. => -4. * high, None => 4. * high };
            if n.open { (y - (CARD.1 + HEADING.1 / 2. + GAP) * z, tall + 2. * GAP * z) } else { (y - line_h() / 2., line_h()) }
        }).collect();
        let x = left + wide;
        for (note, y) in walk.notes.iter().zip(place_notes(&wanted, open, high, 0.)) {
            let Some(y) = y else { continue };
            let y = top + y + if note.open { GAP * z } else { 0. };
            let end = middle(note).and_then(|_| ends.get(&note.line).copied().or_else(|| rows.end(note.line)));
            let lead = |to: f32| end.map(|(end, from)| [point(px(left + end + 14. * z), px(top + from)), point(px(x + if note.open { 0. } else { 4. * z }), px(to))]).filter(|[a, b]| a.x + px(44. * z) < b.x);
            if note.open {
                self.leaders.extend(lead(y + (CARD.1 + HEADING.1 / 2.) * z));
                if let Some(made) = made.take() { card(self, made, x, y); }
            } else {
                self.leaders.extend(lead(y + line_h() / 2.));
                self.notes.push(Title { at: rect(x + 8. * z, y, g.notes - 16. * z, line_h()), row: note.row, title: note.title.clone(), changed: note.changed });
            }
        }
        for n in &mut self.notes { n.title = m.cut(Set::Sans, NOTE, &n.title, f32::from(n.at.size.width) - 16. * z - if n.changed { m.wide(Set::Sans, SMALL.0, CHANGED) + 10. * z } else { 0. }); }
    }
}

/// Moves what is painted to where the view is in its window.
type Flat = (f32, f32, f32, f32);

impl WalkLayout {
    /// Paints it over its pane, in a view whose corner is at `(x0, y0)`.
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, mono: &Font, (x0, y0): (f32, f32)) {
        let (z, look, p) = (self.zoom, &self.look, &self.inks.p);
        let flat = |b: Bounds<Pixels>| -> Flat { (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height)) };
        let mask = |b: Bounds<Pixels>| { let (x, y, w, h) = flat(b); Some(gpui::ContentMask { bounds: rect(x, y, w, h) }) };
        let mut b = Brush::new(&self.inks, mono, z);
        let (left, top, wide, _) = flat(self.column);
        if wide > 0. { for y in &self.lit { lenz_gpui::fill(window, left, top + y, wide, line_h(), code_core::agent::canvas::hues::lit(p, p.bg)); } }
        window.with_content_mask(mask(self.body), |window| {
            for w in &self.ways {
                let (thick, color) = match (w.past, w.solid) { (true, _) => (7. * z, look.accent), (_, true) => (2.5 * z, look.soft), _ => (5. * z, look.soft) };
                track(window, (x0 + self.rail - thick / 2., y0 + w.top, thick, w.end - w.top), thick, color, w.solid, look.ground);
            }
            for &(from, to) in &self.exits { exit(window, x0 + self.rail, y0 + from, y0 + to, z, look.soft); }
            for s in &self.stops { self.stop(window, cx, &mut b, flat(s.at), s); }
            for j in &self.jumps {
                let (x, y, w, h) = flat(j.at);
                panel(window, x, y, w, h, 6. * z, if self.hot == Some(j.at) { mix(look.ground, look.accent, 0.18) } else { look.ground }, Some(look.accent));
                b.write(window, cx, Set::Strong, (JUMP.0, h / z), (x + 8. * z, y), look.accent, &j.label, &[]);
            }
        });
        // Before the other notes, which its shadow would dim.
        if let Some(c) = &self.card { window.with_content_mask(mask(if c.over { self.body } else { Bounds::from_corners(point(self.body.left(), self.column.top()), self.column.bottom_right()) }), |window| self.card(window, cx, &mut b, &flat, c)); }
        // The text and the notes beside it are one for what goes from the one to the other.
        let both = Bounds::from_corners(self.body.origin, point(self.column.right().max(self.body.right()), self.body.bottom()));
        window.with_content_mask(mask(both), |window| for [from, to] in &self.leaders {
            let at = |p: &Point<Pixels>| (x0 + f32::from(p.x), y0 + f32::from(p.y));
            dotted(window, at(from), at(to), z, look.soft);
        });
        for n in &self.notes {
            let ((x, y, w, h), hot) = (flat(n.at), self.hot == Some(n.at));
            if hot { rounded(window, x, y, w, h, 6. * z, mix(look.ground, look.ink, 0.08)); }
            b.write(window, cx, Set::Sans, (NOTE, h / z), (x + 8. * z, y), if hot { look.ink } else { look.note }, &n.title, &[]);
            if n.changed { let room = b.width(window, Set::Sans, SMALL.0, CHANGED); b.write(window, cx, Set::Sans, (SMALL.0, h / z), (x + w - 8. * z - room, y), look.yellow, CHANGED, &[]); }
        }
        if self.head.size.height > px(0.) { window.with_content_mask(mask(self.head), |window| {
            let (x, y, w, h) = flat(self.head);
            lenz_gpui::fill(window, x, y, w, h, look.ground);
            lenz_gpui::fill(window, x, y + h - 1., w, 1., p.border);
            let row = y + (h - TITLE.1 * z) / 2.;
            if let Some((at, text)) = &self.title { b.write(window, cx, Set::Strong, TITLE, (x0 + at, row), look.ink, text, &[]); }
            if let Some((at, text)) = &self.count { b.write(window, cx, Set::Sans, COUNT, (x0 + at, row), look.soft, text, &[]); }
            for button in &self.buttons { self.control(window, cx, &mut b, flat(button.at), button); }
        }); }
    }

    fn stop(&self, window: &mut Window, cx: &mut App, b: &mut Brush<'_>, (x, y, w, h): Flat, s: &Stop) {
        let (z, look) = (self.zoom, &self.look);
        let quad = |window: &mut Window, out: f32, fill: gpui::Hsla, line: f32, color: u32| window.paint_quad(gpui::quad(rect(x - out, y - out, w + 2. * out, h + 2. * out), px(h / 2. + out), fill, px(line), rgb(color), BorderStyle::Solid));
        if s.when == When::Now { quad(window, 5.5 * z, gpui::Hsla { a: 0.28, ..lenz_gpui::color(look.accent) }, 0., look.accent); }
        let (ground, line, ink) = match s.when { When::Now => (look.accent, look.ink, look.on_accent), When::Past => (look.ground, look.ink, look.ink), When::Next => (look.ground, look.soft, look.soft) };
        let ground = if self.hot == Some(s.at) && s.when != When::Now { mix(ground, look.accent, 0.22) } else { ground };
        quad(window, 0., lenz_gpui::color(ground), 2.5 * z, if s.changed { look.yellow } else { line });
        let (text, wide) = &s.shown;
        if text.is_empty() { rounded(window, x + w / 2. - 3. * z, y + h / 2. - 3. * z, 6. * z, 6. * z, 3. * z, ink); }
        else { b.write(window, cx, Set::Strong, (NUMBER, h / z), (x + (w - wide) / 2., y), ink, text, &[]); }
    }

    fn card(&self, window: &mut Window, cx: &mut App, b: &mut Brush<'_>, flat: &impl Fn(Bounds<Pixels>) -> Flat, c: &Card) {
        let (z, look) = (self.zoom, &self.look);
        let (x, y, w, h) = flat(c.at);
        window.paint_drop_shadows(rect(x, y, w, h), gpui::Corners::all(px(12. * z)), &lenz_gpui::popup::shadows(&self.inks.p));
        panel(window, x, y, w, h, 12. * z, look.card, Some(look.accent));
        let (left, mut at) = (x + CARD.0 * z, y + CARD.1 * z);
        for row in &c.titles { b.write(window, cx, Set::Strong, HEADING, (left, at), look.card_ink, row, &[]); at += HEADING.1 * z; }
        if c.changed { b.write(window, cx, Set::Sans, SMALL, (left, at), look.card_yellow, CHANGED, &[]); }
        let (bx, by, bw, bh) = flat(c.body);
        if bh > 0. {
            window.with_content_mask(Some(gpui::ContentMask { bounds: rect(bx, by, bw, bh) }), |window| {
                for (n, row) in c.text.iter().enumerate() {
                    let top = n as f32 * READING.1 * z - c.scroll;
                    if top < bh && top + READING.1 * z > 0. { b.write(window, cx, Set::Serif, READING, (bx, by + top), look.card_ink, row, &[]); }
                }
            });
            // Cut where there is more, so that a row in half is not the only sign of it.
            if c.most > 0. { lenz_gpui::popup::scrollbar(window, bx, by, w - CARD.0 * z - 2. * z, bh, lenz_gpui::popup::Scrolled { total: (c.most + bh) as usize, first: c.scroll as usize, visible: bh as usize }, &self.inks.p); }
        }
        if let Some(ask) = &self.ask { self.control(window, cx, b, flat(ask.at), ask); }
    }

    /// A button: raised, or filled with the accent for Next, the way on.
    fn control(&self, window: &mut Window, cx: &mut App, b: &mut Brush<'_>, (x, y, w, h): Flat, button: &Button) {
        let (z, look, hues) = (self.zoom, &self.look, &self.inks.h);
        let (main, hot) = (button.on && button.does == WalkCommand::Step(Step::Next), button.on && self.hot == Some(button.at));
        let ground = match (main, hot) { (true, false) => look.accent, (true, true) => mix(look.accent, look.ink, 0.16), (_, true) => mix(hues.raised, hues.ink, 0.12), _ => hues.raised };
        panel(window, x, y, w, h, 7. * z, ground, (!main).then_some(hues.edge));
        let ink = if main { legible(look.on_accent, ground, far(ground), 4.5) } else if button.on { hues.ink } else { mix(hues.soft, hues.raised, 0.45) };
        match &button.label {
            Some(label) => b.write(window, cx, Set::Strong, LABEL, (x + PAD * z, y), ink, label, &[]),
            None => {
                let unit = SIGN * z / 16.;
                let cross: &[&[(f32, f32)]] = &[&[(4., 4.), (12., 12.)], &[(12., 4.), (4., 12.)]];
                let lines = match button.does { WalkCommand::Step(Step::Back) => sign(CommandId::CanvasBack), WalkCommand::Step(_) => sign(CommandId::CanvasNext), _ => None }.unwrap_or(cross);
                for line in lines { let line: Vec<_> = line.iter().map(|(a, b)| (x + (w - SIGN * z) / 2. + a * unit, y + (h - SIGN * z) / 2. + b * unit)).collect(); stroke(window, &line, 1.8 * unit, ink); }
            }
        }
        if self.focused == Some(button.does) { outline(window, x - 3. * z, y - 3. * z, w + 6. * z, h + 6. * z, 9. * z, look.accent, false); }
    }
}

/// The arrow from a step at `from` to the line at `to` where it ends, right before the code.
fn exit(window: &mut Window, rail: f32, from: f32, to: f32, z: f32, color: u32) {
    let down = if to < from { -z } else { z };
    let (a, b) = (from + 5. * down, to);
    let bend = |from: (f32, f32), by: (f32, f32), to: (f32, f32)| (0..=6).map(move |n| { let t = n as f32 / 6.; let at = |a: f32, b: f32, c: f32| (1. - t) * (1. - t) * a + 2. * t * (1. - t) * b + t * t * c; (at(from.0, by.0, to.0), at(from.1, by.1, to.1)) });
    let way: Vec<_> = bend((rail + 9. * z, a), (rail + 17. * z, a), (rail + 17. * z, a + 8. * down)).chain(bend((rail + 17. * z, b - 8. * down), (rail + 17. * z, b), (rail + 24. * z, b))).collect();
    stroke(window, &way, 2.5 * z, color);
    let mut head = PathBuilder::fill();
    head.move_to(point(px(rail + 31. * z), px(b)));
    for (x, y) in [(23., -5.), (23., 5.)] { head.line_to(point(px(rail + x * z), px(b + y * z))); }
    head.close();
    if let Ok(head) = head.build() { window.paint_path(head, rgb(color)); }
}

/// The line from the end of a line of code to its note: along the line, then, where the note had to move, up or down to it
/// before the column starts, clear of the open one.
fn dotted(window: &mut Window, from: (f32, f32), to: (f32, f32), z: f32, color: u32) {
    let mut path = PathBuilder::stroke(px(1.3 * z)).dash_array(&[px(2. * z), px(4. * z)]);
    path.move_to(point(px(from.0), px(from.1)));
    if (from.1 - to.1).abs() > 1. { for (x, y) in [(38., from.1), (18., to.1)] { path.line_to(point(px(to.0 - x * z), px(y))); } }
    path.line_to(point(px(to.0), px(to.1)));
    if let Ok(path) = path.build() { window.paint_path(path, rgb(color)); }
}

/// `5 steps` at the end of a file's row in the explorer, left of its other marks; without room after the name the number alone.
#[allow(clippy::too_many_arguments)]
pub(super) fn count(window: &mut Window, cx: &mut App, inks: &Inks, mono: &Font, steps: usize, (name, end, y): (f32, f32, f32), ground: u32) {
    let z = zoom();
    let mut b = Brush::new(inks, mono, z);
    let high = (BADGE.1 * z).min(line_h() - 2.);
    let words = if steps == 1 { "1 step".to_owned() } else { format!("{steps} steps") };
    let pill = |text: String| { let wide = b.width(window, Set::Strong, BADGE.0, &text) + 14. * z; (text, wide) };
    let (text, wide) = Some(pill(words)).filter(|(_, wide)| name + 6. * z + wide <= end).unwrap_or_else(|| pill(steps.to_string()));
    let (x, y, color) = (end - wide, y + (line_h() - high) / 2., Look::new(inks).count(ground));
    rounded(window, x, y, wide, high, high / 2., ground);
    outline(window, x, y, wide, high, high / 2., color, false);
    b.write(window, cx, Set::Strong, (BADGE.0, high / z), (x + 7. * z, y), color, &text, &[]);
}

impl ReaderView {
    /// What of the Walkthrough is at `at`, where nothing floats over it.
    fn walk_at(&self, at: Point<Pixels>) -> Option<Over> {
        let hit = self.walk.as_ref().filter(|_| self.modal.is_none())?.hit(at)?;
        let floats = self.panes.iter().any(|g| self.find_box(g).is_some_and(|b| b.bounds.contains(&at)) || self.preview_button(*g).is_some_and(|b| b.0.contains(&at)));
        let state = self.session.state();
        let popups = [self.completion_drawn.filter(|_| state.completion().is_some()).map(|c| c.0), self.completion_doc_drawn.filter(|_| state.completion().is_some()), self.code_actions_drawn.filter(|_| state.code_actions().is_some()).map(|c| c.0), self.doc_popup.as_ref().map(|d| d.bounds)];
        (!floats && !popups.into_iter().flatten().any(|b| b.contains(&at)) && self.divider_at(f32::from(at.x), f32::from(at.y)).is_none()).then_some(hit)
    }

    pub(super) fn over_walk(&self, at: Point<Pixels>) -> bool { self.walk_at(at).is_some() }
    pub(super) fn walk_hover(&self, at: Point<Pixels>) -> Option<Bounds<Pixels>> { self.walk_at(at)?.map(|hit| hit.0) }

    /// A press on it goes there and leaves the keys where they are, so that a Claude Code in the terminal can go on. `false`
    /// beside it: in the code that closes the note over the code, and goes on.
    pub(super) fn walk_down(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        match self.walk_at(at) {
            Some(Some((_, does))) => self.dispatch(Command::Walk(does), cx),
            Some(None) => {}
            None => {
                if self.walk_card_over() && self.panes.iter().any(|g| g.text.contains(&at)) { self.dispatch(Command::Walk(WalkCommand::Toggle), cx); }
                return false;
            }
        }
        cx.notify();
        true
    }

    fn walk_card_over(&self) -> bool { self.walk.as_ref().and_then(|l| l.card.as_ref()).is_some_and(|c| c.over) }

    /// The wheel over a note with more text than room scrolls it.
    pub(super) fn walk_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let over = self.over_walk(ev.position);
        let Some(most) = self.walk.as_ref().and_then(|l| l.card.as_ref()).filter(|c| over && c.most > 0. && c.at.contains(&ev.position)).map(|c| c.most) else { return false };
        let by = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y), ScrollDelta::Lines(p) => -p.y * 3. * line_h() };
        self.walk_scroll.1 = (self.walk_scroll.1 + by).clamp(0., most);
        cx.notify();
        true
    }

    /// Escape in the text closes the note that lies over the code, before it does anything else in the code.
    pub(super) fn walk_escape(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let elsewhere = self.log_focus || self.tree_focus || self.results_focus || self.find_focus.is_some() || self.crumb_focus.is_some() || self.input_state.capture.is_some();
        if k.key != "escape" || k.modifiers.modified() || elsewhere || !self.session.walk_escapes() || !self.walk_card_over() { return false; }
        self.dispatch(Command::Walk(WalkCommand::Toggle), cx);
        true
    }

    /// The keys of its buttons, which follow the breadcrumbs: Tab goes into them and on, Shift+Tab back, Enter or Space runs one
    /// and stays on it. The page keys scroll the open note. `false` for a key that is the breadcrumbs' or the text's.
    pub(super) fn walk_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &ev.keystroke;
        let Some(l) = self.walk.clone().filter(|l| self.crumb_focus.is_some_and(|(pane, _)| pane == l.pane) && !(k.modifiers.control || k.modifiers.platform || k.modifiers.alt)) else { return false };
        if let (Some(c), Some(way)) = (l.card.as_ref().filter(|c| c.most > 0.), match k.key.as_str() { "pageup" => Some(-1.), "pagedown" => Some(1.), _ => None }) {
            self.walk_scroll.1 = (self.walk_scroll.1 + way * (f32::from(c.body.size.height) - line_h()).max(line_h())).clamp(0., c.most);
            cx.notify();
            return true;
        }
        match (self.walk_focus, k.key.as_str(), k.modifiers.shift) {
            (None, "tab", false) => match l.after(false) { Some(first) => self.walk_focus = Some(first), None => return false },
            (None, ..) => return false,
            (_, "tab", false) | (_, "right", _) => self.walk_focus = l.after(false).or(self.walk_focus),
            (_, "tab", true) => {
                self.walk_focus = l.after(true);
                if self.walk_focus.is_none() { self.crumb_focus = self.last_crumb(l.pane); }
            }
            (_, "left", _) => self.walk_focus = l.after(true).or(self.walk_focus),
            (Some(does), "enter" | "space", _) => {
                // Asking goes to the terminal.
                if does == WalkCommand::Ask { (self.walk_focus, self.crumb_focus) = (None, None); }
                self.dispatch(Command::Walk(does), cx);
            }
            (_, key, _) => {
                (self.walk_focus, self.crumb_focus) = (None, None);
                return key == "escape" && { cx.notify(); true };
            }
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
thread_local! { static SIZED: std::cell::Cell<Option<&'static lenz_content::appearance::FontPreferences>> = const { std::cell::Cell::new(None) }; }

/// Another editor font size in a test's own thread.
#[cfg(test)]
pub(super) fn sized() -> Option<&'static lenz_content::appearance::FontPreferences> { SIZED.get() }
#[cfg(test)]
pub(super) fn size_for_test(size: Option<f32>) { SIZED.set(size.map(|font_size| &*Box::leak(Box::new(lenz_content::appearance::FontPreferences { font_size, ..Default::default() })))); }
