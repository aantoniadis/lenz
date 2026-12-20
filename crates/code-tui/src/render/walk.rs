//! The Walkthrough in the terminal: its header over the pane, its numbers and the ways between them beside the code, its notes
//! in a column right of the code or, where there is no room for one, the open one at the pane's foot, and the count in the
//! explorer. What there is to show comes from the core ([`code_core::agent_marks::FileWalk`]), and what a press does goes there.
//! [`room`] takes the cells from the text before it is laid out; [`App::draw_walk`] draws into them after it.
use super::*;
use code_core::agent::canvas::Step;
use code_core::agent::canvas::hues::{Inks, Look, legible};
use code_core::agent_marks::{FileWalk, Note, When, place_notes};
use code_core::session::{Session, WalkCommand, WalkHead};
use crossterm::event::{KeyCode, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::{contrast, mix};
use ratatui::layout::Position;

/// The cells between the line numbers and the fold marks, with the way down in the middle one.
const RAIL: u16 = 5;
/// The notes' column, the columns of code that must stay beside it, and those that must stay beside the rail.
const COLUMN: u16 = 36;
const CODE: u16 = 64;
const LEAST: u16 = 8;
/// A pane with fewer rows has one for the open note.
const LOW: u16 = 8;
const CHANGED: &str = "Changed since";

/// Where it stands in a pane as drawn.
#[derive(Default)]
pub(crate) struct WalkGeometry {
    /// The header, the notes' column and the foot: a press there is not the text's.
    own: Vec<Rect>,
    targets: Vec<(Rect, WalkCommand)>,
    /// The open note, and how far its rows scroll there.
    card: Rect,
    most: usize,
}

impl WalkGeometry {
    pub fn contains(&self, at: Position) -> bool { self.own.iter().chain(self.targets.iter().map(|t| &t.0)).any(|r| r.contains(at)) }
}

/// What a row of the open note is.
#[derive(Clone, Copy)]
enum Part { Title, Changed, Text, Ask(bool) }

fn ordered(walk: &FileWalk) -> bool { walk.stops.iter().any(|s| !s.label.is_empty()) }

/// A note's title, after its step's number where the steps have one: no line leads from the one to the other here.
fn titled(note: &Note, ordered: bool) -> String { if ordered { format!("{} {}", note.row + 1, note.title) } else { note.title.clone() } }

/// The open note in `wide` columns. All of it scrolls where there are more rows than room.
fn parts(note: &Note, ordered: bool, ask: Option<bool>, wide: u16) -> Vec<(Part, String)> {
    let wide = usize::from(wide.max(1));
    let mut parts: Vec<_> = wrap_text(&titled(note, ordered), wide).into_iter().map(|row| (Part::Title, row)).collect();
    if note.changed { parts.push((Part::Changed, CHANGED.to_owned())); }
    parts.extend(note.text.iter().flat_map(|text| wrap_text(text, wide)).map(|row| (Part::Text, row)));
    parts.extend(ask.map(|on| (Part::Ask(on), format!(" {} ", CommandId::AskClaudeAboutThis.label()))));
    parts
}

/// What the Walkthrough takes of pane `pane` of `area`, whose text would be `text` without it.
pub(super) fn room(session: &Session, pane: u8, area: Rect, text: Rect) -> WalkRoom {
    let state = session.state();
    if state.walk_head(pane).is_none() || area.width < 5 { return WalkRoom::default(); }
    let mut room = WalkRoom { head: u16::from(text.height > 3), ..WalkRoom::default() };
    let Some(tab) = state.shown(pane).filter(|t| marker_cells(state, pane) > 0 && state.csv(t.id()).is_none()) else { return room };
    let walk = state.agent_marks(tab.id()).walk;
    if walk.is_empty() { return room; }
    if text.width >= RAIL + LEAST { room.rail = RAIL; }
    if text.width >= RAIL + CODE + COLUMN { room.column = COLUMN; return room; }
    let high = text.height - room.head;
    if let Some(note) = walk.notes.iter().find(|n| n.open).filter(|_| high > 2) {
        room.foot = if high < LOW { 1 } else { (parts(note, ordered(&walk), session.walk_ask(), area.width - 2).len() as u16).min(high * 2 / 5) };
    }
    room
}

/// The rows of a pane's text as drawn, without those under the sticky lines.
struct Rows<'a> { text: Rect, rows: &'a [(u16, usize, usize)], band: u16 }

impl<'a> Rows<'a> {
    fn of(g: &'a PaneGeometry) -> Rows<'a> { Rows { text: g.text, rows: &g.rows, band: g.text.y + g.pinned } }
    fn shown(&self) -> impl DoubleEndedIterator<Item = &(u16, usize, usize)> { self.rows.iter().filter(|r| r.0 >= self.band) }
    /// A line's first row.
    fn first(&self, line: usize) -> Option<u16> { self.shown().find(|r| r.1 == line && r.2 == 0).map(|r| r.0) }
    /// Where a line's text ends with what stands after it, on its last row.
    fn end(&self, buf: &Buffer, line: usize) -> Option<(u16, u16)> {
        let y = self.shown().rev().find(|r| r.1 == line)?.0;
        let last = (self.text.left()..self.text.right()).rev().find(|x| buf.cell((*x, y)).is_some_and(|c| !c.symbol().trim().is_empty()));
        Some((last.map_or(self.text.left(), |x| x + 1), y))
    }
}

/// Whether a way between two lines goes over a row: not over the rows of the numbers at its ends.
fn over(from: usize, to: usize, &(_, line, index): &(u16, usize, usize)) -> bool {
    let (top, end) = (from.min(to), from.max(to));
    line < end && (line > top || line == top && index > 0)
}

/// The colours, with a ground for the open note that shows without the outline it has in the window.
fn look(inks: &Inks) -> Look {
    let (h, bg) = (inks.h, inks.p.bg);
    let card = legible(if contrast(h.raised, bg) > contrast(h.ground, bg) { h.raised } else { h.ground }, bg, h.ink, 1.08);
    let mut look = Look::new(inks);
    (look.card, look.card_ink, look.card_yellow) = (card, Look::on(h.ink, card), Look::on(h.yellow, card));
    look
}

fn bold(st: Style) -> Style { st.add_modifier(Modifier::BOLD) }

impl App {
    /// The canvas's colours in the theme, worked out once for it.
    pub(super) fn inks(&mut self, p: &Palette) -> std::rc::Rc<Inks> {
        let inks = match &self.canvas_inks { Some(inks) if inks.p == *p => inks.clone(), _ => std::rc::Rc::new(Inks::new(p)) };
        self.canvas_inks = Some(inks.clone());
        inks
    }

    /// Draws it around the text that pane `g` of `area` shows.
    pub(super) fn draw_walk(&mut self, buf: &mut Buffer, g: &mut PaneGeometry, area: Rect, p: &Palette) {
        let Some(head) = self.session.state().walk_head(g.pane) else { return };
        let inks = self.inks(p);
        let (look, state) = (look(&inks), self.session.state());
        let mut w = WalkGeometry::default();
        if g.room.head > 0 { header(buf, &mut w, Rect::new(area.x, g.text.y - 1, area.width, 1), &head, (&inks, &look)); }
        let agent = state.shown(g.pane).map(|t| state.agent_marks(t.id())).unwrap_or_default();
        // A note starts at its top, and stays as far down as there is more of it.
        let open = agent.walk.notes.iter().find(|n| n.open);
        let key = open.map(|n| (n.row, n.title.clone()));
        if self.walk_scroll.0 != key { self.walk_scroll = (key, 0); }
        if !agent.walk.is_empty() && !g.rows.is_empty() {
            let rows = Rows::of(g);
            beside(buf, &mut w, &rows, g.room.rail, &agent, p, &look);
            jumps(buf, &mut w, &rows, &agent.walk, &look);
            let card = |buf: &mut Buffer, w: &mut WalkGeometry, note: &Note, at: Rect, scroll: &mut usize| {
                let parts = parts(note, ordered(&agent.walk), self.session.walk_ask(), at.width.saturating_sub(2));
                (w.card, w.most) = (at, parts.len().saturating_sub(usize::from(at.height)));
                *scroll = (*scroll).min(w.most);
                write(buf, &mut w.targets, at, &parts, *scroll, &look);
            };
            if g.room.column > 0 {
                let column = Rect::new(g.text.right(), g.text.y, g.room.column, g.text.height);
                w.own.push(column);
                for (y, ..) in rows.shown().filter(|r| agent.lit(r.1)) { fill(buf, Rect { y: *y, height: 1, ..column }, style(look.ink, agent.ground)); }
                for (note, y, high) in placed(&agent.walk, &rows, |note| parts(note, ordered(&agent.walk), self.session.walk_ask(), COLUMN - 3).len()) {
                    if note.open { card(buf, &mut w, note, Rect::new(column.x + 1, y, COLUMN - 1, high), &mut self.walk_scroll.1); continue; }
                    let at = Rect::new(column.x + 2, y, COLUMN - 3, 1);
                    let changed = if note.changed { CHANGED.width() + 1 } else { 0 };
                    let ground = if rows.shown().any(|r| r.0 == y && agent.lit(r.1)) { agent.ground } else { p.bg };
                    line(buf, at, &code_core::chrome::ellipsize(&titled(note, ordered(&agent.walk)), usize::from(at.width).saturating_sub(changed)), style(Look::on(look.note, ground), ground));
                    if note.changed { line(buf, Rect { x: at.right() - CHANGED.width() as u16, width: CHANGED.width() as u16, ..at }, CHANGED, style(Look::on(look.yellow, ground), ground)); }
                    w.targets.push((Rect::new(column.x, y, COLUMN, 1), WalkCommand::Select(note.row)));
                }
            }
            if let Some(note) = open.filter(|_| g.room.foot > 0) {
                let foot = Rect::new(area.x, g.text.bottom(), area.width, g.room.foot);
                w.own.push(foot);
                card(buf, &mut w, note, foot, &mut self.walk_scroll.1);
            }
        }
        g.walk = w;
    }

    /// Scrolls the open note by `by` rows. `false` where all of it shows.
    fn walk_scrolls(&mut self, by: isize) -> bool {
        let Some(most) = self.layout.panes.iter().map(|g| g.walk.most).find(|most| *most > 0) else { return false };
        self.walk_scroll.1 = self.walk_scroll.1.saturating_add_signed(by).min(most);
        true
    }

    pub(crate) fn over_walk(&self, at: Position) -> bool {
        let floats = [self.layout.completion, self.layout.completion_doc, self.layout.signature, self.layout.code_actions].into_iter().chain(self.layout.controls.iter().map(|c| c.1)).any(|r| r.contains(at));
        !floats && self.session.state().documentation().is_none() && self.layout.panes.iter().any(|g| g.over_walk(at))
    }

    /// A press on it goes there and leaves the keys where they are, so that a Claude Code in the terminal can go on; the wheel
    /// over a note with more text than room scrolls that. `false` for what is the text's.
    pub(crate) fn walk_mouse(&mut self, event: MouseEvent) -> bool {
        let at = Position::new(event.column, event.row);
        if !self.over_walk(at) { return false; }
        match event.kind {
            MouseEventKind::Down(button) => {
                self.drag = None;
                let does = self.layout.panes.iter().flat_map(|g| &g.walk.targets).find(|(r, _)| r.contains(at)).map(|t| t.1);
                if let Some(does) = does.filter(|_| button == MouseButton::Left) { self.dispatch(Command::Walk(does)); }
                true
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let Some(high) = self.layout.panes.iter().map(|g| g.walk.card).find(|card| card.contains(at)).map(|card| card.height.min(3) as isize) else { return false };
                self.walk_scrolls(if event.kind == MouseEventKind::ScrollUp { -high } else { high })
            }
            _ => false,
        }
    }

    /// Escape closes the note at the foot, which takes rows of the code; that beside the code stays.
    pub(crate) fn walk_escape(&mut self) -> bool {
        let open = self.focus == Focus::Text && self.session.walk_escapes() && self.layout.panes.iter().any(|g| g.room.foot > 0);
        if open { self.dispatch(Command::Walk(WalkCommand::Toggle)); }
        open
    }

    /// The keys over the code, at the breadcrumbs, scroll the open note by a page.
    pub(crate) fn walk_page(&mut self, key: KeyCode) -> bool {
        let page = self.layout.panes.iter().map(|g| g.walk.card.height).max().unwrap_or(0).saturating_sub(1).max(1) as isize;
        match key { KeyCode::PageUp => self.walk_scrolls(-page), KeyCode::PageDown => self.walk_scrolls(page), _ => false }
    }
}

/// The title and how far the user is at the left, the buttons at the right. Where they do not fit, Show as Canvas is only in the
/// menus, then the title is cut, then the count goes, and at last the other buttons are signs.
fn header(buf: &mut Buffer, w: &mut WalkGeometry, at: Rect, head: &WalkHead, (inks, look): (&Inks, &Look)) {
    let h = &inks.h;
    let (wide, title) = (usize::from(at.width), head.title.width());
    // What each step down leaves: the count, the words, Show as Canvas, and the least of the title.
    let shapes = [(true, true, true, usize::MAX), (true, true, false, 12), (false, true, false, 12), (false, false, false, 0)];
    let taken = |buttons: &[(WalkCommand, String, bool)]| buttons.iter().map(|b| b.1.width() + 1).sum::<usize>() + 1;
    let (mut buttons, mut counted) = (Vec::new(), false);
    for (n, &(with, words, canvas, least)) in shapes.iter().enumerate() {
        buttons = head.buttons().into_iter().filter(|b| canvas || b.0 != WalkCommand::ShowAsCanvas).map(|(does, label, on)| (does, match does {
            WalkCommand::Step(Step::Back) if !words => " ‹ ".to_owned(),
            WalkCommand::Step(_) if !words => " › ".to_owned(),
            WalkCommand::Close if !words => " × ".to_owned(),
            _ => format!(" {label} "),
        }, on)).collect();
        counted = with;
        if n + 1 == shapes.len() || taken(&buttons) + 1 + title.min(least) + if with { head.counted.width() + 2 } else { 0 } <= wide { break; }
    }
    for gone in [WalkCommand::Close, WalkCommand::Step(Step::Back)] { if taken(&buttons) > wide { buttons.retain(|b| b.0 != gone); } }
    fill(buf, at, style(h.ink, h.ground));
    w.own.push(at);
    let mut right = at.right() - 1;
    for (does, label, on) in buttons.into_iter().rev() {
        let width = (label.width() as u16).min(right.saturating_sub(at.x));
        let button = Rect::new(right - width, at.y, width, 1);
        // Next is the way on. One that cannot run has no ground of its own.
        let st = match (on, does) { (false, _) => style(h.soft, h.ground), (_, WalkCommand::Step(Step::Next)) => style(look.on_accent, look.accent), _ => style(h.ink, h.raised) };
        line(buf, button, &label, if on { bold(st) } else { st });
        w.targets.push((button, does));
        right = button.x.saturating_sub(1);
    }
    let count = if counted { head.counted.width() + 2 } else { 0 };
    let room = usize::from(right.saturating_sub(at.x + 1)).saturating_sub(count);
    if room < 4 { return; }
    let title = code_core::chrome::ellipsize(&head.title, room);
    line(buf, Rect::new(at.x + 1, at.y, room as u16, 1), &title, bold(style(h.ink, h.ground)));
    if counted { line(buf, Rect::new(at.x + 3 + title.width() as u16, at.y, count as u16 - 2, 1), &head.counted, style(h.soft, h.ground)); }
}

/// The numbers, the ways between them and the arrows to where a step ends; without a rail the numbers on those of the lines.
fn beside(buf: &mut Buffer, w: &mut WalkGeometry, rows: &Rows<'_>, rail: u16, agent: &code_core::agent_marks::AgentMarks, p: &Palette, look: &Look) {
    let walk = &agent.walk;
    let Some(end) = rows.text.x.checked_sub(1) else { return };
    let ground = |line: usize| if agent.lit(line) { agent.ground } else { p.gutter_bg };
    let put = |buf: &mut Buffer, x: u16, y: u16, sign: &str, ink: u32, line: usize| { buf.set_stringn(x, y, sign, 2, style(Look::on(ink, ground(line)), ground(line))); };
    if rail > 0 {
        let x = end - rail;
        for row in rows.shown() {
            // The way gone lies over the others, and a confirmed one over one that is not.
            if let Some(way) = walk.ways.iter().filter(|s| over(s.from, s.to, row)).max_by_key(|s| (s.past, s.solid)) {
                let sign = match (way.past, way.solid) { (true, true) => "┃", (true, false) => "┇", (false, true) => "│", (false, false) => "┆" };
                put(buf, x + 2, row.0, sign, if way.past { look.accent } else { look.soft }, row.1);
            }
            for exit in &walk.exits {
                if over(exit.from, exit.to, row) { put(buf, x + 3, row.0, "│", look.soft, row.1); }
                else if exit.to == row.1 && row.2 == 0 { put(buf, x + 3, row.0, if exit.to > exit.from { "╰▸" } else { "╭▸" }, look.soft, row.1); }
            }
        }
    }
    for stop in &walk.stops {
        let Some(y) = rows.first(stop.line) else { continue };
        let label = if stop.label.is_empty() { "●" } else { &stop.label };
        // The first cell stays free between a long one and the line's number.
        let shown = if label.width() + 2 <= usize::from(RAIL) { format!(" {label} ") } else { code_core::chrome::ellipsize(label, usize::from(RAIL) - 1) };
        let wide = shown.width() as u16;
        let x = if rail > 0 { end - rail + (rail - wide + u16::from(wide == RAIL - 1)) / 2 } else { end.saturating_sub(wide) };
        let ground = ground(stop.line);
        let st = match stop.when {
            When::Now => bold(style(look.on_accent, look.accent)),
            _ if stop.changed => bold(style(Look::on(look.yellow, ground), ground)),
            When::Past => bold(style(Look::on(look.ink, ground), ground)),
            When::Next => style(Look::on(look.soft, ground), ground),
        };
        let at = Rect::new(x, y, wide.min(end - x), 1);
        line(buf, at, &shown, st);
        if let Some(row) = stop.rows.first() { w.targets.push((at, WalkCommand::Select(*row))); }
    }
}

/// The buttons after a line to the steps it leads to in other files. Where the line goes on past the pane they stay at its edge,
/// over the text, unless they would hide most of it: the next step is there by the header too.
fn jumps(buf: &mut Buffer, w: &mut WalkGeometry, rows: &Rows<'_>, walk: &FileWalk, look: &Look) {
    let text = rows.text;
    for of in walk.jumps.chunk_by(|a, b| a.line == b.line) {
        let Some((end, y)) = of.first().and_then(|j| rows.end(buf, j.line)) else { continue };
        let all = of.iter().map(|j| j.label.width() as u16 + 3).sum::<u16>() - 1;
        let mut x = (end + 2).min(text.right().saturating_sub(all).max(text.x));
        if x < text.x + text.width / 2 && x < end { continue; }
        for jump in of {
            let at = Rect::new(x, y, jump.label.width() as u16 + 2, 1);
            if at.right() > text.right() { break; }
            line(buf, at, &format!(" {} ", jump.label), bold(style(Look::on(look.accent, look.card), look.card)));
            w.targets.push((at, WalkCommand::Select(jump.row)));
            x = at.right() + 1;
        }
    }
}

/// The notes of the column with their row and height: each beside its line, or as near to it as the others leave it.
fn placed<'a>(walk: &'a FileWalk, rows: &Rows<'_>, high: impl Fn(&Note) -> usize) -> Vec<(&'a Note, u16, u16)> {
    let (top, all) = (rows.shown().next().map_or(0, |r| r.1), f32::from(rows.text.height));
    let open = walk.notes.iter().position(|n| n.open);
    let wanted: Vec<(f32, f32)> = walk.notes.iter().map(|n| {
        let y = match rows.first(n.line) { Some(y) => f32::from(y - rows.text.y), None if n.line <= top => -4. * all, None => 4. * all };
        (y, if n.open { (high(n) as f32).min(all) } else { 1. })
    }).collect();
    walk.notes.iter().zip(&wanted).zip(place_notes(&wanted, open, all, 0.)).filter_map(|((note, (_, high)), y)| Some((note, rows.text.y + y? as u16, *high as u16))).collect()
}

/// The open note in `at`, from its row `scroll`.
fn write(buf: &mut Buffer, targets: &mut Vec<(Rect, WalkCommand)>, at: Rect, parts: &[(Part, String)], scroll: usize, look: &Look) {
    fill(buf, at, style(look.card_ink, look.card));
    for y in at.top()..at.bottom() { line(buf, Rect { y, height: 1, ..at }, &" ".repeat(usize::from(at.width)), style(look.card_ink, look.card)); }
    for (n, (part, text)) in parts.iter().skip(scroll).take(usize::from(at.height)).enumerate() {
        let row = Rect::new(at.x + 1, at.y + n as u16, at.width.saturating_sub(2), 1);
        let st = match part {
            Part::Title => bold(style(look.card_ink, look.card)),
            Part::Changed => style(look.card_yellow, look.card),
            Part::Text | Part::Ask(false) => style(look.card_ink, look.card),
            Part::Ask(true) => { let ground = mix(look.card, look.card_ink, 0.16); bold(style(Look::on(look.card_ink, ground), ground)) }
        };
        line(buf, row, text, st);
        if matches!(part, Part::Ask(_)) { targets.push((Rect { width: (text.width() as u16).min(row.width), ..row }, WalkCommand::Ask)); }
    }
    let visible = usize::from(at.height);
    lenz_terminal_ui::scroll_thumb(buf, at.right().saturating_sub(1), at.y, at.height, (parts.len(), scroll, visible), style(look.card_ink, look.card));
}

/// `5 steps` at the end of a file's row in the explorer, left of its other marks; without room after the name the number alone.
pub(super) fn count(buf: &mut Buffer, look: &Look, row: Rect, (steps, marks, name): (usize, usize, usize), ground: u32) {
    let words = if steps == 1 { "1 step".to_owned() } else { format!("{steps} steps") };
    let Some(end) = usize::from(row.width).checked_sub(1 + 2 * marks) else { return };
    let text = if name + 1 + words.len() <= end { words } else { steps.to_string() };
    let Some(x) = end.checked_sub(text.len() + 1) else { return };
    line(buf, Rect { x: row.x + x as u16, width: text.len() as u16 + 2, ..row }, &format!(" {text} "), style(look.count(ground), ground));
}
