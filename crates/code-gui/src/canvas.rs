//! Canvases in the window: a trace's and the ones an Agent draws in a chat, one in each pane that shows one. What stands
//! where on the page comes from the core ([`code_core::agent::canvas::chart`]), as do its colours
//! ([`code_core::agent::canvas::hues`]) and what the keys do. Here are the measure of the fonts, the header, the scroll, the
//! presses and the painting. A page is laid out once for a width and kept until the canvas changes.
use super::*;
use super::sketch::rect;
use code_core::agent::canvas::chart::{Area, Chart, Columns, Face, Mark, Measure, Piece, Plate, Sheet, StopBox, Tone, chart};
use code_core::agent::canvas::hues::{Hues, hues, legible};
use code_core::agent::canvas::{Canvas, CanvasView, one_row};
use code_core::agent::lineage::Step;
use code_core::session::CanvasCommand;
use code_core::tabs::ResultOf;
use gpui::{BorderStyle, PathBuilder, TextSystem, point};
use lenz_content::highlight::Capture;
use lenz_content::theme::{Palette, contrast, mix};
use lenz_content::wrap;
use lenz_gpui::markdown::{READING_SANS, READING_SERIF, panel, register_reading_font, rounded};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// The page's measures that the core's do not have, at the editor's default font size: its left, right and top padding, the
/// header's rows and what stands between them.
const LEFT: f32 = 30.;
const RIGHT: f32 = 32.;
const TOP: f32 = 22.;
const UNDER: f32 = 12.;
const TITLE: (f32, f32) = (21., 28.);
const SMALL: (f32, f32) = (12.5, 18.);
const LABEL: (f32, f32) = (13., 30.);
const GAP: f32 = 10.;
const ROWS: f32 = 8.;
/// A button's padding beside words and beside a sign alone, and the sign's size.
const PAD: f32 = 11.;
const PAD_SIGN: f32 = 8.;
const SIGN: f32 = 14.;

/// The fonts of a canvas: Plex Sans, also at 600; Literata; the editor's own, also at 600.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Set { Sans, Strong, Serif, Mono, Bold }

impl Set {
    fn of(face: Face) -> Set {
        match face {
            Face::Title | Face::EndTitle | Face::Tag | Face::Head | Face::Button => Set::Strong,
            Face::End | Face::Small => Set::Sans,
            Face::Name => Set::Bold,
            Face::Value | Face::Code => Set::Mono,
            Face::Reading => Set::Serif,
        }
    }

    fn font(self, mono: &Font) -> Font {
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
struct Letters { texts: Arc<TextSystem>, mono: Font, char_w: f32, zoom: f32, widths: RefCell<Widths> }

impl Letters {
    fn column(&self, size: f32) -> f32 { self.char_w * size / 13. }

    /// `text` in `set`, whose letters are `size` high at the editor's default font size, as wide as it is painted.
    fn wide(&self, set: Set, size: f32, text: &str) -> f32 {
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

    fn rows(&self, set: Set, size: f32, text: &str, room: f32) -> Vec<std::ops::Range<usize>> {
        if matches!(set, Set::Mono | Set::Bold) { return Columns.wrap(Face::Code, text, (room / self.column(size)).floor()); }
        if self.wide(set, size, text) <= room { return std::iter::once(0..text.len()).collect(); }
        let mut from = 0;
        let mut wrapper = self.texts.line_wrapper(self.font(set), px(size * self.zoom));
        let mut rows: Vec<_> = wrapper.wrap_line(&[gpui::LineFragment::text(text)], px(room.max(1.)), gpui::IndentAdjustment::NoIndent).map(|b| { let row = from..b.ix; from = b.ix; row }).collect();
        rows.push(from..text.len());
        rows
    }

    /// `text` with an ellipsis after as much of it as fits.
    fn cut(&self, set: Set, size: f32, text: &str, room: f32) -> String {
        if self.wide(set, size, text) <= room { return text.to_owned(); }
        let mut text = text.to_owned();
        while text.pop().is_some() { let cut = format!("{}…", text.trim_end()); if self.wide(set, size, &cut) <= room { return cut; } }
        text
    }
}

impl Measure for Letters {
    fn width(&self, face: Face, text: &str) -> f32 { self.wide(Set::of(face), face.size().0, text) }
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<std::ops::Range<usize>> { self.rows(Set::of(face), face.size().0, text, room) }
}

/// The colours of a canvas in one theme.
pub(super) struct Inks { p: Palette, h: Hues, spans: RefCell<HashMap<(Capture, u32), u32>> }

impl Inks {
    fn new(p: &Palette) -> Inks { Inks { p: *p, h: hues(p), spans: RefCell::default() } }

    fn tone(&self, tone: Tone) -> u32 {
        let h = &self.h;
        match tone { Tone::Ink => h.ink, Tone::Soft => h.soft, Tone::Ground => h.ground, Tone::Yellow => h.yellow, Tone::Red => h.red, Tone::Code => self.p.fg, Tone::Number => legible(self.p.num_fg, self.p.bg, self.p.fg, 3.2) }
    }

    /// The theme's colour for code, so that it reads on `ground`: a comment may stand back.
    fn span(&self, capture: Capture, ground: u32) -> u32 {
        *self.spans.borrow_mut().entry((capture, ground)).or_insert_with(|| {
            let toward = if contrast(ground, 0xffffff) > contrast(ground, 0) { 0xffffff } else { 0 };
            legible(self.p.syntax_color(capture), ground, toward, if matches!(capture, Capture::Comment | Capture::DocComment) { 3.2 } else { 4.5 })
        })
    }
}

/// What the window keeps of a canvas between frames, by its tab.
#[derive(Default)]
pub(super) struct CanvasTab {
    scroll: f32,
    /// The trace and the stop last laid out, and whether that was open: the page follows when it is another one.
    seen: Option<(u64, usize, bool)>,
    /// Where the pressed stop's top is on the page as it shows: there it stays when it opens.
    hold: Option<f32>,
    /// The stop the last press went to, for a second press on it.
    pressed: Option<usize>,
    kept: Option<(Kept, Rc<Chart>)>,
}

/// What a chart was laid out for: which canvas, as it was then, in which width, zoom and width of a column.
struct Kept { canvas: Arc<Canvas>, generation: u64, size: [f32; 3] }

/// A row of text of the header or of a trace that has no answer yet; its place is the window's.
#[derive(Clone, Debug)]
pub(super) struct Line { x: f32, y: f32, size: (f32, f32), strong: bool, tone: Tone, pub text: String }

/// What a press does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Control(CommandId),
    /// Goes to the stop a way leads back to.
    Back(usize),
    Stop(usize),
    /// In the text or the code of the stop the user is on: only a second press does something.
    Inside(usize),
}

/// A button of the header: where, what it does, its words or none for an arrow, and whether it can run now.
pub(super) type Button = (Bounds<Pixels>, CommandId, Option<&'static str>, bool);

/// The canvas of one pane, computed before painting and for hit-testing.
pub(super) struct CanvasLayout {
    pub pane: u8,
    pub tab: TabId,
    pub bounds: Bounds<Pixels>,
    /// It has the keys.
    pub focused: bool,
    zoom: f32,
    title: Vec<Line>,
    /// Which stop of how many, and how many are hidden.
    said: Vec<Line>,
    /// What there is to know of a trace's answer, or what a trace without one says.
    told: Vec<Line>,
    /// The line of `told` that a light moves over, and since when.
    live: Option<Duration>,
    pub buttons: Vec<Button>,
    /// Where the stops are; they scroll there.
    pub body: Bounds<Pixels>,
    pub chart: Rc<Chart>,
    pub scroll: f32,
    /// The furthest it scrolls, and how far the column at the right has moved with it.
    pub most: f32,
    side: f32,
    /// The stop the user is on.
    at: usize,
}

impl CanvasLayout {
    #[cfg(test)]
    pub fn title(&self) -> String { self.title.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ") }
    #[cfg(test)]
    pub fn said(&self) -> Vec<String> { self.said.iter().map(|l| l.text.clone()).collect() }
    #[cfg(test)]
    pub fn told(&self) -> Vec<String> { self.told.iter().map(|l| l.text.clone()).collect() }
    #[cfg(test)]
    pub fn button(&self, id: CommandId) -> Option<Bounds<Pixels>> {
        let inside = self.chart.stops.iter().flat_map(|s| &s.controls).filter(|c| c.0 == id).map(|c| self.place(c.2));
        self.buttons.iter().filter(|b| b.1 == id).map(|b| b.0).chain(inside).next()
    }

    /// Where a part of the stops is in the window.
    pub fn place(&self, a: Area) -> Bounds<Pixels> { rect(f32::from(self.bounds.left()) + a.x, f32::from(self.body.top()) + a.y - self.scroll, a.w, a.h) }

    /// The ground of a stop, from the lines to the end of its text's room.
    fn ground(&self, stop: &StopBox) -> Area {
        let ([_, right], z) = (self.chart.text, self.zoom);
        Area { x: LEFT * z, y: stop.top, w: right + 12. * z - LEFT * z, h: stop.high }
    }

    /// What is at `at`, and where that is.
    pub fn hit(&self, at: gpui::Point<Pixels>) -> Option<(Bounds<Pixels>, Hit)> {
        if let Some(b) = self.buttons.iter().find(|b| b.0.contains(&at)) { return Some((b.0, Hit::Control(b.1))); }
        if !self.body.contains(&at) { return None; }
        let stop = self.chart.stops.iter().find(|s| self.place(self.ground(s)).contains(&at))?;
        let over = |a: &Area| Some(self.place(*a)).filter(|b| b.contains(&at));
        let inner = stop.controls.iter().find_map(|c| Some((over(&c.2)?, Hit::Control(c.0)))).or_else(|| stop.back.iter().find_map(|b| Some((over(&b.0)?, Hit::Back(b.1)))));
        if inner.is_some() { return inner; }
        let all = self.place(self.ground(stop));
        let code = stop.plates.iter().filter(|p| p.1 == Plate::Code).map(|p| p.0.y);
        let said = stop.pieces.iter().filter(|p| matches!(p.face, Face::Reading | Face::Head)).map(|p| p.area.y);
        let head = code.chain(said).chain(stop.controls.iter().map(|c| c.2.y)).fold(f32::MAX, f32::min);
        let inside = stop.row == self.at && f32::from(at.y) >= f32::from(self.place(Area { y: head, ..Area::default() }).top());
        Some((all, if inside { Hit::Inside(stop.row) } else { Hit::Stop(stop.row) }))
    }
}

/// What stands in the header after the title.
enum Item { Button(CommandId, Option<&'static str>, bool), Said(String, f32) }

impl ReaderView {
    /// The panes that show a canvas, or a trace that is to become one.
    fn canvas_panes(&self) -> Vec<(u8, TabId, Bounds<Pixels>)> {
        let state = self.session.state();
        self.panes.iter().filter_map(|g| {
            let tab = state.shown(g.pane)?;
            let shows = state.canvas_of(tab.id()).is_some() || tab.result_of() == Some(&ResultOf::Shared) && state.lineage().is_some();
            shows.then_some((g.pane, tab.id(), self.pane_bounds(g.pane)?))
        }).collect()
    }

    pub(super) fn canvas_at(&self, at: gpui::Point<Pixels>) -> bool { self.canvas_panes().iter().any(|(.., bounds)| bounds.contains(&at)) }

    /// The canvases on screen. Of one that shows no more only its scroll is kept, and of a closed one nothing.
    pub(super) fn canvas_layouts(&mut self, cx: &mut Context<Self>) -> Vec<CanvasLayout> {
        let mut kept = std::mem::take(&mut self.canvases);
        let panes = self.canvas_panes();
        kept.retain(|id, tab| { if panes.iter().all(|(_, shown, _)| shown != id) { tab.kept = None; } self.session.state().tabs().iter().any(|t| t.id() == *id) });
        let mut widths = std::mem::take(&mut self.canvas_widths);
        if widths.len() > 8192 { widths.clear(); }
        let m = Letters { texts: cx.text_system().clone(), mono: self.font.clone(), char_w: self.char_w, zoom: font_size() / 13., widths: RefCell::new(widths) };
        let keys = self.result_keys();
        let out = panes.into_iter().filter_map(|(pane, id, bounds)| self.canvas_layout(&m, kept.entry(id).or_default(), (pane, id, bounds), keys && pane == self.session.state().focused_pane())).collect();
        (self.canvases, self.canvas_widths) = (kept, m.widths.into_inner());
        out
    }

    fn canvas_layout(&self, m: &Letters, tab: &mut CanvasTab, (pane, id, bounds): (u8, TabId, Bounds<Pixels>), focused: bool) -> Option<CanvasLayout> {
        let state = self.session.state();
        let view = state.canvas_of(id);
        let trace = state.lineage().filter(|_| state.tabs().iter().any(|t| t.id() == id && t.result_of() == Some(&ResultOf::Shared)));
        let title = match (trace, view) { (Some(trace), _) => trace.title(), (None, view) => view?.canvas().title.clone() };
        let mut l = CanvasLayout { pane, tab: id, bounds, focused, zoom: m.zoom, title: Vec::new(), said: Vec::new(), told: Vec::new(), live: None, buttons: Vec::new(), body: bounds, chart: Rc::default(), scroll: 0., most: 0., side: 0., at: view.map_or(0, CanvasView::at) };
        let actions = trace.map_or_else(Vec::new, |t| t.actions(self.session.recording()));
        l.header(m, &one_row(&title), view, actions.into_iter().map(|(id, label)| (id, label, self.session.disabled(id).is_none())), trace.and_then(|t| t.aside()));
        let Some(view) = view else {
            if let Some(trace) = trace.and_then(|t| Some((t.waiting()?, t.wait.since().elapsed()))) { l.waits(m, trace.0, trace.1); }
            (tab.scroll, tab.seen, tab.kept) = (0., None, None);
            return Some(l);
        };
        let size = [f32::from(bounds.size.width), m.zoom, m.char_w];
        let same = |k: &Kept| Arc::ptr_eq(&k.canvas, view.canvas()) && k.generation == view.generation() && k.size == size;
        if !tab.kept.as_ref().is_some_and(|(k, _)| same(k)) {
            let page = chart(view, size[0], &Sheet::window(m.zoom), m);
            tab.kept = Some((Kept { canvas: view.canvas().clone(), generation: view.generation(), size }, Rc::new(page)));
        }
        l.chart = tab.kept.as_ref().map(|(_, page)| page.clone()).unwrap_or_default();
        let (high, below) = (f32::from(l.body.size.height), LEFT * m.zoom);
        l.most = (l.chart.high.max(l.chart.side_high) + below - high).max(0.);
        let seen = Some((trace.map_or(0, |t| t.request), l.at, view.is_open(l.at)));
        let held = tab.hold.take();
        if tab.seen != seen && let Some(stop) = l.chart.stops.iter().find(|s| s.row == l.at) {
            if let Some(held) = held { tab.scroll = stop.top - held; }
            // As little as it takes to show the stop, and its top where the pane does not hold it.
            let (top, end) = (stop.top - 5. * m.zoom, stop.top + stop.high);
            tab.scroll = tab.scroll.max(end - high).min(top);
        }
        tab.seen = seen;
        tab.scroll = tab.scroll.clamp(0., l.most);
        l.scroll = tab.scroll;
        l.side = l.scroll.min((l.chart.side_high + below - high).max(0.));
        Some(l)
    }

    /// A key while a canvas has them that only moves the page; the others are the core's.
    pub(super) fn canvas_page(&mut self, name: &str, cx: &mut Context<Self>) -> bool {
        let up = match name { "pageup" => true, "pagedown" => false, _ => return false };
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.focused) else { return false };
        let page = (f32::from(l.body.size.height) - 40. * l.zoom).max(20. * l.zoom);
        self.canvas_scroll(&l, if up { -page } else { page }, cx);
        true
    }

    fn canvas_scroll(&mut self, l: &CanvasLayout, by: f32, cx: &mut Context<Self>) {
        let to = (l.scroll + by).clamp(0., l.most);
        if to != l.scroll && let Some(tab) = self.canvases.get_mut(&l.tab) { tab.scroll = to; cx.notify(); }
    }

    /// The wheel over a canvas scrolls it, to its ends. `false` outside of all of them.
    pub(super) fn canvas_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&ev.position)) else { return false };
        self.canvas_scroll(&l, match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y), ScrollDelta::Lines(p) => -p.y * 3. * line_h() }, cx);
        self.result_move(ev.position, cx);
        true
    }

    /// A press in a canvas. `false` outside of all of them.
    pub(super) fn canvas_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&ev.position)) else { return false };
        if l.pane != self.session.state().focused_pane() { self.dispatch(Command::FocusPane(l.pane), cx); }
        cx.notify();
        let hit = l.hit(ev.position).map(|h| h.1);
        let stop = match hit { Some(Hit::Stop(row) | Hit::Inside(row)) => Some(row), _ => None };
        let Some(tab) = self.canvases.get_mut(&l.tab) else { return true };
        // The page may have moved under the pointer since the first press.
        let pressed = if ev.click_count > 1 && tab.pressed.is_some() { tab.pressed } else { tab.pressed = stop; None };
        let mut held = |row: usize| tab.hold = l.chart.stops.iter().find(|s| s.row == row).map(|s| s.top - l.scroll);
        match (pressed, hit) {
            (Some(row), _) => {
                if ev.click_count > 2 { return true; }
                let open = |r: &Self| r.session.state().canvas_of(l.tab).is_some_and(|v| v.at() == row && v.is_open(row));
                held(row);
                if l.at != row { self.dispatch(Command::Canvas(CanvasCommand::Select(row)), cx); }
                if !open(self) { self.dispatch(Command::Canvas(CanvasCommand::Toggle), cx); }
                self.run(CommandId::OpenResultCode, window, cx);
            }
            (None, Some(Hit::Control(id))) => self.run(id, window, cx),
            (None, Some(Hit::Back(row))) => self.dispatch(Command::Canvas(CanvasCommand::Select(row)), cx),
            (None, Some(Hit::Stop(row))) => {
                held(row);
                self.dispatch(Command::Canvas(if row == l.at { CanvasCommand::Toggle } else { CanvasCommand::Select(row) }), cx);
            }
            (None, Some(Hit::Inside(_)) | None) => {}
        }
        true
    }

    /// What the pointer raises at `at`, over a canvas.
    pub(super) fn canvas_hover(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        if !self.canvas_at(at) { return None; }
        let l = self.canvas_layouts(cx).into_iter().find(|l| l.bounds.contains(&at))?;
        let (bounds, hit) = l.hit(at)?;
        let off = l.buttons.iter().any(|b| b.0 == bounds && !b.3);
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
    /// The title with the way through the stops beside it, and at the right what a trace offers. Where they do not fit in one
    /// row, the title has rows of its own and the buttons flow under it. At most two thirds of the pane.
    fn header(&mut self, m: &Letters, title: &str, view: Option<&CanvasView>, actions: impl Iterator<Item = (CommandId, &'static str, bool)>, aside: Option<String>) {
        let z = m.zoom;
        let (x, top) = (f32::from(self.bounds.left()) + LEFT * z, f32::from(self.bounds.top()));
        let (wide, high) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let room = wide.min(1180. * z) - (LEFT + RIGHT) * z;
        let from = top + (TOP * z).min(high * 0.06);
        let free = (high * 0.6 - (from - top) - UNDER * z).max(0.);

        let mut groups = Vec::new();
        if let Some(view) = view.filter(|v| v.rows() > 0) {
            let digits = "0".repeat(view.rows().to_string().len());
            let counter = m.wide(Set::Sans, LABEL.0, &format!("Stop {digits} of {digits}"));
            groups.push(vec![Item::Button(CommandId::CanvasBack, None, view.leads(Step::Back).is_some()), Item::Said(view.counted(), counter), Item::Button(CommandId::CanvasNext, None, view.leads(Step::Next).is_some())]);
            if let Some(hidden) = view.hides() { let w = m.wide(Set::Sans, LABEL.0, &hidden); groups.push(vec![Item::Said(hidden, w), Item::Button(CommandId::CanvasShowAll, Some("Show All"), true)]); }
        }
        let after = groups.len();
        groups.extend(actions.map(|(id, label, on)| vec![Item::Button(id, Some(label), on)]));
        let item = |i: &Item| match i { Item::Said(_, w) => *w, Item::Button(_, None, _) => (SIGN + 2. * PAD_SIGN) * z, Item::Button(_, Some(label), _) => m.wide(Set::Strong, LABEL.0, label) + 2. * PAD * z };
        let group = |g: &Vec<Item>| g.iter().map(item).sum::<f32>() + g.len().saturating_sub(1) as f32 * GAP * z;
        let apart = 18. * z;
        let title_w = m.wide(Set::Strong, TITLE.0, title);
        let all: f32 = groups.iter().map(|g| group(g) + apart).sum();

        let mut y = from;
        let put = |l: &mut Self, g: Vec<Item>, mut x: f32, y: f32| for i in g {
            let w = item(&i);
            match i {
                Item::Button(id, label, on) => l.buttons.push((rect(x, y, w, LABEL.1 * z), id, label, on)),
                Item::Said(text, room) => { let w = m.wide(Set::Sans, LABEL.0, &text); l.said.push(Line { x: x + (room - w) / 2., y, size: LABEL, strong: false, tone: Tone::Soft, text }); }
            }
            x += w + GAP * z;
        };
        let line = |text: String, y: f32| Line { x, y, size: TITLE, strong: true, tone: Tone::Ink, text };
        if title_w + all <= room && LABEL.1 * z <= free {
            self.title.push(line(title.to_owned(), y + (LABEL.1 - TITLE.1) / 2. * z));
            // What a trace offers stands at the page's end.
            let mut end = x + room;
            let acts = groups.split_off(after);
            let mut at = x + title_w + apart;
            for g in groups { let w = group(&g); put(self, g, at, y); at += w + apart; }
            for g in acts.into_iter().rev() { end -= group(&g); put(self, g, end, y); end -= GAP * z; }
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
        if let Some(aside) = aside {
            let small = SMALL.1 * z;
            let most = ((free - (y - from) - 4. * z) / small).max(0.) as usize;
            if most > 0 { y += 4. * z; }
            for at in m.rows(Set::Sans, SMALL.0, &aside, room.max(row_least(z))).into_iter().take(most) {
                self.told.push(Line { x, y, size: SMALL, strong: false, tone: Tone::Soft, text: aside.get(at).unwrap_or_default().trim_end().to_owned() });
                y += small;
            }
        }
        if y > from { y += UNDER * z; }
        let y = y.max(top).min(top + high);
        self.body = rect(f32::from(self.bounds.left()), y, wide, top + high - y);
    }

    /// How a trace goes, or why it has no answer: what it does now, then as many of the last reports as there is room for.
    fn waits(&mut self, m: &Letters, w: code_core::agent::lineage::panel::Waiting, since: Duration) {
        let z = m.zoom;
        let (x, mut y) = (f32::from(self.bounds.left()) + LEFT * z, f32::from(self.body.top()) + 5. * z);
        let room = (f32::from(self.bounds.size.width).min(860. * z) - (LEFT + RIGHT) * z).max(row_least(z));
        let (size, tone) = ((14., 22.), if w.failed { Tone::Red } else { Tone::Soft });
        let mut end = x;
        for at in m.rows(Set::Sans, size.0, &w.status, room) {
            let text = w.status.get(at).unwrap_or_default().trim_end().to_owned();
            end = x + m.wide(Set::Sans, size.0, &text);
            self.told.push(Line { x, y, size, strong: false, tone, text });
            y += size.1 * z;
        }
        if let Some(meter) = w.meter {
            // A light over one row only.
            if self.told.len() == 1 { self.live = Some(since); }
            let at = if end + 18. * z + m.wide(Set::Sans, SMALL.0, &meter) <= x + room { (end + 18. * z, y - (size.1 + SMALL.1) / 2. * z) } else { y += SMALL.1 * z; (x, y - SMALL.1 * z) };
            self.told.push(Line { x: at.0, y: at.1, size: SMALL, strong: false, tone: Tone::Soft, text: meter });
        }
        y += 8. * z;
        let rows: Vec<String> = w.notes.iter().flat_map(|note| m.rows(Set::Sans, SMALL.0, note, room).into_iter().filter_map(|at| Some(note.get(at)?.trim_end().to_owned()))).collect();
        let shown = ((f32::from(self.body.bottom()) - y) / (SMALL.1 * z)).max(0.) as usize;
        for text in rows.iter().skip(rows.len().saturating_sub(shown)) {
            self.told.push(Line { x, y, size: SMALL, strong: false, tone: Tone::Soft, text: text.clone() });
            y += SMALL.1 * z;
        }
    }
}

/// The least room for a text in a pane too narrow for one.
fn row_least(z: f32) -> f32 { 24. * z }

/// What every part of the painting needs.
struct Brush<'a> { inks: &'a Inks, mono: &'a Font, zoom: f32, fonts: [Option<Font>; 5] }

impl Brush<'_> {
    #[allow(clippy::too_many_arguments)]
    fn write(&mut self, window: &mut Window, cx: &mut App, set: Set, size: (f32, f32), (x, y): (f32, f32), color: u32, text: &str, spans: &[(std::ops::Range<usize>, u32)]) {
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
    fn piece(&mut self, window: &mut Window, cx: &mut App, (x, y): (f32, f32), p: &Piece, ground: u32) {
        let spans: Vec<_> = p.spans.iter().map(|(at, capture)| (at.clone(), self.inks.span(*capture, ground))).collect();
        self.write(window, cx, Set::of(p.face), p.face.size(), (x, y), self.inks.tone(p.tone), &p.text, &spans);
    }

    /// A button: raised, and brighter under the pointer.
    #[allow(clippy::too_many_arguments)]
    fn button(&mut self, window: &mut Window, cx: &mut App, (x, y, w, h): (f32, f32, f32, f32), id: CommandId, label: Option<&str>, on: bool, hot: bool) {
        let (h_, z) = (self.inks.h, self.zoom);
        panel(window, x, y, w, h, 8. * z, if hot && on { mix(h_.raised, h_.ink, 0.12) } else { h_.raised }, Some(h_.edge));
        let color = if on { h_.ink } else { mix(h_.soft, h_.raised, 0.45) };
        let sign: Option<&[&[(f32, f32)]]> = match id {
            CommandId::CanvasBack => Some(&[&[(10., 4.), (6., 8.), (10., 12.)]]),
            CommandId::CanvasNext => Some(&[&[(6., 4.), (10., 8.), (6., 12.)]]),
            CommandId::OpenResultCode => Some(&[&[(5.5, 4.5), (2., 8.), (5.5, 11.5)], &[(10.5, 4.5), (14., 8.), (10.5, 11.5)]]),
            _ => None,
        };
        let mut left = x + if label.is_some() { PAD } else { PAD_SIGN } * z;
        if let Some(sign) = sign {
            let unit = SIGN * z / 16.;
            for way in sign { let way: Vec<_> = way.iter().map(|(a, b)| (left + a * unit, y + (h - SIGN * z) / 2. + b * unit)).collect(); stroke(window, &way, 1.8 * unit, color); }
            left += 21. * z;
        }
        if let Some(label) = label { self.write(window, cx, Set::Strong, LABEL, (left, y), color, label, &[]); }
    }
}

/// A line through `way`, round at its ends and corners.
fn stroke(window: &mut Window, way: &[(f32, f32)], wide: f32, color: u32) {
    let mut path = PathBuilder::stroke(px(wide));
    for (i, (x, y)) in way.iter().enumerate() {
        if i == 0 { path.move_to(point(px(*x), px(*y))); } else { path.line_to(point(px(*x), px(*y))); }
        rounded(window, x - wide / 2., y - wide / 2., wide, wide, wide / 2., color);
    }
    if let Ok(path) = path.build() { window.paint_path(path, rgb(color)); }
}

/// The track of a line, `wide` across: filled where Lenz confirms the way, open where only the Agent says so.
fn track(window: &mut Window, (x, y, w, h): (f32, f32, f32, f32), wide: f32, color: u32, solid: bool, ground: u32) {
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(wide / 2.), rgb(if solid { color } else { ground }), px(if solid { 0. } else { wide / 4. }), rgb(color), BorderStyle::Solid));
}

/// Paints a canvas at the window's origin `(x0, y0)`; `hot` is what the pointer raises.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, mono: &Font, inks: &Inks, (x0, y0): (f32, f32), l: &CanvasLayout, hot: Option<Bounds<Pixels>>) {
    let (h, z) = (inks.h, l.zoom);
    let mut b = Brush { inks, mono, zoom: z, fonts: Default::default() };
    let flat = |b: Bounds<Pixels>| (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let (x, y, w, high) = flat(l.bounds);
    lenz_gpui::fill(window, x, y, w, high, h.ground);
    for line in l.title.iter().chain(&l.said) { b.line(window, cx, (x0, y0), line); }
    for (at, id, label, on) in &l.buttons { b.button(window, cx, flat(*at), *id, *label, *on, hot == Some(*at)); }
    for (n, line) in l.told.iter().enumerate() {
        match l.live.filter(|_| n == 0) {
            Some(since) => { let font = Set::Sans.font(mono); chat::paint_light(window, cx, Metrics { font: &font, font_size: line.size.0 * z, line_h: line.size.1 * z, num_w: 0. }, &inks.p, (x0 + line.x, y0 + line.y), &line.text, h.ground, since); }
            None => b.line(window, cx, (x0, y0), line),
        }
    }
    let body = flat(l.body);
    if l.scroll > 0. { lenz_gpui::fill(window, x, body.1, w, 1., h.edge); }
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(body.0, body.1, body.2, body.3) }), |window| {
        let page = (body.0, body.1 - l.scroll);
        let shown = |top: f32, end: f32| end >= l.scroll - 8. * z && top <= l.scroll + body.3 + 8. * z;
        for t in l.chart.tracks.iter().filter(|t| shown(t.top, t.end)) {
            let (wide, color) = match t.hue.and_then(|hue| h.line.get(usize::from(hue))) { Some(color) => (8. * z, *color), None => (5. * z, h.soft) };
            track(window, (page.0 + t.x - wide / 2., page.1 + t.top - wide / 2., wide, t.end - t.top + wide), wide, color, t.solid, h.ground);
        }
        for stop in l.chart.stops.iter().filter(|s| shown(s.top, s.top + s.high)) { stop_at(window, cx, &mut b, page, l, stop, hot); }
        for (at, solid, text) in &l.chart.key {
            track(window, (page.0 + at.x, page.1 + at.y + (at.h - 8. * z) / 2., at.w, 8. * z), 8. * z, h.soft, *solid, h.ground);
            b.piece(window, cx, (page.0 + text.area.x, page.1 + text.area.y), text, h.ground);
        }
        let side = body.1 - l.side + 5. * z;
        if let Some(a) = l.chart.side_card { panel(window, body.0 + a.x, side + a.y, a.w, a.h, 12. * z, h.raised, Some(h.edge)); }
        for p in &l.chart.side { b.piece(window, cx, (body.0 + p.area.x, side + p.area.y), p, h.ground); }
    });
    if l.most > 0. { lenz_gpui::popup::scrollbar(window, body.0, body.1, body.2, body.3, lenz_gpui::popup::Scrolled { total: (l.most + body.3) as usize, first: l.scroll as usize, visible: body.3 as usize }, &inks.p); }
}

/// A stop: its ground when it is open or under the pointer, its mark on the lines, and what it says.
fn stop_at(window: &mut Window, cx: &mut App, b: &mut Brush<'_>, page: (f32, f32), l: &CanvasLayout, stop: &StopBox, hot: Option<Bounds<Pixels>>) {
    let (h, z, p) = (b.inks.h, b.zoom, &b.inks.p);
    let at = |a: &Area| (page.0 + a.x, page.1 + a.y, a.w, a.h);
    let ground = if let Some(card) = &stop.card {
        let (x, y, w, high) = at(card);
        panel(window, x, y, w, high, 12. * z, h.raised, Some(h.edge));
        h.raised
    } else if hot == Some(l.place(l.ground(stop))) {
        let [left, right] = l.chart.text;
        let ground = mix(h.ground, h.raised, 0.6);
        rounded(window, page.0 + left - 14. * z, page.1 + stop.top - 5. * z, right - left + 26. * z, stop.high + 2. * z, 12. * z, ground);
        ground
    } else { h.ground };
    mark(window, b.inks, page, &stop.mark, stop.ahead, l.focused, z);
    let mut lit = Vec::new();
    for (area, plate) in &stop.plates {
        let (x, y, w, high) = at(area);
        match plate {
            Plate::Example => panel(window, x, y, w, high, 6. * z, ground, Some(h.edge)),
            Plate::Recorded => panel(window, x, y, w, high, 6. * z, mix(ground, h.edge, 0.6), Some(h.edge)),
            Plate::Wrong => panel(window, x, y, w, high, 6. * z, ground, Some(h.red)),
            Plate::Asked => rounded(window, x, y, w, high, 9. * z, h.ink),
            Plate::Code => panel(window, x, y, w, high, 8. * z, p.bg, Some(h.edge)),
            Plate::Lit => { lenz_gpui::fill(window, x + 1., y, w - 2., high, h.lit); lit.push(area.y..area.y + area.h); }
            Plate::Card => panel(window, x, y, w, high, 12. * z, h.raised, Some(h.edge)),
        }
    }
    for (area, back) in &stop.signs {
        let (x, y, _, high) = at(area);
        let cy = y + high / 2.;
        if *back {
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
    for piece in &stop.pieces {
        let on = match piece.tone { Tone::Code | Tone::Number if lit.iter().any(|at| at.contains(&piece.area.y)) => h.lit, Tone::Code | Tone::Number => p.bg, _ => ground };
        b.piece(window, cx, (page.0 + piece.area.x, page.1 + piece.area.y), piece, on);
    }
    for (id, label, area) in &stop.controls { let place = l.place(*area); b.button(window, cx, at(area), *id, Some(label), true, hot == Some(place)); }
}

fn mark(window: &mut Window, inks: &Inks, page: (f32, f32), m: &Mark, ahead: bool, focused: bool, z: f32) {
    let (h, a) = (&inks.h, m.area);
    let (x, y) = (page.0 + a.x, page.1 + a.y);
    let hue = m.hue.and_then(|hue| h.line.get(usize::from(hue))).copied().unwrap_or(h.soft);
    let radius = if m.bar { 2. * z } else if m.square { 4. * z } else { a.h / 2. };
    if m.ring {
        let ring = 5. * z;
        let color = gpui::Hsla { a: if focused { 0.36 } else { 0.18 }, ..lenz_gpui::color(hue) };
        window.paint_quad(gpui::quad(rect(x - ring, y - ring, a.w + 2. * ring, a.h + 2. * ring), px(radius + ring), color, px(0.), gpui::transparent_black(), BorderStyle::Solid));
    }
    if m.bar { return rounded(window, x, y, a.w, a.h, radius, h.soft); }
    let line = if ahead { h.soft } else { h.ink };
    window.paint_quad(gpui::quad(rect(x, y, a.w, a.h), px(radius), rgb(if m.filled { hue } else { h.ground }), px(4. * z), rgb(line), BorderStyle::Solid));
    if m.dot { rounded(window, x + a.w / 2. - 3. * z, y + a.h / 2. - 3. * z, 6. * z, 6. * z, 3. * z, line); }
}
