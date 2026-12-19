//! Canvases in the terminal: a trace's and the ones an Agent draws in a chat, one in each pane that shows one. What stands
//! where on the page ([`code_core::agent::canvas::chart`]), its colours, its scroll and what a key or a press does come from
//! the core. Here are the header, the lanes as lines of cells like a commit graph's, and the painting.
use super::result::light;
use super::sketch::Sketched;
use super::*;
use crate::app::count_click;
use code_core::agent::canvas::chart::{Area, Chart, Columns, Face, Measure, Piece, Plate, Sheet, StopBox, Tone, Track, chart};
use code_core::agent::canvas::hues::{Inks, legible};
use code_core::agent::canvas::page::{Act, Hit, Page, Placed};
use code_core::agent::canvas::{CanvasView, Step};
use code_core::agent::sketch::SketchView;
use code_core::session::{CanvasPane, SketchCommand};
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::mix;
use ratatui::layout::Position;
use std::rc::Rc;

/// Between the groups of the header, and how high a pane is that has a free row under it.
const APART: usize = 3;
const AIRY: u16 = 12;

/// A canvas on screen, a Sketch, or a trace that has no answer yet.
#[derive(Clone, Default)]
pub struct CanvasGeometry {
    pub pane: u8,
    pub tab: Option<TabId>,
    pub area: Rect,
    /// Where the stops are; they scroll there.
    pub body: Rect,
    pub chart: Rc<Chart>,
    pub placed: Placed,
    /// The stop the user is on.
    pub at: usize,
    /// A Sketch has a page of its own kind in the body.
    pub sketch: Option<Sketched>,
}

impl CanvasGeometry {
    /// The cells a part of the page takes on screen.
    pub fn place(&self, a: &Area) -> Rect { self.cells(a, self.placed.scroll) }

    fn cells(&self, a: &Area, scroll: f32) -> Rect {
        let (top, end) = ((a.y - scroll).max(0.), (a.y + a.h - scroll).clamp(0., f32::from(self.body.height)));
        let (left, right) = (a.x.max(0.), (a.x + a.w).clamp(0., f32::from(self.body.width)));
        Rect::new(self.body.x + left.min(right) as u16, self.body.y + top.min(end) as u16, (right - left).max(0.) as u16, (end - top).max(0.) as u16)
    }

    /// The cell of the page's point `(x, y)`.
    fn cell(&self, x: f32, y: f32) -> Option<Position> {
        let (x, y) = (x.floor(), (y - self.placed.scroll).floor());
        (x >= 0. && x < f32::from(self.body.width) && y >= 0. && y < f32::from(self.body.height)).then(|| Position::new(self.body.x + x as u16, self.body.y + y as u16))
    }

    /// The cell of a stop's mark, while it is in sight.
    #[cfg(test)]
    pub fn mark(&self, row: usize) -> Option<Position> { let stop = self.chart.stops.iter().find(|s| s.row == row)?; self.cell(stop.mark.lane, stop.mark.area.y) }

    fn hit(&self, at: Position) -> Option<Hit> {
        if !self.body.contains(at) { return None; }
        self.chart.hit(f32::from(at.x - self.body.x) + 0.5, f32::from(at.y - self.body.y) + 0.5 + self.placed.scroll, self.at).map(|h| h.1)
    }
}

/// What stands in the header after the title: a button and whether it can run now, or words.
enum Item { Button(CommandId, &'static str, bool), Said(String) }

impl Item {
    fn wide(&self) -> usize { match self { Item::Button(_, label, _) => label.width() + 2, Item::Said(text) => text.width() } }
}

/// The columns of a group, one free cell between its items.
fn group(items: &[Item]) -> usize { items.iter().map(Item::wide).sum::<usize>() + items.len().saturating_sub(1) }

fn bold(st: Style) -> Style { st.add_modifier(Modifier::BOLD) }

/// Letters in `fg` on the ground that is there.
fn ink(fg: u32) -> Style { Style::default().fg(color(fg)) }

impl App {
    pub(super) fn draw_canvases(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let state = self.session.state();
        let panes: Vec<(u8, CanvasPane<'_>, Rect)> = geometry.panes.iter().filter(|g| g.text.height >= 2 && g.text.width > 2).filter_map(|g| Some((g.pane, state.canvas_in(g.pane)?, g.text))).collect();
        self.canvases.retain(|id, page| { if panes.iter().all(|(_, shown, _)| shown.tab != *id) { page.rest(); } state.tabs().iter().any(|t| t.id() == *id) });
        self.sketches.retain(|id, page| { if panes.iter().all(|(_, shown, _)| shown.tab != *id) { page.rest(); } state.tabs().iter().any(|t| t.id() == *id) });
        if panes.is_empty() { return; }
        let inks = match &self.canvas_inks { Some(inks) if inks.p == *p => inks.clone(), _ => Rc::new(Inks::new(p)) };
        let keys = self.result_keys();
        let buf = frame.buffer_mut();
        for (pane, CanvasPane { tab, view, trace, sketch }, area) in panes {
            let shown = CanvasPane { tab, view, trace, sketch };
            fill(buf, area, style(inks.h.ink, inks.h.ground));
            let actions = trace.map(|t| t.actions(self.session.recording_of() == Some(t.request))).or(sketch.map(|s| s.controls())).unwrap_or_default();
            let actions: Vec<_> = actions.into_iter().map(|(id, label)| Item::Button(id, label, self.session.disabled(id).is_none())).collect();
            let body = header(buf, &mut geometry.controls, area, (&shown.title(), (view, sketch.and_then(SketchView::counted)), actions, trace.and_then(|t| t.aside()).or(sketch.map(|_| SketchView::ASIDE.to_owned()))), &inks);
            let mut c = CanvasGeometry { pane, tab: Some(tab), area, body, at: view.map_or(0, CanvasView::at), ..CanvasGeometry::default() };
            if let Some(view) = sketch {
                let shown = Sketched::new(view, body, self.sketches.entry(tab).or_default());
                shown.paint(buf, body, &inks, keys && pane == state.focused_pane(), view.since().elapsed());
                c.sketch = Some(shown);
                geometry.canvases.push(c);
                continue;
            }
            let page = self.canvases.entry(tab).or_default();
            if let Some(view) = view {
                // The last column is the scrollbar's.
                let wide = f32::from(area.width - 1);
                c.chart = page.chart(view, [wide, 1., 1.], || chart(view, wide, &Sheet::cells(), &Columns));
                c.placed = page.place(view, shown.request(), &c.chart, f32::from(body.height), 0.);
                paint(buf, &c, &inks, keys && pane == state.focused_pane());
            } else {
                *page = Page::default();
                if let Some((trace, waiting)) = trace.and_then(|t| Some((t, t.waiting()?))) { waits(buf, body, waiting, trace.wait.since().elapsed(), &inks); }
            }
            geometry.canvases.push(c);
        }
        self.canvas_inks = Some(inks);
    }

    /// Scrolls the canvas in front by a page, without a step. In a Sketch the keys go from line to line.
    pub(super) fn canvas_page(&mut self, up: bool) -> bool {
        let Some(c) = self.layout.canvases.iter().find(|c| c.pane == self.session.state().focused_pane()) else { return false };
        if c.sketch.is_some() { return false; }
        let page = f32::from(c.body.height.saturating_sub(2).max(1));
        if let Some(kept) = c.tab.and_then(|tab| self.canvases.get_mut(&tab)) { kept.scroll(if up { -page } else { page }, c.placed.most); }
        true
    }

    /// A press on a canvas or the wheel over it. `false` outside of all of them.
    pub(crate) fn canvas_mouse(&mut self, event: MouseEvent) -> bool {
        let at = Position::new(event.column, event.row);
        let Some(c) = self.layout.canvases.iter().find(|c| c.area.contains(at)).cloned() else { return false };
        let Some(tab) = c.tab else { return true };
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if c.pane != self.session.state().focused_pane() { self.dispatch(Command::FocusPane(c.pane)); }
                self.leave_panels();
                let clicks = count_click(&mut self.terminal_clicks, (at.x, at.y));
                let button = self.layout.controls.iter().find(|(_, rect)| rect.contains(at)).map(|(id, _)| Hit::Control(*id));
                if let Some(command) = c.sketch.as_ref().filter(|_| button.is_none() && c.body.contains(at)).and_then(|s| s.command(c.body, at)) {
                    let line = matches!(command, SketchCommand::Select { .. });
                    self.dispatch(Command::Sketch(command));
                    // A second press on a line opens its code.
                    if line && clicks == 2 { self.dispatch(Command::OpenResultCode); }
                    return true;
                }
                let hit = button.or_else(|| c.hit(at));
                let acts = match (self.canvases.get_mut(&tab), self.session.state().canvas_of(tab), hit) {
                    (Some(page), Some(view), _) => page.press(hit, usize::from(clicks), view, &c.chart),
                    // A trace without an answer has only its buttons.
                    (_, _, Some(Hit::Control(id))) => vec![Act::Run(id)],
                    _ => Vec::new(),
                };
                for act in acts { match act { Act::Run(id) => self.run(id), Act::Do(command) => self.dispatch(Command::Canvas(command)) } }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => if let Some(shown) = &c.sketch {
                let by = if event.kind == MouseEventKind::ScrollUp { -3. } else { 3. };
                if let Some(page) = self.sketches.get_mut(&tab) { page.scroll(shown.part(c.body, at), by); }
            } else if let Some(page) = self.canvases.get_mut(&tab) { page.scroll(if event.kind == MouseEventKind::ScrollUp { -3. } else { 3. }, c.placed.most); },
            _ => {}
        }
        true
    }
}

/// What stands over a canvas: its title, its stops or how many lines it has, its controls and what is said under these.
type Head<'a> = (&'a str, (Option<&'a CanvasView>, Option<String>), Vec<Item>, Option<String>);

/// The title with the way through the stops beside it, and at the right what a trace offers. Where they do not fit in one row,
/// the title has rows of its own and the buttons flow under it. At most three fifths of the pane; what is left is the stops'.
fn header(buf: &mut Buffer, controls: &mut Vec<(CommandId, Rect)>, area: Rect, (title, (view, counted), actions, aside): Head<'_>, inks: &Inks) -> Rect {
    let h = &inks.h;
    let (x, room) = (area.x + 1, usize::from(area.width - 2));
    let free = usize::from((area.height * 3 / 5).clamp(1, area.height - 1));
    let mut groups = Vec::new();
    if let Some(view) = view.filter(|v| v.rows() > 0) {
        // The buttons stay where they are while the number grows.
        let wide = view.rows().to_string().len();
        groups.push(vec![Item::Button(CommandId::CanvasBack, "‹", view.leads(Step::Back).is_some()), Item::Said(format!("{:<1$}", view.counted(), "Stop  of ".len() + 2 * wide)), Item::Button(CommandId::CanvasNext, "›", view.leads(Step::Next).is_some())]);
        if let Some(hidden) = view.hides() { groups.push(vec![Item::Said(hidden), Item::Button(CommandId::CanvasShowAll, "Show All", true)]); }
    }
    if let Some(counted) = counted { groups.push(vec![Item::Said(counted)]); }
    let after = groups.len();
    groups.extend(actions.into_iter().map(|button| vec![button]));
    let mut put = |buf: &mut Buffer, items: &[Item], mut from: usize, y: u16| for item in items {
        let at = Rect::new(x + from as u16, y, item.wide() as u16, 1);
        match item {
            Item::Button(id, label, on) => {
                // One that cannot run has no ground of its own.
                line(buf, at, &format!(" {label} "), if *on { bold(style(h.ink, h.raised)) } else { style(h.soft, h.ground) });
                controls.push((*id, at));
            }
            Item::Said(text) => line(buf, at, text, style(h.soft, h.ground)),
        }
        from += item.wide() + 1;
    };
    let mut y = area.y;
    let strong = bold(style(h.ink, h.ground));
    if title.width() + groups.iter().map(|g| group(g) + APART).sum::<usize>() <= room {
        line(buf, Rect::new(x, y, room as u16, 1), title, strong);
        let (mut at, mut end) = (title.width() + APART, room);
        for g in groups.iter().take(after) { put(buf, g, at, y); at += group(g) + APART; }
        for g in groups.iter().skip(after).rev() { end -= group(g); put(buf, g, end, y); end = end.saturating_sub(1); }
        y += 1;
    } else {
        // The buttons' rows come before the title's second one, and its first one before them.
        let mut flow: Vec<Vec<(&[Item], usize)>> = Vec::new();
        let mut used = usize::MAX;
        for g in groups.iter().filter(|g| group(g) <= room) {
            if used.saturating_add(group(g)) > room { flow.push(Vec::new()); used = 0; }
            if let Some(row) = flow.last_mut() { row.push((g, used)); }
            used += group(g) + APART;
        }
        flow.truncate(free - 1);
        let rows = Columns.wrap(Face::Title, title, room as f32);
        let most = free - flow.len();
        let cut = rows.len() > most;
        for (n, at) in rows.into_iter().take(most).enumerate() {
            let text = if cut && n + 1 == most { title.get(at.start..) } else { title.get(at) };
            line(buf, Rect::new(x, y, room as u16, 1), &code_core::chrome::ellipsize(text.unwrap_or_default().trim_end(), room), strong);
            y += 1;
        }
        for row in flow { for (g, from) in row { put(buf, g, from, y); } y += 1; }
    }
    for at in aside.iter().flat_map(|text| Columns.wrap(Face::Small, text, room as f32).into_iter().filter_map(|at| text.get(at))).take(free.saturating_sub(usize::from(y - area.y))) {
        line(buf, Rect::new(x, y, room as u16, 1), at.trim_end(), style(h.soft, h.ground));
        y += 1;
    }
    if area.height >= AIRY { y += 1; }
    Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y))
}

/// How a trace goes, or why it has no answer: what it does now, then as many of the last reports as there is room for.
fn waits(buf: &mut Buffer, body: Rect, w: code_core::agent::lineage::panel::Waiting, since: std::time::Duration, inks: &Inks) {
    let (h, room) = (&inks.h, usize::from(body.width - 2));
    let rows = |text: &str| Columns.wrap(Face::Small, text, room as f32).into_iter().filter_map(|at| Some(text.get(at)?.trim_end().to_owned())).collect::<Vec<_>>();
    let row = |y: u16| Rect::new(body.x + 1, y, if y < body.bottom() { room as u16 } else { 0 }, 1);
    let (mut y, status) = (body.y, rows(&w.status));
    let end = status.last().map_or(0, |text| text.width());
    // A light over one row only.
    let live = w.meter.is_some() && status.len() == 1 && y < body.bottom();
    for text in &status {
        if live { light(buf, row(y), text, h.ground, since, &inks.p); } else { line(buf, row(y), text, style(if w.failed { h.red } else { h.soft }, h.ground)); }
        y += 1;
    }
    if let Some(meter) = w.meter {
        let (x, at) = if end + APART + meter.width() <= room { ((end + APART) as u16, y - 1) } else { y += 1; (0, y - 1) };
        let at = row(at);
        line(buf, Rect { x: at.x + x, width: at.width.saturating_sub(x), ..at }, &meter, style(h.soft, h.ground));
    }
    if body.height >= AIRY { y += 1; }
    let notes: Vec<String> = w.notes.iter().flat_map(|note| rows(note)).collect();
    for text in notes.iter().skip(notes.len().saturating_sub(usize::from(body.bottom().saturating_sub(y)))) { line(buf, row(y), text, style(h.soft, h.ground)); y += 1; }
}

fn paint(buf: &mut Buffer, c: &CanvasGeometry, inks: &Inks, focused: bool) {
    let h = &inks.h;
    let seen = |top: f32, end: f32| end >= c.placed.scroll && top <= c.placed.scroll + f32::from(c.body.height);
    let hue = |t: &Track| t.hue.filter(|_| !t.again).and_then(|hue| h.line.get(usize::from(hue)).copied()).unwrap_or(h.soft);
    for t in c.chart.tracks.iter().filter(|t| seen(t.top, t.end)) {
        let mut y = t.top.max(c.placed.scroll - 1.) + 1.;
        while y < t.end.min(c.placed.scroll + f32::from(c.body.height)) { symbol(buf, c.cell(t.x, y), if t.solid { "│" } else { "┊" }, hue(t)); y += 1.; }
    }
    for stop in c.chart.stops.iter().filter(|s| seen(s.top, s.top + s.high)) {
        let ground = if let Some(card) = &stop.card { fill(buf, c.place(card), style(h.ink, h.raised)); h.raised } else { h.ground };
        lanes(buf, c, stop, inks, focused, &hue);
        let mut lit = Vec::new();
        for (area, plate) in &stop.plates {
            let on = match plate {
                // An outline does not fit in cells: the words before an example and after a wrong value tell them.
                Plate::Example | Plate::Wrong => continue,
                Plate::Recorded => mix(ground, h.edge, 0.6),
                Plate::Asked => h.ink,
                Plate::Code => inks.p.bg,
                Plate::Lit => { lit.push(area.y..area.y + area.h); h.lit }
                Plate::Card => h.raised,
                // Only a Sketch has these.
                Plate::Case(_) | Plate::Other | Plate::Keys | Plate::Fold | Plate::Picked | Plate::Way(_) => continue,
            };
            buf.set_style(c.place(area), Style::default().bg(color(on)));
        }
        for (area, back) in &stop.signs { symbol(buf, c.cell(area.x, area.y), if *back { "↺" } else { "╴" }, h.soft); }
        for piece in &stop.pieces {
            let on = match piece.tone { Tone::Code | Tone::Number if lit.iter().any(|at| at.contains(&piece.area.y)) => h.lit, Tone::Code | Tone::Number => inks.p.bg, _ => ground };
            write(buf, c.place(&piece.area), piece, on, inks);
        }
        for (_, label, area) in &stop.controls { line(buf, c.place(area), &format!(" {label} "), bold(style(h.ink, mix(h.raised, h.ink, 0.16)))); }
    }
    for (area, solid, piece) in &c.chart.key {
        symbol(buf, c.cell(area.x, area.y), if *solid { "│" } else { "┊" }, h.soft);
        write(buf, c.place(&piece.area), piece, h.ground, inks);
    }
    if let Some(card) = &c.chart.side_card { fill(buf, c.cells(card, c.placed.side), style(h.ink, h.raised)); }
    for piece in &c.chart.side { write(buf, c.cells(&piece.area, c.placed.side), piece, h.ground, inks); }
    if c.placed.most > 0. {
        let visible = usize::from(c.body.height);
        lenz_terminal_ui::scroll_thumb(buf, c.area.right() - 1, c.body.y, c.body.height, (c.placed.most as usize + visible, c.placed.scroll as usize, visible), style(h.soft, h.ground));
    }
}

pub(super) fn symbol(buf: &mut Buffer, at: Option<Position>, symbol: &str, fg: u32) {
    if let Some(cell) = at.and_then(|at| buf.cell_mut(at)) { cell.set_symbol(symbol).set_style(ink(fg)); }
}

/// A text of the page in `at`, which has the colour `on`.
pub(super) fn write(buf: &mut Buffer, at: Rect, piece: &Piece, on: u32, inks: &Inks) {
    let strong = matches!(piece.face, Face::Title | Face::Name | Face::EndTitle | Face::Tag | Face::Head | Face::Button);
    let of = |fg: u32| if strong { bold(ink(fg)) } else { ink(fg) };
    let tone = if piece.tone == Tone::Number { legible(inks.p.num_fg, on, inks.p.fg, 4.5) } else { inks.on(piece.tone, on) };
    line(buf, at, &piece.text, of(tone));
    for (span, capture) in &piece.spans {
        let (Some(before), Some(text)) = (piece.text.get(..span.start), piece.text.get(span.clone())) else { continue };
        let from = (before.width() as u16).min(at.width);
        line(buf, Rect { x: at.x + from, width: at.width - from, ..at }, text, of(inks.span(*capture, on)));
    }
}

/// The sign for a cell of a stop's row: where the line there comes from and goes to, and whether the row goes on at its sides.
pub(crate) fn turn(up: bool, down: bool, left: bool, right: bool) -> &'static str {
    match (up, down, left, right) {
        (false, false, ..) => "─",
        (true, true, true, true) => "┼",
        (true, true, true, false) => "┤",
        (true, true, false, _) => "├",
        (true, false, true, true) => "┴",
        (false, true, true, true) => "┬",
        (true, false, true, false) => "╯",
        (false, true, true, false) => "╮",
        (true, false, false, _) => "╰",
        (false, true, false, _) => "╭",
    }
}

/// A stop's row on the lines: its mark on its own, and across to every other one that meets there.
fn lanes(buf: &mut Buffer, c: &CanvasGeometry, stop: &StopBox, inks: &Inks, focused: bool, hue: &dyn Fn(&Track) -> u32) {
    let (h, m) = (&inks.h, &stop.mark);
    let y = m.area.y + m.area.h / 2.;
    let here = |x: f32| c.chart.tracks.iter().filter(move |t| t.x == x && t.top <= y && t.end >= y);
    let meets = |x: f32| here(x).find(|t| t.top == y || t.end == y);
    let (first, last) = (m.area.x.round(), m.area.x.round() + m.area.w - 1.);
    let mut x = first;
    while x <= last {
        if x != m.lane {
            let (up, down) = (here(x).any(|t| t.top < y), here(x).any(|t| t.end > y));
            let sign = turn(up, down, x > first, x < last);
            // A cell between two lines has the colour of the one it leads to.
            let mut out = x;
            while meets(out).is_none() && out > first && out < last { out += if x < m.lane { -1. } else { 1. }; }
            let of = here(x).next().or_else(|| meets(out)).map_or(h.soft, hue);
            symbol(buf, c.cell(x, m.area.y), sign, of);
        }
        x += 1.;
    }
    let own = meets(m.lane).map_or_else(|| m.hue.and_then(|hue| h.line.get(usize::from(hue)).copied()).unwrap_or(h.soft), hue);
    let sign = if m.bar { "┴" } else { match (m.filled, m.square, m.dot) { (true, true, _) => "■", (true, ..) => "●", (_, true, _) => "□", (.., true) => "◉", _ => "○" } };
    let at = c.cell(m.lane, m.area.y);
    // The stop the user is on is in ink on its line's colour, so that it reads there.
    symbol(buf, at, sign, if m.ring { h.ink } else if m.bar { h.soft } else if m.filled { own } else if stop.ahead { h.soft } else { h.ink });
    if m.ring && let Some(cell) = at.and_then(|at| buf.cell_mut(at)) { cell.set_bg(color(mix(h.ground, own, if focused { 0.36 } else { 0.18 }))); }
}
