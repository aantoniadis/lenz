//! Canvases in the terminal: the ones Claude Code draws, one in each pane that shows one. What stands
//! where on the page ([`code_core::agent::canvas::chart`]), its colours, its scroll and what a key or a press does come from
//! the core. Here are the header, the lanes as lines of cells like a commit graph's, and the painting.
use super::*;
use crate::app::count_click;
use code_core::agent::canvas::chart::{Area, Chart, Columns, Face, KeyPart, Mark, Measure, Piece, Plate, Sheet, Sign, StopBox, Sure, Tone, Track, chart, sheet_look};
use code_core::agent::canvas::hues::{Hues, Inks, legible};
use code_core::agent::canvas::page::{Act, Hit, Placed};
use code_core::agent::canvas::Step;
use code_core::agent::walk::near;
use code_core::session::CanvasPane;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::mix;
use ratatui::layout::Position;
use std::rc::Rc;

/// Between the groups of the header, and how high a pane is that has a free row under it.
const APART: usize = 3;
const AIRY: u16 = 12;

/// A canvas on screen.
#[derive(Clone, Default)]
pub struct CanvasGeometry {
    pub pane: u8,
    pub tab: Option<TabId>,
    pub area: Rect,
    /// Where the stops are; they scroll there.
    pub body: Rect,
    pub chart: Rc<Chart>,
    pub placed: Placed,
    /// The switch between the canvas's states, by their number.
    pub states: Vec<Rect>,
    /// The switch between Lines and Sheet, in that order.
    pub looks: Vec<Rect>,
    /// The stop the user is on.
    pub at: usize,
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
        self.chart.hit(f32::from(at.x - self.body.x) + 0.5, f32::from(at.y - self.body.y) + 0.5 + self.placed.scroll, 0., self.at).map(|h| h.1)
    }
}

/// What stands in the header after the title: a button and whether it can run now, or words.
enum Item { Button(CommandId, &'static str, bool), Said(String), States(Vec<(String, bool)>), Looks(bool) }

/// The looks, in order: whether the second is the one that shows.
const LOOKS: [&str; 2] = ["Lines", "Sheet"];

impl Item {
    fn wide(&self) -> usize {
        match self {
            Item::Button(_, label, _) => label.width() + 2,
            Item::Said(text) => text.width(),
            Item::States(all) => all.iter().map(|s| s.0.width() + 2).sum(),
            Item::Looks(_) => LOOKS.iter().map(|name| name.width() + 2).sum(),
        }
    }
}

/// The columns of a group, one free cell between its items.
fn group(items: &[Item]) -> usize { items.iter().map(Item::wide).sum::<usize>() + items.len().saturating_sub(1) }

fn bold(st: Style) -> Style { st.add_modifier(Modifier::BOLD) }

/// Letters in `fg` on the ground that is there.
fn ink(fg: u32) -> Style { Style::default().fg(color(fg)) }

impl App {
    pub(super) fn draw_canvases(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let inks = self.inks(p);
        let state = self.session.state();
        let panes: Vec<(u8, CanvasPane<'_>, Rect)> = geometry.panes.iter().filter(|g| g.text.height >= 2 && g.text.width > 2).filter_map(|g| Some((g.pane, state.canvas_in(g.pane)?, g.text))).collect();
        self.canvases.retain(|id, page| { if panes.iter().all(|(_, shown, _)| shown.tab != *id) { page.rest(); } state.tabs().iter().any(|t| t.id() == *id) });
        if panes.is_empty() { return; }
        let (keys, sheet) = (self.result_keys(), state.canvas_sheet());
        let buf = frame.buffer_mut();
        for (pane, shown, area) in panes {
            let CanvasPane { tab, view, .. } = shown;
            fill(buf, area, style(inks.h.ink, inks.h.ground));
            let (body, states, looks) = header(buf, &mut geometry.controls, area, (&shown, sheet), &inks);
            let mut c = CanvasGeometry { pane, tab: Some(tab), area, body, states, looks, at: view.at(), ..CanvasGeometry::default() };
            let page = self.canvases.entry(tab).or_default();
            // The last column is the scrollbar's.
            let wide = f32::from(area.width - 1);
            c.chart = page.chart(view, [wide, 1., 1.], sheet, || if sheet { sheet_look(view, wide, &Sheet::cells(), &Columns) } else { chart(view, wide, &Sheet::cells(), &Columns) });
            c.placed = page.place(view, &c.chart, f32::from(body.height), 0.);
            c.body.height = c.placed.high as u16;
            paint(buf, &c, &inks, keys && pane == state.focused_pane());
            geometry.canvases.push(c);
        }
    }

    /// Scrolls the canvas in front by a page, without a step.
    pub(super) fn canvas_page(&mut self, up: bool) -> bool {
        let Some(c) = self.layout.canvases.iter().find(|c| c.pane == self.session.state().focused_pane()) else { return false };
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
                let state = || c.states.iter().position(|s| s.contains(at)).map(Hit::State);
                // The look that shows is no control.
                let look = || c.looks.iter().position(|s| s.contains(at)).filter(|n| (*n == 1) != c.chart.sheet).map(|_| Hit::Control(CommandId::CanvasSheet));
                let hit = button.or_else(state).or_else(look).or_else(|| c.hit(at));
                let Some((page, view)) = self.canvases.get_mut(&tab).zip(self.session.state().canvas_of(tab)) else { return true };
                let acts = page.press(hit, usize::from(clicks), view, &c.chart);
                for act in acts { match act { Act::Run(id) => self.run(id), Act::Do(command) => self.dispatch(Command::Canvas(command)) } }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => if let Some(page) = self.canvases.get_mut(&tab) { page.scroll(if event.kind == MouseEventKind::ScrollUp { -3. } else { 3. }, c.placed.most); },
            _ => {}
        }
        true
    }
}

/// The title with the way through the stops beside it. Where they do not fit in one row, the title has rows of its own and the
/// buttons flow under it. At most three fifths of the pane; what is left is the stops'. That, where the switch has each state, and
/// where the other switch has each look.
fn header(buf: &mut Buffer, controls: &mut Vec<(CommandId, Rect)>, area: Rect, (shown, sheet): (&CanvasPane<'_>, bool), inks: &Inks) -> (Rect, Vec<Rect>, Vec<Rect>) {
    let (h, view, title) = (&inks.h, shown.view, &*shown.title());
    let (x, room) = (area.x + 1, usize::from(area.width - 2));
    let free = usize::from((area.height * 3 / 5).clamp(1, area.height - 1));
    let (mut groups, mut switch, mut looks) = (Vec::new(), Vec::new(), Vec::new());
    // First of all, so that it is there in a pane with room for little else.
    let states = view.states();
    if !states.is_empty() {
        let most = (room / states.len()).saturating_sub(2);
        groups.push(vec![Item::States(states.iter().enumerate().map(|(n, name)| (code_core::chrome::ellipsize(name, most), n == view.state())).collect())]);
    }
    if view.rows() > 0 {
        groups.push(vec![Item::Looks(sheet)]);
        // The buttons stay where they are while the number grows.
        let wide = view.rows().to_string().len();
        groups.push(vec![Item::Button(CommandId::CanvasBack, "‹", view.leads(Step::Back).is_some()), Item::Said(format!("{:<1$}", view.counted(), "Stop  of ".len() + 2 * wide)), Item::Button(CommandId::CanvasNext, "›", view.leads(Step::Next).is_some())]);
        groups.push(vec![Item::Button(CommandId::ShowInFiles, CommandId::ShowInFiles.label(), near(view).is_some())]);
        // Sheet shows every stop whole.
        if !sheet { groups.push(vec![Item::Button(CommandId::CanvasExpandAll, view.expand_label(), true)]); }
        groups.push(vec![Item::Button(CommandId::SaveAs, CommandId::SaveAs.label(), true)]);
        if shown.file { groups.push(vec![Item::Button(CommandId::ShowInSource, CommandId::ShowInSource.label(), true)]); }
        if let Some(hidden) = view.hides() { groups.push(vec![Item::Said(hidden), Item::Button(CommandId::CanvasShowAll, "Show All", true)]); }
    }
    let mut put = |buf: &mut Buffer, items: &[Item], mut from: usize, y: u16| for item in items {
        let at = Rect::new(x + from as u16, y, item.wide() as u16, 1);
        match item {
            Item::Button(id, label, on) => {
                // One that cannot run has no ground of its own.
                line(buf, at, &format!(" {label} "), if *on { bold(style(h.ink, h.raised)) } else { style(h.soft, h.ground) });
                controls.push((*id, at));
            }
            Item::Said(text) => line(buf, at, text, style(h.soft, h.ground)),
            Item::States(all) => {
                let mut x = at.x;
                for (name, on) in all {
                    let at = Rect { x, width: name.width() as u16 + 2, ..at };
                    line(buf, at, &format!(" {name} "), bold(if *on { style(h.ground, h.ink) } else { style(h.ink, h.raised) }));
                    switch.push(at);
                    x = at.right();
                }
            }
            Item::Looks(sheet) => {
                let mut x = at.x;
                for (n, name) in LOOKS.iter().enumerate() {
                    let (at, on) = (Rect { x, width: name.width() as u16 + 2, ..at }, (n == 1) == *sheet);
                    line(buf, at, &format!(" {name} "), bold(if on { style(h.ground, h.ink) } else { style(h.ink, h.raised) }));
                    looks.push(at);
                    x = at.right();
                }
            }
        }
        from += item.wide() + 1;
    };
    let mut y = area.y;
    let strong = bold(style(h.ink, h.ground));
    if title.width() + groups.iter().map(|g| group(g) + APART).sum::<usize>() <= room {
        line(buf, Rect::new(x, y, room as u16, 1), title, strong);
        let mut at = title.width() + APART;
        for g in &groups { put(buf, g, at, y); at += group(g) + APART; }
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
    if area.height >= AIRY { y += 1; }
    (Rect::new(area.x, y, area.width, area.bottom().saturating_sub(y)), switch, looks)
}

/// A cell of a line: heavy where Lenz confirms the way, light where it needs no call, with gaps where Lenz cannot confirm it,
/// and heavy with one gap where it is planned.
fn track(sure: Sure) -> &'static str { match sure { Sure::Confirmed => "┃", Sure::Runs => "│", Sure::Said => "┊", Sure::Planned => "╏" } }

/// The same lying down, in the key and before a way that is named: upright, those of two rows would meet.
fn lying(sure: Sure) -> &'static str { match sure { Sure::Confirmed => "━", Sure::Runs => "─", Sure::Said => "┈", Sure::Planned => "╍" } }

fn paint(buf: &mut Buffer, c: &CanvasGeometry, inks: &Inks, focused: bool) {
    let h = &inks.h;
    let seen = |top: f32, end: f32| end >= c.placed.scroll && top <= c.placed.scroll + f32::from(c.body.height);
    let hue = |t: &Track| line_color(h, t.hue, t.again);
    for t in c.chart.tracks.iter().filter(|t| seen(t.top, t.end)) {
        let mut y = t.top.max(c.placed.scroll - 1.) + 1.;
        while y < t.end.min(c.placed.scroll + f32::from(c.body.height)) { symbol(buf, c.cell(t.x, y), track(t.sure), hue(t)); y += 1.; }
        // Sheet's ways go down to the next figure.
        if c.chart.sheet { symbol(buf, c.cell(t.x, t.end), "↓", hue(t)); }
    }
    // Sheet's code: its boxes lie under the stops.
    for b in &c.chart.boxes { buf.set_style(c.place(b), Style::default().bg(color(inks.p.bg))); }
    for stop in c.chart.stops.iter().chain(&c.chart.again).filter(|s| seen(s.top, s.top + s.high)) {
        if let Some(k) = &stop.head {
            key_sign(buf, c.cell(k.at.x, k.at.y), c.area, k, h);
            write(buf, c.place(&k.text.area), &k.text, h.ground, inks);
        }
        let ground = if let Some(card) = &stop.card { fill(buf, c.place(card), style(h.ink, h.raised)); h.raised } else { h.ground };
        // Sheet's stops have no mark.
        if stop.mark.area.w > 0. { lanes(buf, c, stop, inks, focused, &hue); }
        let mut lit = Vec::new();
        for (area, plate) in &stop.plates {
            let on = match plate {
                // An outline does not fit in cells: the words before an example tell it.
                Plate::Example => continue,
                Plate::Asked => h.ink,
                Plate::Tag => tagged(h),
                Plate::Code => inks.p.bg,
                Plate::Lit => { lit.push(area.y..area.y + area.h); h.lit }
                Plate::Card => h.raised,
            };
            buf.set_style(c.place(area), Style::default().bg(color(on)));
        }
        for (area, back) in &stop.signs { symbol(buf, c.cell(area.x, area.y), under(*back), h.soft); }
        for way in &stop.lines {
            let Some((x, y)) = way.points.first() else { continue };
            for x in [*x, x + 1.] { symbol(buf, c.cell(x, *y), lying(way.sure), line_color(h, way.hue, way.again)); }
        }
        for piece in &stop.pieces {
            let on = match piece.tone { _ if piece.face == Face::Tag && piece.tone == Tone::Ink => tagged(h), Tone::Code | Tone::Number if lit.iter().any(|at| at.contains(&piece.area.y)) => h.lit, Tone::Code | Tone::Number => inks.p.bg, _ => ground };
            write(buf, c.place(&piece.area), piece, on, inks);
        }
        for (_, label, area) in &stop.controls { line(buf, c.place(area), &format!(" {label} "), bold(style(h.ink, tagged(h)))); }
    }
    for k in &c.chart.key {
        let y = f32::from(c.body.y) + c.placed.key + k.at.y;
        if y < f32::from(c.body.y) || y >= f32::from(c.area.bottom()) { continue; }
        let text = Rect::new(c.body.x + k.text.area.x as u16, y as u16, k.text.area.w as u16, 1);
        key_sign(buf, Some(Position::new(c.body.x + k.at.x as u16, y as u16)), c.area, k, h);
        write(buf, text.intersection(c.area), &k.text, h.ground, inks);
    }
    if let Some(card) = &c.chart.side_card { fill(buf, c.cells(card, c.placed.side), style(h.ink, h.raised)); }
    for piece in &c.chart.side { write(buf, c.cells(&piece.area, c.placed.side), piece, h.ground, inks); }
    if c.placed.most > 0. {
        let visible = usize::from(c.body.height);
        lenz_terminal_ui::scroll_thumb(buf, c.area.right() - 1, c.body.y, c.body.height, (c.placed.most as usize + visible, c.placed.scroll as usize, visible), style(h.soft, h.ground));
    }
}

/// A sign of the key from the cell `at` on, where that is in `area`.
fn key_sign(buf: &mut Buffer, at: Option<Position>, area: Rect, k: &KeyPart, h: &Hues) {
    let Some(at) = at else { return };
    let own = h.line.first().copied().unwrap_or(h.soft);
    let mut cells = |signs: &[(&str, u32)]| for (x, (sign, fg)) in (at.x..).zip(signs) { symbol(buf, Some(Position { x, ..at }).filter(|at| area.contains(*at)), sign, *fg); };
    match k.sign {
        Sign::Here | Sign::Stop | Sign::Ahead | Sign::Data | Sign::Start | Sign::Changes | Sign::Meet => if let Some(m) = k.sign.mark(k.at) { stop_sign(buf, Some(at).filter(|at| area.contains(*at)), &m, own, k.sign == Sign::Ahead, true, h); },
        Sign::Several => cells(&[("○", h.ink), ("─", own), ("╮", own)]),
        Sign::End | Sign::Back => cells(&[(under(k.sign == Sign::Back), h.soft)]),
        // Upright, as the ways run down the page.
        Sign::Track(sure) => cells(&[(track(sure), h.soft)]),
        Sign::Line { hue, again } => cells(&[("━", line_color(h, hue, again)); 2]),
        Sign::Paths => cells(&h.line.iter().take(2).map(|hue| ("┃", *hue)).collect::<Vec<_>>()),
        // A hollow number, as Sheet has beside a stop's code.
        Sign::Number => for (x, sign) in (at.x..).zip([" ", "1", " "]) {
            if let Some(cell) = Some(Position { x, ..at }).filter(|at| area.contains(*at)).and_then(|at| buf.cell_mut(at)) { cell.set_symbol(sign).set_style(ink(h.ink).bg(color(tagged(h)))); }
        },
        Sign::Example | Sign::Ran | Sign::Words => {}
    }
}

/// The colour of a line; one that would have the colour of another has none.
fn line_color(h: &Hues, hue: Option<u8>, again: bool) -> u32 { hue.filter(|_| !again).and_then(|hue| h.line.get(usize::from(hue)).copied()).unwrap_or(h.soft) }

/// The sign before a way that ends early, or with `back` goes back.
fn under(back: bool) -> &'static str { if back { "↺" } else { "╴" } }

/// A stop's mark in its cell, `own` the colour of its line.
fn stop_sign(buf: &mut Buffer, at: Option<Position>, m: &Mark, own: u32, ahead: bool, focused: bool, h: &Hues) {
    let sign = if m.bar { "┴" } else { match (m.filled, m.square, m.dot) { (true, true, _) => "■", (true, ..) => "●", (_, true, _) => "□", (.., true) => "◉", _ => "○" } };
    // The stop the user is on is in ink on its line's colour, so that it reads there.
    symbol(buf, at, sign, if m.ring { h.ink } else if m.bar { h.soft } else if m.filled { own } else if ahead { h.soft } else { h.ink });
    if m.ring && let Some(cell) = at.and_then(|at| buf.cell_mut(at)) { cell.set_bg(color(mix(h.ground, own, if focused { 0.36 } else { 0.18 }))); }
}

/// The ground of a tag and of a button in a stop, which shows on an open one too.
fn tagged(h: &Hues) -> u32 { mix(h.raised, h.ink, 0.16) }

fn symbol(buf: &mut Buffer, at: Option<Position>, symbol: &str, fg: u32) {
    if let Some(cell) = at.and_then(|at| buf.cell_mut(at)) { cell.set_symbol(symbol).set_style(ink(fg)); }
}

/// A text of the page in `at`, which has the colour `on`.
fn write(buf: &mut Buffer, at: Rect, piece: &Piece, on: u32, inks: &Inks) {
    let strong = matches!(piece.face, Face::Title | Face::Name | Face::Stop | Face::EndTitle | Face::Tag | Face::Head | Face::Button);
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
    stop_sign(buf, c.cell(m.lane, m.area.y), m, own, stop.ahead, focused, h);
}
