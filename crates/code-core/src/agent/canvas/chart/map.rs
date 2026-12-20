//! What stands where on a map in the window: the stops in their columns with their names under them, the ways between them, the
//! stops on no way, and under all of it what the open stops say. Columns and rows are as far apart as the names need, also those
//! of hidden stops, so that nothing moves when one is hidden or opens.
use std::collections::{BTreeMap, HashSet};

use super::super::lines::HUES;
use super::super::map::{Map, Spot};
use super::*;

/// A stop's mark, from one line to the next at a stop, and from one way up or down to the next one beside it.
const MARK: f32 = 22.;
const APART: f32 = 14.;
const BESIDE: f32 = 16.;
/// From one column to the next where the names leave the choice; from the first and the last one to the map's end.
const COLUMN: [f32; 2] = [116., 260.];
const EDGE: f32 = 95.;
/// Between the names of two columns, and from one row to the next where the names leave the choice.
const FREE: f32 = 34.;
const ROW: f32 = 128.;
/// The first row below the top, a name below the middle of its mark, and what is free under a row's names and under the map.
const TOP: f32 = 54.;
const NAME: f32 = 16.;
const UNDER: f32 = 14.;
const FOOT: f32 = 26.;
/// The most rows of a name; what an open stop says has all of it.
const ROWS: usize = 4;
/// What is free over a tag.
const TAG: f32 = 3.;
/// How far a stop's ground reaches past its mark and its name.
const AROUND: f32 = 5.;
/// The left of what stands under the map, and between a stop's code and its words beside that.
const LEFT: f32 = 30.;
const GUTTER: f32 = 24.;
/// The colour of a line beside a way that an open stop lists, and from there to its words; the height of such a row.
const LINE: f32 = 22.;
const LIST: (f32, f32) = (32., 21.);

/// What stands under a mark, each text in a row of its own.
struct Name { rows: Vec<(Face, Tone, String, Option<Plate>)>, wide: f32, high: f32 }

impl Page<'_> {
    pub(super) fn map(self, map: &Map, wide: f32) -> Chart {
        let (view, s) = (self.view, self.s);
        let page = wide.min(s.most);
        let last = map.cols.saturating_sub(1);
        let spots = || map.spots.iter().enumerate().filter_map(|(row, spot)| Some((row, (*spot)?)));

        // The names' room by column, and from there where the columns are.
        let usual = ((page - 2. * EDGE) / last.max(1) as f32).clamp(COLUMN[0], COLUMN[1]);
        let mut room = vec![usual - FREE; map.cols];
        for (row, spot) in spots() { if let Some(room) = room.get_mut(spot.col) { *room = room.max(self.longest(row).min(COLUMN[1] - FREE)); } }
        let room = |col: usize| room.get(col).copied().unwrap_or_default();
        let names: Vec<Option<Name>> = map.spots.iter().enumerate().map(|(row, spot)| Some(self.name(row, room((*spot)?.col), ROWS))).collect();
        let name = |row: usize| names.get(row).and_then(Option::as_ref);
        let turns = |col: usize| map.turns.get(col).copied().unwrap_or(0);
        let mut steps = Vec::new();
        for col in 0..last { steps.push(usual.max((room(col) + room(col + 1)) / 2. + FREE.max(turns(col).saturating_sub(1) as f32 * BESIDE + FREE - 10.))); }
        let span: f32 = steps.iter().sum();
        let edge = |col: usize| EDGE.max(room(col) / 2. + 2. * AROUND);
        let mut xs = vec![edge(0).max((page - span) / 2. - if map.cols < 4 { 60. } else { 0. })];
        for step in steps { xs.push(xs.last().copied().unwrap_or_default() + step); }
        let x = |col: usize| xs.get(col).copied().unwrap_or_default();

        // Where each row is: as far down as what stands over it needs.
        let named = view.canvas.lines.len();
        let off = |line: usize| map.off.get(line).copied().unwrap_or(0) as f32 * APART;
        let line_of: Vec<usize> = view.canvas.edges.iter().map(|e| view.canvas.lines.iter().position(|l| Some(&l.id) == e.line.as_ref()).unwrap_or(named)).collect();
        let line = |edge: usize| line_of.get(edge).copied().unwrap_or(named);
        // How far a stop's lines are from its row's middle, the first and the last one.
        let reach = |row: usize| map.on.get(row).into_iter().flatten().map(|l| off(*l)).fold(None, |r: Option<[f32; 2]>, y| Some(r.map_or([y, y], |[a, b]| [a.min(y), b.max(y)]))).unwrap_or_default();
        let (mut above, mut below) = (vec![0f32; map.rows], vec![0f32; map.rows]);
        let mut takes = |row: usize, up: f32, down: f32| if let (Some(a), Some(b)) = (above.get_mut(row), below.get_mut(row)) { (*a, *b) = (a.max(up), b.max(down)); };
        for (row, spot) in spots() { let [first, last] = reach(row); takes(spot.row, MARK / 2. + AROUND - first, last + NAME + name(row).map_or(0., |n| n.high) + UNDER); }
        for leg in &map.legs { if let Some(way) = view.layout.ways.get(leg.way) { for row in [leg.from, leg.to] { let y = off(line(way.edge)); takes(row, MARK / 2. - y, y + MARK / 2. + UNDER); } } }
        let up = |row: usize| above.get(row).copied().unwrap_or_default();
        let mut ys = vec![TOP + (up(0) - MARK / 2. - AROUND).max(0.)];
        for (row, down) in below.iter().enumerate().take(map.rows.saturating_sub(1)) { ys.push(ys.last().copied().unwrap_or_default() + ROW.max(down + up(row + 1))); }
        let y = |row: usize| ys.get(row).copied().unwrap_or_default();
        let mut foot = if map.rows == 0 { s.card[1] } else { y(map.rows - 1) + below.last().copied().unwrap_or_default() - UNDER + FOOT };

        // What is a fraction of a pixel wider than the pane is the pane's width shared out, and nothing to scroll.
        let across = if map.cols == 0 { 0. } else { x(last) + edge(last) };
        let mut chart = Chart { wide, across: if across > wide + 1. { across } else { wide }, ground: [LEFT, page - s.right], lead: AROUND, ..Chart::default() };
        for (row, spot) in spots().filter(|(row, _)| !view.is_hidden(*row)) {
            let ([first, end], Some(name)) = (reach(row), name(row)) else { continue };
            let (cx, cy, half) = (x(spot.col), y(spot.row), room(spot.col) / 2. + AROUND);
            let top = cy + first - MARK / 2. - AROUND;
            let mark = Area { x: cx - MARK / 2., y: cy + first - MARK / 2., w: MARK, h: MARK + end - first };
            let mut stop = StopBox { row, top, high: cy + end + NAME + name.high + AROUND - top, side: Some([cx - half, cx + half]), ..StopBox::default() };
            stop.mark = self.sign(row, mark, map.on.get(row).and_then(|on| on.first()).map_or(Some(0), |l| hue(*l, named).0));
            self.write(name, |w| cx - w / 2., cy + end + NAME, &mut stop);
            chart.stops.push(stop);
        }
        let at = |spot: Spot, line: usize| (x(spot.col), y(spot.row) + off(line));
        let mut routes: Vec<(usize, Route)> = Vec::new();
        let shown = self.leads_on(&line_of);
        for (n, way) in view.layout.ways.iter().enumerate().filter(|(n, _)| shown.contains(n)) {
            let (line, mut points) = (line(way.edge), Vec::new());
            let (hue, again) = hue(line, named);
            for leg in map.legs.iter().filter(|leg| leg.way == n) {
                let (from, to) = (at(Spot { col: leg.col, row: leg.from }, line), at(Spot { col: leg.col + 1, row: leg.to }, line));
                points.push(from);
                if let Some(turn) = leg.turn {
                    // In the middle of what the names of both columns leave free.
                    let middle = (from.0 + to.0 + (room(leg.col) - room(leg.col + 1)) / 2.) / 2. + (turn as f32 - (turns(leg.col).saturating_sub(1)) as f32 / 2.) * BESIDE;
                    points.extend([(middle, from.1), (middle, to.1)]);
                }
                points.push(to);
            }
            // Only where it turns: each part is then one line however many columns it passes.
            let mut kept: Vec<(f32, f32)> = Vec::new();
            for p in points { if let [.., a, b] = kept.as_slice() && (a.1 == b.1 && b.1 == p.1) { kept.pop(); } kept.push(p); }
            routes.push((line, Route { points: kept, hue, again, sure: self.sure(way.edge) }));
        }
        // The first line lies over the others, and what is surer over what is not.
        routes.sort_by_key(|(line, route)| (std::cmp::Reverse(*line), route.sure));
        chart.routes = routes.into_iter().map(|(_, route)| route).collect();

        foot = self.alone(map, wide, foot, &mut chart);
        let open = || chart.stops.iter().map(|stop| stop.row).filter(|row| view.is_open(*row));
        let order: Vec<usize> = open().filter(|row| *row == view.at).chain(open().filter(|row| *row != view.at)).collect();
        for row in order { let card = self.card(row, foot, page, &line_of); foot += card.high; chart.cards.push(card); }
        chart.high = foot;
        self.map_key(&shown, &line_of, &mut chart);
        chart
    }

    /// The ways that show, by their number: those with a stop in sight at each end, or further on along their line.
    fn leads_on(&self, line_of: &[usize]) -> HashSet<usize> {
        let (view, ways) = (self.view, &self.view.layout.ways);
        let line = |edge: usize| line_of.get(edge).copied().unwrap_or_default();
        let along = |back: bool| {
            let mut order: Vec<usize> = (0..ways.len()).collect();
            let ends = |n: usize| ways.get(n).map_or((0, 0, 0), |w| if back { (w.from, w.to, line(w.edge)) } else { (w.to, w.from, line(w.edge)) });
            // Every way into a stop comes before those out of it.
            order.sort_by_key(|n| if back { ends(*n).0 as i64 } else { -(ends(*n).0 as i64) });
            let mut reached = HashSet::new();
            order.into_iter().filter(|n| { let (from, to, line) = ends(*n); let on = !view.is_hidden(from) || reached.contains(&(from, line)); if on { reached.insert((to, line)); } on }).collect::<HashSet<_>>()
        };
        along(true).intersection(&along(false)).copied().collect()
    }

    /// A stop's mark: with corners where it is data.
    fn sign(&self, row: usize, area: Area, hue: Option<u8>) -> Mark {
        let here = row == self.view.at;
        Mark { area, lane: area.x + area.w / 2., hue, filled: here || self.asked(row), ring: here, square: self.view.node(row).is_some_and(|n| n.kind == Kind::Data), ..Mark::default() }
    }

    /// Whose a stop is and how it is called there: `Cart` and `add` of `Cart#add`.
    fn called(&self, row: usize) -> (String, String) {
        let title = self.view.title(row);
        let word = |text: &str| text.starts_with(|c: char| c.is_alphabetic() || c == '_') && text.chars().all(|c| c.is_alphanumeric() || c == '_');
        let parts = ["::", ".", "#"].iter().find_map(|sign| title.split_once(sign)).filter(|(of, name)| word(of) && word(name.strip_suffix("()").unwrap_or(name)));
        match parts.filter(|_| self.view.node(row).is_some_and(|n| n.kind != Kind::Data)) { Some((of, name)) => (of.to_owned(), name.to_owned()), None => (String::new(), title) }
    }

    /// What becomes of a stop and what is wrong with it, under its name.
    fn said(&self, row: usize) -> Vec<(Face, Tone, String, Option<Plate>)> {
        let stop = self.view.stop(row);
        let tag = stop.and_then(|stop| tag(stop.change)).map(|tag| (Face::Tag, Tone::Ink, tag.into(), Some(Plate::Tag)));
        let asked = self.asked(row).then(|| (Face::Tag, Tone::Ground, "You asked here".into(), Some(Plate::Asked)));
        tag.into_iter().chain(asked).chain(stop.and_then(|stop| lost(stop.here)).map(|lost| (Face::Small, Tone::Yellow, lost.into(), None))).collect()
    }

    fn takes(&self, (face, _, text, plate): &(Face, Tone, String, Option<Plate>)) -> f32 { self.m.width(*face, text) + if plate.is_some() { 2. * self.s.tag } else { 0. } }

    /// What its name's longest word takes, or what is said of it.
    fn longest(&self, row: usize) -> f32 {
        let (of, name) = self.called(row);
        let said = self.said(row).iter().map(|said| self.takes(said)).fold(self.m.width(Face::Small, &of), f32::max);
        name.split_whitespace().map(|word| self.m.width(Face::Stop, word)).fold(said, f32::max)
    }

    /// A stop's name in `room`, at most `most` rows of it, and what becomes of the stop.
    fn name(&self, row: usize, room: f32, most: usize) -> Name {
        let (of, name) = self.called(row);
        let mut rows = Vec::new();
        if !of.is_empty() { rows.push((Face::Small, Tone::Soft, if self.m.width(Face::Small, &of) > room { shorten(self.m, Face::Small, &of, room) } else { of }, None)); }
        let all = self.m.wrap(Face::Stop, &name, room);
        let cut = all.len() > most;
        for (n, at) in all.into_iter().take(most).enumerate() {
            let text = name.get(at).unwrap_or_default().trim_end();
            rows.push((Face::Stop, Tone::Ink, if cut && n + 1 == most { shorten(self.m, Face::Stop, text, room) } else { text.to_owned() }, None));
        }
        rows.extend(self.said(row));
        Name { wide: rows.iter().map(|row| self.takes(row)).fold(0., f32::max), high: rows.iter().map(|(face, _, _, plate)| self.s.row(*face) + if plate.is_some() { TAG } else { 0. }).sum(), rows }
    }

    /// Sets `name` from `y` down, each text where `x` says for its width.
    fn write(&self, name: &Name, x: impl Fn(f32) -> f32, mut y: f32, stop: &mut StopBox) {
        for (face, tone, text, plate) in &name.rows {
            let (w, h, pad) = (self.m.width(*face, text), self.s.row(*face), if plate.is_some() { self.s.tag } else { 0. });
            let left = x(w + 2. * pad);
            if let Some(plate) = plate { y += TAG; stop.plates.push((Area { x: left, y, w: w + 2. * pad, h }, *plate)); }
            stop.pieces.push(Piece { area: Area { x: left + pad, y, w, h }, face: *face, tone: *tone, text: text.clone(), spans: Vec::new() });
            y += h;
        }
    }

    /// The stops that no way touches, side by side from `y` down. Where the next thing may stand.
    fn alone(&self, map: &Map, wide: f32, y: f32, chart: &mut Chart) -> f32 {
        let (view, s) = (self.view, self.s);
        let (mut x, mut y, mut high, mut first) = (LEFT, y, 0f32, map.cols > 0);
        for row in (0..view.rows()).filter(|row| map.spots.get(*row).is_none_or(Option::is_none) && !view.is_hidden(*row)) {
            let indent = s.mark + 2. * AROUND;
            let name = self.name(row, (wide - LEFT - s.right - indent).clamp(s.room_least, COLUMN[1] - FREE), ROWS);
            let mut lead = None;
            if std::mem::take(&mut first) {
                let (text, h) = ("On no line here", s.row(Face::Small));
                lead = Some(Piece { area: Area { x, y, w: self.m.width(Face::Small, text), h }, face: Face::Small, tone: Tone::Soft, text: text.into(), spans: Vec::new() });
                y += h + 2. * AROUND;
            }
            if x > LEFT && x + indent + name.wide > wide - s.right { (x, y, high) = (LEFT, y + high, 0.); }
            let mark = Area { x, y: y + AROUND, w: s.mark, h: s.mark };
            let mut stop = StopBox { row, top: y, high: name.high.max(s.mark) + 2. * AROUND, side: Some([x - AROUND, x + indent + name.wide + AROUND]), mark: self.sign(row, mark, None), ..StopBox::default() };
            self.write(&name, |_| x + indent, y + AROUND, &mut stop);
            stop.pieces.extend(lead);
            (x, high) = (x + indent + name.wide + 2. * GUTTER, high.max(stop.high + AROUND));
            chart.stops.push(stop);
        }
        chart.stops.sort_by_key(|stop| stop.row);
        if high > 0. { y + high + AROUND } else { y }
    }

    /// What an open stop says: its code, and its words and its ways beside that or under it.
    fn card(&self, row: usize, top: f32, page: f32, line_of: &[usize]) -> StopBox {
        let (view, s) = (self.view, self.s);
        let mut out = StopBox { row, top, ..StopBox::default() };
        let [left, _, right, below] = s.card;
        let full = page - LEFT - s.right;
        let wide = page >= s.two;
        let beside = wide && (self.spread(row).is_some() || view.snippets.iter().any(|s| s.row == row && !s.lines.is_empty()));
        let w = if wide { ((full - GUTTER) * 0.6).round() } else { full };
        let mut pen = Pen::new(s, self.m, LEFT + left, w - left - right, top + below);
        self.heading(row, &mut pen);
        let (tag, stop) = (view.stop(row).and_then(|stop| tag(stop.change)), view.stop(row));
        if let Some(tag) = tag { pen.beside(Face::Tag, Tone::Ink, "", tag, Some(Plate::Tag), usize::MAX); }
        if let Some(value) = view.value(row).filter(|_| self.spread(row).is_none()) { pen.beside(Face::Value, Tone::Ink, crate::agent_marks::lead(stop.is_some_and(|s| s.from_run)), &one_row(value), Some(Plate::Example), usize::MAX); }
        let (place, lost) = (self.place(row).unwrap_or_default(), stop.and_then(|stop| lost(stop.here)).unwrap_or_default());
        let apart = if place.is_empty() || lost.is_empty() { "" } else { " · " };
        if !place.is_empty() || !lost.is_empty() { pen.rows(Face::Small, 0., s.row(Face::Small), &[(Tone::Soft, &place), (Tone::Soft, apart), (Tone::Yellow, lost)], &[]); }
        if !beside { self.words(row, &mut pen); }
        self.value_in_full(row, &mut pen);
        self.snippets(row, &mut pen);
        if row == view.at { self.go_to_code(row, &mut pen, &mut out); }
        if !beside { self.ways(row, line_of, &mut pen, &mut out); }
        pen.end_row();
        let mut end = pen.y + below;
        out.card = Some(Area { x: LEFT, y: top, w, h: end - top });
        if beside {
            let mut words = Pen::new(s, self.m, LEFT + w + GUTTER, full - w - GUTTER, top + below - s.part);
            self.words(row, &mut words);
            self.ways(row, line_of, &mut words, &mut out);
            words.end_row();
            end = end.max(words.y);
            pen.pieces.append(&mut words.pieces);
        }
        out.high = end - top + UNDER;
        (out.pieces, out.plates) = (pen.pieces, pen.plates);
        out
    }

    /// The ways to and from a stop, each in the colour of its line; a press on one goes to the stop at its other end.
    fn ways(&self, row: usize, line_of: &[usize], pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s) = (self.view, self.s);
        let (ways, ends) = (&view.layout.ways, &view.layout.ends);
        let from = ways.iter().filter(|w| w.to == row).map(|w| ("from ", w.edge, Some(w.from), false)).chain(ends.iter().filter(|e| e.back == Some(row)).map(|e| ("from ", e.edge, Some(e.at), false)));
        let to = ways.iter().filter(|w| w.from == row).map(|w| ("to ", w.edge, Some(w.to), false)).chain(ends.iter().filter(|e| e.at == row).map(|e| ("back to ", e.edge, e.back, true)));
        let mut first = true;
        for (lead, edge, other, back) in from.chain(to) {
            let (Some(other), Some(e)) = (other, view.canvas.edges.get(edge)) else { continue };
            pen.end_row();
            if std::mem::take(&mut first) { pen.part(); }
            let (top, middle) = (pen.y, pen.y + s.row(Face::End) / 2.);
            if back { out.signs.push((Area { x: pen.x, y: top, w: s.sign, h: s.row(Face::End) }, true)); } else {
                let (hue, again) = hue(line_of.get(edge).copied().unwrap_or_default(), view.canvas.lines.len());
                out.lines.push(Route { points: vec![(pen.x, middle), (pen.x + LINE, middle)], hue, again, sure: self.sure(edge) });
            }
            let said: Vec<String> = e.label.as_deref().map(one_row).into_iter().chain(e.kind.map(|kind| edge_label(kind).to_owned())).filter(|said| !said.is_empty()).collect();
            let said = if said.is_empty() { String::new() } else { format!(": {}", said.join(", ")) };
            pen.rows(Face::End, LIST.0, LIST.1, &[(Tone::Soft, lead), (Tone::Ink, &view.title(other)), (Tone::Soft, &said)], &[]);
            if !view.is_hidden(other) { out.back.push((Area { x: pen.x, y: top, w: pen.w, h: pen.y - top }, other)); }
        }
    }

    /// The map's lines by their names, then the signs that are on it.
    fn map_key(&self, shown: &HashSet<usize>, line_of: &[usize], chart: &mut Chart) {
        let (view, named) = (self.view, self.view.canvas.lines.len());
        let mut signs: BTreeMap<usize, (Sign, String)> = BTreeMap::new();
        if named > 0 {
            for n in shown {
                let line = view.layout.ways.get(*n).and_then(|way| line_of.get(way.edge)).copied().unwrap_or(named);
                let (hue, again) = hue(line, named);
                let label = view.canvas.lines.get(line).map(|l| one_row(l.label.as_deref().filter(|l| !l.trim().is_empty()).unwrap_or(&l.id)));
                let sign = Sign::Line { hue, again };
                signs.entry(line).or_insert_with(|| (sign, label.unwrap_or_else(|| sign.words().to_owned())));
            }
        }
        let stops = |is: &dyn Fn(&StopBox) -> bool| chart.stops.iter().any(is);
        let track = |sure: Sure| (Sign::Track(sure), chart.routes.iter().any(|r| r.sure == sure));
        let value = |ran: bool| chart.cards.iter().any(|c| view.value(c.row).is_some() && view.stop(c.row).is_some_and(|s| s.from_run == ran));
        let others = [(Sign::Here, !chart.stops.is_empty()), (Sign::Stop, stops(&|s| !s.mark.square)), (Sign::Data, stops(&|s| s.mark.square)), (Sign::Meet, stops(&|s| s.mark.area.h > s.mark.area.w)),
            track(Sure::Confirmed), track(Sure::Said), track(Sure::Planned), (Sign::Example, value(false)), (Sign::Ran, value(true))];
        let all: Vec<(Sign, String)> = signs.into_values().chain(others.into_iter().filter(|s| s.1).map(|(sign, _)| (sign, sign.words().to_owned()))).collect();
        self.key(all, chart);
    }
}

/// The colour of a line by its number, and whether it has the colour of one before it. One of none of the `named` lines has none,
/// unless there are no named ones: then one thing travels.
fn hue(line: usize, named: usize) -> (Option<u8>, bool) { if line < named { (u8::try_from(line % HUES).ok(), line >= HUES) } else { ((named == 0).then_some(0), false) } }
