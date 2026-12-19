//! A Sketch's page: its Cases; the method's own code with a line per Case in its gutter, which stops where that Case's lines
//! come from; and beside it the lines that run. Three parts that scroll by themselves between what stays in place. In a
//! narrow pane the lines stand alone, and the one the user is on shows its code. Nothing is cut for good: a closed line takes
//! two rows at most, and the one the user is on stands whole.
use std::ops::Range;

use lenz_agent::result::sketch::FadeBy;
use lenz_agent::result::Lines;
use lenz_content::highlight::Capture;
use lenz_content::theme::mix;

use super::{Area, Face, Mark, Measure, Pen, Piece, Plate, Sheet, Tone, Zoomed, cut};
use crate::agent::canvas::hues::Inks;
use crate::agent::canvas::{Shown, Snippet, one_row};
use crate::agent::sketch::{Cell, Chip, ChipState, ListRow, Pick, Scope, SketchView, Stretch, fade_mark, retold_text};
use crate::session::SketchCommand;

/// The parts that scroll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part { Cases, Code, Runs }

/// A stretch of a Case's line: thick where its lines run, thin where it passes lines that do not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rail { pub x: f32, pub top: f32, pub end: f32, pub hue: u8, pub thick: bool }

/// What stands on one ground, in the order it is drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    pub plates: Vec<(Area, Plate)>,
    pub rails: Vec<Rail>,
    pub marks: Vec<Mark>,
    /// A Case's colour: beside its name, before its value and in the legend.
    pub dots: Vec<(Area, u8)>,
    /// Before a stretch of lines: whether it is open.
    pub folds: Vec<(Area, bool)>,
    pub pieces: Vec<Piece>,
    /// What a press there does, the one on top first.
    pub hits: Vec<(Area, SketchCommand)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pane {
    /// Where it shows on the page, and how high all of it is.
    pub area: Area,
    pub high: f32,
    pub layer: Layer,
    /// From where to where the user is in it.
    pub at: Option<[f32; 2]>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub still: Layer,
    pub cases: Pane,
    pub code: Pane,
    pub runs: Pane,
    /// The piece of `runs` that says what the Agent does now: a light moves over it.
    pub live: Option<usize>,
}

impl Board {
    pub fn panes(&self) -> [(Part, &Pane); 3] { [(Part::Cases, &self.cases), (Part::Code, &self.code), (Part::Runs, &self.runs)] }
}

/// The measures of the page, as [`Sheet`] has those of a trace.
struct Sizes {
    left: f32,
    right: f32,
    most: f32,
    /// From this room on the code and the lines stand side by side, so much of it for the code, so far apart.
    two: f32,
    share: f32,
    between: f32,
    /// A Case: its height, what is free at its sides and above its name, its colour's size, what follows that, and what is
    /// free between two.
    chip: f32,
    chip_pad: [f32; 2],
    swatch: [f32; 2],
    after: f32,
    chip_gap: [f32; 2],
    /// Between the page's parts; at a card's sides, above and below its head, and above and below what it holds.
    part: f32,
    pad: f32,
    head: f32,
    inner: f32,
    /// The first Case's line from the card's edge, the second's from the first; a mark's size in the code and in the list.
    lane: f32,
    lanes: f32,
    stop: f32,
    mark: f32,
    /// From the last line to the numbers, and from the numbers to the text.
    number: f32,
    text: f32,
    /// A row of the list: above and below its text, and between two.
    row: [f32; 2],
    fold: f32,
    legend: f32,
    /// The least a part of the page keeps before the legend goes, and before the Cases go.
    least: f32,
    tight: f32,
}

/// The row of a stretch of code that does not run is so much nearer to the ink than the code.
pub const FOLDED: f32 = 0.08;

/// No page in the window is wider.
pub const WIDEST: f32 = 1500.;

const WINDOW: Sizes = Sizes { left: 30., right: 32., most: WIDEST, two: 700., share: 0.54, between: 22., chip: 30., chip_pad: [11., 6.], swatch: [18., 7.], after: 8., chip_gap: [8., 8.], part: 16., pad: 16., head: 12., inner: 8.,
    lane: 24., lanes: 10., stop: 14., mark: 12., number: 16., text: 22., row: [6., 2.], fold: 26., legend: 34., least: 260., tight: 90. };
const CELLS: Sizes = Sizes { left: 1., right: 2., most: 220., two: 84., share: 0.54, between: 2., chip: 1., chip_pad: [1., 0.], swatch: [2., 1.], after: 1., chip_gap: [1., 0.], part: 1., pad: 1., head: 0., inner: 0.,
    lane: 1.5, lanes: 2., stop: 1., mark: 1., number: 1.5, text: 2., row: [0., 0.], fold: 1., legend: 1., least: 10., tight: 4. };

/// A line of the list that the user is not on takes so many rows, and its value so many.
const CLOSED: usize = 2;
/// Under the line the user is on, so many lines of its code at most where the code does not stand beside it.
const BESIDE: usize = 12;

/// `view` in a body of `size`: the same for the same two.
// shortcut: lays out the whole method whenever a line is selected, only what shows when methods of thousands of lines lag
pub fn board(view: &SketchView, size: [f32; 2], sheet: &Sheet, m: &dyn Measure) -> Board {
    let (zoom, k) = (sheet.zoom, if sheet.cells { &CELLS } else { &WINDOW });
    let [w, h] = size.map(|v| v / zoom);
    let x = k.left.min((w / 4.).floor());
    let room = (w.min(k.most) - x - k.right.min((w / 4.).floor())).max(1.);
    let mut board = Maker { view, s: sheet, k, m: &Zoomed { m, zoom }, x, room, high: h }.draw();
    if zoom != 1. {
        board.still.grow(zoom);
        for pane in [&mut board.cases, &mut board.code, &mut board.runs] {
            pane.area.grow(zoom);
            pane.high *= zoom;
            pane.layer.grow(zoom);
            for v in pane.at.iter_mut().flatten() { *v *= zoom; }
        }
    }
    board
}

impl Layer {
    fn grow(&mut self, zoom: f32) {
        let areas = self.plates.iter_mut().map(|p| &mut p.0).chain(self.marks.iter_mut().map(|m| &mut m.area)).chain(self.dots.iter_mut().map(|d| &mut d.0));
        areas.chain(self.folds.iter_mut().map(|f| &mut f.0)).chain(self.pieces.iter_mut().map(|p| &mut p.area)).chain(self.hits.iter_mut().map(|h| &mut h.0)).for_each(|a| a.grow(zoom));
        for m in &mut self.marks { m.lane *= zoom; }
        for r in &mut self.rails { for v in [&mut r.x, &mut r.top, &mut r.end] { *v *= zoom; } }
    }

    /// What colour is under a part of the page that stands there, in `part` or in its place on the page itself.
    pub fn ground(&self, a: &Area, part: Option<Part>, inks: &Inks) -> u32 {
        let (h, p) = (&inks.h, &inks.p);
        let on = self.plates.iter().rev().filter(|(on, _)| a.x >= on.x && a.x < on.x + on.w && a.y >= on.y - 0.5 && a.y < on.y + on.h).find_map(|(_, plate)| match plate {
            Plate::Lit | Plate::Picked => Some(h.lit),
            Plate::Code => Some(p.bg),
            Plate::Fold => Some(mix(p.bg, h.ink, FOLDED)),
            Plate::Card | Plate::Case(_) => Some(h.raised),
            _ => None,
        });
        on.unwrap_or(match part { Some(Part::Code) => p.bg, Some(Part::Runs) => h.raised, _ => h.ground })
    }

    fn take(&mut self, pen: Pen<'_>) { self.plates.extend(pen.plates); self.pieces.extend(pen.pieces); }
}

impl Pen<'_> {
    /// A line of code from the row under way on, as far in as it is in the code, at most `most` rows of it. What does not fit
    /// goes on a little further in. The last row stays under way.
    fn line(&mut self, tone: Tone, text: &str, spans: &[(Range<usize>, Capture)], most: usize) {
        self.end_row();
        let (text, letter, high) = (text.trim_end(), self.m.width(Face::Code, " "), self.s.row(Face::Code));
        let own = text.len() - text.trim_start_matches(' ').len();
        let deep = (own as f32).min((self.w / letter / 2.).floor()) * letter;
        let code = text.get(own..).unwrap_or_default();
        let whole = deep + self.m.width(Face::Code, code) <= self.w + 0.01;
        let room = (self.w - deep - 2. * letter).max(letter);
        let rows = if whole { std::iter::once(0..code.len()).collect() } else { self.m.wrap(Face::Code, code, room) };
        let count = rows.len().min(most);
        for (n, row) in rows.iter().take(count).enumerate() {
            if n > 0 { self.y += high; }
            let shown = code.get(row.clone()).unwrap_or_default().trim_end();
            let last = n + 1 == count && rows.len() > count;
            let words = if last { self.shorten(Face::Code, shown, room) } else { shown.to_owned() };
            let at = own + row.start..own + row.start + words.trim_end_matches('…').len();
            let x = self.x + deep + if n > 0 { 2. * letter } else { 0. };
            let w = self.piece(x, self.y, Face::Code, tone, &words, cut(spans, &at));
            self.used = if last { self.w } else { x - self.x + w };
        }
        self.high = high;
    }
}

struct Maker<'a> {
    view: &'a SketchView,
    s: &'a Sheet,
    k: &'static Sizes,
    m: &'a dyn Measure,
    x: f32,
    room: f32,
    high: f32,
}

impl Maker<'_> {
    fn draw(&self) -> Board {
        let (k, mut board) = (self.k, Board::default());
        let mut top = self.cases(&mut board) + k.part;
        let answered = self.view.runs.iter().any(|r| r.sketch.is_some());
        // With room for hardly anything beside the Cases, what runs shows instead of them, unless the keys are on them.
        if answered && self.view.chip.is_none() && self.high - top < k.tight { (board, top) = (Board::default(), 0.); }
        let left = self.high - top;
        let meanings = self.meanings();
        let under = k.legend + meanings.len().saturating_sub(1) as f32 * (self.s.row(Face::Small) + k.inner / 2.);
        let legend = if answered && left - under - k.part >= k.least { under + k.part } else { 0. };
        let high = (left - legend).max(0.);
        if legend > 0. { self.legend(meanings, self.high - under, &mut board.still); }
        if self.room >= k.two {
            let code = (self.room * k.share).floor();
            self.code(Area { x: self.x, y: top, w: code, h: high }, &mut board);
            self.runs(Area { x: self.x + code + k.between, y: top, w: self.room - code - k.between, h: high }, false, &mut board);
        } else if answered {
            self.runs(Area { x: self.x, y: top, w: self.room, h: high }, true, &mut board);
        } else {
            // What there is to say stands over the code.
            let said = (high * 0.45).floor();
            let end = self.runs(Area { x: self.x, y: top, w: self.room, h: said }, true, &mut board) + k.part;
            self.code(Area { x: self.x, y: end, w: self.room, h: (top + high - end).max(0.) }, &mut board);
        }
        board
    }

    fn pen(&self, x: f32, w: f32, y: f32) -> Pen<'_> { let mut pen = Pen::new(self.s, self.m, x, w, y); pen.w = w.max(1.); pen }

    // The Cases.

    /// The chips in rows, and where they end. Where they take too much of the page they scroll, and what is not a Case keeps
    /// its place under them.
    fn cases(&self, board: &mut Board) -> f32 {
        let (k, strip) = (self.k, self.view.strip());
        let cases = strip.chips.len().saturating_sub(2);
        let most = (self.high * 0.4).floor().max(k.chip);
        let (mut layer, mut high, mut at) = self.chips(&strip.lead, &strip.chips, 0..strip.chips.len(), cases);
        let mut end = high;
        if high > most && cases > 0 {
            (layer, high, at) = self.chips(&strip.lead, &strip.chips, 0..cases, cases);
            let shown = (most - k.chip - k.chip_gap[1]).max(k.chip).min(high);
            let (controls, under, _) = self.chips("", &strip.chips, cases..strip.chips.len(), cases);
            board.still = controls;
            let down = shown + k.chip_gap[1];
            let still = &mut board.still;
            for a in still.plates.iter_mut().map(|p| &mut p.0).chain(still.pieces.iter_mut().map(|p| &mut p.area)).chain(still.hits.iter_mut().map(|h| &mut h.0)) { a.y += down; }
            end = shown;
            board.cases = Pane { area: Area { x: 0., y: 0., w: self.x + self.room + k.right, h: shown }, high, layer, at };
            return end + k.chip_gap[1] + under;
        }
        board.cases = Pane { area: Area { x: 0., y: 0., w: self.x + self.room + k.right, h: end }, high, layer, at };
        end
    }

    fn chips(&self, lead: &str, chips: &[Chip], shown: Range<usize>, cases: usize) -> (Layer, f32, Option<[f32; 2]>) {
        let (k, s, mut out) = (self.k, self.s, Layer::default());
        let (end, rise) = (self.x + self.room, (k.chip - s.row(Face::Small)) / 2.);
        let (mut x, mut y, mut at) = (self.x, 0., None);
        // Where a row begins: after the word before the first, where that is short.
        let mut left = self.x;
        // The room of the widest name in a row of its own.
        let widest = (self.room * 0.85 - 2. * k.chip_pad[0] - k.swatch[0] - k.after).max(1.);
        if !lead.is_empty() {
            let mut pen = self.pen(x, self.room, y + rise);
            pen.beside(Face::Small, Tone::Soft, "", lead, None, usize::MAX);
            (x, y) = if pen.y > y + rise { (self.x, pen.y + pen.high + k.chip_gap[1]) } else { (x + pen.used + k.after + k.chip_gap[0], y) };
            out.take(pen);
            if x - self.x < self.room * 0.15 { left = x; }
        }
        // `Other…` and `Compare` stay together.
        let one = |chip: &Chip| 2. * k.chip_pad[0] + self.m.width(Face::Small, &chip.label);
        let controls = chips.get(cases..).unwrap_or_default().iter().map(|c| one(c) + k.chip_gap[0]).sum::<f32>() - k.chip_gap[0];
        let names: Vec<&str> = chips.iter().take(cases).map(|c| c.label.as_str()).collect();
        for (i, chip) in chips.iter().enumerate().take(shown.end).skip(shown.start) {
            let keys = self.view.chip == Some(i);
            let hue = match chip.state { ChipState::First => Some(0), ChipState::Shown => Some(u8::from(self.view.comparing && self.view.runs.len() > 1)), _ => None };
            let dot = if hue.is_some() { k.swatch[0] + k.after } else { 0. };
            let (face, tone) = match chip.state { ChipState::Off => (Face::Small, Tone::Soft), _ if i >= cases => (Face::Small, Tone::Ink), _ => (Face::Value, Tone::Ink) };
            let others = names.iter().enumerate().filter(|(n, _)| *n != i).map(|(_, name)| *name);
            let label = if i >= cases || hue.is_some() || keys { one_row(&chip.label) } else { self.apart(&one_row(&chip.label), others, widest) };
            // The name, and after it who passes it.
            let note = if chip.note.is_empty() { 0. } else { self.m.width(Face::Small, &chip.note) + k.after };
            let one = 2. * k.chip_pad[0] + dot + self.m.width(face, &label) + note;
            if x > left && x + if i == cases { controls.max(one) } else { one } > end + 0.01 { (x, y) = (left, y + k.chip + k.chip_gap[1]); }
            let mut pen = self.pen(x + k.chip_pad[0] + dot, (end - x - 2. * k.chip_pad[0] - dot).max(1.), y + k.chip_pad[1]);
            pen.beside(face, tone, "", &label, None, usize::MAX);
            if note > 0. {
                let fits = pen.used + note <= pen.w + 0.01;
                if fits { let at = pen.x + pen.used + k.after; pen.piece(at, pen.y + pen.high - s.row(Face::Small), Face::Small, Tone::Soft, &chip.note, Vec::new()); pen.used += note; }
                else { pen.beside(Face::Small, Tone::Soft, "", &chip.note, None, usize::MAX); }
            }
            pen.end_row();
            let high = pen.y + k.chip_pad[1] - y;
            let w = if x + one <= end + 0.01 { one } else { end - x };
            let area = Area { x, y, w, h: high };
            if keys { out.plates.push((area, Plate::Keys)); at = Some([y, y + high]); }
            out.plates.push((area, if chip.pick == Pick::Other && i >= cases { Plate::Other } else { Plate::Case(hue) }));
            if let Some(hue) = hue { out.dots.push((Area { x: x + k.chip_pad[0], y: y + (k.chip - k.swatch[1]) / 2., w: k.swatch[0], h: k.swatch[1] }, hue)); }
            out.take(pen);
            if chip.state != ChipState::Off { out.hits.push((area, SketchCommand::Pick(chip.pick))); }
            x += w + k.chip_gap[0];
            if high > k.chip + 0.01 { (x, y) = (left, y + high + k.chip_gap[1]); }
        }
        let end = out.plates.iter().map(|(a, _)| a.y + a.h).fold(0., f32::max);
        (out, end, at)
    }

    /// A Case's name in two rows at most. What it shares with the one most like it gives way, so that the two differ in what shows.
    fn apart<'b>(&self, name: &str, others: impl Iterator<Item = &'b str>, room: f32) -> String {
        let fits = |text: &str| self.m.wrap(Face::Value, text, room).len() <= CLOSED;
        if fits(name) { return name.to_owned(); }
        let shared = others.map(|other| name.char_indices().zip(other.chars()).find(|((_, a), b)| a != b).map_or(name.len().min(other.len()), |((at, _), _)| at)).max().unwrap_or(0);
        let letters: Vec<char> = name.chars().collect();
        let shared = name.get(..shared).map_or(0, |same| same.rfind(' ').map_or(same, |at| same.get(..=at).unwrap_or(same)).chars().count());
        let mut most = (CLOSED as f32 * room / self.m.width(Face::Value, " ")) as usize;
        loop {
            most = most.saturating_sub(1);
            let tail = (letters.len() - shared).min(most.saturating_sub(most / 4 + 2));
            let head = most.saturating_sub(tail + 2).min(shared);
            let part = |at: Range<usize>| letters.get(at).map_or_else(String::new, |l| l.iter().collect::<String>());
            let text = format!("{}…{}{}", part(0..head).trim_end(), part(shared..shared + tail), if shared + tail < letters.len() { "…" } else { "" });
            if most < 4 || fits(&text) { return text; }
        }
    }

    // The code.

    fn lane(&self, run: usize) -> f32 { self.k.lane + run as f32 * self.k.lanes }

    /// The runs that have a Sketch, with the faded lines of each.
    fn drawn(&self) -> Vec<(usize, Vec<u32>)> { self.view.runs.iter().enumerate().filter(|(_, r)| r.sketch.is_some()).map(|(i, r)| (i, r.faded_lines(&self.view.unit).into_iter().map(|(n, _)| n).collect())).collect() }

    /// A card with its head: where what it holds starts.
    fn head(&self, at: Area, y: f32, out: &mut Layer, write: impl FnOnce(&mut Pen<'_>)) -> f32 {
        let mut pen = self.pen(at.x + self.k.pad, at.w - 2. * self.k.pad, y + self.k.head);
        write(&mut pen);
        pen.end_row();
        let end = pen.y + self.k.head;
        out.take(pen);
        end
    }

    fn code(&self, at: Area, board: &mut Board) {
        let (view, k, s) = (self.view, self.k, self.s);
        if at.h < s.row(Face::Code) { return; }
        let lines = view.code();
        let stretches = view.stretches();
        let plates = board.still.plates.len();
        let mut toggle = None;
        let top = self.head(at, at.y, &mut board.still, |pen| {
            let all = (!stretches.is_empty()).then(|| if stretches.iter().any(|s| s.open) { "Hide Left Out" } else { "Show All Lines" });
            let keep = all.map_or(0., |all| self.m.width(Face::Small, all) + k.part);
            pen.w -= keep;
            pen.beside(Face::Head, Tone::Ink, "", &view.label, None, usize::MAX);
            let name = view.unit.file.rsplit('/').next().unwrap_or(&view.unit.file);
            let free = pen.w - pen.used - s.gap[0];
            let path = if self.m.width(Face::Small, &view.unit.file) <= free { &view.unit.file } else { name };
            pen.beside(Face::Small, Tone::Soft, "", path, None, usize::MAX);
            pen.w += keep;
            if let Some(all) = all {
                let w = self.m.width(Face::Small, all);
                let area = Area { x: pen.x + pen.w - w, y: at.y + k.head + (s.row(Face::Head) - s.row(Face::Small)) / 2., w, h: s.row(Face::Small) };
                pen.piece(area.x, area.y, Face::Small, Tone::Ink, all, Vec::new());
                toggle = Some(area);
            }
        });
        if let Some(a) = toggle { board.still.hits.push((a, SketchCommand::Fold(None))); }
        let pane = &mut board.code;
        pane.area = Area { x: at.x, y: top, w: at.w, h: (at.y + at.h - top).max(0.) };
        let out = &mut pane.layer;
        let mut y = k.inner;
        if lines.is_empty() {
            let mut pen = self.pen(at.x + k.pad, at.w - 2. * k.pad, y);
            pen.text(Face::Small, Tone::Soft, "Its file cannot be read");
            y = pen.y;
            out.take(pen);
        }
        let shared = lines.iter().filter(|l| !l.text.trim().is_empty()).map(|l| l.text.len() - l.text.trim_start_matches(' ').len()).min().unwrap_or(0);
        let runs = self.drawn();
        let digits = self.m.width(Face::Code, &view.unit.end.to_string());
        let numbers = at.x + self.lane(runs.len().max(1) - 1) + k.number;
        let text = numbers + digits + k.text;
        // Where each line stands: its middle, and the stretch that hides it.
        let mut middle: Vec<f32> = Vec::with_capacity(lines.len());
        let half = s.row(Face::Code) / 2.;
        for line in &lines {
            if let Some(stretch) = stretches.iter().find(|s| s.lines.start <= line.number && line.number <= s.lines.end) {
                if stretch.lines.start == line.number { self.stretch(stretch, at, text, y, out); y += k.fold; }
                if !stretch.open { middle.push(y - k.fold / 2.); continue; }
            }
            let mut pen = self.pen(text, at.x + at.w - k.pad - text, y);
            let number = line.number.to_string();
            let w = self.m.width(Face::Code, &number);
            pen.piece(numbers + digits - w, y, Face::Code, Tone::Number, &number, Vec::new());
            if let Some(by) = line.fade { pen.piece(numbers + digits + if s.cells { 0. } else { (k.text - self.m.width(Face::Code, "×")) / 2. }, y, Face::Code, Tone::Soft, fade_mark(by), Vec::new()); }
            let shown = line.text.get(shared..).unwrap_or_default();
            let spans = cut(view.spans(line.number), &(shared..line.text.len()));
            pen.line(if line.fade.is_some() { Tone::Soft } else { Tone::Code }, shown, if line.fade.is_some() { &[] } else { &spans }, usize::MAX);
            pen.end_row();
            let area = Area { x: at.x, y, w: at.w, h: pen.y - y };
            if line.lit {
                out.plates.push((area, Plate::Lit));
                pane.at = Some([pane.at.map_or(y, |at| at[0]), pen.y]);
            }
            if let Some(command) = self.from(line.number) { out.hits.push((area, command)); }
            middle.push(y + half);
            y = pen.y;
            out.take(pen);
        }
        pane.high = y + k.inner;
        self.rails(&runs, &stretches, &middle, at.x, out);
        pane.area.h = pane.area.h.min(pane.high);
        board.still.plates.insert(plates, (Area { h: top - at.y + pane.area.h, ..at }, Plate::Card));
        board.still.plates.insert(plates + 1, (pane.area, Plate::Code));
    }

    /// The row that opens and closes a stretch of lines.
    fn stretch(&self, stretch: &Stretch, at: Area, text: f32, y: f32, out: &mut Layer) {
        let (k, s) = (self.k, self.s);
        let area = Area { x: at.x, y, w: at.w, h: k.fold };
        let mut pen = self.pen(text, at.x + at.w - k.pad - text, y + (k.fold - s.row(Face::Small)) / 2.);
        let words = stretch.text();
        let short = pen.shorten(Face::Small, &words, pen.w);
        let whole = self.m.width(Face::Small, &words) <= pen.w;
        pen.piece(pen.x, pen.y, Face::Small, Tone::Soft, if whole { &words } else { &short }, Vec::new());
        out.take(pen);
        out.plates.push((area, Plate::Fold));
        out.folds.push((Area { x: text - k.text, y, w: k.text, h: k.fold }, stretch.open));
        out.hits.push((area, SketchCommand::Fold(Some(stretch.lines.start))));
    }

    /// The line that runs and comes from line `number` of the file, of the shown Case first.
    // shortcut: searches every line's Origins for each line of the method, index them when methods of thousands of lines lag
    fn from(&self, number: u32) -> Option<SketchCommand> {
        let on = self.view.selected.map_or(0, |(run, _)| run);
        let mut found: Vec<(bool, u32, usize, usize)> = self.view.runs.iter().enumerate().flat_map(|(run, r)| r.sketch.iter().flat_map(move |s| s.lines.iter().enumerate().flat_map(move |(line, l)| {
            l.origins.iter().filter(move |o| o.anchor.start <= number && number <= o.anchor.end).map(move |o| (run != on, o.anchor.end - o.anchor.start, run, line))
        }))).collect();
        found.sort_unstable();
        found.first().map(|(_, _, run, line)| SketchCommand::Select { run: *run, line: *line })
    }

    /// Each Case's line through the code, with a mark where one of its lines comes from; where both do, one mark over both.
    fn rails(&self, runs: &[(usize, Vec<u32>)], stretches: &[Stretch], middle: &[f32], left: f32, out: &mut Layer) {
        let (view, k, first) = (self.view, self.k, self.view.unit.start);
        let y = |line: u32| line.checked_sub(first).and_then(|i| middle.get(i as usize)).copied();
        let mut stops: Vec<(u32, usize)> = Vec::new();
        for (lane, (run, faded)) in runs.iter().enumerate() {
            let origins: Vec<Lines> = view.runs.get(*run).iter().flat_map(|r| &r.sketch).flat_map(|s| &s.lines).flat_map(|l| &l.origins).map(|o| Lines { start: o.anchor.start, end: o.anchor.end }).collect();
            let (Some(from), Some(to)) = (origins.iter().map(|l| l.start).min(), origins.iter().map(|l| l.end).max()) else { continue };
            let x = left + self.lane(lane);
            let passes = |n: u32| faded.binary_search(&n).is_ok() || stretches.iter().any(|s| s.by.is_none() && s.lines.start <= n && n <= s.lines.end);
            let mut rails: Vec<Rail> = Vec::new();
            for n in from..to {
                let (Some(top), Some(end)) = (y(n), y(n + 1)) else { continue };
                let thick = !passes(n) && !passes(n + 1);
                match rails.last_mut().filter(|r| r.thick == thick) { Some(last) => last.end = end, None => rails.push(Rail { x, top, end, hue: *run as u8, thick }) }
            }
            out.rails.extend(rails);
            for start in origins.iter().map(|l| l.start) { if !stops.contains(&(start, lane)) { stops.push((start, lane)); } }
        }
        stops.sort_unstable();
        let lit = view.origins();
        for (i, (line, lane)) in stops.iter().enumerate() {
            if i > 0 && stops.get(i - 1).is_some_and(|(before, _)| before == line) { continue; }
            let both = stops.get(i + 1).is_some_and(|(next, _)| next == line);
            let Some(y) = y(*line) else { continue };
            out.marks.push(self.mark(left + self.lane(*lane), both, y, k.stop, *lane, lit.iter().any(|l| l.start == *line)));
        }
    }

    fn mark(&self, x: f32, both: bool, y: f32, size: f32, lane: usize, on: bool) -> Mark {
        let w = size + if both { self.k.lanes } else { 0. };
        let lane = if both && on { self.view.selected.map_or(0, |(run, _)| run) } else { lane };
        Mark { area: Area { x: x - size / 2., y: y - size / 2., w, h: size }, lane: x, hue: Some(lane as u8), filled: on, ring: on, ..Mark::default() }
    }

    // The lines that run.

    /// The list in a card, or what there is to say before there is one; where it ends.
    fn runs(&self, at: Area, alone: bool, board: &mut Board) -> f32 {
        let (view, k, s) = (self.view, self.k, self.s);
        if at.h < s.row(Face::Code) { return at.y; }
        let (rows, plates) = (view.list(), board.still.plates.len());
        let mut top = at.y;
        // Where hardly anything shows, the lines come before their head.
        if at.h >= k.least / 2. {
            top = self.head(at, at.y, &mut board.still, |pen| {
                pen.beside(Face::Head, Tone::Ink, "", "What runs", None, usize::MAX);
                if !rows.is_empty() { pen.beside(Face::Small, Tone::Soft, "", &view.summary(), None, usize::MAX); }
            });
        }
        let pane = &mut board.runs;
        let mut y = k.inner;
        // The second Case of a Compare is still asked while the first one shows.
        if let Some(waiting) = view.waiting() {
            let mut pen = self.pen(at.x + k.pad, at.w - 2. * k.pad, y);
            if waiting.meter.is_some() { board.live = Some(pane.layer.pieces.len()); }
            pen.beside(Face::Small, if waiting.failed { Tone::Red } else { Tone::Soft }, "", &waiting.status, None, usize::MAX);
            // A light over one row only.
            if pen.pieces.len() > 1 { board.live = None; }
            if let Some(meter) = &waiting.meter { pen.beside(Face::Small, Tone::Soft, "", meter, None, usize::MAX); }
            pen.end_row();
            for note in &waiting.notes { pen.text(Face::Small, Tone::Soft, note); }
            if !view.running() { pen.text(Face::Small, Tone::Ink, &format!("Choose its {} again to ask once more.", view.scope.case_word())); }
            y = pen.y + k.part;
            pane.layer.take(pen);
        } else if rows.is_empty() {
            let mut pen = self.pen(at.x + k.pad, at.w - 2. * k.pad, y);
            pen.text(Face::Small, Tone::Soft, &view.pick_hint());
            y = pen.y + k.part;
            pane.layer.take(pen);
        }
        if !rows.is_empty() { y = self.list(&rows, at, alone, y, pane); }
        pane.high = y + k.inner;
        pane.area = Area { x: at.x, y: top, w: at.w, h: (at.y + at.h - top).max(0.).min(pane.high) };
        let end = top + pane.area.h;
        board.still.plates.insert(plates, (Area { h: end - at.y, ..at }, Plate::Card));
        end
    }

    fn list(&self, rows: &[ListRow], at: Area, alone: bool, mut y: f32, pane: &mut Pane) -> f32 {
        let (view, k, s, out) = (self.view, self.k, self.s, &mut pane.layer);
        let compare = rows.iter().any(|r| r.compare);
        let lanes = [at.x + k.lane, at.x + k.lane + k.lanes];
        // Where a line comes from, in a column of its own.
        let from = |cell: &Cell| view.runs.get(cell.run).and_then(|r| r.sketch.as_ref()?.lines.get(cell.line)).and_then(|l| Some((l.origins.first()?.anchor.start, l.origins.len() > 1)));
        let digits = self.m.width(Face::Code, &view.unit.end.to_string());
        let numbers = at.x + k.lane + if compare { k.lanes } else { 0. } + k.number;
        let text = numbers + digits + k.text;
        let mut middle: Vec<(f32, [bool; 2])> = Vec::new();
        for row in rows {
            let on = row.holds(view.selected);
            let cell = row.right.as_ref().filter(|c| view.selected == Some((c.run, c.line))).or(row.first());
            let Some(cell) = cell else { continue };
            let top = y;
            let mut pen = self.pen(text, at.x + at.w - k.pad - text, y + k.row[0]);
            if let Some((line, more)) = from(cell) {
                let number = line.to_string();
                pen.piece(numbers + digits - self.m.width(Face::Code, &number), pen.y, Face::Code, Tone::Number, &number, Vec::new());
                if more { pen.piece(numbers + digits, pen.y, Face::Code, Tone::Number, "+", Vec::new()); }
            }
            let most = if on { usize::MAX } else { CLOSED };
            pen.line(Tone::Code, &retold_text(&cell.text), view.retold(cell.run, cell.line), most);
            let case = |run: usize| view.runs.get(run).map(|r| r.case.value.as_str()).filter(|v| v.chars().count() <= 24);
            if row.differs {
                for (cell, hue) in [(&row.left, 0), (&row.right, 1)] {
                    let Some(value) = cell.as_ref().map(|c| c.value.as_deref().unwrap_or("no value")) else { continue };
                    let plates = pen.plates.len();
                    pen.beside(Face::Value, Tone::Ink, "    e.g. ", &one_row(value), Some(Plate::Example), most);
                    if let Some((a, _)) = pen.plates.get(plates) { let size = k.swatch[1]; out.dots.push((Area { x: a.x + s.chip[0], y: a.y + s.chip[1] + (s.row(Face::Value) - size) / 2., w: size, h: size }, hue)); }
                }
            } else {
                if let Some(value) = &cell.value { pen.value(&Shown::Example(value.clone()), most); }
                if row.compare && (row.left.is_none() || row.right.is_none()) {
                    let word = match view.scope { Scope::Method => "Case", Scope::Class => "State" };
                    let only = case(cell.run).map_or_else(|| format!("only the {} {word}", if cell.run == 0 { "first" } else { "second" }), |v| format!("only {v}"));
                    pen.beside(Face::Small, if on { Tone::Ink } else { Tone::Soft }, "", &only, None, usize::MAX);
                }
            }
            if cell.claimed { pen.beside(Face::Small, if on { Tone::Ink } else { Tone::Soft }, "", "Claimed: no line of the code was found for it", None, usize::MAX); }
            if cell.stale { pen.beside(Face::Small, Tone::Yellow, "", "Changed since", None, usize::MAX); }
            if on {
                let origins = view.origins();
                if origins.len() > 1 || origins.iter().any(|l| l.end > l.start) { pen.end_row(); pen.text(Face::Small, Tone::Ink, &said(&origins)); }
                if alone { self.beside(&origins, &mut pen); }
            }
            pen.end_row();
            y = pen.y + k.row[0];
            let area = Area { x: at.x + if s.cells { 0. } else { 6. }, y: top, w: at.w - if s.cells { 0. } else { 12. }, h: y - top };
            if on { out.plates.push((area, Plate::Picked)); pane.at = Some([top - k.row[0], y + k.row[0]]); }
            if let Some(right) = row.right.as_ref().filter(|_| compare && row.left.is_some()) {
                // The second Case's mark and value are its own.
                let mine = [Area { x: lanes[1] - k.lanes / 2., y: top, w: k.lanes, h: area.h }];
                let value = out.dots.iter().filter(|(a, hue)| *hue == 1 && a.y >= top).filter_map(|(dot, _)| pen.plates.iter().map(|p| p.0).find(|p| p.x <= dot.x && dot.x < p.x + p.w && p.y <= dot.y && dot.y < p.y + p.h));
                let mine: Vec<Area> = mine.into_iter().chain(value).collect();
                out.hits.extend(mine.into_iter().map(|a| (a, SketchCommand::Select { run: right.run, line: right.line })));
            }
            if let Some(cell) = row.first() { out.hits.push((area, SketchCommand::Select { run: cell.run, line: cell.line })); }
            middle.push((top + k.row[0] + s.row(Face::Code) / 2., [&row.left, &row.right].map(|side| side.is_some())));
            out.take(pen);
            y += k.row[1];
        }
        for (run, x) in lanes.into_iter().enumerate().take(1 + usize::from(compare)) {
            let has = |m: &(f32, [bool; 2])| m.1.get(run) == Some(&true);
            let (Some(first), Some(last)) = (middle.iter().position(has), middle.iter().rposition(has)) else { continue };
            for pair in middle.get(first..=last).unwrap_or_default().windows(2) {
                let [a, b] = pair else { continue };
                let thick = has(a) && has(b);
                match out.rails.last_mut().filter(|r| r.hue == run as u8 && r.thick == thick && r.end == a.0) { Some(r) => r.end = b.0, None => out.rails.push(Rail { x, top: a.0, end: b.0, hue: run as u8, thick }) }
            }
        }
        for ((middle, sides), row) in middle.iter().zip(rows) {
            let lane = usize::from(!sides[0]);
            out.marks.push(self.mark(lanes.get(lane).copied().unwrap_or_default(), sides[0] && sides[1], *middle, k.mark, lane, row.holds(view.selected)));
        }
        y
    }

    /// The code the line the user is on comes from, where it does not stand beside the list.
    fn beside(&self, origins: &[Lines], pen: &mut Pen<'_>) {
        let lines = self.view.code();
        let mut left = BESIDE;
        for at in origins {
            let shown: Vec<_> = lines.iter().filter(|l| at.start <= l.number && l.number <= at.end).take(left).collect();
            let (Some(first), false) = (shown.first(), shown.is_empty()) else { continue };
            left -= shown.len();
            let texts: Vec<String> = shown.iter().map(|l| l.text.clone()).collect();
            let spans: Vec<_> = shown.iter().map(|l| self.view.spans(l.number).to_vec()).collect();
            pen.end_row();
            pen.y += self.s.part;
            pen.snippet(&Snippet::new(0, first.number, at.start..at.end + 1, &texts, &spans));
        }
    }

    // What the lines mean.

    /// What the lines and marks of the page mean, in rows: the marks are those of the code beside the list.
    fn meanings(&self) -> Vec<Vec<(Sign, String, f32)>> {
        let word = match self.view.scope { Scope::Method => "Case", Scope::Class => "State" };
        let mut all = vec![(Sign::Way(true), format!("Runs for the {word}")), (Sign::Way(false), "Passed without running".to_owned())];
        if self.view.comparison.is_some() { all.push((Sign::Both, format!("Both {word}s stop here"))); }
        if self.room >= self.k.two { all.extend([(Sign::Fade(FadeBy::Proven), "Cannot run, proven by Lenz".to_owned()), (Sign::Fade(FadeBy::Model), "Left out, says the Agent".to_owned())]); }
        let (mut rows, mut used): (Vec<Vec<_>>, f32) = (Vec::new(), f32::MAX);
        for (sign, words) in all {
            let w = self.sign(sign) + self.s.sign_gap + self.m.width(Face::Small, &words);
            if used + w > self.room { rows.push(Vec::new()); used = 0.; }
            used += w + 2.5 * self.s.gap[0];
            if let Some(row) = rows.last_mut() { row.push((sign, words, w)); }
        }
        rows
    }

    /// What a sign takes in the legend.
    fn sign(&self, sign: Sign) -> f32 { match sign { Sign::Fade(by) => self.m.width(Face::Code, fade_mark(by)), Sign::Way(_) => self.k.swatch[0], Sign::Both => self.k.lanes + self.k.mark } }

    fn legend(&self, rows: Vec<Vec<(Sign, String, f32)>>, y: f32, out: &mut Layer) {
        let (k, s, high) = (self.k, self.s, self.s.row(Face::Small));
        let mut top = y + (k.legend - high) / 2.;
        for row in rows {
            let mut x = self.x;
            for (sign, words, w) in row {
                let (wide, mut pen) = (self.sign(sign), self.pen(x, w, top));
                match sign {
                    // Along the row, unlike the lines: a swatch of each.
                    Sign::Way(thick) => out.plates.push((Area { x, y: top, w: wide, h: high }, Plate::Way(thick))),
                    Sign::Both => { let mark = self.mark(x + k.mark / 2., true, top + high / 2., k.mark, 0, false); out.marks.push(mark); }
                    Sign::Fade(by) => { pen.piece(x, top + (high - s.row(Face::Code)) / 2., Face::Code, Tone::Soft, fade_mark(by), Vec::new()); }
                }
                pen.piece(x + wide + s.sign_gap, top, Face::Small, Tone::Soft, &words, Vec::new());
                out.take(pen);
                x += w + 2.5 * s.gap[0];
            }
            top += high + k.inner / 2.;
        }
    }
}

/// A sign of the legend: a line of either kind, the mark of both Cases, or that of a line that does not run.
#[derive(Clone, Copy)]
enum Sign { Way(bool), Both, Fade(FadeBy) }

/// `Line 12`, `Lines 170–180 and 12`.
fn said(origins: &[Lines]) -> String {
    let one = |l: &Lines| if l.start == l.end { l.start.to_string() } else { format!("{}–{}", l.start, l.end) };
    let many = origins.len() > 1 || origins.iter().any(|l| l.end > l.start);
    let all: Vec<String> = origins.iter().map(one).collect();
    let text = match all.split_last() { Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")), _ => all.concat() };
    format!("From line{} {text}", if many { "s" } else { "" })
}
