//! Canvases in the window: the ones Claude Code draws, one in each pane that shows one. What stands
//! where on the page comes from the core ([`code_core::agent::canvas::chart`]), as do its colours
//! ([`code_core::agent::canvas::hues`]) and what the keys do. Here are the measure of the fonts, the header, the scroll, the
//! presses and the painting. A page is laid out once for a width and kept until the canvas changes.
use super::*;
use code_core::agent::canvas::chart::{Area, Chart, Columns, Face, KeyPart, Mark, Measure, Piece, Plate, Route, Sheet, Sign, StopBox, Sure, Tone, chart, sheet_look};
use code_core::agent::canvas::hues::{Hues, Inks};
use code_core::agent::canvas::page::{Act, Hit, Page, Placed};
use code_core::agent::canvas::{CanvasView, Step, fitting};
use code_core::agent::walk::near;
use code_core::session::CanvasPane;
use gpui::{BorderStyle, PathBuilder, TextSystem, point, size};
use lenz_content::theme::{Palette, mix};
use lenz_content::wrap;
use lenz_gpui::markdown::{READING_SANS, READING_SERIF, panel, register_reading_font, rounded};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

pub(super) mod motion;

/// The page's measures that the core's do not have, at the editor's default font size: its left, right and top padding, the
/// header's rows and what stands between them.
const LEFT: f32 = 30.;
/// How much of a line's width one that needs no call has.
const THIN: f32 = 0.4;
const RIGHT: f32 = 32.;
const TOP: f32 = 22.;
const UNDER: f32 = 12.;
const TITLE: (f32, f32) = (21., 28.);
const LABEL: (f32, f32) = (13., 30.);
const GAP: f32 = 10.;
const ROWS: f32 = 8.;
/// The header is at most this wide, however wide the pane.
const WIDEST: f32 = 1180.;
/// A button's padding beside words and beside a sign alone, and the sign's size.
const PAD: f32 = 11.;
const PAD_SIGN: f32 = 8.;
const SIGN: f32 = 14.;
/// What a sign takes before a label.
const SIGN_ROOM: f32 = 21.;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> { Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) } }

/// The fonts of a canvas: Plex Sans, also at 600; Literata; the editor's own, also at 600.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Set { Sans, Strong, Serif, Mono, Bold }

impl Set {
    fn of(face: Face) -> Set {
        match face {
            Face::Title | Face::Stop | Face::EndTitle | Face::Tag | Face::Head | Face::Button => Set::Strong,
            Face::End | Face::Small => Set::Sans,
            Face::Name => Set::Bold,
            Face::Value | Face::Code => Set::Mono,
            Face::Reading => Set::Serif,
        }
    }

    pub fn font(self, mono: &Font) -> Font {
        let strong = |font: Font| Font { weight: gpui::FontWeight::SEMIBOLD, ..font };
        match self {
            Set::Sans => gpui::font(READING_SANS),
            Set::Strong => strong(gpui::font(READING_SANS)),
            Set::Serif => gpui::font(READING_SERIF),
            Set::Mono => mono.clone(),
            Set::Bold => strong(mono.clone()),
        }
    }
}

/// The widths of letters by font and size, kept between layouts.
pub(super) type Widths = HashMap<(Set, u32, char), f32>;

/// What texts take in the window. Plex Sans and Literata are measured letter by letter, the editor's font by columns.
pub(super) struct Letters { texts: Arc<TextSystem>, mono: Font, pub char_w: f32, pub zoom: f32, widths: RefCell<Widths> }

impl Letters {
    /// `zoom` is how much larger than written the sizes are, `char_w` what a column of the editor takes.
    pub fn new(texts: Arc<TextSystem>, mono: Font, char_w: f32, zoom: f32, mut widths: Widths) -> Letters {
        if widths.len() > 8192 { widths.clear(); }
        Letters { texts, mono, char_w, zoom, widths: RefCell::new(widths) }
    }
    pub fn into_widths(self) -> Widths { self.widths.into_inner() }

    fn column(&self, size: f32) -> f32 { self.char_w * size / 13. }

    /// `text` in `set`, whose letters are `size` high at the editor's default font size, as wide as it is painted.
    pub fn wide(&self, set: Set, size: f32, text: &str) -> f32 {
        if matches!(set, Set::Mono | Set::Bold) { return wrap::width(text) as f32 * self.column(size); }
        let at = size * self.zoom;
        let mut widths = self.widths.borrow_mut();
        let mut font = None;
        text.chars().map(|c| *widths.entry((set, at.to_bits(), c)).or_insert_with(|| {
            let font = *font.get_or_insert_with(|| self.texts.resolve_font(&self.font(set)));
            f32::from(self.texts.layout_width(font, px(at), c))
        })).sum()
    }

    fn font(&self, set: Set) -> Font {
        match set { Set::Sans | Set::Strong => register_reading_font(READING_SANS, &self.texts), Set::Serif => register_reading_font(READING_SERIF, &self.texts), _ => {} }
        set.font(&self.mono)
    }

    pub fn rows(&self, set: Set, size: f32, text: &str, room: f32) -> Vec<std::ops::Range<usize>> {
        if matches!(set, Set::Mono | Set::Bold) { return Columns.wrap(Face::Code, text, (room / self.column(size)).floor()); }
        if self.wide(set, size, text) <= room { return std::iter::once(0..text.len()).collect(); }
        let mut from = 0;
        let mut wrapper = self.texts.line_wrapper(self.font(set), px(size * self.zoom));
        let mut rows: Vec<_> = wrapper.wrap_line(&[gpui::LineFragment::text(text)], px(room.max(1.)), gpui::IndentAdjustment::NoIndent).map(|b| { let row = from..b.ix; from = b.ix; row }).collect();
        rows.push(from..text.len());
        rows
    }

    /// `text` with an ellipsis after as much of it as fits.
    pub fn cut(&self, set: Set, size: f32, text: &str, room: f32) -> String {
        if fitting(text, |start| self.wide(set, size, start) <= room).len() == text.len() { return text.to_owned(); }
        let cut = |start: &str| format!("{}…", start.trim_end());
        let shown = cut(fitting(text, |start| self.wide(set, size, &cut(start)) <= room));
        if self.wide(set, size, &shown) <= room { shown } else { String::new() }
    }
}

impl Measure for Letters {
    fn width(&self, face: Face, text: &str) -> f32 { self.wide(Set::of(face), face.size().0, text) }
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<std::ops::Range<usize>> { self.rows(Set::of(face), face.size().0, text, room) }
}

/// The left, the top, the width and the height of what is painted.
pub(super) type Flat = (f32, f32, f32, f32);

/// A row of text of the header; its place is the window's.
#[derive(Clone, Debug)]
struct Line { x: f32, y: f32, size: (f32, f32), strong: bool, tone: Tone, text: String }

/// A button of the header: where, what it does, its words or none for an arrow, and whether it can run now.
pub(super) type Button = (Bounds<Pixels>, CommandId, Option<&'static str>, bool);

/// The canvas of one pane, computed before painting and for hit-testing.
pub(super) struct CanvasLayout {
    pub pane: u8,
    pub tab: TabId,
    pub bounds: Bounds<Pixels>,
    /// It has the keys.
    pub focused: bool,
    pub zoom: f32,
    title: Vec<Line>,
    /// Which stop of how many, and how many are hidden.
    said: Vec<Line>,
    pub buttons: Vec<Button>,
    /// The switch between the canvas's states: each with its name, and whether it shows.
    pub states: Vec<(Bounds<Pixels>, String, bool)>,
    /// The switch between Lines and Sheet, the same way.
    pub looks: Vec<(Bounds<Pixels>, &'static str, bool)>,
    /// Where the stops are; they scroll there.
    pub body: Bounds<Pixels>,
    pub chart: Rc<Chart>,
    pub placed: Placed,
    /// The stop the user is on.
    at: usize,
    /// On its way here from another of its states. Everything above is as at the end of that.
    pub(super) moving: Option<motion::Moving>,
}

impl CanvasLayout {
    #[cfg(test)]
    pub fn title(&self) -> String { self.title.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ") }
    #[cfg(test)]
    pub fn said(&self) -> Vec<String> { self.said.iter().map(|l| l.text.clone()).collect() }
    #[cfg(test)]
    pub fn button(&self, id: CommandId) -> Option<Bounds<Pixels>> {
        let inside = self.chart.stops.iter().chain(&self.chart.cards).flat_map(|s| &s.controls).filter(|c| c.0 == id).map(|c| self.place(c.2));
        self.buttons.iter().filter(|b| b.1 == id).map(|b| b.0).chain(inside).next()
    }

    /// Where a part of the stops is in the window.
    pub fn place(&self, a: Area) -> Bounds<Pixels> { rect(f32::from(self.bounds.left()) + a.x, f32::from(self.body.top()) + a.y - self.placed.scroll, a.w, a.h) }

    /// What is at `at`, and where that is.
    pub fn hit(&self, at: gpui::Point<Pixels>) -> Option<(Bounds<Pixels>, Hit)> {
        if let Some(b) = self.buttons.iter().find(|b| b.0.contains(&at)) { return Some((b.0, Hit::Control(b.1))); }
        if let Some((n, s)) = self.states.iter().enumerate().find(|(_, s)| s.0.contains(&at)) { return Some((s.0, Hit::State(n))); }
        // The look that shows is no control.
        if let Some(s) = self.looks.iter().find(|s| s.0.contains(&at)) { return (!s.2).then_some((s.0, Hit::Control(CommandId::CanvasSheet))); }
        if !self.body.contains(&at) { return None; }
        let (x, y) = (at.x - self.bounds.left(), at.y - self.body.top());
        self.chart.hit(f32::from(x), f32::from(y) + self.placed.scroll, self.placed.across, self.at).map(|(area, hit)| (self.place(area), hit))
    }

    /// The ground of a stop in the window, as [`Self::hit`] has it.
    fn ground(&self, stop: &StopBox) -> Bounds<Pixels> {
        let a = self.chart.ground(stop);
        self.place(Area { x: a.x - if stop.side.is_some() { self.placed.across } else { 0. }, ..a })
    }
}

/// What stands in the header after the title.
enum Item { Button(CommandId, Option<&'static str>, bool), Said(String, f32), States(Vec<(String, f32, bool)>), Looks(Vec<(&'static str, f32, bool)>) }

impl ReaderView {
    /// The panes that show a canvas.
    fn canvas_panes(&self) -> Vec<(u8, CanvasPane<'_>, Bounds<Pixels>)> {
        self.panes.iter().filter_map(|g| Some((g.pane, self.session.state().canvas_in(g.pane)?, self.pane_bounds(g.pane)?))).collect()
    }

    pub(super) fn canvas_at(&self, at: gpui::Point<Pixels>) -> bool { self.canvas_panes().iter().any(|(.., bounds)| bounds.contains(&at)) }

    /// The canvases on screen. Of one that shows no more only its scroll is kept, and of a closed one nothing.
    pub(super) fn canvas_layouts(&mut self, cx: &mut Context<Self>) -> Vec<CanvasLayout> {
        let (mut kept, widths, mut motions) = (std::mem::take(&mut self.canvases), std::mem::take(&mut self.canvas_widths), std::mem::take(&mut self.canvas_motions));
        let now = self.session.state().animations().then(|| cx.background_executor().now());
        let panes = self.canvas_panes();
        motions.retain(|id, _| panes.iter().any(|(_, shown, _)| shown.tab == *id));
        kept.retain(|id, page| { if panes.iter().all(|(_, shown, _)| shown.tab != *id) { page.rest(); } self.session.state().tabs().iter().any(|t| t.id() == *id) });
        let m = Letters::new(cx.text_system().clone(), self.font.clone(), self.char_w, font_size() / 13., widths);
        let (keys, sheet) = (self.result_keys(), self.session.state().canvas_sheet());
        let out = panes.into_iter().map(|(pane, shown, bounds)| {
            let (view, focused) = (shown.view, keys && pane == self.session.state().focused_pane());
            let mut l = CanvasLayout::new(&m, kept.entry(shown.tab).or_default(), (pane, shown, bounds), focused, sheet);
            // Sheet shows another state at once.
            if !l.states.is_empty() { l.moving = motions.entry(l.tab).or_default().step(&l, view, now.filter(|_| !sheet)); }
            l
        }).collect();
        (self.canvases, self.canvas_widths, self.canvas_motions) = (kept, m.into_widths(), motions);
        out
    }

    /// Ends every way of a canvas to another state: what the user does next is done on what shows then.
    pub(super) fn canvas_rest(&mut self) { for motion in self.canvas_motions.values_mut() { motion.rest(); } }

    /// A key while a canvas has them that only moves the page; the others are the core's.
    pub(super) fn canvas_page(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let up = match name { "pageup" => true, "pagedown" => false, _ => return false };
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.focused) else { return false };
        let page = (f32::from(l.body.size.height) - 40. * l.zoom).max(20. * l.zoom);
        self.canvas_scroll(&l, if up { -page } else { page }, cx);
        true
    }

    fn canvas_scroll(&mut self, l: &CanvasLayout, by: f32, cx: &mut Context<Self>) {
        if self.canvases.get_mut(&l.tab).is_some_and(|page| page.scroll(by, l.placed.most)) { cx.notify(); }
    }

    /// The wheel over a canvas scrolls it, to its ends. `false` outside of all of them.
    pub(super) fn canvas_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&ev.position)) else { return false };
        self.canvas_rest();
        let (across, by) = match ev.delta { ScrollDelta::Pixels(p) => (-f32::from(p.x), -f32::from(p.y)), ScrollDelta::Lines(p) => (-p.x * 3. * line_h(), -p.y * 3. * line_h()) };
        self.canvas_scroll(&l, by, cx);
        if self.canvases.get_mut(&l.tab).is_some_and(|page| page.scroll_across(across, l.placed.most_across)) { cx.notify(); }
        self.result_move(ev.position, cx);
        true
    }

    /// A press in a canvas. `false` outside of all of them.
    pub(super) fn canvas_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&ev.position)) else { return false };
        if l.pane != self.session.state().focused_pane() { self.dispatch(Command::FocusPane(l.pane), cx); }
        cx.notify();
        self.canvas_rest();
        let hit = l.hit(ev.position).map(|h| h.1);
        let Some((page, view)) = self.canvases.get_mut(&l.tab).zip(self.session.state().canvas_of(l.tab)) else { return true };
        let acts = page.press(hit, ev.click_count, view, &l.chart);
        for act in acts { match act { Act::Run(id) => self.run(id, window, cx), Act::Do(command) => self.dispatch(Command::Canvas(command), cx) } }
        true
    }

    /// What the pointer raises at `at`, over a canvas.
    pub(super) fn canvas_hover(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        if !self.canvas_at(at) { return None; }
        let l = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&at))?;
        let (bounds, hit) = l.hit(at)?;
        let off = l.buttons.iter().any(|b| b.0 == bounds && !b.3) || l.states.iter().any(|s| s.0 == bounds && s.2);
        (!off && !matches!(hit, Hit::Inside(_))).then_some(bounds)
    }

    /// The colours of a canvas, worked out once for a theme.
    pub(super) fn canvas_inks(&mut self, p: &Palette) -> Rc<Inks> {
        if let Some(inks) = self.canvas_inks.as_ref().filter(|inks| inks.p == *p) { return inks.clone(); }
        let inks = Rc::new(Inks::new(p));
        self.canvas_inks = Some(inks.clone());
        inks
    }
}

impl CanvasLayout {
    fn new(m: &Letters, page: &mut Page, (pane, shown, bounds): (u8, CanvasPane<'_>, Bounds<Pixels>), focused: bool, sheet: bool) -> CanvasLayout {
        let (view, wide) = (shown.view, f32::from(bounds.size.width));
        let mut l = CanvasLayout { pane, tab: shown.tab, bounds, focused, zoom: m.zoom, title: Vec::new(), said: Vec::new(), buttons: Vec::new(), states: Vec::new(), looks: Vec::new(), body: bounds, chart: Rc::default(), placed: Placed::default(), at: view.at(), moving: None };
        l.header(m, &shown.title(), view, shown.file, sheet);
        let size = Sheet::window(m.zoom);
        l.chart = page.chart(view, [wide, m.zoom, m.char_w], sheet, || if sheet { sheet_look(view, wide, &size, m) } else { chart(view, wide, &size, m) });
        l.placed = page.place(view, &l.chart, f32::from(l.body.size.height), LEFT * m.zoom);
        l.body.size.height = px(l.placed.high);
        l
    }

    /// The title with the way through the stops beside it. Where they do not fit in one row, the title has rows of its own and
    /// the buttons flow under it. At most two thirds of the pane.
    fn header(&mut self, m: &Letters, title: &str, view: &CanvasView, file: bool, sheet: bool) {
        let z = m.zoom;
        let (x, top) = (f32::from(self.bounds.left()) + LEFT * z, f32::from(self.bounds.top()));
        let (wide, high) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let room = wide.min(WIDEST * z) - (LEFT + RIGHT) * z;
        let from = top + (TOP * z).min(high * 0.06);
        let free = (high * 0.6 - (from - top) - UNDER * z).max(0.);

        let mut groups = Vec::new();
        // First of all, so that it is there in a pane with room for little else.
        let states = view.states();
        if !states.is_empty() {
            let most = (room / states.len() as f32 - 2. * PAD * z).max(0.);
            groups.push(vec![Item::States(states.iter().enumerate().map(|(n, name)| { let name = m.cut(Set::Strong, LABEL.0, name, most); let w = m.wide(Set::Strong, LABEL.0, &name) + 2. * PAD * z; (name, w, n == view.state()) }).collect())]);
        }
        if view.rows() > 0 {
            let looks = [("Lines", !sheet), ("Sheet", sheet)].map(|(name, on)| (name, m.wide(Set::Strong, LABEL.0, name) + 2. * PAD * z, on));
            groups.push(vec![Item::Looks(looks.to_vec())]);
            let digits = "0".repeat(view.rows().to_string().len());
            let counter = m.wide(Set::Sans, LABEL.0, &format!("{} {digits} of {digits}", view.noun()));
            groups.push(vec![Item::Button(CommandId::CanvasBack, None, view.leads(Step::Back).is_some()), Item::Said(view.counted(), counter), Item::Button(CommandId::CanvasNext, None, view.leads(Step::Next).is_some())]);
            groups.push(vec![Item::Button(CommandId::ShowInFiles, Some(CommandId::ShowInFiles.label()), near(view).is_some())]);
            // Sheet shows every stop whole.
            if !sheet { groups.push(vec![Item::Button(CommandId::CanvasExpandAll, Some(view.expand_label()), true)]); }
            groups.push(vec![Item::Button(CommandId::SaveAs, Some(CommandId::SaveAs.label()), true)]);
            if file { groups.push(vec![Item::Button(CommandId::ShowInSource, Some(CommandId::ShowInSource.label()), true)]); }
            if let Some(hidden) = view.hides() { let w = m.wide(Set::Sans, LABEL.0, &hidden); groups.push(vec![Item::Said(hidden, w), Item::Button(CommandId::CanvasShowAll, Some("Show All"), true)]); }
        }
        let item = |i: &Item| match i { Item::Said(_, w) => *w, Item::States(all) => all.iter().map(|s| s.1).sum(), Item::Looks(all) => all.iter().map(|s| s.1).sum(), Item::Button(_, None, _) => (SIGN + 2. * PAD_SIGN) * z, Item::Button(id, Some(label), _) => m.wide(Set::Strong, LABEL.0, label) + (2. * PAD + if sign(*id).is_some() { SIGN_ROOM } else { 0. }) * z };
        let group = |g: &Vec<Item>| g.iter().map(item).sum::<f32>() + g.len().saturating_sub(1) as f32 * GAP * z;
        let apart = 18. * z;
        let title_w = m.wide(Set::Strong, TITLE.0, title);
        let all: f32 = groups.iter().map(|g| group(g) + apart).sum();

        let mut y = from;
        let put = |l: &mut Self, g: Vec<Item>, mut x: f32, y: f32| for i in g {
            let w = item(&i);
            match i {
                Item::Button(id, label, on) => l.buttons.push((rect(x, y, w, LABEL.1 * z), id, label, on)),
                Item::States(all) => { let mut x = x; for (name, w, on) in all { l.states.push((rect(x, y, w, LABEL.1 * z), name, on)); x += w; } }
                Item::Looks(all) => { let mut x = x; for (name, w, on) in all { l.looks.push((rect(x, y, w, LABEL.1 * z), name, on)); x += w; } }
                Item::Said(text, room) => { let w = m.wide(Set::Sans, LABEL.0, &text); l.said.push(Line { x: x + (room - w) / 2., y, size: LABEL, strong: false, tone: Tone::Soft, text }); }
            }
            x += w + GAP * z;
        };
        let line = |text: String, y: f32| Line { x, y, size: TITLE, strong: true, tone: Tone::Ink, text };
        if title_w + all <= room && LABEL.1 * z <= free {
            self.title.push(line(title.to_owned(), y + (LABEL.1 - TITLE.1) / 2. * z));
            let mut at = x + title_w + apart;
            for g in groups { let w = group(&g); put(self, g, at, y); at += w + apart; }
            y += LABEL.1 * z;
        } else {
            // The buttons' rows come before the title's second one, and its first one before them.
            let mut flow: Vec<Vec<(Vec<Item>, f32)>> = Vec::new();
            let mut used = f32::MAX;
            for g in groups.into_iter().filter(|g| group(g) <= room) {
                let w = group(&g);
                if used + w > room { flow.push(Vec::new()); used = 0.; }
                if let Some(row) = flow.last_mut() { row.push((g, used)); }
                used += w + apart;
            }
            let (row, under) = (TITLE.1 * z, (LABEL.1 + ROWS) * z);
            let first = usize::from(row <= free);
            flow.truncate(((free - first as f32 * row) / under).max(0.) as usize);
            let most = first.max(((free - flow.len() as f32 * under) / row).max(0.) as usize);
            let rows = m.rows(Set::Strong, TITLE.0, title, room.max(row));
            let cut = rows.len() > most;
            for (n, at) in rows.into_iter().take(most).enumerate() {
                let text = if cut && n + 1 == most { title.get(at.start..).unwrap_or_default() } else { title.get(at).unwrap_or_default() };
                self.title.push(line(m.cut(Set::Strong, TITLE.0, text.trim_end(), room.max(row)), y));
                y += row;
            }
            for row in flow { y += ROWS * z; for (g, at) in row { put(self, g, x + at, y); } y += LABEL.1 * z; }
        }
        if y > from { y += UNDER * z; }
        let y = y.max(top).min(top + high);
        self.body = rect(f32::from(self.bounds.left()), y, wide, top + high - y);
    }
}

/// What every part of the painting needs.
pub(super) struct Brush<'a> { pub inks: &'a Inks, pub mono: &'a Font, pub zoom: f32, fonts: [Option<Font>; 5] }

impl<'a> Brush<'a> {
    pub fn new(inks: &'a Inks, mono: &'a Font, zoom: f32) -> Brush<'a> { Brush { inks, mono, zoom, fonts: Default::default() } }
}

impl Brush<'_> {
    /// What `text` takes as [`Self::write`] paints it.
    pub fn width(&self, window: &Window, set: Set, size: f32, text: &str) -> f32 {
        let run = gpui::TextRun { len: text.len(), font: set.font(self.mono), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
        f32::from(window.text_system().shape_line(text.to_owned().into(), px(size * self.zoom), &[run], None).width)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write(&mut self, window: &mut Window, cx: &mut App, set: Set, size: (f32, f32), (x, y): (f32, f32), color: u32, text: &str, spans: &[(std::ops::Range<usize>, u32)]) {
        let mono = self.mono;
        let Some(font) = self.fonts.get_mut(set as usize) else { return };
        let font = font.get_or_insert_with(|| set.font(mono));
        let m = Metrics { font, font_size: size.0 * self.zoom, line_h: size.1 * self.zoom, num_w: 0. };
        if spans.is_empty() { lenz_gpui::text(window, cx, m, x, y, text, color); } else { lenz_gpui::colored_text(window, cx, m, color, x, y, text, spans, &[]); }
    }

    fn line(&mut self, window: &mut Window, cx: &mut App, (x0, y0): (f32, f32), l: &Line) {
        self.write(window, cx, if l.strong { Set::Strong } else { Set::Sans }, l.size, (x0 + l.x, y0 + l.y), self.inks.tone(l.tone), &l.text, &[]);
    }

    /// A text of the page at `(x, y)`, on `ground`.
    pub fn piece(&mut self, window: &mut Window, cx: &mut App, (x, y): (f32, f32), p: &Piece, ground: u32) {
        let spans: Vec<_> = p.spans.iter().map(|(at, capture)| (at.clone(), self.inks.span(*capture, ground))).collect();
        self.write(window, cx, Set::of(p.face), p.face.size(), (x, y), self.inks.on(p.tone, ground), &p.text, &spans);
    }

    /// A button: raised, and brighter under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, window: &mut Window, cx: &mut App, (x, y, w, h): (f32, f32, f32, f32), id: CommandId, label: Option<&str>, on: bool, hot: bool) {
        let (h_, z) = (self.inks.h, self.zoom);
        panel(window, x, y, w, h, 8. * z, if hot && on { mix(h_.raised, h_.ink, 0.12) } else { h_.raised }, Some(h_.edge));
        let color = if on { h_.ink } else { mix(h_.soft, h_.raised, 0.45) };
        let mut left = x + if label.is_some() { PAD } else { PAD_SIGN } * z;
        if let Some(sign) = sign(id) {
            let unit = SIGN * z / 16.;
            for way in sign { let way: Vec<_> = way.iter().map(|(a, b)| (left + a * unit, y + (h - SIGN * z) / 2. + b * unit)).collect(); stroke(window, &way, 1.8 * unit, color); }
            left += SIGN_ROOM * z;
        }
        if let Some(label) = label { self.write(window, cx, Set::Strong, LABEL, (left, y), color, label, &[]); }
    }
}

/// The switch between the states: raised as a button, with the one that shows in ink.
fn switch(window: &mut Window, cx: &mut App, b: &mut Brush<'_>, states: &[(Flat, &str, bool, bool)]) {
    let (Some((first, ..)), Some((last, ..))) = (states.first(), states.last()) else { return };
    let (h, z) = (b.inks.h, b.zoom);
    panel(window, first.0, first.1, last.0 + last.2 - first.0, first.3, 8. * z, h.raised, Some(h.edge));
    for &((x, y, w, high), name, on, hot) in states {
        if on || hot { rounded(window, x + 2. * z, y + 2. * z, w - 4. * z, high - 4. * z, 6. * z, if on { h.ink } else { mix(h.raised, h.ink, 0.12) }); }
        b.write(window, cx, Set::Strong, LABEL, (x + PAD * z, y), if on { h.ground } else { h.ink }, name, &[]);
    }
}

/// The sign of a control that has one, as lines in a square of 16.
pub(super) fn sign(id: CommandId) -> Option<&'static [&'static [(f32, f32)]]> {
    match id {
        CommandId::CanvasBack => Some(&[&[(10., 4.), (6., 8.), (10., 12.)]]),
        CommandId::CanvasNext => Some(&[&[(6., 4.), (10., 8.), (6., 12.)]]),
        CommandId::OpenCanvasCode => Some(&[&[(5.5, 4.5), (2., 8.), (5.5, 11.5)], &[(10.5, 4.5), (14., 8.), (10.5, 11.5)]]),
        _ => None,
    }
}

/// A line through `way`, round at its ends and corners.
pub(super) fn stroke(window: &mut Window, way: &[(f32, f32)], wide: f32, color: u32) {
    let mut path = PathBuilder::stroke(px(wide));
    for (i, (x, y)) in way.iter().enumerate() {
        if i == 0 { path.move_to(point(px(*x), px(*y))); } else { path.line_to(point(px(*x), px(*y))); }
        rounded(window, x - wide / 2., y - wide / 2., wide, wide, wide / 2., color);
    }
    if let Ok(path) = path.build() { window.paint_path(path, rgb(color)); }
}

/// The track of a line, `wide` across: filled where Lenz confirms the way, thin where it needs no call, open where Lenz
/// cannot confirm it, and with holes where it is planned.
pub(super) fn track(window: &mut Window, (x, y, w, h): (f32, f32, f32, f32), wide: f32, color: u32, sure: Sure, ground: u32) {
    if sure == Sure::Runs {
        let thin = wide * THIN;
        let (x, y, w, h) = if w > h { (x, y + (h - thin) / 2., w, thin) } else { (x + (w - thin) / 2., y, thin, h) };
        return rounded(window, x, y, w, h, thin / 2., color);
    }
    let said = sure == Sure::Said;
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(wide / 2.), rgb(if said { ground } else { color }), px(if said { wide / 4. } else { 0. }), rgb(color), BorderStyle::Solid));
    if sure != Sure::Planned { return; }
    for (from, long) in holes(w.max(h), wide) {
        let (x, y, w, h) = if w > h { (x + from, y + wide * 0.27, long, wide * 0.46) } else { (x + wide * 0.27, y + from, wide * 0.46, long) };
        rounded(window, x, y, w, h, wide * 0.23, ground);
    }
}

/// Where the holes of a planned track start that is `long`, and how long they are: whole ones, with the rest at both ends.
pub(super) fn holes(long: f32, wide: f32) -> impl Iterator<Item = (f32, f32)> {
    let (hole, apart) = (wide, wide * 0.85);
    let count = ((long - apart) / (hole + apart)).floor().clamp(0., 4096.);
    let from = (long - count * (hole + apart) + apart) / 2.;
    (0..count as usize).map(move |n| (from + n as f32 * (hole + apart), hole))
}

/// The ways of one line of a map that are equally sure, round where they turn: filled, open or with holes as [`track`] is.
/// First all in the line's colour, then what is open in them, so that they are one where they part.
fn routes(window: &mut Window, at: (f32, f32), routes: &[Route], (wide, color): (f32, u32), ground: u32, z: f32) {
    for r in routes { route(window, at, r, if r.sure == Sure::Runs { wide * THIN } else { wide }, color, None, z); }
    for r in routes {
        match r.sure {
            Sure::Confirmed | Sure::Runs => {}
            Sure::Said => route(window, at, r, wide / 2., ground, None, z),
            Sure::Planned => route(window, at, r, wide * 0.4, ground, Some([px(wide * 0.9), px(wide * 0.7)]), z),
        }
    }
}

fn route(window: &mut Window, (x, y): (f32, f32), route: &Route, wide: f32, color: u32, holes: Option<[Pixels; 2]>, z: f32) {
    let points: Vec<(f32, f32)> = route.points.iter().map(|p| (x + p.0, y + p.1)).collect();
    let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    let mut path = PathBuilder::stroke(px(wide));
    if let Some(holes) = holes { path = path.dash_array(&holes); }
    path.move_to(at(*first));
    for corner in points.windows(3) {
        let &[a, b, c] = corner else { continue };
        let long = |p: (f32, f32)| (p.0 - b.0).abs() + (p.1 - b.1).abs();
        let round = (20. * z).min(long(a) / 2.).min(long(c) / 2.);
        let from = |p: (f32, f32)| (b.0 + (p.0 - b.0).clamp(-round, round), b.1 + (p.1 - b.1).clamp(-round, round));
        path.line_to(at(from(a)));
        path.curve_to(at(from(c)), at(b));
    }
    path.line_to(at(*last));
    if let Ok(path) = path.build() { window.paint_path(path, rgb(color)); }
}

/// How wide a line of a map is and its colour: one that has the colour of another is narrower, one without a name thin.
fn line_of(h: &Hues, hue: Option<u8>, again: bool) -> (f32, u32) {
    match hue.and_then(|hue| h.line.get(usize::from(hue))) { Some(color) if again => (6., *color), Some(color) => (10., *color), None => (4., h.soft) }
}

/// Paints a canvas at the window's origin `(x0, y0)`; `hot` is what the pointer raises.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, mono: &Font, inks: &Inks, (x0, y0): (f32, f32), l: &CanvasLayout, hot: Option<Bounds<Pixels>>) {
    let (h, z) = (inks.h, l.zoom);
    let mut b = Brush::new(inks, mono, z);
    let flat = |b: Bounds<Pixels>| (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let (x, y, w, high) = flat(l.bounds);
    lenz_gpui::fill(window, x, y, w, high, h.ground);
    for line in l.title.iter().chain(&l.said) { b.line(window, cx, (x0, y0), line); }
    for (at, id, label, on) in &l.buttons { b.button(window, cx, flat(*at), *id, *label, *on, hot == Some(*at)); }
    switch(window, cx, &mut b, &l.states.iter().map(|(at, name, on)| (flat(*at), name.as_str(), *on, hot == Some(*at))).collect::<Vec<_>>());
    switch(window, cx, &mut b, &l.looks.iter().map(|(at, name, on)| (flat(*at), *name, *on, hot == Some(*at))).collect::<Vec<_>>());
    let body = flat(l.body);
    if l.placed.scroll > 0. { lenz_gpui::fill(window, x, body.1, w, 1., h.edge); }
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(body.0, body.1, body.2, body.3) }), |window| {
        if let Some(moving) = &l.moving {
            let (chart, placed, rests, cover) = moving.under(l);
            ways(window, body, &h, chart, placed, z);
            stops(window, cx, &mut b, body, l, (chart, placed), None, &|n| rests(n).then_some((0., 0.)));
            window.paint_quad(gpui::fill(rect(body.0, body.1, body.2, body.3), gpui::Hsla { a: cover, ..lenz_gpui::color(h.ground) }));
            stops(window, cx, &mut b, body, l, (&l.chart, &l.placed), None, &|n| moving.from(n));
        } else {
            // Sheet's page lies under all of it, and what the pointer raises on it under the ways, then the code's boxes.
            if let Some(a) = l.chart.page {
                let top = body.1 - l.placed.scroll;
                panel(window, body.0 + a.x, top + a.y, a.w, a.h, 12. * z, h.raised, Some(h.edge));
                for stop in l.chart.stops.iter().filter(|s| hot == Some(l.ground(s))) { rounded(window, body.0 + a.x + 6. * z, top + stop.top, a.w - 12. * z, stop.high, 8. * z, sheet_hot(&h)); }
                let code = b.inks.p.bg;
                for a in l.chart.boxes.iter().filter(|a| top + a.y < body.1 + body.3 && top + a.y + a.h > body.1) { panel(window, body.0 + a.x, top + a.y, a.w, a.h, 8. * z, code, Some(h.edge)); }
            }
            // A map's stop lies on its ways, so what the pointer raises comes before them.
            for stop in l.chart.stops.iter().filter(|s| s.side.is_some() && hot == Some(l.ground(s))) { let (x, y, w, high) = flat(l.ground(stop)); rounded(window, x, y, w, high, 10. * z, raised(&h)); }
            ways(window, body, &h, &l.chart, &l.placed, z);
            stops(window, cx, &mut b, body, l, (&l.chart, &l.placed), hot, &|_| Some((0., 0.)));
        }
        let side = body.1 - l.placed.side + 5. * z;
        if let Some(a) = l.chart.side_card { panel(window, body.0 + a.x, side + a.y, a.w, a.h, 12. * z, h.raised, Some(h.edge)); }
        for p in &l.chart.side { b.piece(window, cx, (body.0 + p.area.x, side + p.area.y), p, h.ground); }
    });
    if l.placed.most_across > 0. { sideways(window, body, &l.placed, l.chart.wide, &inks.p, z); }
    // At the pane's foot it has a line over it, as the header has one under it once the stops scroll.
    let foot = body.1 + l.placed.key;
    if l.placed.key == l.placed.high && l.placed.most > 0. { lenz_gpui::fill(window, x, foot, w, 1., h.edge); }
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(body.0, body.1, body.2, y + high - body.1) }), |window| for k in &l.chart.key { key(window, cx, &mut b, (body.0, foot), k); });
    if l.placed.most > 0. { lenz_gpui::popup::scrollbar(window, body.0, body.1, body.2, body.3, lenz_gpui::popup::Scrolled { total: (l.placed.most + body.3) as usize, first: l.placed.scroll as usize, visible: body.3 as usize }, &inks.p); }
}

/// The lines of a chart in `body`.
fn ways(window: &mut Window, body: Flat, h: &Hues, chart: &Chart, placed: &Placed, z: f32) {
    let page = (body.0, body.1 - placed.scroll);
    let ground = if chart.page.is_some() { h.raised } else { h.ground };
    for t in chart.tracks.iter().filter(|t| t.end >= placed.scroll - 8. * z && t.top <= placed.scroll + body.3 + 8. * z) {
        let (wide, color) = match t.hue.and_then(|hue| h.line.get(usize::from(hue))) { Some(color) => (8. * z, *color), None => (5. * z, h.soft) };
        track(window, (page.0 + t.x - wide / 2., page.1 + t.top - wide / 2., wide, t.end - t.top + wide), wide, color, t.sure, ground);
        // Sheet's ways go down to the next figure.
        if chart.sheet { let (x, y) = (page.0 + t.x, page.1 + t.end); stroke(window, &[(x - 5. * z, y - z), (x, y + 5. * z), (x + 5. * z, y - z)], 2.2 * z, color); }
    }
    for of in chart.routes.chunk_by(|a, b| (a.hue, a.again, a.sure) == (b.hue, b.again, b.sure)) {
        let Some(first) = of.first() else { continue };
        let (wide, color) = line_of(h, first.hue, first.again);
        routes(window, (page.0 - placed.across, page.1), of, (wide * z, color), ground, z);
    }
}

/// The stops of a chart in `body`, then its cards: those that `by` says how far from their places to paint.
#[allow(clippy::too_many_arguments)]
fn stops(window: &mut Window, cx: &mut App, b: &mut Brush<'_>, body: Flat, l: &CanvasLayout, (chart, placed): (&Chart, &Placed), hot: Option<Bounds<Pixels>>, by: &dyn Fn(usize) -> Option<(f32, f32)>) {
    for (n, stop) in chart.stops.iter().chain(&chart.cards).enumerate() {
        let Some((x, y)) = by(n) else { continue };
        let top = stop.top + y - placed.scroll;
        if top + stop.high < -8. * b.zoom || top > body.3 + 8. * b.zoom { continue; }
        stop_at(window, cx, b, (body.0 + x - if stop.side.is_some() { placed.across } else { 0. }, body.1 + y - placed.scroll), l, stop, hot);
    }
}

/// The ground of a stop under the pointer.
fn raised(h: &Hues) -> u32 { mix(h.ground, h.raised, 0.6) }

/// The same on Sheet's page, across it.
fn sheet_hot(h: &Hues) -> u32 { mix(h.raised, h.ink, 0.07) }

/// How far a map is scrolled sideways, at the foot of the stops' part of the pane.
fn sideways(window: &mut Window, (x, y, w, high): Flat, placed: &Placed, wide: f32, p: &Palette, z: f32) {
    let bar = lenz_content::scrollbar::Scrollbar { total: f64::from(wide + placed.most_across), top: f64::from(placed.across), visible: f64::from(wide) };
    let Some((start, long)) = bar.thumb(w, (24. * z).min(w)) else { return };
    let thick = 5. * z;
    rounded(window, x + start, y + high - thick - 2. * z, long, thick, thick / 2., mix(lenz_gpui::popup::colors(p).0, p.fg, 0.38));
}

/// A part of the key, whose top left is `from`: the sign as the drawing has it, and its words.
fn key(window: &mut Window, cx: &mut App, b: &mut Brush<'_>, from: (f32, f32), k: &KeyPart) {
    let (h, z) = (b.inks.h, b.zoom);
    let (x, y, wide) = (from.0 + k.at.x, from.1 + k.at.y, 8. * z);
    match k.sign {
        Sign::Here | Sign::Stop | Sign::Ahead | Sign::Data | Sign::Start | Sign::Changes | Sign::Several | Sign::Meet => if let Some(m) = k.sign.mark(k.at) { mark(window, b.inks, from, &m, k.sign == Sign::Ahead, true, z); },
        Sign::End | Sign::Back => under(window, &h, (x, y + k.at.h / 2.), k.sign == Sign::Back, z),
        // Upright, as the ways run down the page.
        Sign::Track(sure) => track(window, (x + (k.at.w - wide) / 2., y, wide, k.at.h), wide, h.soft, sure, h.ground),
        Sign::Line { hue, again } => { let (wide, color) = line_of(&h, hue, again); let wide = wide * 0.8 * z; track(window, (x, y + (k.at.h - wide) / 2., k.at.w, wide), wide, color, Sure::Confirmed, h.ground); }
        Sign::Paths => for (n, color) in h.line.iter().take(2).enumerate() { track(window, (x + n as f32 * (wide + 4. * z), y, wide, k.at.h), wide, *color, Sure::Confirmed, h.ground); },
        // A hollow number, as Sheet has beside a stop's code.
        Sign::Number => panel(window, x, y, k.at.w, k.at.h, k.at.h / 2., h.ground, Some(h.soft)),
        Sign::Example | Sign::Ran | Sign::Words => {}
    }
    b.piece(window, cx, (from.0 + k.text.area.x, from.1 + k.text.area.y), &k.text, h.ground);
}

/// The sign before a way that ends early, or with `back` goes back; `cy` is its middle.
fn under(window: &mut Window, h: &Hues, (x, cy): (f32, f32), back: bool, z: f32) {
    if back {
        let spot = |a: f32, b: f32| (x + a * z, cy + (b - 8.) * z);
        let turn = (0..=8).map(|n| { let t = n as f32 / 8. * std::f32::consts::PI; spot(13. + 4.5 * t.sin(), 8.5 + 4.5 * t.cos()) });
        let way: Vec<_> = std::iter::once(spot(2., 13.)).chain(turn).chain([spot(6., 4.)]).collect();
        stroke(window, &way, 3. * z, h.soft);
        stroke(window, &[spot(9., 1.), spot(5.5, 4.), spot(9., 7.5)], 3. * z, h.soft);
    } else {
        lenz_gpui::fill(window, x + z, cy - 2.5 * z, 17. * z, 5. * z, h.soft);
        lenz_gpui::fill(window, x + 16.5 * z, cy - 6. * z, 5. * z, 12. * z, h.soft);
    }
}

/// A stop: its ground when it is open or under the pointer, its mark on the lines, and what it says.
fn stop_at(window: &mut Window, cx: &mut App, b: &mut Brush<'_>, page: (f32, f32), l: &CanvasLayout, stop: &StopBox, hot: Option<Bounds<Pixels>>) {
    let (h, z, p) = (b.inks.h, b.zoom, &b.inks.p);
    let at = |a: &Area| (page.0 + a.x, page.1 + a.y, a.w, a.h);
    let ground = if let Some(card) = &stop.card {
        let (x, y, w, high) = at(card);
        panel(window, x, y, w, high, 12. * z, h.raised, Some(h.edge));
        h.raised
    } else if hot == Some(l.ground(stop)) && l.chart.page.is_some() {
        sheet_hot(&h)
    } else if hot == Some(l.ground(stop)) {
        let [left, right] = l.chart.text;
        let ground = raised(&h);
        if stop.side.is_none() {
            rounded(window, page.0 + left - 14. * z, page.1 + stop.top - 5. * z, right - left + 26. * z, stop.high + 2. * z, 12. * z, ground);
        }
        ground
    } else if l.chart.page.is_some() { h.raised } else { h.ground };
    if stop.mark.area.w > 0. { mark(window, b.inks, page, &stop.mark, stop.ahead, l.focused, z); }
    for r in &stop.lines {
        let (Some(&(x, y)), Some(&(end, _))) = (r.points.first(), r.points.last()) else { continue };
        let (wide, color) = line_of(&h, r.hue, r.again);
        let wide = wide * 0.7 * z;
        track(window, (page.0 + x, page.1 + y - wide / 2., end - x, wide), wide, color, r.sure, ground);
    }
    let mut lit = Vec::new();
    for (area, plate) in &stop.plates {
        let (x, y, w, high) = at(area);
        match plate {
            Plate::Example => panel(window, x, y, w, high, 6. * z, ground, Some(h.edge)),
            Plate::Tag => panel(window, x, y, w, high, high / 2., ground, Some(h.soft)),
            Plate::Asked => rounded(window, x, y, w, high, 9. * z, h.ink),
            Plate::Code => panel(window, x, y, w, high, 8. * z, p.bg, Some(h.edge)),
            Plate::Lit => { lenz_gpui::fill(window, x + 1., y, w - 2., high, h.lit); lit.push(area.y..area.y + area.h); }
            Plate::Card => panel(window, x, y, w, high, 12. * z, h.raised, Some(h.edge)),
        }
    }
    for (area, back) in &stop.signs { let (x, y, _, high) = at(area); under(window, &h, (x, y + high / 2.), *back, z); }
    for piece in &stop.pieces {
        let on = match piece.tone { Tone::Code | Tone::Number if lit.iter().any(|at| at.contains(&piece.area.y)) => h.lit, Tone::Code | Tone::Number => p.bg, _ => ground };
        b.piece(window, cx, (page.0 + piece.area.x, page.1 + piece.area.y), piece, on);
    }
    for (id, label, area) in &stop.controls { let place = l.place(*area); b.button(window, cx, at(area), *id, Some(label), true, hot == Some(place)); }
}

pub(super) fn mark(window: &mut Window, inks: &Inks, page: (f32, f32), m: &Mark, ahead: bool, focused: bool, z: f32) {
    let (h, a) = (&inks.h, m.area);
    let (x, y) = (page.0 + a.x, page.1 + a.y);
    let hue = m.hue.and_then(|hue| h.line.get(usize::from(hue))).copied().unwrap_or(h.soft);
    let radius = if m.bar { 2. * z } else if m.square { 4. * z } else { a.w.min(a.h) / 2. };
    if m.ring {
        let ring = (a.h * 0.28).min(5. * z);
        let color = gpui::Hsla { a: if focused { 0.36 } else { 0.18 }, ..lenz_gpui::color(hue) };
        window.paint_quad(gpui::quad(rect(x - ring, y - ring, a.w + 2. * ring, a.h + 2. * ring), px(radius + ring), color, px(0.), gpui::transparent_black(), BorderStyle::Solid));
    }
    if m.bar { return rounded(window, x, y, a.w, a.h, radius, h.soft); }
    let line = if ahead { h.soft } else { h.ink };
    window.paint_quad(gpui::quad(rect(x, y, a.w, a.h), px(radius), rgb(if m.filled { hue } else { h.ground }), px((a.w.min(a.h) * 0.23).min(4. * z)), rgb(line), BorderStyle::Solid));
    if m.dot { let dot = (a.h * 0.28).min(6. * z); rounded(window, x + (a.w - dot) / 2., y + (a.h - dot) / 2., dot, dot, dot / 2., line); }
}
