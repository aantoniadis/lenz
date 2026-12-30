//! A dashboard's page in cells: its heading, its charts at their places, and one of them or its rows over the whole page.
//! What the page holds and does is the core's; here it is drawn, and the keys and the pointer become its commands.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::{Palette, mix};
use lenz_terminal_ui::frame::{self, Button, look};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use sql_core::{Area, Command, GridMove, Statement, chart::{Kind, Shape, Spot}, dash::{self, Dash, board::{Board, LEAST, Side, View}, file::{Change, Place, Show, Slot}}, mark::{Corner, Marked}, result::Value};
use unicode_width::UnicodeWidthStr;

use super::{App, chart::{self, PlotAt}, clip, fill, put, row, style};

/// Columns between charts beside each other.
const GUTTER: u16 = 3;
/// From here on the page has charts beside each other.
const WIDE: u16 = 80;

/// What the last draw put where, and what the pointer is doing.
#[derive(Default)]
pub(crate) struct Page {
    /// The page, and its charts' part under the heading; empty while no dashboard shows.
    pub(crate) at: Rect,
    body: Rect,
    pub(crate) tiles: Vec<Drawn>,
    /// The first line of the chart over the whole page, when it scrolls.
    pub(crate) first: Corner,
    /// The chart under the pointer.
    over: Option<usize>,
    drag: Option<Drag>,
    /// The last press on a chart's title, for a double click.
    pressed: Option<(std::time::Instant, usize)>,
}

/// A chart as drawn: its cells on the screen, the line of the screen its first one would be on, and its plot, from its own
/// first cell.
pub(crate) struct Drawn { pub(crate) tile: usize, at: Rect, top: i32, pub(crate) plot: PlotAt }

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// Places being picked, from one.
    Pick { tile: usize, from: Spot, to: Spot, add: bool },
    Move { tile: usize, change: Option<Change>, on: Option<usize> },
    Size { tile: usize, tall: bool },
}

impl Drawn {
    /// A cell of the screen in the chart's own.
    pub(crate) fn local(&self, x: u16, y: u16) -> Option<(u16, u16)> { self.at.contains((x, y).into()).then(|| (x - self.at.x, (i32::from(y) - self.top) as u16)) }
}

/// The columns of a chart in a page `width` wide with its margins: where it starts and how wide it is.
fn across(slot: &Slot, width: u16) -> (u16, u16) {
    let whole = u32::from(width.saturating_sub(2) + GUTTER);
    let at = |x: u8| (whole * u32::from(x) / u32::from(dash::file::COLUMNS)) as u16;
    (1 + at(slot.x), (at(slot.x + slot.width) - at(slot.x)).saturating_sub(GUTTER))
}

/// `text`'s words in lines of `width` columns.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut out = String::new();
        for word in line.split_whitespace() {
            if !out.is_empty() && out.width() + 1 + word.width() > width { lines.push(std::mem::take(&mut out)); }
            if !out.is_empty() { out.push(' '); }
            out.push_str(word);
        }
        lines.push(out);
    }
    lines
}

impl App {
    /// The page in place of its file's text, `at` on the screen; the view it goes into starts at `view`.
    pub(crate) fn page_over(&mut self, at: Rect, view: Rect, p: &Palette) -> Buffer {
        let mut buf = Buffer::empty(at);
        self.draw_page(&mut buf, at, p);
        (buf.area.x, buf.area.y) = (at.x - view.x, at.y - view.y);
        buf
    }

    pub(crate) fn draw_page(&mut self, buf: &mut Buffer, area: Rect, p: &Palette) {
        let mut page = std::mem::take(&mut self.page);
        (page.at, page.body) = (area, area);
        page.tiles.clear();
        self.controls_at.clear();
        let base = style(p.fg, p.bg);
        fill(buf, area, base);
        if area.width < 4 || area.height == 0 { self.page = page; return; }
        let session = self.editor.session();
        let Some((_, b)) = self.sql.page(session) else { self.page = page; return };
        let said = b.problem.is_some() || b.asks.is_some();
        let head = if area.height >= 8 || said && area.height >= 3 { 2 } else { 1 };
        let body = Rect { y: area.y + head, height: area.height - head, ..area };
        page.body = body;
        self.sql.set_page(View { lines: body.height, narrow: area.width < WIDE, gap: 1 }, session);
        let session = self.editor.session();
        let Some((_, b)) = self.sql.page(session) else { self.page = page; return };
        let mut at = Vec::new();
        draw_head(buf, Rect { height: head, ..area }, b, p, &mut at);
        let live = self.sql.area() == Area::Results && self.sql.board(session).is_some() && self.sql.dialog().is_none() && !self.editor.0.modal();
        if b.cells.is_empty() {
            let lines = Board::EMPTY.iter().flat_map(|t| wrap(t, usize::from(body.width.saturating_sub(4)))).collect::<Vec<_>>();
            for (n, line) in lines.iter().enumerate().take(usize::from(body.height)) { put(buf, Rect { x: body.x + 2, width: body.width - 2, ..row(body, n as u16) }, line, if n == 0 { base } else { style(p.dim, p.bg) }); }
        } else if let Some(rows) = b.full {
            let inner = Rect { x: body.x + 1, width: body.width - 2, ..body };
            let i = b.selected;
            if rows { if let Some(cell) = b.cells.get(i) && let Some(s) = &cell.shown { draw_table(buf, inner, s, &cell.listed, b.top, p); } }
            else {
                let mut own = Buffer::empty(Rect::new(0, 0, inner.width, inner.height));
                let plot = draw_tile(&mut own, b, i, (false, true), &mut page.first, p, &mut |_, _| {});
                copy(buf, &own, inner, 0);
                page.tiles.push(Drawn { tile: i, at: inner, top: i32::from(inner.y), plot });
            }
        } else if area.width < LEAST.0 || area.height < LEAST.1 {
            // Too small for charts: their names, each opened over the page.
            let first = (b.selected + 1).saturating_sub(usize::from(body.height));
            for (n, cell) in b.cells.iter().enumerate().skip(first).take(usize::from(body.height)) {
                let line = row(body, (n - first) as u16);
                let title = if cell.title.is_empty() { cell.text.as_deref().unwrap_or_default() } else { &cell.title };
                put(buf, line, &format!(" {}", clip(title, usize::from(line.width.saturating_sub(2)))), if n == b.selected && live { frame::on(p) } else { base });
                at.push((line, Command::Dash(Dash::Select(n))));
            }
        } else {
            for slot in &b.slots {
                let (x, w) = across(slot, area.width);
                let top = i32::from(body.y) + i32::from(slot.y) - i32::from(b.scroll);
                let (from, to) = (top.max(i32::from(body.y)), (top + i32::from(slot.height)).min(i32::from(body.bottom())));
                if from >= to || w == 0 { continue; }
                let mut own = Buffer::empty(Rect::new(0, 0, w, slot.height));
                let on = page.over == Some(slot.tile) || live && b.selected == slot.tile;
                let shown = Rect { x: area.x + x, y: from as u16, width: w, height: (to - from) as u16 };
                let plot = draw_tile(&mut own, b, slot.tile, (on, live && b.selected == slot.tile), &mut Corner::default(), p, &mut |r: Rect, d| {
                    let y = top + i32::from(r.y);
                    if y >= from && y < to { at.push((Rect { x: shown.x + r.x, y: y as u16, ..r }, Command::Dash(d))); }
                });
                copy(buf, &own, shown, (from - top) as u16);
                if b.editing {
                    // Its right and lower edges, to drag.
                    let edge = style(if on { p.accent } else { p.border }, p.bg);
                    for y in shown.y..shown.bottom() { put(buf, Rect { x: shown.right(), y, width: 1, height: 1 }, "▕", edge); }
                    let y = top + i32::from(slot.height);
                    if y >= i32::from(body.y) && y < i32::from(body.bottom()) { put(buf, Rect { y: y as u16, height: 1, ..shown }, &"▔".repeat(usize::from(w)), edge); }
                }
                page.tiles.push(Drawn { tile: slot.tile, at: shown, top, plot });
            }
            if b.lines() > body.height { lenz_terminal_ui::scroll_thumb(buf, body.right() - 1, body.y, body.height, (usize::from(b.lines()), usize::from(b.scroll), usize::from(body.height)), style(p.dim, p.bg)); }
            if let Some(Drag::Move { change: Some(change), on, .. }) = &page.drag { draw_drop(buf, body, &page.tiles, change, *on, p); }
        }
        self.controls_at.append(&mut at);
        self.page = page;
    }

    /// The page's keys: moving, one chart over the page, its picks and its layout; Lenz Code's own for files, tabs and the
    /// window.
    pub(crate) fn page_key(&mut self, key: KeyEvent) {
        let Some(b) = self.sql.page(self.editor.session()).map(|p| p.1) else { return };
        let (ctrl, shift, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::SHIFT), key.modifiers.contains(KeyModifiers::ALT));
        let page = usize::from(self.page.body.height.max(1));
        let to = match key.code {
            KeyCode::Up => Some(GridMove::Up), KeyCode::Down => Some(GridMove::Down), KeyCode::Left => Some(GridMove::Left), KeyCode::Right => Some(GridMove::Right),
            KeyCode::PageUp => Some(GridMove::PageUp(page)), KeyCode::PageDown => Some(GridMove::PageDown(page)), KeyCode::Home => Some(GridMove::First), KeyCode::End => Some(GridMove::Last),
            _ => None,
        };
        // A chart that scrolls, over the page: the keys its places do not take.
        if let (Some(false), Some(to @ (GridMove::PageUp(_) | GridMove::PageDown(_) | GridMove::First | GridMove::Last)), false) = (b.full, to, ctrl || alt)
            && let Some(lines) = b.plot(b.selected).and_then(|p| p.down()) && let Some(first) = sql_core::chart::scroll(self.page.first.line, lines, to) {
            self.page.first.line = first;
            return;
        }
        let side = match to { Some(GridMove::Up) => Some(Side::Up), Some(GridMove::Down) => Some(Side::Down), Some(GridMove::Left) => Some(Side::Left), Some(GridMove::Right) => Some(Side::Right), _ => None };
        let d = match key.code {
            KeyCode::F(5) if !ctrl && !shift && !alt => Dash::Refresh,
            KeyCode::Enter if !ctrl && !alt => Dash::Full,
            KeyCode::Delete if b.editing => Dash::Remove,
            KeyCode::Esc => if self.sql.ready(&Command::Dash(Dash::Back), self.editor.session()).is_ok() { Dash::Back } else { return },
            KeyCode::Char('z' | 'Z') if ctrl && !alt => if shift || key.code == KeyCode::Char('Z') { Dash::Redo } else { Dash::Undo },
            KeyCode::Char('y') if ctrl && !alt => Dash::Redo,
            KeyCode::Char('s') if ctrl && !alt => Dash::Save,
            _ if let (Some(side), true, true, false) = (side, shift, b.editing, ctrl || alt) => Dash::Move(side),
            _ if let (Some(to), false) = (to, ctrl || alt || shift) => Dash::Go(to),
            KeyCode::Char(c) if !ctrl && !alt && let Some(d) = Dash::typed(c, b.editing) => d,
            _ => {
                if let Some(id) = self.editor.0.command_for(key).filter(|id| dash::passes(*id)) { self.editor.0.run(id); }
                return;
            }
        };
        let moved = matches!(d, Dash::Go(_));
        if matches!(d, Dash::Full | Dash::Rows) { self.page.first = Corner::default(); }
        self.command(Command::Dash(d));
        // The place pointed at stays in view.
        if moved && let Some(b) = self.sql.page(self.editor.session()).map(|p| p.1) && b.full == Some(false) && let Some((tile, spot)) = b.at
            && let Some(plot) = b.plot(tile) && let Some(shown) = self.page.tiles.first().and_then(|t| chart::shown(t.plot)) {
            self.page.first = self.page.first.follow(plot, shown, spot);
        }
    }

    /// The chart under the pointer, and the place of it there.
    fn page_under(&self, x: u16, y: u16) -> Option<(usize, Option<Spot>)> {
        let t = self.page.tiles.iter().find(|t| t.at.contains((x, y).into()))?;
        let (lx, ly) = t.local(x, y)?;
        let plot = self.sql.page(self.editor.session()).map(|p| p.1)?.plot(t.tile);
        Some((t.tile, plot.and_then(|plot| chart::hovered(plot, t.plot, lx, ly))))
    }

    /// The line or column of a pivot table whose name is under the pointer.
    fn page_part(&self, x: u16, y: u16) -> Option<Marked> {
        let t = self.page.tiles.iter().find(|t| t.at.contains((x, y).into()))?;
        let (lx, ly) = t.local(x, y)?;
        chart::part(self.sql.page(self.editor.session()).map(|p| p.1)?.plot(t.tile)?, t.plot, lx, ly).map(|(table, part)| table.mark_of(part))
    }

    /// The pointer over the page; whether it was the page's.
    pub(crate) fn page_mouse(&mut self, mouse: MouseEvent) -> bool {
        let Some(b) = self.sql.page(self.editor.session()).map(|p| p.1).filter(|_| !self.page.at.is_empty()) else { return false };
        let (x, y) = (mouse.column, mouse.row);
        let inside = self.page.at.contains((x, y).into());
        let extend = mouse.modifiers.intersects(KeyModifiers::SHIFT | KeyModifiers::CONTROL);
        let (scroll, top, full, editing, pointed) = (b.scroll, b.top, b.full, b.editing, b.at);
        if let Some(drag) = self.page.drag.clone() {
            match mouse.kind {
                MouseEventKind::Drag(MouseButton::Left) => self.page_drag(drag, x, y),
                MouseEventKind::Up(MouseButton::Left) => {
                    self.page.drag = None;
                    match drag {
                        Drag::Pick { tile, from, to, add } => self.command(Command::Dash(Dash::Pick { tile, mark: Marked { to, ..Marked::at(from) }, add })),
                        Drag::Move { change: Some(change), .. } => self.command(Command::Dash(Dash::Drop(change))),
                        Drag::Move { change: None, .. } => {}
                        Drag::Size { .. } => self.command(Command::Dash(Dash::Sized)),
                    }
                }
                _ => {}
            }
            return true;
        }
        if !inside {
            if mouse.kind == MouseEventKind::Moved { self.page.over = None; if pointed.is_some() && full.is_none() { self.command(Command::Dash(Dash::Point(None))); } }
            return false;
        }
        let under = self.page_under(x, y);
        match mouse.kind {
            MouseEventKind::Moved => {
                self.page.over = under.map(|u| u.0);
                let at = under.and_then(|(tile, spot)| Some((tile, spot?)));
                // Over nothing, a chart opened by the keys keeps the place they moved to.
                if at != pointed && (at.is_some() || full.is_none()) { self.command(Command::Dash(Dash::Point(at))); }
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight if full == Some(false) => slide(&mut self.page.first, mouse.kind == MouseEventKind::ScrollRight, true),
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                match full {
                    Some(false) => slide(&mut self.page.first, down, mouse.modifiers.contains(KeyModifiers::SHIFT)),
                    Some(true) => self.command(Command::Dash(Dash::Top(if down { (top + 3).min(self.page_last()) } else { top.saturating_sub(3) }))),
                    None => self.command(Command::Dash(Dash::Scroll(if down { scroll.saturating_add(3) } else { scroll.saturating_sub(3) }))),
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.sql.focus_page(&mut self.editor);
                if let Some((_, command)) = self.controls_at.iter().find(|(r, _)| r.contains((x, y).into())) {
                    let command = match command.clone() { Command::Dash(Dash::PickSeries { tile, series, .. }) => Command::Dash(Dash::PickSeries { tile, series, add: extend }), c => c };
                    self.command(command);
                    return true;
                }
                if self.sql.area() != Area::Results { self.command(Command::SwitchArea); }
                if editing && full.is_none() {
                    // An edge of a chart: its right one is one column past it, its lower one the line under it.
                    let edge = self.page.tiles.iter().find_map(|t| {
                        let bottom = t.top + i32::from(self.sql.page(self.editor.session()).map(|p| p.1)?.slots.iter().find(|s| s.tile == t.tile)?.height);
                        if x == t.at.right() && y >= t.at.y && y < t.at.bottom() { Some(Drag::Size { tile: t.tile, tall: false }) }
                        else if i32::from(y) == bottom && x >= t.at.x && x < t.at.right() { Some(Drag::Size { tile: t.tile, tall: true }) } else { None }
                    });
                    if let Some(edge) = edge {
                        if let Drag::Size { tile, .. } = &edge { self.command(Command::Dash(Dash::Select(*tile))); }
                        self.page.drag = Some(edge);
                        return true;
                    }
                }
                let Some((tile, spot)) = under else { return true };
                if full.is_none() { self.command(Command::Dash(Dash::Select(tile))); }
                match spot {
                    _ if editing && full.is_none() => self.page.drag = Some(Drag::Move { tile, change: None, on: None }),
                    Some(from) => self.page.drag = Some(Drag::Pick { tile, from, to: from, add: extend }),
                    None if let Some(mark) = self.page_part(x, y) => self.command(Command::Dash(Dash::Pick { tile, mark, add: extend })),
                    None => {
                        let now = std::time::Instant::now();
                        let twice = self.page.pressed.is_some_and(|(at, t)| t == tile && now.duration_since(at).as_millis() < 500);
                        self.page.pressed = if twice { None } else { Some((now, tile)) };
                        if twice { self.command(Command::Dash(Dash::Full)); }
                    }
                }
            }
            _ => {}
        }
        true
    }

    /// The last first row of the list over the page.
    fn page_last(&self) -> usize {
        self.sql.page(self.editor.session()).map(|p| p.1).and_then(|b| b.cells.get(b.selected)).map_or(0, |c| c.listed.len().saturating_sub(usize::from(self.page.body.height.saturating_sub(1))))
    }

    fn page_drag(&mut self, drag: Drag, x: u16, y: u16) {
        match drag {
            Drag::Pick { tile, from, to, add } => {
                let at = self.page_under(x, y).filter(|u| u.0 == tile).and_then(|u| u.1);
                if let Some(at) = at.filter(|at| *at != to) { self.page.drag = Some(Drag::Pick { tile, from, to: at, add }); }
            }
            Drag::Move { tile, .. } => {
                let Some(b) = self.sql.page(self.editor.session()).map(|p| p.1) else { return };
                let on = self.page.tiles.iter().find(|t| t.at.contains((x, y).into()));
                let place = on.map(|t| (t.tile, f32::from(x - t.at.x) / f32::from(t.at.width.max(1)), f32::from(y - t.at.y) / f32::from(t.at.height.max(1))));
                // Between charts nothing is meant; under them all, a row of its own.
                let below = self.page.tiles.iter().all(|t| y > t.at.bottom()) && y < self.page.body.bottom();
                let change = if place.is_some() || below { b.dropped(tile, place) } else { None };
                self.page.drag = Some(Drag::Move { tile, change, on: place.map(|p| p.0) });
            }
            Drag::Size { tile, tall } => {
                let Some(b) = self.sql.page(self.editor.session()).map(|p| p.1) else { return };
                let (Some(t), Some(of)) = (self.page.tiles.iter().find(|t| t.tile == tile), b.sheet.tiles.get(tile)) else { return };
                let (width, height) = if tall { (of.width, (i32::from(y) - t.top - 1).max(1) as u16) } else {
                    let column = f32::from(self.page.at.width.saturating_sub(2) + GUTTER) / f32::from(dash::file::COLUMNS);
                    ((f32::from(x.saturating_sub(t.at.x) + GUTTER) / column).round().clamp(0.0, 255.0) as u8, of.height)
                };
                self.command(Command::Dash(Dash::Sizing(Some((tile, width, height)))));
            }
        }
    }
}

/// `own`'s lines from `skip` into `at`.
fn copy(buf: &mut Buffer, own: &Buffer, at: Rect, skip: u16) {
    for y in 0..at.height { for x in 0..at.width { if let (Some(to), Some(from)) = (buf.cell_mut((at.x + x, at.y + y)), own.cell((x, y + skip))) { *to = from.clone(); } } }
}

/// The title, the values and the picks, then the time of reading and what can be done at the end; under it what it asks or
/// why its file is no dashboard.
fn draw_head(buf: &mut Buffer, area: Rect, b: &Board, p: &Palette, at: &mut Vec<(Rect, Command)>) {
    let (base, dim) = (style(p.fg, p.bg), style(p.dim, p.bg));
    let line = row(area, 0);
    let title = b.full.and_then(|_| b.cells.get(b.selected)).map_or(b.title(), |c| c.title.as_str());
    let title = clip(title, usize::from((area.width - 2).min(40)));
    let mut end = area.right() - 1;
    let least = area.x + 2 + title.width() as u16;
    for d in b.commands().iter().rev() {
        let label = format!(" {} ", b.word(d));
        let w = label.width() as u16;
        if end < least + w + 1 { break; }
        end -= w;
        let cell = Rect { x: end, width: w, ..line };
        put(buf, cell, &label, look(Button::Plain, p.bg, p));
        at.push((cell, Command::Dash(d.clone())));
        end -= 1;
    }
    let status = b.status();
    let w = status.width() as u16;
    if end >= least + w + 2 { end -= w + 1; put(buf, Rect { x: end, width: w, ..line }, &status, dim); }
    put(buf, Rect { x: area.x + 1, width: title.width() as u16, ..line }, &title, base.add_modifier(Modifier::BOLD));
    let said = b.problem.as_ref().map(|why| (why.clone(), p.error, None)).or_else(|| b.asks.as_ref().map(|asks| (asks.clone(), p.fg, Some(Dash::Allow))));
    let (mut line, mut x, mut right) = (line, least + 1, end);
    let mut second = area.height > 1 && said.is_none();
    let mut chip = |buf: &mut Buffer, parts: &[(String, Style)], command: Dash| {
        let w = parts.iter().map(|(t, _)| t.width() as u16).sum::<u16>();
        // The second line takes what the first has no room for.
        if x + w > right && second { (second, line, x, right) = (false, row(area, 1), area.x + 1, area.right() - 1); }
        if x + w > right { return; }
        at.push((Rect { x, width: w, ..line }, Command::Dash(command)));
        for (text, look) in parts { let w = text.width() as u16; put(buf, Rect { x, width: w, ..line }, text, *look); x += w; }
        x += 1;
    };
    let quiet = look(Button::Plain, p.bg, p);
    for (name, value) in b.values() {
        let value = value.map_or(("not set".to_owned(), p.error), |v| (clip(v, 24).into_owned(), p.fg));
        chip(buf, &[(format!(" {name} "), quiet.fg(Color::from_u32(p.dim))), (format!("{} ", value.0), quiet.fg(Color::from_u32(value.1)))], Dash::Values);
    }
    for (n, pick) in b.picks.iter().enumerate() { chip(buf, &[(format!(" {} × ", clip(&pick.name, 24)), look(Button::Main, p.bg, p))], Dash::Unpick(n)); }
    if let Some((text, ink, command)) = said && area.height > 1 {
        let line = row(area, 1);
        let button = command.as_ref().map_or(String::new(), |d| format!(" {} ", b.word(d)));
        let room = usize::from(area.width - 2).saturating_sub(button.width() + 1);
        let text = clip(&text, room);
        put(buf, Rect { x: area.x + 1, width: area.width - 2, ..line }, &text, style(ink, p.bg));
        if let Some(d) = command {
            let cell = Rect { x: area.x + 2 + text.width() as u16, width: button.width() as u16, ..line }.intersection(area);
            put(buf, cell, &button, look(Button::Main, p.bg, p));
            at.push((cell, Command::Dash(d)));
        }
    }
}

/// Three lines or a column of the chart over the page.
pub(crate) fn slide(first: &mut Corner, on: bool, across: bool) {
    let (at, by) = if across { (&mut first.column, 1) } else { (&mut first.line, 3) };
    *at = if on { *at + by } else { at.saturating_sub(by) };
}

/// Chart `i` from the first cell of `buf`: its title with what it shows, or with its controls while it is `on`, and under it the
/// chart, table, figures or text. `press` takes each control's cells.
fn draw_tile(buf: &mut Buffer, b: &Board, i: usize, (on, keys): (bool, bool), first: &mut Corner, p: &Palette, press: &mut dyn FnMut(Rect, Dash)) -> PlotAt {
    let area = buf.area;
    let (base, dim) = (style(p.fg, p.bg), style(p.dim, p.bg));
    fill(buf, area, base);
    let cell = b.cells.get(i)?;
    let whole = b.full.is_some();
    let body = Rect { y: 1.min(area.height), height: area.height.saturating_sub(1), ..area };
    let trouble = b.trouble(i);
    let mut plot_at = None;
    if let Some(text) = &cell.text {
        // Without a title its words start on the first line.
        let body = if cell.title.is_empty() { area } else { body };
        for (n, line) in wrap(text, usize::from(body.width)).into_iter().enumerate().take(usize::from(body.height)) { put(buf, row(body, n as u16), &line, if n == 0 && cell.title.is_empty() { base } else { dim }); }
    } else if trouble.as_ref().is_none_or(|t| t.1) && let Some(s) = &cell.shown {
        match (cell.show, &s.plot) {
            (Show::Chart, Some(plot)) => {
                let legend = b.legend(i);
                // The plot's first line is its title's, which stands above already: the names of the series take it, or it is
                // the title's line itself.
                let spare = plot.bare && plot.second.is_none() && legend.is_empty() && !matches!(plot.shape, Shape::Grid(_) | Shape::Table(_)) && (plot.kind != Kind::HorizontalBar || plot.lines().is_some_and(|l| l.len() + 2 <= usize::from(body.height)));
                plot_at = chart::draw_plot(buf, if spare { area } else { body }, plot, (b.hover(i).map(|h| h.at), &b.marks(i)), first, p);
                let mut x = body.x;
                for (series, name) in legend {
                    let name = clip(name, 24);
                    let w = name.width() as u16 + 2;
                    if x + w > body.right().saturating_sub(12) { put(buf, Rect { x, width: 1, ..row(body, 0) }, "…", dim); break; }
                    let ink = if b.series_on(i, series) { p.fg } else { p.dim };
                    put(buf, Rect { x, width: 1, ..row(body, 0) }, "■", style(plot.color(p, series), p.bg));
                    put(buf, Rect { x: x + 2, width: w - 2, ..row(body, 0) }, &name, style(ink, p.bg));
                    press(Rect { x, width: w, ..row(body, 0) }, Dash::PickSeries { tile: i, series, add: false });
                    x += w + 2;
                }
            }
            (Show::Figures, _) => draw_figures(buf, body, b, i, p),
            _ => draw_table(buf, body, s, &s.order, 0, p),
        }
    }
    if let Some((why, old)) = trouble {
        if old {
            // The picture as it was, faded under why there is none of now.
            for y in body.y..body.bottom() { for x in body.x..body.right() { let c = &mut buf[(x, y)]; let fade = |c: Color| match c { Color::Rgb(r, g, b) => Color::from_u32(mix(u32::from_be_bytes([0, r, g, b]), p.bg, 0.65)), c => c }; (c.fg, c.bg) = (fade(c.fg), fade(c.bg)); } }
        }
        let failed = cell.problem.is_some() || old;
        let lines = wrap(&why, usize::from(body.width.saturating_sub(2)));
        let n = lines.len().min(usize::from(body.height.saturating_sub(u16::from(failed))));
        let mut y = body.y + body.height.saturating_sub(n as u16 + u16::from(failed)) / 2;
        for line in &lines[..n] { put(buf, Rect { x: body.x + 1, y, width: body.width.saturating_sub(1), height: 1 }, line, style(if failed { p.error } else { p.dim }, p.bg)); y += 1; }
        if failed && y < body.bottom() {
            let label = " Try Again ";
            let cell = Rect { x: body.x + 1, y, width: label.width() as u16, height: 1 }.intersection(area);
            put(buf, cell, label, look(Button::Plain, p.bg, p));
            press(cell, Dash::Refresh);
        }
    }
    // The title over whatever the plot left on its line.
    let head = row(area, 0);
    if whole || cell.title.is_empty() && !on { 
        if whole { let line = b.line(i); let w = area.width; put(buf, Rect { width: w, ..head }, &format!("{:<1$}", clip(&line, usize::from(w)), usize::from(w)), dim); }
        return plot_at;
    }
    let mut right = area.right();
    if on {
        for d in b.tile_commands(i).iter().rev() {
            let label = format!(" {} ", b.word(d));
            let w = label.width() as u16;
            if right < area.x + w + (cell.title.width() as u16).clamp(8, 12) + 1 { break; }
            right -= w;
            let cell = Rect { x: right, width: w, ..head };
            put(buf, cell, &label, look(Button::Plain, p.bg, p));
            press(cell, d.clone());
        }
        right = right.saturating_sub(1);
    }
    let room = usize::from(right.saturating_sub(area.x));
    let title = clip(&cell.title, room);
    let mut x = area.x;
    put(buf, Rect { x, width: title.width() as u16, ..head }, &title, if keys { base.fg(Color::from_u32(p.readable_on(p.accent, p.bg))) } else { base }.add_modifier(Modifier::BOLD));
    x += title.width() as u16 + 2;
    let line = if cell.reading { "Reading…".to_owned() } else { b.line(i) };
    if x + 4 < right { put(buf, Rect { x, width: right - x, ..head }, &clip(&line, usize::from(right - x)), dim); }
    plot_at
}

/// A name, its value and its change, a line each.
fn draw_figures(buf: &mut Buffer, area: Rect, b: &Board, i: usize, p: &Palette) {
    let Some(f) = b.figures(i) else { return };
    let (base, dim) = (style(p.fg, p.bg), style(p.dim, p.bg));
    let change_w = f.list.iter().filter_map(|f| f.change.as_ref()).map(|c| c.width() as u16).max().unwrap_or(0);
    // Where there is room a line stands free between them.
    let step = if area.height >= f.list.len() as u16 * 2 { 2 } else { 1 };
    for (n, figure) in f.list.iter().enumerate() {
        let line = row(area, n as u16 * step);
        if line.height == 0 { break; }
        let change_x = line.right().saturating_sub(change_w);
        let value_end = if change_w > 0 { change_x.saturating_sub(3) } else { line.right() };
        let w = (figure.value.width() as u16).min(value_end.saturating_sub(line.x));
        put(buf, Rect { width: value_end.saturating_sub(line.x + w + 1), ..line }, &clip(&figure.name, usize::from(value_end.saturating_sub(line.x + w + 1))), dim);
        put(buf, Rect { x: value_end - w, width: w, ..line }, &figure.value, base.add_modifier(Modifier::BOLD));
        if let Some(change) = &figure.change { put(buf, Rect { x: line.right().saturating_sub(change.width() as u16).max(line.x), width: change.width() as u16, ..line }, change, dim); }
    }
    if f.more > 0 { put(buf, row(area, f.list.len() as u16 * step), &format!("and {} more", f.more), dim); }
}

/// `rows` of a result from the one at `top`, under its columns' names.
fn draw_table(buf: &mut Buffer, area: Rect, s: &Statement, rows: &[usize], top: usize, p: &Palette) {
    if area.height == 0 { return; }
    let (base, dim) = (style(p.fg, p.bg), style(p.dim, p.bg));
    let shown = &rows[top.min(rows.len())..rows.len().min(top + usize::from(area.height - 1))];
    let cell = |r: usize, c: usize| s.rows.rows().get(r).and_then(|r| r.get(c));
    let columns = s.rows.columns();
    let widths: Vec<u16> = columns.iter().enumerate().map(|(c, column)| shown.iter().filter_map(|r| cell(*r, c)).map(|v| v.display().width()).chain([column.name.width()]).max().unwrap_or(1).min(40) as u16).collect();
    // The room left goes between them, so the last column ends where the page does.
    let used = widths.iter().map(|w| w + 2).sum::<u16>().saturating_sub(2);
    let gap = 2 + (area.width.saturating_sub(used) / (columns.len().max(2) as u16 - 1)).min(12);
    let mut x = area.x;
    for (c, column) in columns.iter().enumerate() {
        if x >= area.right() { break; }
        let w = widths[c].min(area.right() - x);
        let numeric = s.rows.numeric(c);
        let mut line = |n: u16, text: &str, look: Style| {
            let text = clip(text, usize::from(w));
            let text_w = text.width() as u16;
            put(buf, Rect { x: if numeric { x + w - text_w } else { x }, width: text_w, ..row(area, n) }, &text, look);
        };
        line(0, &column.name, dim);
        for (n, r) in shown.iter().enumerate() { if let Some(v) = cell(*r, c) { line(n as u16 + 1, &v.display(), if *v == Value::Null { dim.add_modifier(Modifier::ITALIC) } else { base }); } }
        x += w + gap;
    }
}

/// Where a chart being dragged would go: in another's place, beside or under it, or on a row of its own.
fn draw_drop(buf: &mut Buffer, body: Rect, tiles: &[Drawn], change: &Change, on: Option<usize>, p: &Palette) {
    let ink = style(p.accent, p.bg);
    let under = |buf: &mut Buffer, x: u16, y: u16, w: u16| put(buf, Rect { x, y, width: w, height: 1 }.intersection(body), &"━".repeat(usize::from(w)), ink);
    let target = tiles.iter().find(|t| Some(t.tile) == on);
    match (change, target) {
        (Change::Swap(..), Some(t)) => buf.set_style(t.at, Style::default().bg(Color::from_u32(mix(p.bg, p.accent, 0.2)))),
        (Change::Move { place: Place::Beside, .. }, Some(t)) => for y in t.at.y..t.at.bottom() { put(buf, Rect { x: t.at.right(), y, width: 1, height: 1 }, "┃", ink); },
        (Change::Move { .. }, Some(t)) => under(buf, t.at.x, t.at.bottom(), t.at.width),
        (Change::Move { .. }, None) => if let Some(y) = tiles.iter().map(|t| t.at.bottom()).max() { under(buf, body.x + 1, y, body.width.saturating_sub(2)); },
        _ => {}
    }
}
