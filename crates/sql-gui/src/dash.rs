//! A dashboard's page, painted over Lenz Code's view: its heading, its charts at their places, and one of them or its rows
//! over the whole page. What the page holds and does is the core's; the pointer and the keys here become its commands.
use super::*;
use chart::{Area as Rect, Dress, Hit};
use lenz_content::display::field_width;
use gpui::{Bounds, ContentMask, DispatchPhase, Hitbox, HitboxBehavior, MouseUpEvent, ScrollEvent};
use lenz_gpui::ui::{self, Ui};
use sql_core::{chart::{Kind, Shape, Spot}, dash::{self, Dash, board::{Board, Side, View}, file::{Change, Place, Show, Slot}}, mark::{Corner, Marked}, result::Value};

/// Sizes at a 13 px interface font: the page's margin, the space between charts beside each other, and the width from
/// which there are any.
const PAD: f32 = 24.0;
const GUTTER: f32 = 36.0;
const WIDE: f32 = 760.0;
/// Free over the first charts, where their edges are drawn.
const ABOVE: f32 = 8.0;
/// Under this many lines, or this wide, there is room for the charts' names only.
const LEAST: (f32, u16) = (320.0, 10);

/// What the last paint put where, and what the pointer is doing.
#[derive(Default)]
pub(crate) struct Page {
    /// The page, and its charts' part under the heading; empty while no dashboard shows.
    pub(crate) at: Rect,
    body: Rect,
    head: Vec<(Rect, Part)>,
    pub(crate) tiles: Vec<Drawn>,
    /// What a click runs, the last painted first.
    pub(crate) hits: Vec<(Rect, Dash)>,
    /// The first line of the chart over the whole page, when it scrolls.
    pub(crate) first: Corner,
    /// The chart under the pointer, and the pointer.
    over: Option<usize>,
    mouse: (f32, f32),
    hot: Option<usize>,
    drag: Option<Drag>,
    /// The keys moved last: the selected chart shows that it has them.
    keys: bool,
    /// What the wheel turned short of a line.
    wheel: f32,
    /// As `wheel`, across a pivot table.
    slide: f32,
    /// A row of the list over the page, in pixels.
    row: f32,
}

/// A chart as painted: the part of it in view, all of it, and where its plot is.
pub(crate) struct Drawn { pub(crate) tile: usize, pub(crate) at: Rect, pub(crate) full: Rect, pub(crate) hit: Option<Hit> }

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    /// Places being picked, from one.
    Pick { tile: usize, from: Spot, to: Spot, add: bool },
    Move { tile: usize, change: Option<Change>, on: Option<usize> },
    Size { tile: usize, tall: bool },
}

/// A part of the heading.
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Title(String),
    /// What it asks, or why its file is no dashboard.
    Said(String, bool),
    Status(String),
    /// A value its charts take: its name and it.
    Value(String, Option<String>),
    Pick(String, usize),
    Button(&'static str, Dash, bool),
}

/// What paints the page: the window, the app, the fonts and the theme.
struct Pen<'a, 'w> {
    window: &'w mut Window,
    cx: &'w mut App,
    ui: &'a Ui,
    font: &'a gpui::Font,
    font_size: f32,
    /// The interface's size over 13, and a line of the page.
    k: f32,
    line: f32,
    pal: &'a Palette,
    mouse: (f32, f32),
    hits: Vec<(Rect, Dash)>,
    dots: &'a crate::dots::Dots,
}

impl Pen<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn text(&mut self, x: f32, y: f32, h: f32, s: &str, at_13: f32, strong: bool, c: u32) { self.ui.text(self.window, self.cx, x, y, h, s, at_13 * self.k, strong, c); }
    fn width(&self, s: &str, at_13: f32, strong: bool) -> f32 { self.ui.width(s, at_13 * self.k, strong) }
    fn fit(&self, s: &str, at_13: f32, strong: bool, w: f32) -> String { self.ui.fit(s, at_13 * self.k, strong, w).into_owned() }
    fn fill(&mut self, r: Rect, c: u32) { lenz_gpui::fill(self.window, r.left, r.top, r.width(), r.height(), c); }
    fn over(&self, r: Rect) -> bool { r.has(self.mouse.0, self.mouse.1) }

    /// A control: its word in a box that is filled for the `main` one, lit under the pointer.
    fn button(&mut self, r: Rect, word: &str, at_13: f32, (main, line): (bool, bool), press: Dash) {
        let p = self.pal;
        let (fill, ink) = if main { p.primary() } else { (if self.over(r) { mix(p.bg, p.fg, 0.10) } else { p.bg }, p.fg) };
        let edge = if main { fill } else if line { mix(p.border, p.fg, 0.2) } else { fill };
        ui::outline(self.window, r.left, r.top, r.width(), r.height(), 5.0 * self.k, fill, edge);
        let w = self.width(word, at_13, false);
        self.text(r.left + (r.width() - w) / 2.0, r.top, r.height(), word, at_13, false, ink);
        self.hits.push((r, press));
    }
}

/// `text`'s words in lines `width` wide by `measure`.
fn wrap(text: &str, width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut out = String::new();
        for word in line.split_whitespace() {
            let longer = if out.is_empty() { word.to_owned() } else { format!("{out} {word}") };
            if !out.is_empty() && measure(&longer) > width { lines.push(std::mem::replace(&mut out, word.to_owned())); } else { out = longer; }
        }
        lines.push(out);
    }
    lines
}

impl SqlWindow {
    /// The page: over `pane` of Lenz Code's view, or filling its element when the file's text is shown too.
    pub(crate) fn page(&self, pane: Option<u8>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let entity = cx.entity();
        let owner = entity.clone();
        // A menu or a question of Lenz Code's stands over the page, and takes the pointer.
        let live = self.editor.read(cx).modal.is_none();
        gpui::canvas(
            move |bounds, window, cx| {
                let at = pane.map_or(bounds, |pane| owner.read(cx).editor.read(cx).host_page(pane));
                owner.update(cx, |w, cx| w.measure_page(at, cx));
                window.insert_hitbox(at, if live { HitboxBehavior::BlockMouse } else { HitboxBehavior::Normal })
            },
            move |_, hitbox: Hitbox, window, cx| {
                entity.update(cx, |w, cx| w.paint_page(window, cx));
                if !live { return; }
                let page = &entity.read(cx).page;
                let style = match page.drag.as_ref().map(|d| matches!(d, Drag::Size { tall: true, .. })) {
                    Some(true) => gpui::CursorStyle::ResizeUpDown,
                    Some(false) if matches!(page.drag, Some(Drag::Size { .. })) => gpui::CursorStyle::ResizeLeftRight,
                    _ if page.hot.is_some() => gpui::CursorStyle::PointingHand,
                    _ => gpui::CursorStyle::Arrow,
                };
                window.set_cursor_style(style, &hitbox);
                let at = |p: gpui::Point<gpui::Pixels>| (f32::from(p.x), f32::from(p.y));
                let (e, h) = (entity.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| if phase == DispatchPhase::Bubble {
                    let inside = h.is_hovered(window);
                    e.update(cx, |w, cx| w.page_move(at(ev.position), inside, ev.pressed_button == Some(MouseButton::Left), window, cx));
                });
                let (e, h) = (entity.clone(), hitbox.clone());
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left && h.is_hovered(window) {
                    e.update(cx, |w, cx| w.page_down(at(ev.position), ev.modifiers.shift || ev.modifiers.secondary(cx), ev.click_count, window, cx));
                });
                let e = entity.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left { e.update(cx, |w, cx| w.page_up(window, cx)); });
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                    entity.update(cx, |w, cx| {
                        let by = ev.delta.pixel_delta(px(w.line_h()));
                        let (x, y) = (-f32::from(by.x), -f32::from(by.y));
                        // Shift turns the wheel along a pivot table's columns.
                        w.page_wheel(if ev.modifiers.shift && x == 0.0 { (y, 0.0) } else { (x, y) }, window, cx);
                    });
                });
            },
        ).size_full()
    }

    /// The dashboard whose page shows.
    fn board(&self, cx: &App) -> Option<&Board> { self.sql.page(self.editor.read(cx).session()).map(|p| p.1) }

    /// Gives the core the room the charts have at `at`, under the heading.
    fn measure_page(&mut self, at: Bounds<gpui::Pixels>, cx: &mut Context<Self>) {
        let (left, top) = (f32::from(at.origin.x), f32::from(at.origin.y));
        let area = Rect { left, top, right: left + f32::from(at.size.width), bottom: top + f32::from(at.size.height) };
        (self.page.at, self.page.body) = (area, area);
        let Some(b) = self.board(cx) else { return };
        let (head, bottom) = self.head_parts(b, area);
        self.page.head = head;
        self.page.body.top = bottom.min(area.bottom);
        let view = View { lines: ((self.page.body.height() - ABOVE * self.k(1.0)) / self.line_h()).max(0.0) as u16, narrow: area.width() < self.k(WIDE), gap: 2 };
        let editor = self.editor.read(cx);
        self.sql.set_page(view, editor.session());
    }

    /// The heading's parts at their places and where it ends: the title, the values and the picks, then the time of reading
    /// and what can be done at the end; under them what it asks, or why its file is no dashboard.
    fn head_parts(&self, b: &Board, area: Rect) -> (Vec<(Rect, Part)>, f32) {
        let k = self.k(1.0);
        let width = |s: &str, at_13: f32, strong: bool| self.ui.width(s, at_13 * k, strong);
        let pad = if area.width() < self.k(WIDE) { 12.0 } else { PAD } * k;
        let (left, right) = (area.left + pad, area.right - pad);
        // A low page keeps its height for the charts.
        let tight = area.height() < 260.0 * k;
        let (high, above, below) = (28.0 * k, if tight { 4.0 } else { 14.0 } * k, if tight { 0.0 } else { 6.0 } * k);
        let mut top = area.top + above;
        let mut parts = Vec::new();
        let title = b.full.and_then(|_| b.cells.get(b.selected)).map_or(b.title(), |c| c.title.as_str());
        let title = self.ui.fit(title, 20.0 * k, true, ((right - left) * 0.5).max(40.0 * k)).into_owned();
        let title_w = width(&title, 20.0, true);
        let mut end = right;
        for (n, d) in b.commands().iter().rev().enumerate() {
            let word = b.word(d);
            let w = width(word, 13.0, false) + 22.0 * k;
            if end - w < left + title_w + 12.0 * k { break; }
            parts.push((Rect { left: end - w, top, right: end, bottom: top + high }, Part::Button(word, d.clone(), n == 0 && b.cells.is_empty())));
            end -= w + 8.0 * k;
        }
        let status = b.status();
        let w = width(&status, 13.0, false);
        if end - w > left + title_w + 16.0 * k { parts.push((Rect { left: end - w - 4.0 * k, top, right: end, bottom: top + high }, Part::Status(status))); end -= w + 16.0 * k; }
        parts.push((Rect { left, top, right: left + title_w, bottom: top + high }, Part::Title(title)));
        // The controls in the first line, and in as many more as they need.
        let mut x = left + title_w + 18.0 * k;
        let mut place = |w: f32, part: Part, parts: &mut Vec<(Rect, Part)>| {
            if x + w > end && x > left { (x, end) = (left, right); top += high + 6.0 * k; }
            parts.push((Rect { left: x, top, right: (x + w).min(end), bottom: top + high }, part));
            x += w + 8.0 * k;
        };
        for (name, value) in b.values() {
            let shown = value.unwrap_or("not set");
            let shown = self.ui.fit(shown, 13.0 * k, false, 180.0 * k).into_owned();
            let w = width(name, 13.0, false) + width(&shown, 13.0, false) + (20.0 + 7.0 + 18.0) * k;
            place(w, Part::Value(name.to_owned(), value.map(|_| shown)), &mut parts);
        }
        for (n, pick) in b.picks.iter().enumerate() {
            let name = self.ui.fit(&pick.name, 13.0 * k, true, 220.0 * k).into_owned();
            place(width(&name, 13.0, true) + 38.0 * k, Part::Pick(name, n), &mut parts);
        }
        let said = b.problem.as_ref().map(|why| (why.clone(), true)).or_else(|| b.asks.as_ref().map(|asks| (asks.clone(), false)));
        if let Some((text, problem)) = said {
            top += high + 6.0 * k;
            let word = b.word(&Dash::Allow);
            let button = if problem { 0.0 } else { width(word, 13.0, false) + 32.0 * k };
            let text = self.ui.fit(&text, 13.0 * k, false, right - left - button).into_owned();
            let w = width(&text, 13.0, false);
            parts.push((Rect { left, top, right: left + w, bottom: top + high }, Part::Said(text, problem)));
            if !problem { parts.push((Rect { left: left + w + 10.0 * k, top, right: left + w + button, bottom: top + high }, Part::Button(word, Dash::Allow, true))); }
        }
        (parts, top + high + below)
    }

    fn paint_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut page = std::mem::take(&mut self.page);
        let palette = self.session(cx).state().palette().clone();
        let live = self.sql.area() == Area::Results && self.sql.board(self.session(cx)).is_some() && self.sql.dialog().is_none() && self.editor.read(cx).modal.is_none();
        page.tiles.clear();
        if let Some((_, b)) = self.sql.page(self.editor.read(cx).session()) {
            let mut pen = Pen { window, cx, ui: &self.ui, font: &self.font, font_size: self.font_size, k: self.k(1.0), line: self.line_h(), pal: &palette, mouse: page.mouse, hits: Vec::new(), dots: &self.dots };
            pen.fill(page.at, palette.bg);
            paint_head(&mut pen, &page.head);
            let mask = ContentMask { bounds: page.body.bounds() };
            // The body's own window: what is painted in it stays in it.
            let window = &mut *pen.window;
            window.with_content_mask(Some(mask), |window| {
                let mut pen = Pen { window, cx: pen.cx, hits: std::mem::take(&mut pen.hits), ..pen };
                paint_body(&mut pen, b, &mut page, live);
                page.hits = pen.hits;
            });
        }
        page.hot = page.hits.iter().rposition(|h| h.0.has(page.mouse.0, page.mouse.1));
        self.page = page;
    }

    /// The page's keys, as in the terminal. Lenz Code's own for files, tabs and the window run too; no key reaches the text
    /// under the page.
    pub(crate) fn page_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.board(cx) else { return };
        let m = ev.keystroke.modifiers;
        let (ctrl, shift, alt) = (m.control || m.platform, m.shift, m.alt);
        let key = ev.keystroke.key.as_str();
        let typed = ev.keystroke.key_char.as_deref().filter(|t| !ctrl && !alt && t.chars().count() == 1).and_then(|t| t.chars().next());
        let rows = if b.full == Some(true) && self.page.row > 0.0 { self.page.body.height() / self.page.row - 1.0 } else { self.page.body.height() / self.line_h() };
        let rows = rows.max(1.0) as usize;
        let to = match key {
            "up" => Some(GridMove::Up), "down" => Some(GridMove::Down), "left" => Some(GridMove::Left), "right" => Some(GridMove::Right),
            "pageup" => Some(GridMove::PageUp(rows)), "pagedown" => Some(GridMove::PageDown(rows)), "home" => Some(GridMove::First), "end" => Some(GridMove::Last),
            _ => None,
        };
        // A chart that scrolls, over the page: the keys its places do not take.
        if let (Some(false), Some(to @ (GridMove::PageUp(_) | GridMove::PageDown(_) | GridMove::First | GridMove::Last)), false) = (b.full, to, ctrl || alt)
            && let Some(lines) = b.plot(b.selected).and_then(|p| p.down()) && let Some(first) = sql_core::chart::scroll(self.page.first.line, lines, to) {
            self.page.first.line = first;
            return cx.notify();
        }
        let side = match to { Some(GridMove::Up) => Some(Side::Up), Some(GridMove::Down) => Some(Side::Down), Some(GridMove::Left) => Some(Side::Left), Some(GridMove::Right) => Some(Side::Right), _ => None };
        let d = match key {
            "f5" if !ctrl && !shift && !alt => Dash::Refresh,
            "enter" if !ctrl && !alt => Dash::Full,
            "delete" if b.editing => Dash::Remove,
            "escape" => if self.sql.ready(&Command::Dash(Dash::Back), self.session(cx)).is_ok() { Dash::Back } else { return },
            "z" if ctrl && !alt => if shift { Dash::Redo } else { Dash::Undo },
            "y" if ctrl && !alt => Dash::Redo,
            "s" if ctrl && !alt => Dash::Save,
            _ if let (Some(side), true, true, false) = (side, shift, b.editing, ctrl || alt) => Dash::Move(side),
            _ if let (Some(to), false) = (to, ctrl || alt || shift) => Dash::Go(to),
            _ if let Some(d) = typed.and_then(|c| Dash::typed(c, b.editing)) => d,
            _ => {
                if let Some(id) = self.editor.read(cx).host_key(ev).filter(|id| dash::passes(*id)) { self.code(id, window, cx); }
                return;
            }
        };
        self.page.keys = true;
        let moved = matches!(d, Dash::Go(_));
        if matches!(d, Dash::Full | Dash::Rows) { self.page.first = Corner::default(); }
        self.command(Command::Dash(d), window, cx);
        // The place pointed at stays in view.
        let Some(shown) = self.page.tiles.first().and_then(|t| chart::shown(t.hit?)) else { return };
        if moved && let Some(b) = self.board(cx) && b.full == Some(false) && let Some((tile, spot)) = b.at && let Some(plot) = b.plot(tile) {
            self.page.first = self.page.first.follow(plot, shown, spot);
        }
    }

    /// The chart at a point, and the place of it there.
    fn page_under(&self, x: f32, y: f32, cx: &App) -> Option<(usize, Option<Spot>)> {
        let t = self.page.tiles.iter().find(|t| t.at.has(x, y))?;
        let plot = self.board(cx)?.plot(t.tile);
        Some((t.tile, plot.zip(t.hit).and_then(|(plot, hit)| chart::hovered(plot, hit, x, y))))
    }

    /// The edge of a chart at a point while the layout is edited: its right one, or its lower one.
    fn page_edge(&self, x: f32, y: f32, cx: &App) -> Option<Drag> {
        if self.board(cx).is_none_or(|b| !b.editing || b.full.is_some()) { return None; }
        let near = self.k(6.0);
        self.page.tiles.iter().find_map(|t| {
            if (x - t.full.right).abs() <= near && y >= t.at.top && y < t.at.bottom { Some(Drag::Size { tile: t.tile, tall: false }) }
            else if (y - t.full.bottom).abs() <= near && x >= t.at.left && x < t.at.right { Some(Drag::Size { tile: t.tile, tall: true }) } else { None }
        })
    }

    /// The line or column of a pivot table whose name is at a point.
    fn page_part(&self, x: f32, y: f32, cx: &App) -> Option<Marked> {
        let t = self.page.tiles.iter().find(|t| t.at.has(x, y))?;
        chart::part(self.board(cx)?.plot(t.tile)?, t.hit?, x, y).map(|(table, part)| table.mark_of(part))
    }

    pub(crate) fn page_move(&mut self, (x, y): (f32, f32), inside: bool, held: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.board(cx) else { return };
        let (pointed, full) = (b.at, b.full);
        self.page.mouse = if inside || self.page.drag.is_some() { (x, y) } else { (f32::MIN, f32::MIN) };
        if self.page.drag.is_some() {
            // Released outside the window.
            if !held { self.page.drag = None; self.command(Command::Dash(Dash::Sizing(None)), window, cx); return; }
            return self.page_drag(x, y, window, cx);
        }
        let under = if inside { self.page_under(x, y, cx) } else { None };
        let over = under.map(|u| u.0);
        let hot = self.page.hits.iter().rposition(|h| h.0.has(self.page.mouse.0, self.page.mouse.1));
        if (over, hot) != (self.page.over, self.page.hot) { (self.page.over, self.page.hot, self.page.keys) = (over, hot, false); cx.notify(); }
        let at = under.and_then(|(tile, spot)| Some((tile, spot?)));
        // Over nothing, a chart opened by the keys keeps the place they moved to.
        if at != pointed && (at.is_some() || full.is_none()) { self.command(Command::Dash(Dash::Point(at)), window, cx); }
    }

    pub(crate) fn page_down(&mut self, (x, y): (f32, f32), extend: bool, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.page.keys = false;
        self.with_editor(cx, |sql, editor| sql.focus_page(editor));
        if let Some((_, d)) = self.page.hits.iter().rfind(|h| h.0.has(x, y)) {
            let d = match d.clone() { Dash::PickSeries { tile, series, .. } => Dash::PickSeries { tile, series, add: extend }, d => d };
            return self.command(Command::Dash(d), window, cx);
        }
        if self.sql.area() != Area::Results { self.command(Command::SwitchArea, window, cx); }
        if !self.focus.is_focused(window) { self.focus.focus(window, cx); }
        let Some((editing, full)) = self.board(cx).map(|b| (b.editing, b.full)) else { return };
        if let Some(edge) = self.page_edge(x, y, cx) {
            if let Drag::Size { tile, .. } = &edge { self.command(Command::Dash(Dash::Select(*tile)), window, cx); }
            self.page.drag = Some(edge);
            return;
        }
        let Some((tile, spot)) = self.page_under(x, y, cx) else { return };
        if full.is_none() { self.command(Command::Dash(Dash::Select(tile)), window, cx); }
        match spot {
            _ if editing && full.is_none() => self.page.drag = Some(Drag::Move { tile, change: None, on: None }),
            Some(from) => self.page.drag = Some(Drag::Pick { tile, from, to: from, add: extend }),
            None if let Some(mark) = self.page_part(x, y, cx) => self.command(Command::Dash(Dash::Pick { tile, mark, add: extend }), window, cx),
            None => if clicks == 2 { self.command(Command::Dash(Dash::Full), window, cx); },
        }
    }

    pub(crate) fn page_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let d = match self.page.drag.take() {
            Some(Drag::Pick { tile, from, to, add }) => Dash::Pick { tile, mark: Marked { to, ..Marked::at(from) }, add },
            Some(Drag::Move { change: Some(change), .. }) => Dash::Drop(change),
            Some(Drag::Size { .. }) => Dash::Sized,
            Some(Drag::Move { change: None, .. }) | None => return,
        };
        // An edge pressed and not moved has nothing to keep.
        if self.sql.ready(&Command::Dash(d.clone()), self.session(cx)).is_ok() { self.command(Command::Dash(d), window, cx); }
    }

    fn page_drag(&mut self, x: f32, y: f32, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.page.drag.clone() else { return };
        let Some(b) = self.board(cx) else { return };
        let tiles = &self.page.tiles;
        match drag {
            Drag::Pick { tile, from, to, add } => {
                let at = self.page_under(x, y, cx).filter(|u| u.0 == tile).and_then(|u| u.1);
                if let Some(at) = at.filter(|at| *at != to) { self.page.drag = Some(Drag::Pick { tile, from, to: at, add }); cx.notify(); }
            }
            Drag::Move { tile, change: was, .. } => {
                let on = tiles.iter().find(|t| t.at.has(x, y));
                let place = on.map(|t| (t.tile, (x - t.full.left) / t.full.width().max(1.0), (y - t.full.top) / t.full.height().max(1.0)));
                // Between charts nothing is meant; under them all, a row of its own.
                let below = tiles.iter().all(|t| y > t.full.bottom + self.k(8.0)) && y < self.page.body.bottom;
                let change = if place.is_some() || below { b.dropped(tile, place) } else { None };
                if change != was { cx.notify(); }
                self.page.drag = Some(Drag::Move { tile, change, on: place.map(|p| p.0) });
            }
            Drag::Size { tile, tall } => {
                let (Some(t), Some(of)) = (tiles.iter().find(|t| t.tile == tile), b.sheet.tiles.get(tile)) else { return };
                let (width, height) = if tall { (of.width, ((y - t.full.top) / self.line_h()).round() as u16) } else {
                    let (pad, gutter) = self.page_pads();
                    let column = (self.page.at.width() - 2.0 * pad + gutter) / f32::from(dash::file::COLUMNS);
                    (((x - t.full.left + gutter) / column).round() as u8, of.height.saturating_add(1))
                };
                self.command(Command::Dash(Dash::Sizing(Some((tile, width, height.saturating_sub(1))))), window, cx);
            }
        }
    }

    /// The page's margin and the space between charts, in pixels.
    fn page_pads(&self) -> (f32, f32) { pads(self.page.at.width(), self.k(1.0)) }

    fn page_wheel(&mut self, (across, by): (f32, f32), window: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.board(cx) else { return };
        let (full, scroll, top) = (b.full, b.scroll, b.top);
        let rows = b.cells.get(b.selected).map_or(0, |c| c.listed.len());
        let step = if full == Some(true) && self.page.row > 0.0 { self.page.row } else { self.line_h() };
        if full == Some(false) && let Some(Hit::Table { cell, .. }) = self.page.tiles.first().and_then(|t| t.hit) {
            self.page.slide += across;
            let columns = (self.page.slide / cell.0).trunc();
            self.page.slide -= columns * cell.0;
            let at = &mut self.page.first.column;
            *at = if columns < 0.0 { at.saturating_sub(-columns as usize) } else { *at + columns as usize };
            if columns != 0.0 { cx.notify(); }
        }
        self.page.wheel += by;
        let lines = (self.page.wheel / step).trunc();
        self.page.wheel -= lines * step;
        if lines == 0.0 { return; }
        let moved = |at: usize| if lines < 0.0 { at.saturating_sub(-lines as usize) } else { at + lines as usize };
        match full {
            Some(false) => { self.page.first.line = moved(self.page.first.line); cx.notify(); }
            Some(true) => { let shown = (self.page.body.height() / step - 1.0).max(1.0) as usize; self.command(Command::Dash(Dash::Top(moved(top).min(rows.saturating_sub(shown)))), window, cx); }
            None => self.command(Command::Dash(Dash::Scroll(moved(usize::from(scroll)).min(usize::from(u16::MAX)) as u16)), window, cx),
        }
    }
}

fn pads(width: f32, k: f32) -> (f32, f32) { (if width < WIDE * k { 12.0 } else { PAD } * k, GUTTER * k) }

fn paint_head(pen: &mut Pen, parts: &[(Rect, Part)]) {
    let (p, k) = (pen.pal, pen.k);
    let quiet = p.ink(p.bg).secondary;
    for (r, part) in parts {
        let r = *r;
        match part {
            Part::Title(text) => pen.text(r.left, r.top, r.height(), text, 20.0, true, p.fg),
            Part::Status(text) => pen.text(r.left, r.top, r.height(), text, 13.0, false, quiet),
            Part::Said(text, problem) => pen.text(r.left, r.top, r.height(), text, 13.0, false, if *problem { p.error } else { p.fg }),
            Part::Button(word, d, main) => pen.button(r, word, 13.0, (*main, true), d.clone()),
            Part::Value(name, value) => {
                pen.button(r, "", 13.0, (false, true), Dash::Values);
                let x = r.left + 10.0 * k;
                pen.text(x, r.top, r.height(), name, 13.0, false, quiet);
                let x = x + pen.width(name, 13.0, false) + 7.0 * k;
                pen.text(x, r.top, r.height(), value.as_deref().unwrap_or("not set"), 13.0, false, if value.is_some() { p.fg } else { p.error });
                pen.ui.icon(pen.window, pen.cx, r.right - 18.0 * k, r.top, r.height(), glyphs::CHEVRON_DOWN, 12.0 * k, quiet);
            }
            Part::Pick(name, n) => {
                let (fill, ink) = p.primary();
                ui::round(pen.window, r.left, r.top, r.width(), r.height(), 5.0 * k, fill);
                pen.text(r.left + 11.0 * k, r.top, r.height(), name, 13.0, true, ink);
                pen.ui.icon(pen.window, pen.cx, r.right - 21.0 * k, r.top, r.height(), glyphs::CLOSE, 12.0 * k, ink);
                pen.hits.push((r, Dash::Unpick(*n)));
            }
        }
    }
}

fn paint_body(pen: &mut Pen, b: &Board, page: &mut Page, live: bool) {
    let (p, k, line, body) = (pen.pal, pen.k, pen.line, page.body);
    let (pad, gutter) = pads(page.at.width(), k);
    let dim = p.ink(p.bg).secondary;
    let inner = Rect { left: body.left + pad, right: body.right - pad, top: body.top + ABOVE * k, bottom: body.bottom - 8.0 * k };
    if inner.width() < 24.0 || body.height() <= 0.0 { return; }
    page.row = line * 1.35;
    if b.cells.is_empty() {
        let mut y = inner.top;
        for (n, text) in Board::EMPTY.iter().enumerate() {
            let lines = wrap(text, inner.width().min(560.0 * k), &|s| pen.width(s, 13.0, false));
            for text in lines { pen.text(inner.left, y, line, &text, 13.0, false, if n == 0 { p.fg } else { dim }); y += line; }
            y += 4.0 * k;
        }
    } else if let Some(rows) = b.full {
        let i = b.selected;
        if rows {
            if let Some(cell) = b.cells.get(i) && let Some(s) = &cell.shown { paint_table(pen, inner, s, &cell.listed, b.top, page.row); }
        } else {
            let hit = paint_tile(pen, b, i, inner, (false, false), &mut page.first);
            page.tiles.push(Drawn { tile: i, at: inner, full: inner, hit });
        }
    } else if page.at.width() < LEAST.0 * k || body.height() < f32::from(LEAST.1) * line {
        // Too small for charts: their names, each opened over the page.
        let row = line * 1.3;
        let fits = (body.height() / row).max(1.0) as usize;
        let first = (b.selected + 1).saturating_sub(fits);
        for (n, cell) in b.cells.iter().enumerate().skip(first).take(fits) {
            let r = Rect { left: body.left, right: body.right, top: body.top + (n - first) as f32 * row, bottom: body.top + (n - first + 1) as f32 * row };
            if n == b.selected && live || pen.over(r) { pen.fill(r, if n == b.selected && live { p.selected_bg } else { mix(p.bg, p.fg, 0.06) }); }
            let title = if cell.title.is_empty() { cell.text.as_deref().unwrap_or_default() } else { &cell.title };
            let title = pen.fit(title, 13.0, false, inner.width());
            pen.text(inner.left, r.top, row, &title, 13.0, false, p.fg);
            pen.hits.push((r, Dash::Select(n)));
        }
    } else {
        let whole = inner.width() + gutter;
        let at = |x: u8| inner.left + whole * f32::from(x) / f32::from(dash::file::COLUMNS);
        for slot in &b.slots {
            let Slot { tile, x, width, y, height } = *slot;
            let top = inner.top + (f32::from(y) - f32::from(b.scroll)) * line;
            let full = Rect { left: at(x), right: at(x + width) - gutter, top, bottom: top + f32::from(height) * line };
            if full.top >= body.bottom || full.bottom <= body.top || full.width() < 8.0 { continue; }
            let shown = Rect { top: full.top.max(body.top), bottom: full.bottom.min(body.bottom), ..full };
            let keys = live && page.keys && b.selected == tile;
            let out = |by: f32| Rect { left: full.left - by, right: full.right + by, top: full.top - by * 0.6, bottom: full.bottom + by * 0.6 };
            if b.editing || keys {
                // Its edges, which can be dragged, or that it has the keys.
                let strong = keys || page.over == Some(tile);
                let r = out(10.0 * k);
                ui::outline(pen.window, r.left, r.top, r.width(), r.height(), 6.0 * k, p.bg, if strong { mix(p.bg, p.accent, 0.7) } else { p.border });
            }
            let from = pen.hits.len();
            let hit = paint_tile(pen, b, tile, full, (page.over == Some(tile) || keys, keys), &mut Corner::default());
            // Out of the page nothing can be pressed.
            for h in &mut pen.hits[from..] { (h.0.top, h.0.bottom) = (h.0.top.max(body.top), h.0.bottom.min(body.bottom)); }
            page.tiles.push(Drawn { tile, at: shown, full, hit });
        }
        let lines = b.lines();
        let fits = b.view.lines;
        if lines > fits {
            let (h, thin) = (body.height(), 4.0 * k);
            let size = (h * f32::from(fits) / f32::from(lines)).max(24.0 * k);
            let top = body.top + (h - size) * f32::from(b.scroll) / f32::from(lines - fits).max(1.0);
            ui::round(pen.window, body.right - thin - 3.0 * k, top, thin, size, thin / 2.0, mix(p.bg, p.dim, 0.45));
        }
        if let Some(Drag::Move { tile, change, on }) = &page.drag {
            if let Some(t) = page.tiles.iter().find(|t| t.tile == *tile) { pen.window.paint_quad(gpui::fill(t.at.bounds(), color(p.bg).opacity(0.5))); }
            if let Some(change) = change { paint_drop(pen, page, change, *on, gutter); }
        }
    }
}

/// Chart `i` in `area`: its title with what it shows, or with its controls while it is `on`, and under it the chart, table,
/// figures or text.
fn paint_tile(pen: &mut Pen, b: &Board, i: usize, area: Rect, (on, _): (bool, bool), first: &mut Corner) -> Option<Hit> {
    let (p, k, line) = (pen.pal, pen.k, pen.line);
    let dim = p.ink(p.bg).secondary;
    let cell = b.cells.get(i)?;
    let whole = b.full.is_some();
    let body = Rect { top: area.top + line, ..area };
    let trouble = b.trouble(i);
    let mut hit = None;
    if let Some(text) = &cell.text {
        // Without a title its words start on the first line.
        let body = if cell.title.is_empty() { area } else { body };
        let lines = wrap(text, body.width().min(640.0 * k), &|s| pen.width(s, 13.0, false));
        for (n, text) in lines.iter().enumerate().take((body.height() / line).max(0.0) as usize) {
            pen.text(body.left, body.top + n as f32 * line, line, text, 13.0, false, if n == 0 && cell.title.is_empty() { p.fg } else { dim });
        }
    } else if trouble.as_ref().is_none_or(|t| t.1) && let Some(s) = &cell.shown {
        match (cell.show, &s.plot) {
            (Show::Chart, Some(plot)) => {
                let names = b.legend(i).into_iter().map(|(n, name)| (n, pen.fit(name, 12.0, false, 160.0 * k), if b.series_on(i, n) { p.fg } else { dim })).collect();
                let m = lenz_gpui::Metrics { font: pen.font, font_size: 12.0 * k, line_h: line, num_w: 0.0 };
                // Room between the title and the plot, where nothing stands there.
                let at = Rect { top: body.top + if matches!(plot.shape, Shape::Grid(_) | Shape::Table(_)) || plot.second.is_some() || plot.kind == Kind::HorizontalBar { 5.0 * k } else { 0.0 }, ..body };
                let hover = b.hover(i).map(|h| h.at);
                let (at, named) = chart::paint(pen.window, pen.cx, plot, (hover, &b.marks(i)), first, at.bounds(), m, p, Dress { ui: Some(pen.ui), quiet: b.full.is_none() && b.at.is_none_or(|(at, _)| at != i), names, dots: Some(pen.dots) });
                hit = at;
                pen.hits.extend(named.into_iter().map(|(series, at)| (at, Dash::PickSeries { tile: i, series, add: false })));
            }
            (Show::Figures, _) => paint_figures(pen, body, b, i),
            _ => paint_table(pen, Rect { top: body.top + 4.0 * k, ..body }, s, &s.order, 0, line * 1.35),
        }
    }
    if let Some((why, old)) = trouble {
        // The picture as it was, faded under why there is none of now.
        if old { pen.window.paint_quad(gpui::fill(body.bounds(), color(p.bg).opacity(0.72))); }
        let failed = cell.problem.is_some() || old;
        let lines = wrap(&why, (body.width() - 16.0 * k).max(40.0), &|s| pen.width(s, 13.0, false));
        let button = if failed { line * 1.9 } else { 0.0 };
        let fits = ((body.height() - button) / line).max(1.0) as usize;
        let mut y = body.top + ((body.height() - button - lines.len().min(fits) as f32 * line) / 2.0).max(0.0);
        for text in lines.iter().take(fits) { pen.text(body.left + 8.0 * k, y, line, text, 13.0, false, if failed { p.error } else { dim }); y += line; }
        if failed {
            let w = pen.width("Try Again", 13.0, false) + 22.0 * k;
            pen.button(Rect { left: body.left + 8.0 * k, right: body.left + 8.0 * k + w, top: y + line * 0.4, bottom: y + line * 0.4 + 26.0 * k }, "Try Again", 13.0, (false, true), Dash::Refresh);
        }
    }
    if whole {
        let text = pen.fit(&b.line(i), 13.0, false, area.width());
        pen.text(area.left, area.top, line, &text, 13.0, false, dim);
        return hit;
    }
    if cell.title.is_empty() && !on { return hit; }
    let mut right = area.right;
    if on {
        let title = pen.width(&cell.title, 13.0, true).min(area.width() * 0.4) + 12.0 * k;
        for d in b.tile_commands(i).iter().rev() {
            let word = b.word(d);
            let w = pen.width(word, 12.0, false) + 14.0 * k;
            if right - w < area.left + title { break; }
            pen.button(Rect { left: right - w, right, top: area.top - 1.0, bottom: area.top - 1.0 + 20.0 * k }, word, 12.0, (false, false), d.clone());
            right -= w + 2.0 * k;
        }
        right -= 10.0 * k;
    }
    let title = pen.fit(&cell.title, 13.0, true, right - area.left);
    pen.text(area.left, area.top, line, &title, 13.0, true, p.fg);
    let x = area.left + pen.width(&title, 13.0, true) + if title.is_empty() { 0.0 } else { 8.0 * k };
    let text = if cell.reading { "Reading…".to_owned() } else { b.line(i) };
    let text = pen.fit(&text, 13.0, false, right - x);
    if x + 60.0 * k < right { pen.text(x, area.top, line, &text, 13.0, false, dim); }
    hit
}

/// A name, its value and its change, a line each.
fn paint_figures(pen: &mut Pen, area: Rect, b: &Board, i: usize) {
    let Some(f) = b.figures(i) else { return };
    let (p, k, line) = (pen.pal, pen.k, pen.line);
    let dim = p.ink(p.bg).secondary;
    let row = ((area.height() - if f.more > 0 { line } else { 0.0 }) / f.list.len().max(1) as f32).clamp(line * 1.05, line * 1.9);
    let size = if row >= line * 1.4 { 17.0 } else { 13.0 };
    let change_w = f.list.iter().filter_map(|f| f.change.as_ref()).map(|c| pen.width(c, 13.0, false)).fold(0.0, f32::max);
    let end = if change_w > 0.0 { area.right - change_w - 24.0 * k } else { area.right };
    let mut top = area.top + 2.0 * k;
    for figure in &f.list {
        if top + row > area.bottom + 1.0 { return; }
        let w = pen.width(&figure.value, size, true);
        let name = pen.fit(&figure.name, 13.0, false, end - w - 12.0 * k - area.left);
        pen.text(area.left, top, row, &name, 13.0, false, p.fg);
        pen.text(end - w, top, row, &figure.value, size, true, p.fg);
        if let Some(change) = &figure.change { let w = pen.width(change, 13.0, false); pen.text(area.right - w, top, row, change, 13.0, false, dim); }
        top += row;
        pen.fill(Rect { top: top - 1.0, bottom: top, ..area }, mix(p.bg, p.dim, 0.18));
    }
    if f.more > 0 && top + line <= area.bottom + 1.0 { pen.text(area.left, top, line, &format!("and {} more", f.more), 12.0, false, dim); }
}

/// `rows` of a result from the one at `top`, under its columns' names, `row` pixels each.
fn paint_table(pen: &mut Pen, area: Rect, s: &Statement, rows: &[usize], top: usize, row: f32) {
    let (p, k) = (pen.pal, pen.k);
    let (dim, rule) = (p.ink(p.bg).secondary, mix(p.bg, p.dim, 0.18));
    let fits = ((area.height() / row) as usize).saturating_sub(1);
    let shown = &rows[top.min(rows.len())..rows.len().min(top + fits)];
    let cell = |r: usize, c: usize| s.rows.rows().get(r).and_then(|r| r.get(c));
    let columns = s.rows.columns();
    let char_w = lenz_gpui::cell_w(pen.font_size);
    let widths: Vec<f32> = columns.iter().enumerate().map(|(c, column)| shown.iter().filter_map(|r| cell(*r, c)).map(|v| (field_width(&v.display()).min(40)) as f32 * char_w)
        .fold(pen.width(&column.name, 12.0, false), f32::max)).collect();
    // The room left goes between them, so the last column ends where the table does.
    let used: f32 = widths.iter().sum();
    let gap = ((area.width() - used) / (columns.len().max(2) - 1) as f32).clamp(16.0 * k, 160.0 * k);
    let m = lenz_gpui::Metrics { font: pen.font, font_size: pen.font_size, line_h: row, num_w: 0.0 };
    let mut x = area.left;
    for (c, column) in columns.iter().enumerate() {
        if x >= area.right { break; }
        let w = widths[c].min(area.right - x);
        let numeric = s.rows.numeric(c);
        let name = pen.fit(&column.name, 12.0, false, w);
        let name_w = pen.width(&name, 12.0, false);
        pen.text(if numeric { x + w - name_w } else { x }, area.top, row, &name, 12.0, false, dim);
        for (n, r) in shown.iter().enumerate() {
            let Some(v) = cell(*r, c) else { continue };
            let text = v.display();
            let room = (w / char_w + 0.01) as usize;
            let text = if field_width(&text) <= room { text.into_owned() } else {
                let mut cut = String::new();
                for c in text.chars() { cut.push(c); if field_width(&cut) >= room { cut.pop(); break; } }
                cut + "…"
            };
            let at = if numeric { x + w - field_width(&text) as f32 * char_w } else { x };
            lenz_gpui::text(pen.window, pen.cx, m, at, area.top + (n + 1) as f32 * row, &text, if *v == Value::Null { p.dim } else { p.fg });
        }
        x += w + gap;
    }
    for n in 0..=shown.len() { let y = (area.top + (n + 1) as f32 * row).round(); pen.fill(Rect { top: y - 1.0, bottom: y, ..area }, rule); }
}

/// Where a chart being dragged would go: in another's place, beside or under it, or on a row of its own.
fn paint_drop(pen: &mut Pen, page: &Page, change: &Change, on: Option<usize>, gutter: f32) {
    let (ink, thick) = (pen.pal.accent, 3.0 * pen.k);
    let target = page.tiles.iter().find(|t| Some(t.tile) == on);
    match (change, target) {
        (Change::Swap(..), Some(t)) => pen.window.paint_quad(gpui::fill(t.at.bounds(), color(ink).opacity(0.18)).corner_radii(px(6.0 * pen.k))),
        (Change::Move { place: Place::Beside, .. }, Some(t)) => { let x = t.full.right + gutter / 2.0; pen.fill(Rect { left: x - thick / 2.0, right: x + thick / 2.0, ..t.at }, ink); }
        (Change::Move { .. }, Some(t)) => { let y = t.full.bottom + pen.line; pen.fill(Rect { top: y - thick / 2.0, bottom: y + thick / 2.0, ..t.full }, ink); }
        (Change::Move { .. }, None) => if let Some(y) = page.tiles.iter().map(|t| t.full.bottom).reduce(f32::max) {
            let (y, pad) = (y + pen.line, pads(page.at.width(), pen.k).0);
            pen.fill(Rect { left: page.body.left + pad, right: page.body.right - pad, top: y - thick / 2.0, bottom: y + thick / 2.0 }, ink);
        },
        _ => {}
    }
}
