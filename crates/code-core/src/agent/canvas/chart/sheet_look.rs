//! Sheet: a canvas read from the top, as a page. Stops that follow each other in one declaration of a file share a figure:
//! its name and file, then each stop's code with its note beside it from its first line on (Docco's rule). The code is one box
//! while its lines follow each other and each note ends beside them; a longer note ends the box, and the code goes on under it.
//! Narrow, each note comes under its code. A way from one figure to the next is a track with its words; the other ways are rows under the note
//! of the stop they leave. Nothing is cut: values and code wrap, and a long range says how many of its lines it leaves out.
use std::collections::{BTreeMap, HashSet};

use lenz_agent::canvas::EdgeKind;

use super::map::hue;
use super::*;

// Each one of the window, then of the terminal.
/// The page's margin; the numbers' column before the code; between code and notes.
const PAD: [f32; 2] = [24., 1.];
const GUTTER: [f32; 2] = [34., 5.];
const GAP: [f32; 2] = [32., 3.];
/// From this width on the notes stand beside the code, at most this wide.
const TWO: [f32; 2] = [900., 130.];
const NOTES: [f32; 2] = [360., 50.];
/// Above the first row; between two parts or two stops of a figure; between figures; a way from one to the next.
const TOP: [f32; 2] = [16., 0.];
const APART: [f32; 2] = [12., 1.];
const FIGURES: [f32; 2] = [24., 1.];
const ARROW: [f32; 2] = [40., 3.];
/// How far the page reaches past the text, in the window.
const EDGE: f32 = 12.;
/// How many lines apart two stops without names may be and still share a figure.
const NEAR: u32 = 3;

/// Where the code and the notes start and how wide they are; `whole` from the code's start to the page's end.
struct Cols { code: [f32; 2], note: [f32; 2], two: bool, whole: f32 }

/// A line of code and its colours.
type Line = (String, Vec<(Range<usize>, Capture)>);

/// A stop's lines of its figure, each part lines that follow each other, and how many lines of its range show nowhere.
#[derive(Default)]
struct Code { parts: Vec<Snippet>, more: u32 }

impl Page<'_> {
    pub(super) fn sheet(mut self, wide: f32) -> Chart {
        let (view, s, c) = (self.view, self.s, usize::from(self.s.cells));
        let cols = self.cols(wide);
        // The page ends where its notes do: arrow words and the key stay on it.
        self.end = cols.code[0] + cols.whole;
        let shown: Vec<usize> = (0..view.rows()).filter(|row| !view.is_hidden(*row)).collect();
        let row_of: HashMap<&str, usize> = shown.iter().filter_map(|row| Some((view.node(*row)?.id.as_str(), *row))).collect();
        // By edge: from and to, both in sight. Ways that end early or go back are told as Lines tells them.
        let ways: Vec<(usize, usize, usize)> = view.canvas.edges.iter().enumerate().filter_map(|(i, e)| Some((i, *row_of.get(e.from.as_str())?, *row_of.get(e.to.as_str())?))).filter(|w| w.1 != w.2).collect();
        let ends: HashSet<usize> = view.layout.ends.iter().map(|e| e.edge).collect();
        let figures = self.figures(&shown);
        let mut chart = Chart { sheet: true, ground: [0., wide], ..Chart::default() };
        let mut y = TOP[c];
        // Lines that follow each other, one stop's after another's.
        let follows = |a: &Code, b: &Code| a.parts.last().zip(b.parts.first()).is_some_and(|(a, b)| a.first + a.lines.len() as u32 == b.first);
        for (n, figure) in figures.iter().enumerate() {
            let code = self.code(figure);
            // Where the stop before ended, when its code goes on in this one's.
            let mut seam = None;
            let next = figures.get(n + 1).and_then(|f| f.first()).copied();
            for (i, &row) in figure.iter().enumerate() {
                let (last, after) = (i + 1 == figure.len(), figure.get(i + 1).copied());
                let from = |w: &&(usize, usize, usize)| w.1 == row && !ends.contains(&w.0);
                let onward: Vec<usize> = ways.iter().filter(from).filter(|w| last && Some(w.2) == next).map(|w| w.0).collect();
                // To the next stop of its figure, a way Lenz finds goes without words.
                let also: Vec<(usize, usize)> = ways.iter().filter(from).filter(|w| !onward.contains(&w.0) && !(Some(w.2) == after && self.sure(w.0) == Sure::Confirmed)).map(|w| (w.0, w.2)).collect();
                let mut out = StopBox { row, top: seam.take().unwrap_or(y), ..StopBox::default() };
                let mut pen = Pen::new(s, self.m, cols.code[0], cols.whole, y);
                if n == 0 && i == 0 { pen.text(Face::Small, Tone::Soft, &self.fact(&shown, &ways)); pen.y += APART[c]; }
                if i == 0 { self.head(row, &mut pen); }
                let (end, fits) = self.sheet_body(row, code.get(i), &also, &cols, pen, &mut out);
                let on = fits.filter(|_| code.get(i).zip(code.get(i + 1)).is_some_and(|(a, b)| follows(a, b)));
                y = match on {
                    // The next stop's first line comes right after this one's last; its band starts there.
                    Some(at) => { seam = Some(at + s.code); at }
                    None if onward.is_empty() => end + if last { FIGURES[c] } else { APART[c] },
                    None => self.arrow(&onward, end, &mut out, &mut chart),
                };
                out.high = seam.unwrap_or(y) - out.top;
                chart.stops.push(out);
            }
        }
        // The code's boxes lie under all stops, one where the code goes on: a stop off screen keeps that of the next.
        for stop in &mut chart.stops {
            stop.plates.retain(|(a, plate)| *plate != Plate::Code || {
                // A value's box in the notes may lie between two of the code's.
                match chart.boxes.iter_mut().rev().find(|b| b.x == a.x && b.w == a.w) { Some(b) if a.y <= b.y + b.h => b.h = b.h.max(a.y + a.h - b.y), _ => chart.boxes.push(*a) }
                false
            });
        }
        let right = self.end;
        (chart.text, chart.high) = ([cols.code[0], right], y);
        chart.page = (!s.cells).then_some(Area { x: PAD[0] - EDGE, y: 0., w: right - PAD[0] + 2. * EDGE, h: y });
        self.sheet_key(&shown, &ways, &mut chart);
        chart
    }

    fn cols(&self, wide: f32) -> Cols {
        let (s, c) = (self.s, usize::from(self.s.cells));
        let code = PAD[c] + GUTTER[c];
        let whole = (wide - PAD[c] - code).max(s.room_least);
        if wide < TWO[c] { return Cols { code: [code, whole], note: [code, whole], two: false, whole }; }
        let free = whole - GAP[c];
        let w = if s.cells { (free - 45.).clamp(50., 80.) } else { (free - 300.).clamp(340., 600.) };
        let note = [code + w + GAP[c], (free - w).min(NOTES[c])];
        Cols { code: [code, w], note, two: true, whole: note[0] + note[1] - code }
    }

    /// Rows that follow each other further down one declaration of one file, or without names near each other. A stop with code
    /// of the agent's own stands alone: that code comes under its file's.
    fn figures(&self, rows: &[usize]) -> Vec<Vec<usize>> {
        let view = self.view;
        let name = |row: usize| view.node(row).and_then(|n| n.at.as_ref()?.name.as_deref());
        let drawn = |row: usize| view.node(row).is_some_and(|n| n.code.is_some());
        let mut out: Vec<Vec<usize>> = Vec::new();
        for &row in rows {
            let joins = out.last().and_then(|f| f.last()).is_some_and(|&last| {
                let (Some((a, a0, a1)), Some((b, b0, _))) = (view.place(last), view.place(row)) else { return false };
                a == b && b0 > a0 && !drawn(last) && !drawn(row) && match (name(last), name(row)) {
                    (Some(x), Some(y)) => x == y,
                    (None, None) => b0 <= a1 + NEAR,
                    _ => false,
                }
            });
            match out.last_mut() { Some(figure) if joins => figure.push(row), _ => out.push(vec![row]) }
        }
        out
    }

    /// The lines of a figure's stops, each line once, as deep as in the file. Lines before a stop's first one in their run are
    /// that stop's; after it, they are its own until the next stop's first line.
    fn code(&self, figure: &[usize]) -> Vec<Code> {
        let view = self.view;
        let own = |row: usize| view.snippets.iter().find(|sn| sn.row == row && !sn.drawn && !sn.lines.is_empty());
        let least = figure.iter().filter_map(|row| own(*row)).map(|sn| sn.cut).min().unwrap_or(0);
        let mut lines: BTreeMap<u32, Line> = BTreeMap::new();
        for sn in figure.iter().filter_map(|row| own(*row)) {
            let more = sn.cut - least;
            for (i, text) in sn.lines.iter().enumerate() {
                let spans = sn.spans.get(i).map_or_else(Vec::new, |spans| spans.iter().map(|(at, capture)| (at.start + more..at.end + more, *capture)).collect());
                let text = if text.is_empty() { String::new() } else { format!("{}{text}", " ".repeat(more)) };
                lines.entry(sn.first + i as u32).or_insert((text, spans));
            }
        }
        let starts: Vec<Option<u32>> = figure.iter().map(|row| view.place(*row).map(|p| p.1)).collect();
        let mut runs: Vec<Vec<u32>> = Vec::new();
        for n in lines.keys().copied() { match runs.last_mut() { Some(run) if run.last().is_some_and(|l| l + 1 == n) => run.push(n), _ => runs.push(vec![n]) } }
        let (mut parts, mut last) = (vec![Vec::<Vec<u32>>::new(); figure.len()], 0);
        for run in runs {
            let inside: Vec<usize> = (0..figure.len()).filter(|k| starts[*k].is_some_and(|start| run.contains(&start))).collect();
            let (mut k, mut part) = (inside.first().copied().unwrap_or(last), Vec::new());
            for n in run {
                if let Some(next) = inside.iter().copied().find(|k| starts[*k] == Some(n)).filter(|next| *next != k) { parts[k].push(std::mem::take(&mut part)); k = next; }
                part.push(n);
            }
            parts[k].push(part);
            last = k;
        }
        figure.iter().zip(parts).map(|(&row, parts)| {
            let mine = own(row);
            let parts = parts.into_iter().filter_map(|numbers| {
                let (lines, spans) = numbers.iter().filter_map(|n| lines.get(n).cloned()).unzip();
                Some(Snippet { row, first: *numbers.first()?, own: mine.map_or(0..0, |sn| sn.own.clone()), lines, spans, drawn: false, cut: least })
            }).collect();
            let more = mine.map_or(0, |sn| (sn.first + sn.lines.len() as u32..sn.own.end).filter(|n| !lines.contains_key(n)).count() as u32);
            Code { parts, more }
        }).collect()
    }

    /// The figure's name and file, over its first stop.
    fn head(&self, row: usize, pen: &mut Pen<'_>) {
        let Some((file, ..)) = self.view.place(row) else { return };
        if let Some(name) = self.view.node(row).and_then(|n| n.at.as_ref()?.name.as_deref()).map(one_row).filter(|n| !n.is_empty()) { pen.beside(Face::Name, Tone::Ink, "", &name, None, usize::MAX); }
        pen.beside(Face::Small, Tone::Soft, "", &one_row(file), None, usize::MAX);
        pen.end_row();
        pen.y += self.s.part;
    }

    /// A stop's code with its number beside it, and its note: beside the code from its first line, else under it. Where the
    /// stop ends, and where the next stop's code may go on in the same box: its note ends beside the code, a row before it does.
    fn sheet_body(&self, row: usize, code: Option<&Code>, also: &[(usize, usize)], cols: &Cols, mut pen: Pen<'_>, out: &mut StopBox) -> (f32, Option<f32>) {
        let (view, s, c) = (self.view, self.s, usize::from(self.s.cells));
        pen.end_row();
        let (top, placed) = (pen.y, view.place(row).is_some());
        let mut beside = None;
        if placed {
            pen.w = cols.code[1];
            let first = view.place(row).map(|p| p.1);
            for (k, part) in code.map_or(&[][..], |code| &code.parts).iter().enumerate() {
                if k > 0 { pen.y += APART[c]; }
                let tops = pen.snippet(part, "");
                if let Some(at) = first.and_then(|first| first.checked_sub(part.first)).and_then(|i| tops.get(i as usize)) { beside.get_or_insert(*at); }
            }
            if let Some(more) = code.map(|code| code.more).filter(|more| *more > 0) { pen.text(Face::Small, Tone::Soft, &format!("and {more} more lines")); }
        }
        // A stop in no file shows the agent's code under its note.
        if placed { self.drawn(row, &mut pen); }
        pen.end_row();
        let below = pen.y;
        let here = row == view.at;
        let (tone, plate) = if here { (Tone::Ground, Plate::Asked) } else { (Tone::Ink, Plate::Tag) };
        if let Some(at) = beside {
            let mut number = Pen::new(s, self.m, PAD[c], GUTTER[c], at + (s.row(Face::Code) - s.row(Face::Tag)).max(0.) / 2.);
            number.beside(Face::Tag, tone, "", &(row + 1).to_string(), Some(plate), usize::MAX);
            pen.pieces.append(&mut number.pieces);
            pen.plates.append(&mut number.plates);
        }
        (pen.x, pen.w, pen.y) = match (placed, cols.two) {
            (true, true) => (cols.note[0], cols.note[1], beside.unwrap_or(top)),
            (true, false) => (cols.code[0], cols.whole, if below > top { below + s.part } else { top }),
            (false, _) => (cols.code[0], cols.whole, below),
        };
        self.note(row, (tone, plate), also, &mut pen, out);
        if !placed { self.drawn(row, &mut pen); }
        pen.end_row();
        let end = pen.y.max(below);
        let fits = placed && cols.two && code.is_some_and(|code| code.more == 0 && !code.parts.is_empty()) && pen.y + APART[c] <= below - s.code;
        (out.pieces, out.plates) = (pen.pieces, pen.plates);
        (end, fits.then_some(below - 2. * s.code))
    }

    /// The code the agent wrote for a stop, which is in no file yet.
    fn drawn(&self, row: usize, pen: &mut Pen<'_>) {
        for snippet in self.view.snippets.iter().filter(|sn| sn.row == row && sn.drawn && !sn.lines.is_empty()) {
            pen.part();
            pen.text(Face::Small, Tone::Soft, if self.view.stop(row).is_some_and(|s| s.here == Here::Changed) { "Planned" } else { "Not written yet" });
            pen.snippet(snippet, "");
        }
    }

    /// The stop's number and name with what becomes of it, the lines of a map it is on, its words, its value whole, and where
    /// its ways go.
    fn note(&self, row: usize, (tone, plate): (Tone, Plate), also: &[(usize, usize)], pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s) = (self.view, self.s);
        // Go to Code stands at the right of the first row, on the middle of its title. Every stop with code keeps its room
        // there, so a step moves nothing.
        let (label, full) = ("Go to Code", pen.w);
        let (y, h) = (pen.y + (s.row(Face::Title) - s.row(Face::Button)) / 2., s.row(Face::Button));
        let go = view.place(row).map(|_| { let w = (self.m.width(Face::Button, label) + s.icon + 2. * s.button).min(full / 2.); if s.cells { w.floor() } else { w } });
        if let Some(w) = go { pen.w = full - w - s.gap[0]; }
        pen.beside(Face::Tag, tone, "", &(row + 1).to_string(), Some(plate), usize::MAX);
        self.heading(row, pen);
        if let Some(tag) = view.stop(row).and_then(|stop| tag(stop.change)) { pen.beside(Face::Tag, Tone::Ink, "", tag, Some(Plate::Tag), usize::MAX); }
        if view.node(row).is_some_and(|n| n.kind == Kind::Data) { pen.beside(Face::Tag, Tone::Ink, "", "Data", Some(Plate::Tag), usize::MAX); }
        if self.asked(row) { pen.beside(Face::Tag, Tone::Ground, "", "You asked here", Some(Plate::Asked), usize::MAX); }
        if let Some(w) = go {
            pen.high = pen.high.max(y + h - pen.y);
            pen.end_row();
            pen.w = full;
            if row == view.at { out.controls.push((CommandId::OpenCanvasCode, label, Area { x: pen.x + full - w, y, w, h })); }
        }
        self.told(row, "", pen);
        self.on_lines(row, pen, out);
        self.words(row, pen);
        if self.spread(row).is_some() { self.value_in_full(row, pen); } else if view.value(row).is_some() { pen.part(); self.chip(row, true, pen); }
        self.ends(row, true, pen, out);
        if !also.is_empty() { pen.part(); }
        for &(edge, to) in also {
            let Some(e) = view.canvas.edges.get(edge) else { continue };
            let lead = match (e.label.as_deref().map(one_row).filter(|l| !l.is_empty()), e.kind) {
                (Some(label), _) => format!("{label}: goes to "),
                (None, Some(kind)) => format!("Also {} ", prep(kind)),
                (None, None) => "Also goes to ".to_owned(),
            };
            let why = match self.sure(edge) { Sure::Confirmed | Sure::Runs => "", Sure::Said => " (no call found)", Sure::Planned => " (planned)" };
            pen.end_row();
            let from = pen.y;
            pen.rows(Face::End, 0., s.row(Face::End), &[(Tone::Soft, &lead), (Tone::Ink, &format!("{} {}", to + 1, view.title(to))), (Tone::Soft, why)], &[]);
            out.back.push((Area { x: pen.x, y: from, w: pen.w, h: pen.y - from }, to));
        }
    }

    /// Each line of a map a stop is on, in its colour and by its name.
    fn on_lines(&self, row: usize, pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s, named) = (self.view, self.s, self.view.canvas.lines.len());
        let Some(id) = view.node(row).map(|n| n.id.as_str()).filter(|_| named > 0) else { return };
        let mut on: Vec<usize> = view.canvas.edges.iter().zip(self.line_of()).filter(|(e, _)| e.from == id || e.to == id).map(|(_, line)| line).filter(|line| *line < named).collect();
        on.sort_unstable();
        on.dedup();
        let (line, indent) = if s.cells { (2., 3.) } else { (22., 30.) };
        for l in on {
            pen.end_row();
            let middle = pen.y + s.row(Face::Small) / 2.;
            let (hue, again) = hue(l, named);
            out.lines.push(Route { points: vec![(pen.x, middle), (pen.x + line, middle)], hue, again, sure: Sure::Confirmed });
            pen.rows(Face::Small, indent, s.row(Face::Small), &[(Tone::Ink, &self.label(l))], &[]);
        }
    }

    /// From a figure's last stop to the next figure's first: a line under the numbers, sure as the surest of `edges`, with what
    /// they say beside it; who draws it puts a head at its end. Where it ends.
    fn arrow(&self, edges: &[usize], y: f32, out: &mut StopBox, chart: &mut Chart) -> f32 {
        let (s, c, m) = (self.s, usize::from(self.s.cells), self.m);
        let x = PAD[c] + if s.cells { 2. } else { GUTTER[0] / 2. };
        let sure = edges.iter().map(|edge| self.sure(*edge)).max().unwrap_or_default();
        let (top, end, words) = if s.cells { (y, y + ARROW[1] - 1., y + 1.) } else { (y + 4., y + ARROW[0] - 16., y + 10.) };
        chart.tracks.push(Track { lane: 0, x, top, end, hue: None, again: false, sure });
        let mut said: Vec<String> = Vec::new();
        for edge in edges { let says = self.says(*edge); if !says.is_empty() && !said.contains(&says) { said.push(says); } }
        let said = said.join(", ");
        if !said.is_empty() {
            let at = x + if s.cells { 2. } else { 14. };
            let room = self.end - at;
            let mut pen = Pen::new(s, m, at, room, words);
            pen.text(Face::Small, Tone::Soft, &said);
            out.pieces.append(&mut pen.pieces);
            return (y + ARROW[c]).max(pen.y + APART[c]);
        }
        y + ARROW[c]
    }

    /// In Lenz's words: how many stops in how many files, what was asked, how many of the ways Lenz finds, and what is planned.
    fn fact(&self, shown: &[usize], ways: &[(usize, usize, usize)]) -> String {
        let view = self.view;
        let count = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
        let files: HashSet<&str> = shown.iter().filter_map(|row| Some(view.place(*row)?.0)).collect();
        let mut said = if files.is_empty() { format!("{}.", count(shown.len(), "stop")) } else { format!("{} in {}.", count(shown.len(), "stop"), count(files.len(), "file")) };
        if let Some(row) = shown.iter().find(|row| self.asked(**row)) { said += &format!(" You asked about {} {}.", row + 1, view.title(*row)); }
        let found = ways.iter().filter(|w| self.sure(w.0) == Sure::Confirmed).count();
        if !ways.is_empty() {
            said += &match found { 0 => " Lenz finds none of the ways in the code.".to_owned(), n if n == ways.len() => " Lenz finds every way in the code.".to_owned(), n => format!(" Lenz finds {n} of the {} ways in the code.", ways.len()) };
        }
        let planned = shown.iter().filter(|row| view.place(**row).is_none() && view.stop(**row).is_some_and(|s| s.change == Change::New)).count();
        if planned > 0 { said += &format!(" {} planned.", count(planned, "stop")); }
        said
    }

    /// What the signs and words on the page mean, of those that are there.
    fn sheet_key(&self, shown: &[usize], ways: &[(usize, usize, usize)], chart: &mut Chart) {
        let (view, named) = (self.view, self.view.canvas.lines.len());
        // Separate findings are notes, as the toolbar counts them.
        let number = if view.noun() == "Note" { "A note: the same number on its code and its text" } else { Sign::Number.words() };
        let mut signs = vec![(Sign::Number, number.to_owned())];
        let value = |ran: bool| shown.iter().any(|row| view.value(*row).is_some() && view.stop(*row).is_some_and(|s| s.from_run == ran));
        let tracks = [Sure::Confirmed, Sure::Runs, Sure::Said, Sure::Planned].into_iter().filter(|sure| chart.tracks.iter().any(|t| t.sure == *sure)).map(Sign::Track);
        let line_of = self.line_of();
        let mut lines: Vec<usize> = ways.iter().filter_map(|w| line_of.get(w.0).copied()).filter(|line| *line < named).collect();
        lines.sort_unstable();
        lines.dedup();
        let lines = lines.into_iter().map(|line| { let (hue, again) = hue(line, named); (Sign::Line { hue, again }, self.label(line)) });
        let stops = |is: &dyn Fn(usize) -> bool| shown.iter().any(|row| is(*row));
        let words = [
            (stops(&|row| view.node(row).is_some_and(|n| n.kind == Kind::Data)), "Data: a table, file or service the code reads or writes"),
            (stops(&|row| view.stop(row).is_some_and(|s| s.change != Change::Same)), "New, Changes, Goes away: against the other state"),
            (stops(&|row| view.stop(row).is_some_and(|s| s.here == Here::Changed)), "Changed since: the code changed after the agent drew it"),
        ];
        signs.extend([(Sign::Example, value(false)), (Sign::Ran, value(true))].into_iter().filter(|s| s.1).map(|(sign, _)| (sign, sign.words().to_owned())));
        signs.extend(tracks.map(|sign| (sign, sign.words().to_owned())));
        signs.extend(lines);
        signs.extend(words.into_iter().filter(|w| w.0).map(|(_, words)| (Sign::Words, words.to_owned())));
        self.key(signs, chart);
    }
}

/// The words before the stop a way of that kind goes to.
fn prep(kind: EdgeKind) -> &'static str {
    match kind { EdgeKind::Passed => "passed to", EdgeKind::Returned => "returned to", EdgeKind::Assigned => "assigned to", EdgeKind::Renamed => "renamed as", EdgeKind::Merged => "merged into" }
}
