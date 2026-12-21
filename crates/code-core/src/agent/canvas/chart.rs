//! What stands where on a canvas in a given width: each stop's mark, lines and text as placed pieces, for the window in
//! pixels and for the terminal in cells. Every number of the look is in [`Sheet`] and [`Face`]; what a text measures comes
//! from the one who draws it. Nothing is cut but a closed stop's long value: opening the stop shows it whole.
use std::collections::HashMap;
use std::ops::Range;

use lenz_agent::canvas::{Change, Kind};
use lenz_content::highlight::Capture;
use lenz_content::wrap;

use super::{CanvasView, Here, Snippet, edge_label, fitting, flowed, named, one_row, wrapped};
use crate::session::CommandId;

mod map;
mod sheet_look;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }

/// A font and its size. Title to Small, Tag, Head and Button are Plex Sans, 600 but for End and Small; Name, Value and Code
/// are the editor's font, Name at 600; Reading is Literata. Stop is a name on a map, as Title in rows that are nearer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face { Title, Name, Stop, EndTitle, End, Small, Tag, Head, Button, Value, Code, Reading }

impl Face {
    /// The size of the letters and the height of a row, in the window.
    pub const fn size(self) -> (f32, f32) {
        match self {
            Face::Title | Face::Name => (13.5, 22.),
            Face::Stop => (13.5, 17.),
            Face::EndTitle => (13., 22.),
            Face::End => (13., 18.),
            Face::Small | Face::Value => (12.5, 18.),
            Face::Tag => (11.5, 17.),
            Face::Head => (15., 20.),
            Face::Button => (13., 30.),
            Face::Code => (12.5, 20.),
            Face::Reading => (16., 25.),
        }
    }
}

/// The colour of a piece, of [`super::hues::Hues`]. Code and Number are the editor's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone { Ink, Soft, Ground, Yellow, Code, Number }

/// A ground or an outline under the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plate {
    /// Around a value.
    Example,
    /// Ink, under "You asked here".
    Asked,
    /// The editor's ground under code, and the stop's own line on it.
    Code,
    Lit,
    /// Raised, around what is known so far.
    Card,
    /// An outline, around what becomes of a stop.
    Tag,
}

/// What is known of a way, the least first. A line is as sure as the least sure of its ways.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sure {
    /// It is in none of the code yet.
    #[default]
    Planned,
    /// Lenz finds no call for it.
    Said,
    /// It needs no call: it runs on in one function, or goes back to the one that called.
    Runs,
    /// Lenz finds it in the code.
    Confirmed,
}

/// What the key explains, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    Here,
    Stop,
    /// A stop the user has not come to yet, which recedes.
    Ahead,
    /// On a map, which says with corners that a stop is data.
    Data,
    Start,
    Changes,
    /// Its mark reaches across every path that parts or meets there.
    Several,
    /// The same on a map.
    Meet,
    End,
    Back,
    /// A line of a map, called by its own name, or with no hue the ways on none of them.
    Line { hue: Option<u8>, again: bool },
    Track(Sure),
    Paths,
    /// Words beside a value, which have no sign.
    Example,
    Ran,
    /// Of Sheet: a stop's number, on its code and its note.
    Number,
    /// Words alone, without a sign.
    Words,
}

impl Sign {
    pub const fn words(self) -> &'static str {
        match self {
            Sign::Here => "You are here",
            Sign::Stop => "Stop",
            Sign::Ahead => "Not reached yet",
            Sign::Data => "Data",
            Sign::Start => "Starts here",
            Sign::Changes => "Changes a value",
            Sign::Several => "Paths part or meet",
            Sign::Meet => "Lines meet",
            Sign::Line { .. } => "On no named line",
            Sign::End => "Ends early",
            Sign::Back => "Goes back",
            Sign::Track(Sure::Confirmed) => "Call found in the code",
            Sign::Track(Sure::Runs) => "Runs on in the same function",
            Sign::Track(Sure::Said) => "No call found",
            Sign::Track(Sure::Planned) => "Planned",
            Sign::Paths => "A colour for each path",
            Sign::Example => "e.g.: from the agent, not seen in a run",
            Sign::Ran => "in a run: seen when the agent ran it",
            Sign::Number => "A stop: the same number on its code and its note",
            Sign::Words => "",
        }
    }

    /// A stop's mark as the drawing has it, in `area`.
    pub fn mark(self, area: Area) -> Option<Mark> {
        let mark = Mark { area, lane: area.x, hue: Some(0), ..Mark::default() };
        match self {
            Sign::Here => Some(Mark { filled: true, ring: true, ..mark }),
            Sign::Stop | Sign::Ahead | Sign::Several | Sign::Meet => Some(mark),
            Sign::Start => Some(Mark { dot: true, ..mark }),
            Sign::Changes | Sign::Data => Some(Mark { square: true, ..mark }),
            _ => None,
        }
    }
}

/// A part of the key: a sign at its place, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPart { pub sign: Sign, pub at: Area, pub text: Piece }

/// What a stop that is not the same in every state says of itself.
fn tag(change: Change) -> Option<&'static str> {
    match change { Change::Same => None, Change::New => Some("New"), Change::Changes => Some("Changes"), Change::Leaves => Some("Goes away") }
}

/// What is wrong with a stop's place.
fn lost(here: Here) -> Option<&'static str> { match here { Here::Changed => Some("Changed since"), Here::Gone => Some("Not found"), _ => None } }

/// What a text takes, in the units of the one who draws it.
pub trait Measure {
    fn width(&self, face: Face, text: &str) -> f32;
    /// The rows of `text` in `room`, none empty but for an empty text. A word too long for a row breaks between letters.
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<Range<usize>>;
}

/// The terminal: every face is one cell high and as wide as its columns.
pub struct Columns;
impl Measure for Columns {
    fn width(&self, _: Face, text: &str) -> f32 { wrap::width(text) as f32 }
    fn wrap(&self, _: Face, text: &str, room: f32) -> Vec<Range<usize>> {
        let room = room.max(1.) as usize;
        let mut rows = wrapped(text, room);
        // A row does not end inside an operator (`&&`, `!==`, `=>`): all of it goes to the next.
        let sign = |c: char| "&|=<>!?+-*/:.".contains(c);
        let mut n = 0;
        while let (Some(row), Some(_)) = (rows.get(n).cloned(), rows.get(n + 1)) {
            let part = |at: Range<usize>| text.get(at).unwrap_or_default();
            let start = row.start + part(row.clone()).trim_end_matches(sign).len();
            if part(row.end..text.len()).starts_with(sign) && start > row.start && (1..=3).contains(&(row.end - start)) {
                rows.truncate(n);
                rows.push(row.start..start);
                rows.extend(wrapped(part(start..text.len()), room).into_iter().map(|r| start + r.start..start + r.end));
            }
            n += 1;
        }
        rows
    }
}

/// The measures of the page. Areas are as the window has them at the editor's default size; `zoom` is applied at the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sheet {
    zoom: f32,
    cells: bool,
    /// The first lane's middle, from one lane to the next, and the least that may become; from the last lane to the text.
    lane: f32,
    step: f32,
    step_least: f32,
    text: f32,
    /// How far a stop's ground reaches to the left of the first lane.
    edge: f32,
    /// The text's room before the lanes move together for it, the least there ever is, and the free space at the right.
    room: f32,
    room_least: f32,
    right: f32,
    /// The page is never wider; from `two` on it has a column at the right, so wide and so far from the stops.
    most: f32,
    two: f32,
    side: f32,
    side_gap: f32,
    /// A stop's mark, one where a value starts, the asked one; an end of its own; their middle below the row's top.
    mark: f32,
    start: f32,
    asked: f32,
    bar: [f32; 2],
    centre: f32,
    /// A row's space above and below, below when open, and its least height, for an end of its own too.
    above: f32,
    below: f32,
    below_open: f32,
    least: f32,
    least_end: f32,
    /// Between pieces beside and under each other; between the parts of an open stop.
    gap: [f32; 2],
    part: f32,
    chip: [f32; 2],
    tag: f32,
    /// How far an open stop's card reaches past its text and its row, at the left, top, right and bottom.
    card: [f32; 4],
    /// Above and below a snippet's lines; its numbers' column, and the space after them.
    code: f32,
    number: f32,
    number_gap: f32,
    /// Free room between a line of code and the end of its box.
    code_end: f32,
    /// A sign under a stop, with the space after it.
    sign: f32,
    sign_gap: f32,
    /// Of the key: a stop's mark, the space above and below, and between two rows.
    key: f32,
    key_edge: [f32; 2],
    key_gap: f32,
    button: f32,
    /// The sign before a button's words, with the space after it.
    icon: f32,
    /// The card "So far": its padding and its rows.
    known: [f32; 2],
    known_row: f32,
}

impl Sheet {
    /// From a stop's number to its text: past the open stop's card, which in a terminal is only a colour it may touch.
    fn before_card(&self) -> f32 { self.card[0] + if self.cells { 0. } else { self.sign_gap } }

    /// The window, where the editor's font is `zoom` times its default size.
    pub fn window(zoom: f32) -> Sheet {
        Sheet { zoom, cells: false, lane: 60., step: 32., step_least: 12., text: 40., edge: 30., room: 240., room_least: 24., right: 32., most: 1180., two: 840., side: 320., side_gap: 40.,
            mark: 18., start: 22., asked: 24., bar: [18., 8.], centre: 13., above: 2., below: 10., below_open: 24., least: 44., least_end: 30., gap: [10., 2.], part: 8., chip: [7., 1.], tag: 8.,
            card: [14., 5., 12., 13.], code: 6., number: 38., number_gap: 14., code_end: 10., sign: 22., sign_gap: 8., key: 14., key_edge: [11., 11.], key_gap: 5., button: 11., icon: 21., known: [16., 13.], known_row: 21. }
    }

    /// The terminal: one row for a row of text, one free row between stops.
    pub fn cells() -> Sheet {
        Sheet { zoom: 1., cells: true, lane: 1., step: 2., step_least: 1., text: 2., edge: 1., room: 24., room_least: 2., right: 1., most: 150., two: 100., side: 34., side_gap: 3.,
            mark: 1., start: 1., asked: 1., bar: [1., 1.], centre: 0.5, above: 0., below: 1., below_open: 2., least: 2., least_end: 2., gap: [2., 0.], part: 1., chip: [0., 0.], tag: 1.,
            card: [1., 0., 1., 1.], code: 0., number: 4., number_gap: 1., code_end: 0., sign: 1., sign_gap: 1., key: 1., key_edge: [1., 0.], key_gap: 0., button: 1., icon: 0., known: [1., 0.], known_row: 1. }
    }

    fn row(&self, face: Face) -> f32 { if self.cells { 1. } else { face.size().1 } }
}

/// Text at its place, in one face and tone.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub area: Area,
    pub face: Face,
    pub tone: Tone,
    pub text: String,
    pub spans: Vec<(Range<usize>, Capture)>,
}

/// A stop's mark on its lines.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mark {
    pub area: Area,
    /// Its own line's middle; it may reach across others.
    pub lane: f32,
    /// Its line's, as in [`super::lines::Lane::hue`].
    pub hue: Option<u8>,
    pub filled: bool,
    /// The user is on it.
    pub ring: bool,
    /// The value changes here; on a map the stop is data.
    pub square: bool,
    /// A value starts here.
    pub dot: bool,
    /// An end of its own: a bar across its line.
    pub bar: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StopBox {
    pub row: usize,
    pub top: f32,
    pub high: f32,
    pub mark: Mark,
    /// The raised ground of an open stop.
    pub card: Option<Area>,
    pub plates: Vec<(Area, Plate)>,
    pub pieces: Vec<Piece>,
    /// Under a stop, before its text: an end, or with `true` a way back.
    pub signs: Vec<(Area, bool)>,
    pub controls: Vec<(CommandId, &'static str, Area)>,
    /// A press there goes to that row.
    pub back: Vec<(Area, usize)>,
    /// The user has not come to it yet: it recedes.
    pub ahead: bool,
    /// On a map, from where to where it reaches there. None for what has the page's whole width.
    pub side: Option<[f32; 2]>,
    /// The colours of the lines beside the ways that an open stop of a map lists.
    pub lines: Vec<Route>,
    /// In the list of a map, over the first stop of a block: the line it is of.
    pub head: Option<KeyPart>,
}

/// A way on a map, through `points` with round corners.
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub points: Vec<(f32, f32)>,
    /// None for a way on none of the named lines, which is thinner.
    pub hue: Option<u8>,
    /// Another line before it has that colour: this one is narrower.
    pub again: bool,
    pub sure: Sure,
}

/// A line between two shown stops that follow each other on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Track {
    pub lane: usize,
    pub x: f32,
    pub top: f32,
    pub end: f32,
    /// None for the line of an end of its own, which is thinner.
    pub hue: Option<u8>,
    pub again: bool,
    /// What is known of every way on it.
    pub sure: Sure,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chart {
    /// From where to where the stops' texts may reach, and the whole stops with their marks.
    pub text: [f32; 2],
    pub ground: [f32; 2],
    /// How far an open stop's card reaches above its row.
    pub lead: f32,
    pub stops: Vec<StopBox>,
    pub tracks: Vec<Track>,
    /// The ways of a map, in the order they are painted, and under it what its open stops say, the one the user is on first.
    pub routes: Vec<Route>,
    pub cards: Vec<StopBox>,
    /// In the list of a map, which the terminal has: the stops by their names alone, in the blocks of their other lines.
    pub again: Vec<StopBox>,
    /// The page's width, and what is there to see sideways: a map may be wider. Only its stops and ways move then.
    pub wide: f32,
    pub across: f32,
    /// The column at the right: what is known so far, and the text of the stop the user is on. It starts at the page's top,
    /// wherever the stops are scrolled to.
    pub side: Vec<Piece>,
    pub side_card: Option<Area>,
    pub side_high: f32,
    /// What the signs on the page mean, of those that are there, from its own top; [`super::page::Page`] says where that is.
    pub key: Vec<KeyPart>,
    pub key_high: f32,
    pub high: f32,
    /// Laid out as Sheet ([`sheet_look`]): no stop opens or closes, and a press anywhere on the stop the user is on is in it.
    pub sheet: bool,
    /// In the window, the page Sheet stands on.
    pub page: Option<Area>,
    /// Sheet's code: a box for lines that follow each other, which may go on from one stop to the next. Under the stops.
    pub boxes: Vec<Area>,
}

/// `view` in `width`: the same for the same two.
pub fn chart(view: &CanvasView, width: f32, sheet: &Sheet, m: &dyn Measure) -> Chart {
    let zoom = sheet.zoom;
    if view.rows() == 0 { return Chart { wide: width, across: width, ..Chart::default() }; }
    let m = Zoomed { m, zoom };
    let (map, wide) = (view.layout.map.as_ref(), width / zoom);
    // A list has no column at the right.
    let page = Page::new(view, wide.min(if map.is_some() && sheet.cells { sheet.two - 1. } else { sheet.most }), sheet, &m);
    let mut chart = match map {
        Some(map) if !sheet.cells => page.map(map, wide),
        Some(map) => Chart { wide, across: wide, ..page.list(map) },
        None => Chart { wide, across: wide, ..page.draw() },
    };
    if zoom != 1. { chart.grow(zoom); }
    chart
}

/// `view` in `width` as Sheet: its code beside the agent's notes, read from the top. The same for the same two.
pub fn sheet_look(view: &CanvasView, width: f32, sheet: &Sheet, m: &dyn Measure) -> Chart {
    let zoom = sheet.zoom;
    if view.rows() == 0 { return Chart { wide: width, across: width, sheet: true, ..Chart::default() }; }
    let m = Zoomed { m, zoom };
    let wide = width / zoom;
    let mut chart = Chart { wide, across: wide, ..Page::new(view, wide, sheet, &m).sheet(wide) };
    if zoom != 1. { chart.grow(zoom); }
    chart
}

/// A measure in the sheet's units.
struct Zoomed<'a> { m: &'a dyn Measure, zoom: f32 }
impl Measure for Zoomed<'_> {
    fn width(&self, face: Face, text: &str) -> f32 { self.m.width(face, text) / self.zoom }
    fn wrap(&self, face: Face, text: &str, room: f32) -> Vec<Range<usize>> { self.m.wrap(face, text, room * self.zoom) }
}

impl Area {
    fn grow(&mut self, zoom: f32) { for v in [&mut self.x, &mut self.y, &mut self.w, &mut self.h] { *v *= zoom; } }
}

impl Chart {
    fn grow(&mut self, zoom: f32) {
        let route = |r: &mut Route| for (x, y) in &mut r.points { (*x, *y) = (*x * zoom, *y * zoom); };
        for stop in self.stops.iter_mut().chain(&mut self.cards) {
            stop.lines.iter_mut().for_each(route);
            for v in stop.side.iter_mut().flatten() { *v *= zoom; }
            stop.top *= zoom;
            stop.high *= zoom;
            stop.mark.area.grow(zoom);
            stop.mark.lane *= zoom;
            let areas = stop.card.iter_mut().chain(stop.plates.iter_mut().map(|p| &mut p.0)).chain(stop.pieces.iter_mut().map(|p| &mut p.area));
            areas.chain(stop.signs.iter_mut().map(|s| &mut s.0)).chain(stop.controls.iter_mut().map(|c| &mut c.2)).chain(stop.back.iter_mut().map(|b| &mut b.0)).for_each(|a| a.grow(zoom));
        }
        self.routes.iter_mut().for_each(route);
        for t in &mut self.tracks { for v in [&mut t.x, &mut t.top, &mut t.end] { *v *= zoom; } }
        self.side.iter_mut().map(|p| &mut p.area).chain(&mut self.side_card).chain(&mut self.page).chain(&mut self.boxes).for_each(|a| a.grow(zoom));
        for k in &mut self.key { k.at.grow(zoom); k.text.area.grow(zoom); }
        for v in self.text.iter_mut().chain(&mut self.ground).chain([&mut self.lead, &mut self.wide, &mut self.across, &mut self.side_high, &mut self.key_high, &mut self.high]) { *v *= zoom; }
    }
}

/// Sets text into a column, from the top down.
struct Pen<'a> {
    s: &'a Sheet,
    m: &'a dyn Measure,
    x: f32,
    w: f32,
    y: f32,
    /// What the row under way has taken of the width, and its height.
    used: f32,
    high: f32,
    pieces: Vec<Piece>,
    plates: Vec<(Area, Plate)>,
}

impl<'a> Pen<'a> {
    fn new(s: &'a Sheet, m: &'a dyn Measure, x: f32, w: f32, y: f32) -> Pen<'a> { Pen { s, m, x, w: w.max(s.room_least), y, used: 0., high: 0., pieces: Vec::new(), plates: Vec::new() } }

    fn end_row(&mut self) { (self.y, self.used, self.high) = (self.y + self.high, 0., 0.); }

    /// Begins the next part of an open stop.
    fn part(&mut self) { self.end_row(); self.y += self.s.part; }

    fn piece(&mut self, x: f32, y: f32, face: Face, tone: Tone, text: &str, spans: Vec<(Range<usize>, Capture)>) -> f32 {
        let w = self.m.width(face, text);
        if !text.is_empty() { self.pieces.push(Piece { area: Area { x, y, w, h: self.s.row(face) }, face, tone, text: text.to_owned(), spans }); }
        w
    }

    /// `parts` as one text in rows of their own, each part in its tone; the rows stand `indent` from the left and `high` apart.
    fn rows(&mut self, face: Face, indent: f32, high: f32, parts: &[(Tone, &str)], spans: &[(Range<usize>, Capture)]) {
        self.end_row();
        let text: String = parts.iter().map(|(_, part)| *part).collect();
        for row in self.m.wrap(face, &text, (self.w - indent).max(self.s.room_least)) {
            let (mut x, mut from) = (self.x + indent, 0);
            let end = row.start + text.get(row.clone()).unwrap_or_default().trim_end().len();
            for (tone, part) in parts {
                let at = row.start.max(from)..end.min(from + part.len());
                from += part.len();
                if let Some(shown) = text.get(at.clone()).filter(|t| !t.is_empty()) { x += self.piece(x, self.y, face, *tone, shown, cut(spans, &at)); }
            }
            self.y += high;
        }
    }

    fn text(&mut self, face: Face, tone: Tone, text: &str) { self.rows(face, 0., self.s.row(face), &[(tone, text)], &[]); }

    /// A line of code from `indent` on; where it is too long for its row, it goes on two spaces further in.
    fn code(&mut self, indent: f32, line: &str, spans: &[(Range<usize>, Capture)]) {
        self.end_row();
        // Every cut below is a character boundary: the end of a trimmed start, or of a row `wrap` gives.
        let own = &line[..line.len() - line.trim_start().len()];
        let (high, hang) = (self.s.row(Face::Code), (self.m.width(Face::Code, own) + 2. * self.m.width(Face::Code, " ")).min((self.w - indent) / 2.));
        let mut start = 0;
        loop {
            let (x, room) = if start == 0 { (self.x + indent, self.w - indent) } else { (self.x + indent + hang, self.w - indent - hang) };
            let rest = &line[start..];
            let mut end = self.m.wrap(Face::Code, rest, room.max(self.s.room_least)).first().map_or(rest.len(), |row| row.end);
            if end == 0 { end = rest.chars().next().map_or(0, char::len_utf8); }
            let shown = rest[..end].trim_end();
            self.piece(x, self.y, Face::Code, Tone::Code, shown, cut(spans, &(start..start + shown.len())));
            self.y += high;
            start += end;
            start += line[start..].len() - line[start..].trim_start().len();
            if start >= line.len() { break; }
        }
    }

    /// A text of more than one paragraph.
    fn paragraphs(&mut self, face: Face, indent: f32, tone: Tone, text: &str) {
        for line in flowed(text).split('\n') { self.rows(face, indent, self.s.row(face), &[(tone, line)], &[]); }
    }

    /// Goes on in the row under way where there is room for all of `text`, else in a new one, at most `most` rows of it. `lead`
    /// stands before it, small and soft.
    fn beside(&mut self, face: Face, tone: Tone, lead: &str, text: &str, plate: Option<Plate>, most: usize) {
        let [pad, rise] = match plate { None => [0.; 2], Some(Plate::Asked | Plate::Tag) => [self.s.tag, 0.], Some(_) => self.s.chip };
        let lead_w = self.m.width(Face::Small, lead) + if self.s.cells || lead.is_empty() { 0. } else { self.s.chip[0] * 0.4 };
        let (mut before, line) = (lead_w, self.s.row(face));
        let one = self.m.width(face, text) + before + 2. * pad;
        if self.used > 0. {
            if self.used + self.s.gap[0] + one <= self.w { self.used += self.s.gap[0]; } else { self.end_row(); self.y += self.s.gap[1]; }
        }
        let left = self.x + self.used;
        let mut room = self.w - self.used - 2. * pad - before;
        let fits = self.used + one <= self.w + 0.01;
        // In the middle of the row it goes on.
        let top = self.y + ((self.high - line - 2. * rise) / 2.).max(0.);
        let mut y = top + rise;
        if !lead.is_empty() {
            self.piece(left + pad, y, Face::Small, Tone::Soft, lead, Vec::new());
            // Hardly anything fits beside it: the text goes under it.
            if !fits && room < before { y += line; room += before; before = 0.; }
        }
        let mut rows = if fits { std::iter::once(0..text.len()).collect() } else { self.m.wrap(face, text, room.max(self.s.room_least)) };
        let whole = rows.len() <= most;
        rows.truncate(most);
        let (count, mut widest) = (rows.len(), 0f32);
        for (n, row) in rows.into_iter().enumerate() {
            let shown = text.get(row).unwrap_or_default().trim_end();
            let shown = if n + 1 == count && !whole { shorten(self.m, face, shown, room) } else { shown.to_owned() };
            widest = widest.max(self.piece(left + pad + before, y, face, tone, &shown, Vec::new()));
            y += line;
        }
        let w = if fits { one } else { widest.max(lead_w - before) + before + 2. * pad };
        if let Some(plate) = plate { self.plates.push((Area { x: left, y: top, w, h: y + rise - top }, plate)); }
        (self.used, self.high) = (if fits { self.used + one } else { self.w }, self.high.max(y + rise - self.y));
    }

    /// What is known at the stop the user is on: each name as it is written, in the code's face where it is code, then its value,
    /// which breaks only between its items and goes on under its first row.
    fn so_far(&mut self, known: &[(String, String, bool)]) {
        let (row, space) = (self.s.known_row, self.m.width(Face::Value, " "));
        for (name, value, code) in known {
            self.end_row();
            let named = self.piece(self.x, self.y, if *code { Face::Value } else { Face::Small }, Tone::Soft, name, Vec::new());
            let mut from = self.x + named + space;
            // After a long name in a narrow pane, the value starts a row of its own.
            if from - self.x > self.w / 2. { self.y += row; from = self.x + 2. * space; }
            let room = (self.x + self.w - from).max(self.s.room_least);
            let mut line = String::new();
            for item in items(&one_row(value)) {
                let more = if line.is_empty() { item.to_owned() } else { format!("{line} {item}") };
                if line.is_empty() || self.m.width(Face::Value, &more) <= room { line = more; continue; }
                self.value_rows(from, room, &line);
                line = item.to_owned();
            }
            self.value_rows(from, room, &line);
        }
    }

    /// `text` from `x` on, in rows of `room`, each a row of [`Self::so_far`].
    fn value_rows(&mut self, x: f32, room: f32, text: &str) {
        for at in self.m.wrap(Face::Value, text, room) {
            self.piece(x, self.y, Face::Value, Tone::Ink, text.get(at).unwrap_or_default().trim_end(), Vec::new());
            self.y += self.s.known_row;
        }
    }

    /// Lines of code with their numbers, or with `lead` over them those of a value.
    /// Its lines in a box; where each line's first row is.
    fn snippet(&mut self, snippet: &Snippet, lead: &str) -> Vec<f32> {
        self.end_row();
        let mut tops = Vec::with_capacity(snippet.lines.len());
        let (top, s) = (self.y, self.s);
        self.y += s.code;
        // The numbers' column grows with the file.
        let last = snippet.first as usize + snippet.lines.len();
        let number = s.number.max(self.m.width(Face::Code, &last.to_string()));
        // Beside many lanes in a narrow pane there is room for the code alone.
        let numbers = lead.is_empty() && number + s.number_gap + s.code_end + s.room_least <= self.w;
        let indent = if numbers { number + s.number_gap } else if lead.is_empty() { 0. } else { s.number_gap };
        if !lead.is_empty() { self.rows(Face::Small, indent, s.row(Face::Small), &[(Tone::Number, lead)], &[]); }
        for (i, line) in snippet.lines.iter().enumerate() {
            let (n, from) = (snippet.first + i as u32, self.y);
            tops.push(from);
            let text = n.to_string();
            if numbers { self.piece(self.x + number - self.m.width(Face::Code, &text), from, Face::Code, Tone::Number, &text, Vec::new()); }
            self.w -= s.code_end;
            self.code(indent, line, snippet.spans.get(i).map_or(&[], Vec::as_slice));
            self.w += s.code_end;
            if snippet.own.len() == 1 && snippet.own.contains(&n) { self.plates.push((Area { x: self.x, y: from, w: self.w, h: self.y - from }, Plate::Lit)); }
        }
        self.y += s.code;
        // The ground comes before the line lit on it.
        let lit = self.plates.iter().rposition(|(a, p)| *p == Plate::Lit && a.y >= top).unwrap_or(self.plates.len());
        self.plates.insert(lit, (Area { x: self.x, y: top, w: self.w, h: self.y - top }, Plate::Code));
        tops
    }
}

/// `text` with an ellipsis after as much of it as fits.
pub(super) fn shorten(m: &dyn Measure, face: Face, text: &str, room: f32) -> String { format!("{}…", fitting(text, |start| m.width(face, &format!("{start}…")) <= room)) }

/// The part of `spans` within `at`, counted from its start.
fn cut(spans: &[(Range<usize>, Capture)], at: &Range<usize>) -> Vec<(Range<usize>, Capture)> {
    spans.iter().map(|(span, capture)| (span.start.max(at.start)..span.end.min(at.end), *capture)).filter(|(span, _)| span.start < span.end).map(|(span, capture)| (span.start - at.start..span.end - at.start, capture)).collect()
}

/// The items of a value, each with its comma: where a value that is too long for its row breaks. A comma in quotes is no end.
/// The cuts are character boundaries: each comes after an ASCII ", ".
fn items(value: &str) -> Vec<&str> {
    let (mut out, mut from, mut quote) = (Vec::new(), 0, None);
    let mut chars = value.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ',' && chars.peek().is_some_and(|(_, next)| *next == ' ') => { out.push(&value[from..=at]); from = at + 2; }
            None => {}
        }
    }
    out.push(&value[from..]);
    out
}

/// Whether a title is a name or an expression of the code rather than words.
pub fn is_code(title: &str) -> bool {
    // What stands in quotes or brackets may be words in code too.
    let mut bare = String::new();
    let mut quoted = title.split('"');
    while let Some(part) = quoted.next() { bare.push_str(part); quoted.next(); }
    for [from, to] in [['{', '}'], ['(', ')']] {
        if let (Some(a), Some(b)) = (bare.find(from), bare.rfind(to)) && a < b { bare.replace_range(a..=b, ""); }
    }
    let letters: Vec<char> = bare.chars().collect();
    let word = |c: Option<&char>| c.is_some_and(char::is_ascii_alphabetic);
    let words = letters.windows(5).any(|w| *w.get(2).unwrap_or(&'.') == ' ' && [0, 1, 3, 4].iter().all(|i| word(w.get(*i))));
    let prose = letters.windows(4).any(|w| matches!(w, [a, ':' | ',', ' ', b] if a.is_ascii_alphanumeric() && b.is_ascii_alphabetic()));
    let name = || title.starts_with(|c: char| c.is_ascii_lowercase()) && title.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    !words && !prose && (title.contains(['.', '_', '(', ':']) || name())
}

fn sure(view: &CanvasView, edge: usize) -> Sure {
    let is = |all: &[bool]| all.get(edge).copied().unwrap_or(false);
    if is(&view.marks.solid) { Sure::Confirmed } else if is(&view.marks.planned) { Sure::Planned } else if is(&view.marks.runs) { Sure::Runs } else { Sure::Said }
}

/// A chart in the making.
struct Page<'a> {
    view: &'a CanvasView,
    s: &'a Sheet,
    m: &'a dyn Measure,
    /// From one lane to the next; where the text starts and what room it has; where the column at the right starts.
    step: f32,
    left: f32,
    room: f32,
    side: Option<f32>,
    /// Where the page's room ends.
    end: f32,
    /// By the rows they join: what is known of the way, and all its labels.
    ways: HashMap<(usize, usize), (Sure, Vec<&'a str>)>,
    /// Whether each stop has its number before its text.
    numbered: bool,
}

impl<'a> Page<'a> {
    fn new(view: &'a CanvasView, width: f32, s: &'a Sheet, m: &'a dyn Measure) -> Page<'a> {
        let side = (width >= s.two).then_some(width - s.right - s.side);
        let right = side.map_or(width - s.right, |side| side - s.side_gap);
        let lanes = view.layout.wide.saturating_sub(1) as f32;
        // Lines number their stops in a column of their own before the text, where the text keeps its least room.
        let gutter = if view.layout.map.is_none() { m.width(Face::Small, &view.rows().to_string()) + s.before_card() } else { 0. };
        let free = right - s.lane - s.text - gutter - s.room;
        let step = if lanes * s.step > free { let step = (free / lanes).clamp(s.step_least, s.step); if s.cells { step.floor() } else { step } } else { s.step };
        let gutter = if s.lane + lanes * step + s.text + gutter + s.room_least <= right { gutter } else { 0. };
        let left = s.lane + lanes * step + s.text + gutter;
        let row: HashMap<&str, usize> = (0..view.rows()).filter_map(|row| Some((view.node(row)?.id.as_str(), row))).collect();
        let mut ways: HashMap<(usize, usize), (Sure, Vec<&str>)> = HashMap::new();
        for (i, e) in view.canvas.edges.iter().enumerate() {
            let (Some(from), Some(to)) = (row.get(e.from.as_str()), row.get(e.to.as_str())) else { continue };
            let way = ways.entry((*from, *to)).or_default();
            way.0 = way.0.max(sure(view, i));
            if let Some(label) = e.label.as_deref().map(str::trim).filter(|l| !l.is_empty() && !way.1.contains(l)) { way.1.push(label); }
        }
        Page { view, s, m, step, left, room: (right - left).max(s.room_least), side, end: width - s.right, ways, numbered: gutter > 0. }
    }

    /// What is known of the way that is edge `edge` of the document.
    fn sure(&self, edge: usize) -> Sure { sure(self.view, edge) }

    fn x(&self, lane: usize) -> f32 { self.s.lane + lane as f32 * self.step }

    fn draw(self) -> Chart {
        let (view, s) = (self.view, self.s);
        // The card of an open first stop reaches above its row.
        let (mut stops, mut y) = (Vec::with_capacity(view.rows()), s.card[1]);
        let mut centre = HashMap::new();
        for row in (0..view.rows()).filter(|row| !view.is_hidden(*row)) {
            let stop = self.stop(row, y);
            centre.insert(row, y + s.centre);
            y += stop.high;
            stops.push(stop);
        }
        let mut tracks = Vec::new();
        let mut meets: HashMap<usize, Vec<usize>> = HashMap::new();
        for line in &view.layout.lines {
            if !line.stops.is_empty() && line.stops.iter().all(|row| view.is_hidden(*row)) { continue; }
            let path: Vec<usize> = line.from.into_iter().chain(line.stops.iter().copied()).chain(line.to).collect();
            let shown: Vec<usize> = (0..path.len()).filter(|i| path.get(*i).is_some_and(|row| !view.is_hidden(*row))).collect();
            for pair in shown.windows(2) {
                let &[a, b] = pair else { continue };
                let (Some(&from), Some(&to), Some(through)) = (path.get(a), path.get(b), path.get(a..=b)) else { continue };
                let sure = through.windows(2).map(|w| match w { [a, b] => self.ways.get(&(*a, *b)).map_or(Sure::Said, |way| way.0), _ => Sure::Said }).min().unwrap_or(Sure::Said);
                let (Some(&top), Some(&end)) = (centre.get(&from), centre.get(&to)) else { continue };
                tracks.push(Track { lane: line.lane, x: self.x(line.lane), top, end, hue: line.hue, again: line.again, sure });
                for row in [from, to] { meets.entry(row).or_default().push(line.lane); }
            }
        }
        for stop in &mut stops { stop.mark = self.mark(stop, meets.get(&stop.row).map_or(&[], Vec::as_slice)); }
        let mut chart = Chart { text: [self.left, self.left + self.room], ground: [s.lane - s.edge, self.left + self.room + s.card[2]], lead: s.card[1], stops, tracks, high: y, ..Chart::default() };
        let signs = self.signs(&chart).into_iter().map(|sign| (sign, if sign == Sign::Stop { self.view.noun() } else { sign.words() }.to_owned())).collect();
        self.key(signs, &mut chart);
        if let Some(x) = self.side { self.side(x, &mut chart); }
        chart
    }

    /// The signs on the page, of which the stops' alone need no words.
    fn signs(&self, chart: &Chart) -> Vec<Sign> {
        let stops = |is: &dyn Fn(&StopBox) -> bool| chart.stops.iter().any(is);
        let track = |sure: Sure| (Sign::Track(sure), chart.tracks.iter().any(|t| t.sure == sure));
        let mut hues = chart.tracks.iter().filter_map(|t| t.hue);
        let first = hues.next();
        let value = |ran: bool| stops(&|s| self.view.value(s.row).is_some() && self.view.stop(s.row).is_some_and(|s| s.from_run == ran));
        let all = [(Sign::Here, true), (Sign::Stop, stops(&|s| !s.mark.bar && !s.mark.dot && !s.mark.square)), (Sign::Ahead, self.view.stepping()), (Sign::Start, stops(&|s| s.mark.dot)), (Sign::Changes, stops(&|s| s.mark.square)), (Sign::Several, stops(&|s| !s.mark.bar && s.mark.area.w > s.mark.area.h)),
            (Sign::End, stops(&|s| s.mark.bar || s.signs.iter().any(|s| !s.1))), (Sign::Back, stops(&|s| s.signs.iter().any(|s| s.1))),
            track(Sure::Confirmed), track(Sure::Runs), track(Sure::Said), track(Sure::Planned), (Sign::Paths, hues.any(|hue| Some(hue) != first)), (Sign::Example, value(false)), (Sign::Ran, value(true))];
        let there: Vec<Sign> = all.into_iter().filter(|s| s.1).map(|s| s.0).collect();
        if there.iter().all(|s| matches!(s, Sign::Here | Sign::Stop)) { Vec::new() } else { there }
    }

    /// Sets the key: each sign with its words beside it, in as many rows as that takes.
    fn key(&self, signs: Vec<(Sign, String)>, chart: &mut Chart) {
        let (s, line) = (self.s, self.s.row(Face::Small));
        let left = if s.cells { s.lane } else { s.lane - s.edge };
        let (mut x, mut y) = (left, s.key_edge[0]);
        for (sign, words) in signs {
            let wide = match sign {
                Sign::Example | Sign::Ran | Sign::Words => 0.,
                Sign::Number if s.cells => 3.,
                // Ways run down the page, so their signs stand upright.
                Sign::Track(_) if s.cells => 1.,
                Sign::Track(_) => s.key,
                Sign::Paths | Sign::Line { .. } if s.cells => 2.,
                Sign::Several if s.cells => 3.,
                Sign::Several | Sign::End | Sign::Back | Sign::Paths | Sign::Line { .. } => s.sign,
                Sign::Meet if !s.cells => s.key * 0.8,
                Sign::Here | Sign::Stop | Sign::Ahead | Sign::Data | Sign::Start | Sign::Changes | Sign::Meet | Sign::Number => s.key,
            };
            let lead = if wide > 0. { wide + s.sign_gap } else { 0. };
            let most = (self.end - left - lead).max(0.);
            // Sheet cuts nothing: its words go on in rows of their own.
            let rows = if chart.sheet { self.m.wrap(Face::Small, &words, most.max(s.room_least)).into_iter().map(|at| words.get(at).unwrap_or_default().trim_end().to_owned()).collect() }
                else if self.m.width(Face::Small, &words) > most { vec![shorten(self.m, Face::Small, &words, most)] } else { vec![words] };
            for (n, words) in rows.into_iter().enumerate() {
                let (sign, wide) = if n == 0 { (sign, wide) } else { (Sign::Words, 0.) };
                let w = self.m.width(Face::Small, &words);
                if n > 0 || (x > left && x + lead + w > self.end) { (x, y) = (left, y + line + s.key_gap); }
                let high = if sign != Sign::Meet && sign.mark(Area::default()).is_some() { s.key } else { line };
                let text = Piece { area: Area { x: x + lead, y, w, h: line }, face: Face::Small, tone: Tone::Soft, text: words, spans: Vec::new() };
                chart.key.push(KeyPart { sign, at: Area { x, y: y + (line - high) / 2., w: wide, h: high }, text });
                x += lead + w + 2. * s.gap[0];
            }
        }
        if !chart.key.is_empty() { chart.key_high = y + line + s.key_edge[1]; }
    }

    /// Whether a stop is an end of its own: a check that ends there, on a line of its own.
    fn is_end(&self, row: usize) -> bool { self.view.layout.of.get(row).and_then(|line| self.view.layout.lines.get(*line)).is_some_and(|line| line.hue.is_none() && line.from.is_some()) }

    fn starts(&self, row: usize) -> bool { !self.view.layout.ways.iter().any(|w| w.to == row) }
    fn leads(&self, row: usize) -> bool { self.view.layout.ways.iter().any(|w| w.from == row) || self.view.layout.ends.iter().any(|e| e.at == row) }

    /// Across every lane that meets there.
    fn mark(&self, stop: &StopBox, meets: &[usize]) -> Mark {
        let (view, s, row) = (self.view, self.s, stop.row);
        let Some(line) = view.layout.of.get(row).and_then(|line| view.layout.lines.get(*line)) else { return Mark::default() };
        let (asked, here) = (self.asked(row), row == view.at);
        let (dot, bar) = (self.starts(row) && self.leads(row), self.is_end(row));
        let y = stop.top + s.centre;
        if bar { let [w, h] = s.bar; return Mark { area: Area { x: self.x(line.lane) - w / 2., y: y - h / 2., w, h }, lane: self.x(line.lane), bar, ring: here, ..Mark::default() }; }
        let (a, b) = meets.iter().fold((line.lane, line.lane), |(a, b), lane| (a.min(*lane), b.max(*lane)));
        let size = if asked { s.asked } else if dot { s.start } else { s.mark };
        Mark { area: Area { x: self.x(a) - size / 2., y: y - size / 2., w: self.x(b) - self.x(a) + size, h: size }, lane: self.x(line.lane), hue: line.hue, filled: asked || here, ring: here, square: view.stop(row).is_some_and(|s| s.changes), dot, bar }
    }

    fn asked(&self, row: usize) -> bool { self.view.canvas.asked.is_some() && self.view.node(row).map(|n| &n.id) == self.view.canvas.asked.as_ref() }

    /// When the ways into a stop are taken, each after `when` unless it says when itself. Nothing where a way comes in without
    /// one, since the stop comes whatever holds; and where every other way of the stop before just ends, the label says nothing
    /// that those ends do not.
    fn when(&self, row: usize, when: &str) -> String {
        let layout = &self.view.layout;
        let into: Vec<_> = layout.ways.iter().filter(|w| w.to == row).collect();
        let out = |from: usize| layout.ways.iter().filter(|w| w.from == from).count();
        let ends = |from: usize| layout.ends.iter().filter(|e| e.at == from).count();
        let labels: Vec<Option<String>> = into.iter().filter(|w| !(into.len() == 1 && ends(w.from) > 0 && out(w.from) == 1))
            .map(|w| self.ways.get(&(w.from, w.to)).filter(|way| !way.1.is_empty()).map(|way| way.1.join(" or "))).collect();
        if labels.iter().any(Option::is_none) { return String::new(); }
        let says_when = |label: &str| label.split_whitespace().next().is_some_and(|word| ["after", "before", "if", "once", "unless", "until", "when", "while"].contains(&&*word.to_lowercase()));
        labels.into_iter().flatten().map(|label| if says_when(&label) { label } else { format!("{when}{label}") }).collect::<Vec<_>>().join(", or ")
    }

    /// Where a value comes from, and how it came here.
    fn word(&self, row: usize) -> String {
        let layout = &self.view.layout;
        let mut words: Vec<&str> = Vec::new();
        if self.starts(row) && self.leads(row) { words.push("starts here"); }
        for kind in layout.ways.iter().filter(|w| w.to == row).filter_map(|w| self.view.canvas.edges.get(w.edge)?.kind) { if !words.contains(&edge_label(kind)) { words.push(edge_label(kind)); } }
        words.join(", ")
    }

    /// Where the stop's lines are: the first and the last of more than one.
    fn place(&self, row: usize) -> Option<String> {
        let at = self.view.node(row)?.at.as_ref()?;
        let (first, last) = self.view.place(row).map_or((at.lines[0], at.lines[1]), |(_, first, last)| (first, last));
        Some(one_row(&if last > first { format!("{}:{first}–{last}", at.file) } else { format!("{}:{first}", at.file) }))
    }

    fn stop(&self, row: usize, top: f32) -> StopBox {
        let (view, s) = (self.view, self.s);
        let mut out = StopBox { row, top, ahead: view.stepping && row > view.at, ..StopBox::default() };
        let Some(stop) = view.stop(row) else { return out };
        let (open, end) = (view.is_open(row), self.is_end(row));
        let mut pen = Pen::new(s, self.m, self.left, self.room, top + s.above);

        let when = one_row(&self.when(row, if end { "" } else { "when " }));
        if end {
            let when = if when.is_empty() { String::new() } else { format!("{when}: ") };
            pen.rows(Face::EndTitle, 0., s.row(Face::EndTitle), &[(Tone::Soft, &when), (Tone::Soft, &view.title(row))], &[]);
        } else { self.heading(row, &mut pen); }
        if self.numbered {
            let (n, face) = (view.number(row).to_string(), if end { Face::EndTitle } else if view.title_is_code(row) { Face::Name } else { Face::Title });
            let y = top + s.above + (s.row(face) - s.row(Face::Small)) / 2.;
            pen.piece(self.left - s.before_card() - self.m.width(Face::Small, &n), if s.cells { y.floor() } else { y }, Face::Small, Tone::Soft, &n, Vec::new());
        }
        let tag = tag(stop.change);
        if let Some(tag) = tag.filter(|_| !end) { pen.beside(Face::Tag, Tone::Ink, "", tag, Some(Plate::Tag), usize::MAX); }
        self.chip(row, open, &mut pen);
        if self.asked(row) { pen.beside(Face::Tag, Tone::Ground, "", "You asked here", Some(Plate::Asked), usize::MAX); }
        let place = self.place(row).unwrap_or_default();
        let told = if end { vec![tag.unwrap_or_default().to_owned(), place] } else { vec![when, self.word(row), place] };
        let told = told.into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        self.told(row, &told, &mut pen);
        self.ends(row, open, &mut pen, &mut out);
        if open { self.inside(row, &mut pen, &mut out); }

        pen.end_row();
        out.high = (pen.y - top + if open { s.below_open } else { s.below }).max(if end { s.least_end } else { s.least });
        if open {
            let [left, above, right, below] = s.card;
            out.card = Some(Area { x: self.left - left, y: top - above, w: self.room + left + right, h: out.high + above - below });
        }
        (out.pieces, out.plates) = (pen.pieces, pen.plates);
        if out.ahead { for p in &mut out.pieces { if matches!(p.tone, Tone::Ink | Tone::Code) { p.tone = Tone::Soft; } p.spans.clear(); } }
        out
    }

    /// A stop's name, in the editor's font and colours where it is code.
    fn heading(&self, row: usize, pen: &mut Pen<'_>) {
        let title = self.view.title(row);
        let face = if self.view.title_is_code(row) { Face::Name } else { Face::Title };
        let (from, mut at) = (pen.pieces.len(), 0);
        pen.beside(face, Tone::Ink, "", &title, None, usize::MAX);
        for piece in pen.pieces.iter_mut().skip(from) {
            let start = at + title.get(at..).and_then(|rest| rest.find(&piece.text)).unwrap_or(0);
            at = start + piece.text.len();
            piece.spans = cut(self.view.title_spans(row), &(start..at));
        }
    }

    /// A stop's value beside its name, unless it is open and has lines of its own for it.
    fn chip(&self, row: usize, open: bool, pen: &mut Pen<'_>) {
        let from_run = self.view.stop(row).is_some_and(|stop| stop.from_run);
        if let Some(value) = self.view.value(row).filter(|_| !open || self.spread(row).is_none()) { pen.beside(Face::Value, Tone::Ink, crate::agent_marks::lead(from_run), &one_row(value), Some(Plate::Example), if open { usize::MAX } else { 2 }); }
    }

    /// What is `told` of a stop under its name, and what is wrong with its place.
    fn told(&self, row: usize, told: &str, pen: &mut Pen<'_>) {
        let lost = self.view.stop(row).and_then(|stop| lost(stop.here)).unwrap_or_default();
        let apart = if told.is_empty() || lost.is_empty() { "" } else { " · " };
        if !told.is_empty() || !lost.is_empty() { pen.rows(Face::Small, 0., self.s.row(Face::Small), &[(Tone::Soft, told), (Tone::Soft, apart), (Tone::Yellow, lost)], &[]); }
    }

    /// The ways that end early or go back, under the stop they leave.
    fn ends(&self, row: usize, open: bool, pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s) = (self.view, self.s);
        for end in view.layout.ends.iter().filter(|e| e.at == row) {
            let Some(edge) = view.canvas.edges.get(end.edge) else { continue };
            let Some((i, to)) = view.canvas.nodes.iter().enumerate().find(|(_, n)| n.id == edge.to) else { continue };
            let label = edge.label.as_deref().map(one_row).filter(|l| !l.is_empty()).map_or_else(String::new, |l| format!("{l}: "));
            let title = match end.back { Some(back) => format!("back to stop {} ({})", view.number(back), named(to)), None => named(to) };
            pen.end_row();
            if !s.cells { pen.y += 3.; }
            let (from, indent) = (pen.y, s.sign + s.sign_gap);
            out.signs.push((Area { x: pen.x, y: from, w: s.sign, h: s.row(Face::End) }, end.back.is_some()));
            let tag = view.marks.stops.get(i).filter(|_| end.back.is_none()).and_then(|stop| tag(stop.change)).map_or_else(String::new, |tag| format!(" · {tag}"));
            pen.rows(Face::End, indent, s.row(Face::End), &[(Tone::Soft, &label), (Tone::Ink, &title), (Tone::Soft, &tag)], &[]);
            match (end.back, &to.text) {
                (Some(back), _) => out.back.push((Area { x: pen.x, y: from, w: pen.w, h: pen.y - from }, back)),
                (None, Some(text)) if open && to.title.is_some() => pen.paragraphs(Face::Small, indent, Tone::Soft, text),
                _ => {}
            }
        }
    }

    /// What only an open stop shows.
    fn inside(&self, row: usize, pen: &mut Pen<'_>, out: &mut StopBox) {
        let here = row == self.view.at;
        self.value_in_full(row, pen);
        // The text of the stop the user is on stands at the right where there is a column for it.
        if !here || self.side.is_none() { self.words(row, pen); }
        self.snippets(row, pen);
        if !here { return; }
        let known = if self.side.is_none() { self.known() } else { Vec::new() };
        if !known.is_empty() {
            pen.part();
            self.so_far_head(pen);
            pen.so_far(&known);
        }
        self.go_to_code(row, pen, out);
    }

    fn value_in_full(&self, row: usize, pen: &mut Pen<'_>) {
        if let Some(value) = self.spread(row) { pen.part(); pen.snippet(value, crate::agent_marks::lead(self.view.stop(row).is_some_and(|s| s.from_run)).trim_end()); }
    }

    fn words(&self, row: usize, pen: &mut Pen<'_>) { if let Some(text) = self.text(row) { pen.part(); pen.paragraphs(Face::Reading, 0., Tone::Ink, text); } }

    fn snippets(&self, row: usize, pen: &mut Pen<'_>) {
        for snippet in self.view.snippets.iter().filter(|s| s.row == row && !s.lines.is_empty()) {
            pen.part();
            // Lines that read differently by now may be these.
            if snippet.drawn { pen.text(Face::Small, Tone::Soft, if self.view.stop(row).is_some_and(|s| s.here == Here::Changed) { "Planned" } else { "Not written yet" }); }
            pen.snippet(snippet, "");
        }
    }

    fn go_to_code(&self, row: usize, pen: &mut Pen<'_>, out: &mut StopBox) {
        if self.view.place(row).is_none() { return; }
        pen.part();
        let (s, label) = (self.s, "Go to Code");
        let w = (self.m.width(Face::Button, label) + s.icon + 2. * s.button).min(pen.w);
        out.controls.push((CommandId::OpenCanvasCode, label, Area { x: pen.x, y: pen.y, w, h: s.row(Face::Button) }));
        pen.y += s.row(Face::Button);
    }

    /// "So far", and what that is: at the right of the heading where it fits, else under it.
    fn so_far_head(&self, pen: &mut Pen<'_>) {
        let (head, told) = ("So far", "what is known at this stop");
        let (wide, gap) = (self.m.width(Face::Small, told), self.m.width(Face::Small, "  "));
        pen.end_row();
        let top = pen.y;
        pen.text(Face::Head, Tone::Ink, head);
        if self.m.width(Face::Head, head) + gap + wide <= pen.w {
            pen.piece(pen.x + pen.w - wide, if self.s.cells { top } else { pen.y - 19. }, Face::Small, Tone::Soft, told, Vec::new());
        } else if !self.s.cells {
            // A narrow terminal keeps its rows for the values.
            pen.text(Face::Small, Tone::Soft, told);
        }
        if !self.s.cells { pen.y += 6.; }
    }

    /// [`CanvasView::so_far`], and whether each name is code.
    fn known(&self) -> Vec<(String, String, bool)> { self.view.so_far().into_iter().map(|(name, value)| { let code = self.view.name_is_code(&name); (name, value, code) }).collect() }

    /// The lines of an open stop's value that takes several.
    fn spread(&self, row: usize) -> Option<&'a Snippet> { self.view.values().iter().find(|s| s.row == row) }

    /// A stop's own words, unless they are its title already.
    fn text(&self, row: usize) -> Option<&'a str> { let node = self.view.node(row)?; node.title.as_ref()?; node.text.as_deref().filter(|t| !t.trim().is_empty()) }

    fn side(&self, x: f32, chart: &mut Chart) {
        let (view, s) = (self.view, self.s);
        let [pad, rise] = s.known;
        let mut pen = Pen::new(s, self.m, x + pad, s.side - 2. * pad, rise);
        let known = self.known();
        if !known.is_empty() {
            self.so_far_head(&mut pen);
            pen.so_far(&known);
            pen.y += rise;
            chart.side_card = Some(Area { x, y: 0., w: s.side, h: pen.y });
            pen.y += if s.cells { 1. } else { 14. };
        }
        if let Some(text) = self.text(view.at) {
            pen.text(Face::Small, Tone::Soft, &format!("{} {}", view.noun(), view.number(view.at)));
            if !s.cells { pen.y += 4.; }
            pen.paragraphs(Face::Reading, 0., Tone::Ink, text);
        }
        (chart.side, chart.side_high) = (pen.pieces, pen.y);
    }
}
