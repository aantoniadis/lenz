//! What stands where on a map in the window: the stops in their columns with their names under them, the ways between them, the
//! stops on no way, and under all of it what the open stops say. Columns and rows are as far apart as the names need, also those
//! of hidden stops, so that nothing moves when one is hidden or opens. The terminal has a list of the same instead: a block for
//! each line, with its stops one under the other.
use std::collections::{BTreeSet, HashMap, HashSet};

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

/// A way as a stop lists it: to or from which other stop, on which line, and with `back` against the order of the stops. Past a
/// hidden stop it is none of the document's.
struct Join { lead: &'static str, edge: Option<usize>, line: usize, sure: Sure, other: usize, back: bool }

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
        let line_of = self.line_of();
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
        let lines = shown.iter().filter_map(|n| view.layout.ways.get(*n)).map(|way| line(way.edge)).collect();
        self.map_key(&lines, &mut chart);
        chart
    }

    /// The terminal's map: a block for each line with its stops in their order. A stop on more than one line has its place in the
    /// first, and is there by its name in the others. Each way is the line down to the next stop, or named under its stop.
    pub(super) fn list(self, map: &Map) -> Chart {
        let (view, s, named) = (self.view, self.s, self.view.canvas.lines.len());
        let line_of = self.line_of();
        let on = |row: usize| map.on.get(row).map_or(&[][..], Vec::as_slice);
        let shown = || (0..view.rows()).filter(|row| !view.is_hidden(*row));
        let mut chart = Chart { text: [self.left, self.left + self.room], ground: [s.lane - s.edge, self.left + self.room + s.card[2]], lead: s.card[1], high: s.card[1], ..Chart::default() };
        let mut lines = BTreeSet::new();
        for line in 0..=named {
            let stops: Vec<usize> = shown().filter(|row| on(*row).contains(&line)).collect();
            let leads: Vec<Vec<Join>> = stops.iter().map(|row| self.onward(*row, line, &line_of)).collect();
            let own = |row: usize| on(row).first() == Some(&line);
            if leads.iter().any(|leads| !leads.is_empty()) { lines.insert(line); } else if !stops.iter().any(|row| own(*row)) { continue; }
            let (hue, again) = hue(line, named);
            let mut over: Option<(f32, Join)> = None;
            for (n, (&row, mut joins)) in stops.iter().zip(leads).enumerate() {
                let mut out = StopBox { row, top: chart.high, ..StopBox::default() };
                let mut pen = Pen::new(s, self.m, self.left, self.room, out.top);
                if n == 0 && named > 0 {
                    let (x, w) = (s.lane + 2. + s.sign_gap, self.m.width(Face::Title, &self.label(line)));
                    let most = self.left + self.room - x;
                    let text = if w > most { shorten(self.m, Face::Title, &self.label(line), most) } else { self.label(line) };
                    let h = s.row(Face::Title);
                    out.head = Some(KeyPart { sign: Sign::Line { hue, again }, at: Area { x: s.lane, y: pen.y, w: 2., h }, text: Piece { area: Area { x, y: pen.y, w: self.m.width(Face::Title, &text), h }, face: Face::Title, tone: Tone::Ink, text, spans: Vec::new() } });
                    pen.y += h;
                }
                let centre = pen.y + s.centre;
                let mut told = Vec::new();
                if let Some((top, join)) = over.take() {
                    chart.tracks.push(Track { lane: 0, x: self.x(0), top, end: centre, hue, again, sure: join.sure });
                    told.extend(join.edge.map(|edge| self.says(edge)));
                }
                // To the next stop the line itself leads.
                if let Some(at) = stops.get(n + 1).and_then(|next| joins.iter().position(|join| join.other == *next)) { over = Some((centre, joins.remove(at))); }
                out.mark = self.sign(row, Area { x: self.x(0) - s.mark / 2., y: centre - s.mark / 2., w: s.mark, h: s.mark }, hue.filter(|_| !again));
                if own(row) {
                    joins.extend(self.joins(row, &line_of).into_iter().filter(|join| join.back));
                    let also: Vec<String> = on(row).iter().skip(1).filter(|line| **line < named).map(|line| self.label(*line)).collect();
                    told.extend(self.place(row));
                    if !also.is_empty() { told.push(format!("also on {}", also.join(", "))); }
                    self.entry(row, &told, &joins, &line_of, &mut pen, &mut out);
                    chart.high = out.top + out.high;
                    chart.stops.push(out);
                    continue;
                }
                (out.mark.filled, out.mark.ring) = (false, false);
                self.heading(row, &mut pen);
                for piece in &mut pen.pieces { piece.tone = Tone::Soft; piece.spans.clear(); }
                self.told(row, &told.join(" · "), &mut pen);
                // Open, it names them all in its own place.
                if !view.is_open(row) { self.ways(&joins, &mut pen, &mut out); }
                pen.end_row();
                pen.y += s.below;
                out.high = pen.y - out.top;
                out.back.push((Area { x: s.lane - s.edge, y: out.top, w: self.left + self.room, h: out.high }, row));
                (out.pieces, out.plates) = (pen.pieces, pen.plates);
                chart.high = pen.y;
                chart.again.push(out);
            }
        }
        for (n, row) in shown().filter(|row| on(*row).is_empty()).enumerate() {
            let mut out = StopBox { row, top: chart.high, ..StopBox::default() };
            let mut pen = Pen::new(s, self.m, self.left, self.room, out.top);
            if n == 0 && map.cols > 0 { pen.text(Face::Small, Tone::Soft, "On no line here"); }
            out.mark = self.sign(row, Area { x: self.x(0) - s.mark / 2., y: pen.y + s.centre - s.mark / 2., w: s.mark, h: s.mark }, None);
            self.entry(row, &self.place(row).into_iter().collect::<Vec<_>>(), &[], &line_of, &mut pen, &mut out);
            chart.high = out.top + out.high;
            chart.stops.push(out);
        }
        self.map_key(&lines, &mut chart);
        chart
    }

    /// A stop of the list in its own place, from where `pen` is: with all it says where it is open, else with `joins`.
    fn entry(&self, row: usize, told: &[String], joins: &[Join], line_of: &[usize], pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s, top) = (self.view, self.s, pen.y);
        let open = view.is_open(row);
        self.heading(row, pen);
        if let Some(tag) = view.stop(row).and_then(|stop| tag(stop.change)) { pen.beside(Face::Tag, Tone::Ink, "", tag, Some(Plate::Tag), usize::MAX); }
        self.chip(row, open, pen);
        if self.asked(row) { pen.beside(Face::Tag, Tone::Ground, "", "You asked here", Some(Plate::Asked), usize::MAX); }
        self.told(row, &told.iter().filter(|told| !told.is_empty()).map(String::as_str).collect::<Vec<_>>().join(" · "), pen);
        if open { self.body(row, false, line_of, pen, out); } else { self.ways(joins, pen, out); }
        pen.end_row();
        pen.y += if open { s.below_open } else { s.below };
        if open { let [left, _, right, below] = s.card; out.card = Some(Area { x: self.left - left, y: top, w: self.room + left + right, h: pen.y - top - below }); }
        out.high = pen.y - out.top;
        (out.pieces, out.plates) = (std::mem::take(&mut pen.pieces), std::mem::take(&mut pen.plates));
    }

    /// Where the ways on `line` lead from a stop, past those that are hidden: to each stop in sight once.
    fn onward(&self, row: usize, line: usize, line_of: &[usize]) -> Vec<Join> {
        let mut ways: Vec<_> = self.view.layout.ways.iter().filter(|w| line_of.get(w.edge) == Some(&line)).collect();
        // Every way into a stop comes before those out of it.
        ways.sort_by_key(|w| w.from);
        let (mut past, mut to) = (HashMap::from([(row, Sure::Confirmed)]), Vec::<Join>::new());
        for way in ways {
            let Some(sure) = past.get(&way.from).map(|sure| self.sure(way.edge).min(*sure)) else { continue };
            if self.view.is_hidden(way.to) { past.entry(way.to).and_modify(|was| *was = sure.max(*was)).or_insert(sure); }
            else if to.iter().all(|join| join.other != way.to) { to.push(Join { lead: "to ", edge: (way.from == row).then_some(way.edge), line, sure, other: way.to, back: false }); }
        }
        to
    }

    /// By way of the document, its line's number; after the last one for a way on none of them.
    pub(super) fn line_of(&self) -> Vec<usize> {
        let lines = &self.view.canvas.lines;
        self.view.canvas.edges.iter().map(|e| lines.iter().position(|l| Some(&l.id) == e.line.as_ref()).unwrap_or(lines.len())).collect()
    }

    /// What a line is called.
    pub(super) fn label(&self, line: usize) -> String {
        self.view.canvas.lines.get(line).map_or_else(|| Sign::Line { hue: None, again: false }.words().to_owned(), |l| one_row(l.label.as_deref().filter(|l| !l.trim().is_empty()).unwrap_or(&l.id)))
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
        if let Some(tag) = view.stop(row).and_then(|stop| tag(stop.change)) { pen.beside(Face::Tag, Tone::Ink, "", tag, Some(Plate::Tag), usize::MAX); }
        self.chip(row, true, &mut pen);
        self.told(row, &self.place(row).unwrap_or_default(), &mut pen);
        self.body(row, beside, line_of, &mut pen, &mut out);
        pen.end_row();
        let mut end = pen.y + below;
        out.card = Some(Area { x: LEFT, y: top, w, h: end - top });
        if beside {
            let mut words = Pen::new(s, self.m, LEFT + w + GUTTER, full - w - GUTTER, top + below - s.part);
            self.words(row, &mut words);
            self.all_ways(row, line_of, &mut words, &mut out);
            words.end_row();
            end = end.max(words.y);
            pen.pieces.append(&mut words.pieces);
        }
        out.high = end - top + UNDER;
        (out.pieces, out.plates) = (pen.pieces, pen.plates);
        out
    }

    /// What only an open stop says: its words, its code and its ways, or where the words and the ways are `beside` that, the code.
    fn body(&self, row: usize, beside: bool, line_of: &[usize], pen: &mut Pen<'_>, out: &mut StopBox) {
        if !beside { self.words(row, pen); }
        self.value_in_full(row, pen);
        self.snippets(row, pen);
        if row == self.view.at { self.go_to_code(row, pen, out); }
        if !beside { self.all_ways(row, line_of, pen, out); }
    }

    fn all_ways(&self, row: usize, line_of: &[usize], pen: &mut Pen<'_>, out: &mut StopBox) {
        let joins = self.joins(row, line_of);
        if !joins.is_empty() { pen.part(); self.ways(&joins, pen, out); }
    }

    /// The ways to a stop and those from it.
    fn joins(&self, row: usize, line_of: &[usize]) -> Vec<Join> {
        let (ways, ends) = (&self.view.layout.ways, &self.view.layout.ends);
        let join = |lead, edge: usize, other, back| Join { lead, edge: Some(edge), line: line_of.get(edge).copied().unwrap_or_default(), sure: self.sure(edge), other, back };
        let from = ways.iter().filter(|w| w.to == row).map(|w| join("from ", w.edge, w.from, false)).chain(ends.iter().filter(|e| e.back == Some(row)).map(|e| join("from ", e.edge, e.at, false)));
        let to = ways.iter().filter(|w| w.from == row).map(|w| join("to ", w.edge, w.to, false)).chain(ends.iter().filter(|e| e.at == row).filter_map(|e| Some(join("back to ", e.edge, e.back?, true))));
        from.chain(to).collect()
    }

    /// What a way says, and how the value goes along it.
    pub(super) fn says(&self, edge: usize) -> String {
        let Some(e) = self.view.canvas.edges.get(edge) else { return String::new() };
        e.label.as_deref().map(one_row).into_iter().chain(e.kind.map(|kind| edge_label(kind).to_owned())).filter(|said| !said.is_empty()).collect::<Vec<_>>().join(", ")
    }

    /// Ways under their stop, each in the colour of its line; a press on one goes to the stop at its other end.
    fn ways(&self, joins: &[Join], pen: &mut Pen<'_>, out: &mut StopBox) {
        let (view, s) = (self.view, self.s);
        let (line, (indent, high)) = if s.cells { (2., (3., 1.)) } else { (LINE, LIST) };
        for join in joins {
            pen.end_row();
            let (top, middle) = (pen.y, pen.y + s.row(Face::End) / 2.);
            if join.back { out.signs.push((Area { x: pen.x, y: top, w: s.sign, h: s.row(Face::End) }, true)); } else {
                let (hue, again) = hue(join.line, view.canvas.lines.len());
                out.lines.push(Route { points: vec![(pen.x, middle), (pen.x + line, middle)], hue, again, sure: join.sure });
            }
            let said = join.edge.map(|edge| self.says(edge)).filter(|said| !said.is_empty()).map_or_else(String::new, |said| format!(": {said}"));
            pen.rows(Face::End, indent, high, &[(Tone::Soft, join.lead), (Tone::Ink, &view.title(join.other)), (Tone::Soft, &said)], &[]);
            if !view.is_hidden(join.other) { out.back.push((Area { x: pen.x, y: top, w: pen.w, h: pen.y - top }, join.other)); }
        }
    }

    /// The map's `lines` by their names, then the signs that are on it.
    fn map_key(&self, lines: &BTreeSet<usize>, chart: &mut Chart) {
        let (view, named) = (self.view, self.view.canvas.lines.len());
        let lines = lines.iter().filter(|_| named > 0).map(|line| { let (hue, again) = hue(*line, named); (Sign::Line { hue, again }, self.label(*line)) });
        let boxes = || chart.stops.iter().chain(&chart.cards).chain(&chart.again);
        let stops = |is: &dyn Fn(&StopBox) -> bool| chart.stops.iter().any(is);
        let track = |sure: Sure| (Sign::Track(sure), chart.routes.iter().chain(boxes().flat_map(|s| &s.lines)).map(|r| r.sure).chain(chart.tracks.iter().map(|t| t.sure)).any(|s| s == sure));
        // On a map only what stands under it says a value.
        let say = if self.s.cells { &chart.stops } else { &chart.cards };
        let value = |ran: bool| say.iter().any(|c| view.value(c.row).is_some() && view.stop(c.row).is_some_and(|s| s.from_run == ran));
        let others = [(Sign::Here, !chart.stops.is_empty()), (Sign::Stop, stops(&|s| !s.mark.square)), (Sign::Data, stops(&|s| s.mark.square)), (Sign::Meet, stops(&|s| s.mark.area.h > s.mark.area.w)), (Sign::Back, boxes().any(|s| !s.signs.is_empty())),
            track(Sure::Confirmed), track(Sure::Runs), track(Sure::Said), track(Sure::Planned), (Sign::Example, value(false)), (Sign::Ran, value(true))];
        let all: Vec<(Sign, String)> = lines.chain(others.into_iter().filter(|s| s.1).map(|(sign, _)| (sign, sign.words().to_owned()))).collect();
        self.key(all, chart);
    }
}

/// The colour of a line by its number, and whether it has the colour of one before it. One of none of the `named` lines has none,
/// unless there are no named ones: then one thing travels.
pub(super) fn hue(line: usize, named: usize) -> (Option<u8>, bool) { if line < named { (u8::try_from(line % HUES).ok(), line >= HUES) } else { ((named == 0).then_some(0), false) } }
