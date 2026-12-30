//! The schema diagram, over the window's body: a heading (what it shows, the find, its buttons), the canvas, and a
//! line on it about the table under the pointer. The core places the tables and holds the selection, the find and
//! which tables show their columns; the window owns the zoom, the scroll, the pointer's table and a drag.
//!
//! The wheel scrolls and, with Ctrl, zooms at the pointer, as a pinch does; a drag moves a table, or the canvas from
//! an empty place. A table under the pointer, else the selected one, is lit with its related tables and the links
//! between them, and the rest is quiet. Only what the canvas shows is painted, and under a size its text reads at, a
//! table is a block, its name on it at a size that reads wherever no other name stands.
use gpui::{Bounds, Context, CursorStyle, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PinchEvent, Pixels, Point, ScrollEvent, Stateful, Window, div, point, prelude::*, px, size};
use lenz_content::theme::{Ink, Palette, mix};
use lenz_gpui::{cell_w, color, ui::{self, Look}};
use sql_core::{Command, Move, TextField, dash::board::Side, diagram::{CHAR, COLUMNS, Diagram, Do, HEAD, HUES, Link, ROW, hues}};

use crate::{SqlWindow, glyphs, tip_view};

pub(crate) const MIN_ZOOM: f32 = 0.05;
const MAX_ZOOM: f32 = 2.5;
/// The code font's size from which a table's text reads: under it a table is a block.
const READS: f32 = 7.5;
/// The canvas's edge left free around all tables shown at once, and under them for the line about the pointer's.
const MARGIN: f32 = 28.0;
const UNDER: f32 = 32.0;
/// The key held to zoom with the wheel and to follow a reference by a click.
const HELD: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
/// The size of a block's name.
const NAME: f32 = 10.0;

/// What a held button drags, from where the pointer went down: the canvas, with its scroll then, or a table, with
/// the pointer's place on it in units. A press that never moves is a click.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Drag {
    Canvas { from: Point<Pixels>, pan: (f32, f32), moved: bool },
    Table { table: usize, from: Point<Pixels>, grab: (f32, f32), moved: bool },
}

/// What of a table is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    Table(usize),
    /// Its heading's arrow, which shows or hides its columns.
    Fold(usize),
    /// A column that references another table: the table, and the link.
    Reference(usize, usize),
}

impl Hit {
    fn table(self) -> usize { match self { Hit::Table(i) | Hit::Fold(i) | Hit::Reference(i, _) => i } }
}

/// How the window shows the diagram.
#[derive(Default)]
pub(crate) struct View {
    /// 1 draws the tables' text at the code font's size.
    pub(crate) zoom: f32,
    /// The diagram's corner from the canvas's, in pixels.
    pub(crate) pan: (f32, f32),
    /// The canvas as last laid out.
    pub(crate) bounds: Bounds<Pixels>,
    /// The arrangement last shown whole, and the selected table last brought into view.
    fitted: Option<u32>,
    seen: Option<usize>,
    pub(crate) hover: Option<Hit>,
    drag: Option<Drag>,
    /// The diagram was in front when last drawn.
    front: bool,
}

impl View {
    /// A unit's pixels: half a character of the code font, zoomed.
    pub(crate) fn unit(&self, font_size: f32) -> f32 { cell_w(font_size) / CHAR as f32 * self.zoom }

    /// The diagram's place under a point of the window, in units.
    pub(crate) fn units(&self, at: Point<Pixels>, font_size: f32) -> (f32, f32) {
        let unit = self.unit(font_size).max(f32::EPSILON);
        ((f32::from(at.x - self.bounds.origin.x) - self.pan.0) / unit, (f32::from(at.y - self.bounds.origin.y) - self.pan.1) / unit)
    }

    /// Zooms by `factor`, the diagram's place under the window's point `at` staying under it.
    fn zoom_at(&mut self, at: Point<Pixels>, factor: f32) {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let (by, x, y) = (zoom / self.zoom.max(f32::EPSILON), f32::from(at.x - self.bounds.origin.x), f32::from(at.y - self.bounds.origin.y));
        (self.zoom, self.pan) = (zoom, (x - (x - self.pan.0) * by, y - (y - self.pan.1) * by));
    }

    fn middle(&self) -> Point<Pixels> { self.bounds.center() }

    /// Every table on the canvas, as large as fits and no larger than the code font's size, in its middle.
    fn fit(&mut self, d: &Diagram, font_size: f32) {
        let Some((x0, y0, x1, y1)) = extent(d) else { return };
        let (w, h) = (f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let at_1 = cell_w(font_size) / CHAR as f32;
        self.zoom = ((w - 2.0 * MARGIN) / ((x1 - x0) as f32 * at_1)).min((h - 2.0 * MARGIN - UNDER) / ((y1 - y0) as f32 * at_1)).clamp(MIN_ZOOM, 1.0);
        let unit = at_1 * self.zoom;
        self.pan = ((w - (x0 + x1) as f32 * unit) / 2.0, (h - UNDER - (y0 + y1) as f32 * unit) / 2.0);
    }

    /// A new arrangement is shown whole; a table selected with the keys comes into view; and the scroll never loses
    /// the diagram.
    fn settle(&mut self, d: &Diagram, font_size: f32) {
        // What the pointer was on or held is not of a diagram read since.
        if self.hover.is_some_and(|hit| hit.table() >= d.tables.len() || matches!(hit, Hit::Reference(_, link) if link >= d.links.len())) { self.hover = None; }
        if matches!(self.drag, Some(Drag::Table { table, .. }) if table >= d.tables.len()) { self.drag = None; }
        if self.fitted != Some(d.arranged) || self.zoom <= 0.0 {
            self.fit(d, font_size);
            (self.fitted, self.seen) = (Some(d.arranged), d.selected);
        }
        let (unit, w, h) = (self.unit(font_size), f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        if self.seen != d.selected && let Some(i) = d.selected.filter(|_| self.drag.is_none()) {
            let ((x, y), (tw, th)) = (d.at[i], d.size(i));
            let (left, top, right, bottom) = (x as f32 * unit + self.pan.0, y as f32 * unit + self.pan.1, (x + tw) as f32 * unit + self.pan.0, (y + th) as f32 * unit + self.pan.1);
            // Out of view, it comes to the middle, so its related tables come with it.
            if left < 0.0 || top < 0.0 || right > w || bottom > h { self.pan = (self.pan.0 + (w - left - right) / 2.0, self.pan.1 + (h - top - bottom) / 2.0); }
        }
        self.seen = d.selected;
        if let Some((x0, y0, x1, y1)) = extent(d) {
            let keep = MARGIN * 2.0;
            let within = |pan: f32, low: i32, high: i32, room: f32| { let (a, b) = (keep - high as f32 * unit, room - keep - low as f32 * unit); pan.clamp(a.min(b), a.max(b)) };
            self.pan = (within(self.pan.0, x0, x1, w), within(self.pan.1, y0, y1, h));
        }
    }
}

/// The corners of the room all tables take, in units.
fn extent(d: &Diagram) -> Option<(i32, i32, i32, i32)> {
    (0..d.tables.len()).map(|i| (d.at[i], d.size(i))).map(|((x, y), (w, h))| (x, y, x + w, y + h)).reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)))
}

/// What is at `at`, in units: the selected table first, which is painted over the others. Drawn as blocks (`far`),
/// a table has no parts.
pub(crate) fn hit(d: &Diagram, at: (f32, f32), far: bool) -> Option<Hit> {
    let inside = |&i: &usize| { let ((x, y), (w, h)) = (d.at[i], d.size(i)); at.0 >= x as f32 && at.0 < (x + w) as f32 && at.1 >= y as f32 && at.1 < (y + h) as f32 };
    let i = d.selected.into_iter().chain((0..d.tables.len()).rev()).find(inside)?;
    let (t, (dx, dy)) = (&d.tables[i], (at.0 - d.at[i].0 as f32, at.1 - d.at[i].1 as f32));
    if far { return Some(Hit::Table(i)); }
    if dy < HEAD as f32 { return Some(if dx >= (d.size(i).0 - 4 * CHAR) as f32 && !t.columns.is_empty() { Hit::Fold(i) } else { Hit::Table(i) }); }
    let row = ((dy - HEAD as f32 - 1.0) / ROW as f32).floor();
    let column = t.columns.get(row.max(0.0) as usize).filter(|c| row >= 0.0 && (row as usize) < COLUMNS && c.3);
    let link = column.and_then(|c| d.links.iter().position(|l| l.from == i && l.columns.iter().any(|pair| pair.0 == c.0)));
    Some(link.map_or(Hit::Table(i), |link| Hit::Reference(i, link)))
}

/// A link's curve in units, from its column's row to the row it references: its ends and the two points it bends
/// toward. It leaves each table by the side nearer the other; a table's link to itself loops at its right side.
pub(crate) fn curve(d: &Diagram, l: &Link) -> [(f32, f32); 4] {
    let side = |i: usize| (d.at[i].0 as f32, d.at[i].1 as f32, d.size(i).0 as f32);
    let ((ax, ay, aw), (bx, by, bw)) = (side(l.from), side(l.to));
    let (from, to) = l.columns.first().map_or(("", ""), |c| (c.0.as_str(), c.1.as_str()));
    let (y1, y2) = (ay + d.row_middle(l.from, from), by + d.row_middle(l.to, to));
    if l.from == l.to {
        let (x, y1, y2) = if y1 == y2 { (ax + aw, y1 - 1.5, y1 + 1.5) } else { (ax + aw, y1, y2) };
        return [(x, y1), (x + 9.0, y1), (x + 9.0, y2), (x, y2)];
    }
    if ax >= bx + bw {
        let bend = ((ax - bx - bw) / 2.0).max(6.0);
        [(ax, y1), (ax - bend, y1), (bx + bw + bend, y2), (bx + bw, y2)]
    } else if bx >= ax + aw {
        let bend = ((bx - ax - aw) / 2.0).max(6.0);
        [(ax + aw, y1), (ax + aw + bend, y1), (bx - bend, y2), (bx, y2)]
    } else {
        // One over the other: around their right sides.
        let bend = 8.0 + (y2 - y1).abs() / 8.0;
        [(ax + aw, y1), (ax + aw + bend, y1), (bx + bw + bend, y2), (bx + bw, y2)]
    }
}

/// `text` within `room` characters, its end an ellipsis when cut.
fn cut(text: &str, room: usize) -> std::borrow::Cow<'_, str> {
    if text.chars().count() <= room { return text.into(); }
    text.chars().take(room.saturating_sub(1)).chain(['…']).collect::<String>().into()
}

impl SqlWindow {
    /// The diagram over the window's body of `width` by `height`, while it is in front. The keys are the window's
    /// then, and Lenz Code's view's again after.
    pub(crate) fn diagram_view(&mut self, palette: &Palette, (width, height): (f32, f32), window: &mut Window, cx: &mut Context<Self>) -> Option<Stateful<gpui::Div>> {
        let front = self.sql.diagram().is_some();
        if front != self.diagram.front {
            self.diagram = View { front, ..View::default() };
            self.settle_focus(window, cx);
        }
        let d = self.sql.diagram()?;
        let (k, chrome, ink) = (self.k(1.0), self.chrome(palette), palette.ink(palette.bg));
        let (head_h, roomy) = (self.head_h(), width >= 900.0 * k);
        self.diagram.bounds = Bounds { origin: point(px(0.0), px(self.top_h() + head_h)), size: size(px(width), px((height - head_h).max(0.0))) };
        self.diagram.settle(d, self.font_size);
        let entity = cx.entity();
        let canvas = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| entity.update(cx, |this, cx| this.paint_diagram(bounds, window, cx))).size_full();

        // The find: a field while it takes the typing, else what it holds, or what to press.
        let found = d.shown().len();
        let field = if d.finding {
            self.text_box(TextField::DiagramFind, d.find.clone(), "diagram-find".into(), palette, cx).into_any_element()
        } else {
            let (text, tone) = if d.find.is_empty() { ("Find table".to_owned(), ink.secondary) } else { (d.find.clone(), ink.normal) };
            div().flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_color(color(tone)).child(text).into_any_element()
        };
        let beside = if d.find.is_empty() { "/".to_owned() } else { format!("{found} of {}", d.tables.len()) };
        let find = div().id("diagram-find-box").debug_selector(|| "diagram-find-box".into()).flex().flex_none().items_center().gap(px(6.0 * k)).w(px(if roomy { 240.0 } else { 150.0 } * k)).h(px(24.0 * k)).px(px(8.0 * k))
            .rounded(px(5.0)).border_1().border_color(color(if d.finding { palette.accent } else { chrome.line })).bg(color(palette.bg)).cursor(CursorStyle::IBeam)
            .child(ui::glyph(&self.ui, k, glyphs::SEARCH, 14.0).text_color(color(ink.secondary)))
            .child(field)
            .child(div().flex_none().text_size(self.small()).text_color(color(ink.secondary)).child(beside))
            .when(!d.finding, |b| b.on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| { cx.stop_propagation(); this.command(Command::Diagram(Do::Find), window, cx); })));

        let small = Look { small: true, ..Look::default() };
        let zoom = ui::button(&self.ui, &chrome, palette, k, "diagram-zoom", None, format!("{}%", (self.diagram.zoom * 100.0).round()).into(), small)
            .tooltip(tip_view(format!("Zoom to 100%  1  ·  {HELD}+wheel, + and - zoom"), palette))
            .on_click(cx.listener(|this, _, _, cx| this.diagram_zoom(1.0 / this.diagram.zoom.max(f32::EPSILON), cx)));
        let fit = ui::button(&self.ui, &chrome, palette, k, "diagram-fit", Some(glyphs::SCREEN_FULL), "".into(), small)
            .tooltip(tip_view("Show All Tables  0".into(), palette))
            .on_click(cx.listener(|this, _, _, cx| { this.diagram.fitted = None; cx.notify(); }));
        let about = if d.note.is_empty() { d.counts() } else { format!("{} · {}", d.counts(), d.note) };
        let head = div().h(px(head_h)).flex_none().flex().items_center().gap(px(8.0 * k)).px(px(10.0 * k)).overflow_hidden()
            .bg(color(chrome.bar)).border_b_1().border_color(color(chrome.line)).text_color(color(chrome.ink.normal))
            .child(ui::glyph(&self.ui, k, glyphs::GRAPH, 16.0).text_color(color(chrome.ink.secondary)))
            .child(div().debug_selector(|| "diagram-title".into()).flex_none().font_weight(FontWeight::SEMIBOLD).text_color(color(chrome.ink.strong)).child(d.title.clone()))
            .child(div().debug_selector(|| "diagram-about".into()).flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(self.small()).text_color(color(chrome.ink.secondary)).child(about))
            .child(find)
            .child(self.diagram_tool("diagram-columns", glyphs::COLLAPSE_ALL, if roomy { "Columns" } else { "" }, Do::ToggleAll, !d.all_collapsed(), palette, cx))
            .child(self.diagram_tool("diagram-arrange", glyphs::TYPE_HIERARCHY, if roomy { "Arrange" } else { "" }, Do::Arrange, false, palette, cx))
            .child(zoom)
            .child(fit)
            .child(self.diagram_tool("diagram-close", glyphs::CLOSE, "", Do::Close, false, palette, cx));

        // What the pointer is on, else the selection, else how the canvas is used.
        let hover = self.diagram.hover.filter(|_| self.diagram.drag.is_none());
        let (raised, edge) = palette.raised();
        let (about, tone) = match (d.marked(), hover, d.selected) {
            (Some(link), None, _) => (format!("{}  ·  g goes there", d.link_text(link)), palette.ink(raised).normal),
            (_, Some(Hit::Reference(_, link)), _) => (format!("{}  ·  {HELD}+click goes there", d.link_text(link)), palette.ink(raised).normal),
            (_, Some(hit), _) => (d.summary(hit.table()), palette.ink(raised).normal),
            (_, None, Some(i)) => (d.summary(i), palette.ink(raised).normal),
            _ if found == 0 => (format!("No table's name holds “{}”", d.find), palette.ink(raised).normal),
            _ => (format!("Drag a table to move it  ·  the wheel scrolls, with {HELD} it zooms  ·  a click lights a table's relations, two open it"), palette.ink(raised).secondary),
        };
        let line = div().debug_selector(|| "diagram-info".into()).absolute().left(px(12.0 * k)).bottom(px(12.0 * k)).max_w(px((width - 24.0 * k).max(0.0))).px(px(9.0 * k)).py(px(4.0 * k))
            .rounded(px(6.0)).border_1().border_color(color(edge)).bg(color(raised)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(self.small()).text_color(color(tone)).child(about);

        let cursor = match (self.diagram.drag, hover) {
            (Some(Drag::Canvas { moved: true, .. } | Drag::Table { moved: true, .. }), _) => CursorStyle::ClosedHand,
            (_, Some(Hit::Fold(_))) => CursorStyle::PointingHand,
            _ => CursorStyle::Arrow,
        };
        Some(div().id("diagram").debug_selector(|| "diagram".into()).absolute().inset_0().occlude().flex().flex_col().bg(color(palette.sidebar_bg))
            .on_mouse_move(cx.listener(Self::diagram_moved))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::diagram_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::diagram_up))
            .child(head)
            .child(div().id("diagram-canvas").debug_selector(|| "diagram-canvas".into()).flex_1().min_h(px(0.0)).relative().overflow_hidden().cursor(cursor)
                .child(canvas)
                .child(line)
                // Off the canvas, the pointer is on no table.
                .on_hover(cx.listener(|this, over: &bool, _, cx| if !*over && this.diagram.hover.take().is_some() { cx.notify() }))
                .on_scroll(cx.listener(Self::diagram_wheel))
                .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| { this.diagram.zoom_at(ev.position, 1.0 + ev.delta); cx.stop_propagation(); cx.notify(); }))
                .on_mouse_down(MouseButton::Left, cx.listener(Self::diagram_down))))
    }

    /// One of the diagram's commands as a button of its heading: its name and key, or why it cannot run now, under
    /// the pointer.
    #[allow(clippy::too_many_arguments)]
    fn diagram_tool(&self, id: &'static str, icon: char, label: &'static str, what: Do, on: bool, palette: &Palette, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let command = Command::Diagram(what);
        let ready = self.sql.ready(&command, self.session(cx));
        let tip = match (&ready, command.local_key(false).map(|key| key.trim_end_matches(" in the diagram"))) {
            (Err(why), _) => format!("{} — {why}", command.label()),
            (Ok(()), Some(key)) => format!("{}  {key}", command.label()),
            (Ok(()), None) => command.label().to_owned(),
        };
        ui::button(&self.ui, &self.chrome(palette), palette, self.k(1.0), id, Some(icon), label.into(), Look { on, disabled: ready.is_err(), small: true, ..Look::default() })
            .tooltip(tip_view(tip, palette))
            .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
    }

    /// The diagram holds every key while it is in front: the find's while it is typed in, else its own, with the
    /// command menu's and Stop's as everywhere.
    pub(crate) fn diagram_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let (ctrl, alt, shift, key) = (k.modifiers.control || k.modifiers.platform, k.modifiers.alt, k.modifiers.shift, k.key.as_str());
        let pressed = crate::chord(k);
        if let Some(command) = [Command::ShowCommands, Command::Stop].into_iter().find(|c| c.key(false) == Some(pressed.as_str())) { return self.command(command, window, cx); }
        let Some(d) = self.sql.diagram() else { return };
        let what = if d.finding {
            match key {
                "enter" => Do::EndFind,
                "escape" => Do::Back,
                "up" => Do::Step(Move::Up),
                "down" => Do::Step(Move::Down),
                _ => return if let Some(edit) = crate::field_command(event, cx) { self.command(Command::Edit(edit), window, cx) },
            }
        } else {
            let typed = k.key_char.as_deref().filter(|_| !alt).unwrap_or(key);
            match (key, typed) {
                ("f", _) if ctrl => Do::Find,
                (_, "+" | "=") => return self.diagram_zoom(1.25, cx),
                (_, "-") => return self.diagram_zoom(0.8, cx),
                (_, "0") => { self.diagram.fitted = None; return cx.notify(); }
                (_, "1") => return self.diagram_zoom(1.0 / self.diagram.zoom.max(f32::EPSILON), cx),
                _ if ctrl || alt => return,
                (_, "/") => Do::Find,
                ("escape", _) => Do::Back,
                ("left", _) => Do::Go(Side::Left),
                ("right", _) => Do::Go(Side::Right),
                ("up", _) => Do::Go(Side::Up),
                ("down", _) => Do::Go(Side::Down),
                ("home", _) => Do::Step(Move::First),
                ("end", _) => Do::Step(Move::Last),
                ("tab", _) => Do::Relation(!shift),
                ("enter", _) => Do::Open,
                ("space", _) => Do::Toggle(None),
                ("g", _) => Do::Follow(None),
                ("c", _) => Do::ToggleAll,
                ("a", _) => Do::Arrange,
                _ => return,
            }
        };
        self.command(Command::Diagram(what), window, cx);
    }

    /// Zooms by `by` at the canvas's middle.
    fn diagram_zoom(&mut self, by: f32, cx: &mut Context<Self>) {
        let at = self.diagram.middle();
        self.diagram.zoom_at(at, by);
        cx.notify();
    }

    fn diagram_hit(&self, at: Point<Pixels>) -> Option<Hit> {
        hit(self.sql.diagram()?, self.diagram.units(at, self.font_size), self.font_size * self.diagram.zoom < READS)
    }

    /// A press: a heading's arrow shows or hides its table's columns; a table is selected, opened by a second press,
    /// and dragged while the button is held; Ctrl on a reference's column goes to the table it references; the
    /// canvas itself is dragged.
    fn diagram_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let Some(d) = self.sql.diagram() else { return };
        let (selected, finding) = (d.selected, d.finding);
        let hit = self.diagram_hit(ev.position);
        // Out of the find, the keys are the diagram's again.
        if finding { self.command(Command::Diagram(Do::EndFind), window, cx); }
        match hit {
            Some(Hit::Fold(i)) => self.command(Command::Diagram(Do::Toggle(Some(i))), window, cx),
            Some(Hit::Reference(_, link)) if ev.modifiers.control || ev.modifiers.platform => self.command(Command::Diagram(Do::Follow(Some(link))), window, cx),
            Some(hit) => {
                let i = hit.table();
                // Selected here, it stays where it is on the canvas.
                self.diagram.seen = Some(i);
                if selected != Some(i) { self.command(Command::Diagram(Do::Select(Some(i))), window, cx); }
                if ev.click_count >= 2 { return self.command(Command::Diagram(Do::Open), window, cx); }
                let Some(d) = self.sql.diagram() else { return };
                let at = self.diagram.units(ev.position, self.font_size);
                self.diagram.drag = Some(Drag::Table { table: i, from: ev.position, grab: (at.0 - d.at[i].0 as f32, at.1 - d.at[i].1 as f32), moved: false });
            }
            None => self.diagram.drag = Some(Drag::Canvas { from: ev.position, pan: self.diagram.pan, moved: false }),
        }
        cx.notify();
    }

    fn diagram_moved(&mut self, ev: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.pressed_button != Some(MouseButton::Left) { self.diagram.drag = None; }
        let by = |from: Point<Pixels>| (f32::from(ev.position.x - from.x), f32::from(ev.position.y - from.y));
        match self.diagram.drag {
            Some(Drag::Canvas { from, pan, moved }) => {
                let (dx, dy) = by(from);
                if !moved && dx.abs() + dy.abs() < 3.0 { return; }
                (self.diagram.pan, self.diagram.drag) = ((pan.0 + dx, pan.1 + dy), Some(Drag::Canvas { from, pan, moved: true }));
            }
            Some(Drag::Table { table, from, grab, moved }) => {
                let (dx, dy) = by(from);
                if !moved && dx.abs() + dy.abs() < 3.0 { return; }
                self.diagram.drag = Some(Drag::Table { table, from, grab, moved: true });
                let at = self.diagram.units(ev.position, self.font_size);
                let to = ((at.0 - grab.0).round() as i32, (at.1 - grab.1).round() as i32);
                if self.sql.diagram().is_some_and(|d| d.at.get(table) != Some(&to)) { self.command(Command::Diagram(Do::Move { table, to }), window, cx); }
            }
            None => {
                let over = self.diagram.bounds.contains(&ev.position).then(|| self.diagram_hit(ev.position)).flatten();
                if over == self.diagram.hover { return; }
                self.diagram.hover = over;
            }
        }
        cx.notify();
    }

    /// The button let go: a press on the canvas that moved nothing selects no table.
    fn diagram_up(&mut self, _: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let drag = self.diagram.drag.take();
        if matches!(drag, Some(Drag::Canvas { moved: false, .. })) && self.sql.diagram().is_some_and(|d| d.selected.is_some()) {
            self.command(Command::Diagram(Do::Select(None)), window, cx);
        }
        if drag.is_some() { cx.notify(); }
    }

    /// The wheel scrolls, sideways with Shift; with Ctrl it zooms at the pointer.
    fn diagram_wheel(&mut self, ev: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let delta = ev.delta.pixel_delta(px(self.line_h()));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        if ev.modifiers.control || ev.modifiers.platform {
            self.diagram.zoom_at(ev.position, (dy * 0.002).exp());
        } else {
            let (dx, dy) = if ev.modifiers.shift && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
            self.diagram.pan = (self.diagram.pan.0 + dx, self.diagram.pan.1 + dy);
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn paint_diagram(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let palette = **self.session(cx).state().palette();
        let Some(d) = self.sql.diagram() else { return };
        let view = &self.diagram;
        let pen = Pen { ui: &self.ui, font: &self.font, size: self.font_size * view.zoom, unit: view.unit(self.font_size), pal: &palette, ink: palette.ink(palette.bg), hues: hues(&palette) };
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| paint(window, cx, d, view, bounds, &pen));
    }
}

/// What the canvas is painted with.
struct Pen<'a> {
    ui: &'a ui::Ui,
    font: &'a gpui::Font,
    /// The code font's size at this zoom, and a unit's pixels.
    size: f32,
    unit: f32,
    pal: &'a Palette,
    /// The text levels on a table.
    ink: Ink,
    hues: [u32; HUES],
}

/// Paints what the canvas shows of the diagram: the links, the quiet tables over them, then the lit links and the
/// tables they join, and the blocks' names.
fn paint(window: &mut Window, cx: &mut gpui::App, d: &Diagram, view: &View, bounds: Bounds<Pixels>, pen: &Pen) {
    let (pal, unit, far) = (pen.pal, pen.unit, pen.size < READS);
    let (ox, oy) = (f32::from(bounds.origin.x) + view.pan.0, f32::from(bounds.origin.y) + view.pan.1);
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    // What the canvas shows, in units.
    let shown = (-view.pan.0 / unit, -view.pan.1 / unit, (w - view.pan.0) / unit, (h - view.pan.1) / unit);
    let dragged = match view.drag { Some(Drag::Table { table, .. }) => Some(table), _ => None };
    // The table whose relations are lit: the one under the pointer, else the selected one.
    let focus = dragged.or(view.hover.map(Hit::table)).or(d.selected);
    let mut lit = vec![false; d.tables.len()];
    if let Some(f) = focus {
        lit[f] = true;
        for (_, other, _) in d.relations(f) { lit[other] = true; }
    }
    let finding = !d.find.is_empty();
    let bright: Vec<bool> = (0..d.tables.len()).map(|i| if finding { d.found(i) || lit[i] } else { focus.is_none() || lit[i] }).collect();
    let quiet = focus.is_some() || finding;
    let hue = |i: usize| d.hue[i].map(|h| pen.hues[h as usize % HUES]);
    let marked = d.marked();

    // The links, one stroke for each colour: under the tables, but those of the lit table over the quiet ones.
    let mut strokes: Vec<Stroke> = Vec::new();
    for (n, l) in d.links.iter().enumerate() {
        let c = curve(d, l);
        let (x0, x1, y0, y1) = c.iter().fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |m, p| (m.0.min(p.0), m.1.max(p.0), m.2.min(p.1), m.3.max(p.1)));
        if x1 < shown.0 || x0 > shown.2 || y1 < shown.1 || y0 > shown.3 { continue; }
        let on = focus.is_some_and(|f| l.from == f || l.to == f);
        let (over, tone, width) = if marked == Some(n) { (true, pal.accent, 2.5) }
            else if on { (true, hue(l.to).unwrap_or(pen.ink.strong), 2.0) }
            else if quiet { (false, mix(pal.sidebar_bg, pal.fg, 0.10), 1.0) }
            else { (false, hue(l.to).map_or(mix(pal.sidebar_bg, pal.fg, 0.34), |h| mix(pal.sidebar_bg, h, 0.62)), 1.25) };
        let at = |p: (f32, f32)| point(px(ox + p.0 * unit), px(oy + p.1 * unit));
        let found = strokes.iter().position(|s| (s.over, s.tone, s.width) == (over, tone, width)).unwrap_or_else(|| {
            strokes.push(Stroke { over, tone, width, path: gpui::PathBuilder::stroke(px(width)), dots: Vec::new() });
            strokes.len() - 1
        });
        let stroke = &mut strokes[found];
        stroke.path.move_to(at(c[0]));
        stroke.path.cubic_bezier_to(at(c[3]), at(c[1]), at(c[2]));
        // The referenced end: a dot on the table's edge.
        if unit >= 1.2 { stroke.dots.push((ox + c[3].0 * unit, oy + c[3].1 * unit)); }
    }
    let mut links = |window: &mut Window, over: bool| {
        for Stroke { tone, width, path, dots, .. } in strokes.extract_if(.., |s| s.over == over) {
            if let Ok(path) = path.build() { window.paint_path(path, color(tone)); }
            let r = (unit * 0.8).clamp(1.5, 3.0) + (width - 1.25).max(0.0);
            for (x, y) in dots { ui::round(window, x - r, y - r, 2.0 * r, 2.0 * r, r, tone); }
        }
    };
    links(window, false);

    // The tables the canvas shows: the quiet ones, the lit links over them, then the others, the selected one last.
    let visible: Vec<usize> = (0..d.tables.len()).filter(|&i| {
        let ((x, y), (tw, th)) = (d.at[i], d.size(i));
        (x + tw) as f32 >= shown.0 && x as f32 <= shown.2 && (y + th) as f32 >= shown.1 && y as f32 <= shown.3
    }).collect();
    let last = dragged.or(d.selected);
    let mut labels: Vec<(u8, usize)> = Vec::new();
    for pass in 0..3 {
        if pass == 1 { links(window, true); }
        for &i in &visible {
            if (if Some(i) == last { 2 } else { usize::from(bright[i]) }) != pass { continue; }
            let ((x, y), (tw, th)) = (d.at[i], d.size(i));
            let (x, y, tw, th) = ((ox + x as f32 * unit).round(), (oy + y as f32 * unit).round(), (tw as f32 * unit).round(), (th as f32 * unit).round());
            let look = Table { selected: d.selected == Some(i), hover: view.hover.map(Hit::table) == Some(i), quiet: !bright[i], found: finding && d.found(i), hue: hue(i),
                related: marked.is_some_and(|m| d.links[m].from == i || d.links[m].to == i) && d.selected != Some(i) };
            if far {
                block(window, d, i, (x, y, tw, th), &look, pen);
                // The names that matter most take their places first: the lit tables', the found ones', the coloured ones'.
                let rank = if look.selected || look.hover { 0 } else if focus.is_some() && lit[i] { 1 } else if look.found { 2 } else if look.hue.is_some() { 3 } else { 4 };
                labels.push((rank + if look.quiet { 5 } else { 0 }, i));
            } else {
                table(window, cx, d, i, (x, y, tw, th), (oy + shown.1 * unit, oy + shown.3 * unit), &look, pen);
            }
        }
    }
    // A block's name starts on it and may end past it, in the room for the links, unless a name before it stands
    // there. The names taken stand in bands as tall as one, so each looks only at those near it.
    labels.sort_unstable();
    let (line, top) = (NAME + 3.0, f32::from(bounds.origin.y));
    let mut taken: Vec<Vec<(f32, f32, f32)>> = vec![Vec::new(); (h / line) as usize + 2];
    for (rank, i) in labels {
        let name = &d.tables[i].name;
        let head = if d.collapsed[i] { d.size(i).1 } else { HEAD } as f32 * unit;
        let (lx, ly, lw) = ((ox + d.at[i].0 as f32 * unit).round() + 4.0, (oy + d.at[i].1 as f32 * unit + (head - line) / 2.0).round(), pen.ui.width(name, NAME, true));
        let band = ((ly - top) / line).floor() as i64;
        let near = (band - 1..=band + 1).filter_map(|b| taken.get(usize::try_from(b).ok()?)).flatten();
        if near.into_iter().any(|&(x0, x1, y)| lx < x1 + 5.0 && x0 < lx + lw + 5.0 && (ly - y).abs() < line) { continue; }
        let Some(own) = usize::try_from(band).ok().and_then(|b| taken.get_mut(b)) else { continue };
        own.push((lx, lx + lw, ly));
        let tone = if rank >= 5 { pal.ink(pal.sidebar_bg).disabled } else if finding && d.found(i) { pal.ink(pal.found_bg).strong } else { pen.ink.strong };
        pen.ui.text(window, cx, lx, ly, line, name, NAME, true, tone);
    }
}

/// The links of one colour and width, drawn as one path: under the tables, or `over` the quiet ones; and the dots
/// at their referenced ends.
struct Stroke {
    over: bool,
    tone: u32,
    width: f32,
    path: gpui::PathBuilder,
    dots: Vec<(f32, f32)>,
}

/// How one table is drawn now.
struct Table {
    selected: bool,
    hover: bool,
    /// Not among what is lit or found.
    quiet: bool,
    found: bool,
    /// The other end of the marked link.
    related: bool,
    hue: Option<u32>,
}

impl Table {
    /// Its heading's fill, its edge and the edge's width, on a table filled with `fill`; a block's (`far`) are
    /// stronger, being all there is of it.
    fn tones(&self, fill: u32, far: bool, pen: &Pen) -> (u32, u32, f32) {
        let pal = pen.pal;
        let band = if self.found { pal.found_bg } else if self.quiet { self.hue.map_or(mix(fill, pal.fg, 0.04), |h| mix(fill, h, 0.10)) }
            else { self.hue.map_or(mix(fill, pal.fg, if far { 0.14 } else { 0.06 }), |h| mix(fill, h, if far { 0.36 } else { 0.24 })) };
        let (edge, width) = if self.selected { (pal.accent, 2.0) } else if self.related { (pal.accent, 1.0) } else if self.hover { (pen.ink.secondary, 1.0) }
            else if self.quiet { (mix(pal.sidebar_bg, pal.border, 0.55), 1.0) } else { (self.hue.map_or(pal.border, |h| mix(pal.border, h, 0.45)), 1.0) };
        (band, edge, width)
    }
}

/// A table too small to read, at `x, y, w, h`: a block in its colour, its heading's over one that shows its columns.
fn block(window: &mut Window, d: &Diagram, i: usize, (x, y, w, h): (f32, f32, f32, f32), look: &Table, pen: &Pen) {
    let pal = pen.pal;
    let fill = if look.quiet { mix(pal.sidebar_bg, pal.bg, 0.5) } else { pal.bg };
    let (band, edge, width) = look.tones(fill, true, pen);
    let head = (HEAD as f32 * pen.unit).round().min(h);
    let at = Bounds { origin: point(px(x), px(y)), size: size(px(w.max(2.0)), px(h.max(2.0))) };
    let radius = px((pen.unit * 1.5).clamp(1.0, 5.0));
    window.paint_quad(gpui::quad(at, radius, color(if d.collapsed[i] { band } else { fill }), px(width), color(edge), Default::default()));
    if !d.collapsed[i] && head >= 3.0 { lenz_gpui::fill(window, x + width, y + width, w - 2.0 * width, head - width, band); }
}

/// A table at `x, y, w, h`: its heading (its schema quieter than its name, and the arrow that shows or hides its
/// columns), then a row for each column between `top` and `bottom`: a key's with a key and its name bold, a
/// reference's with a link in its table's colour, and the type at the right.
#[allow(clippy::too_many_arguments)]
fn table(window: &mut Window, cx: &mut gpui::App, d: &Diagram, i: usize, (x, y, w, h): (f32, f32, f32, f32), (top, bottom): (f32, f32), look: &Table, pen: &Pen) {
    let (pal, unit, t) = (pen.pal, pen.unit, &d.tables[i]);
    let fill = if look.quiet { mix(pal.sidebar_bg, pal.bg, 0.5) } else { pal.bg };
    let (band, edge, width) = look.tones(fill, false, pen);
    let ink = if look.quiet { let quiet = pal.ink(fill).disabled; Ink { strong: quiet, normal: quiet, secondary: quiet, disabled: quiet } } else { pen.ink };
    let (char_w, row_h, head) = (CHAR as f32 * unit, ROW as f32 * unit, (HEAD as f32 * unit).round());
    let radius = px((6.0 * unit / 3.9).clamp(2.0, 6.0));
    let at = Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
    window.paint_quad(gpui::quad(at, radius, color(if d.collapsed[i] { band } else { fill }), px(width), color(edge), Default::default()));
    if !d.collapsed[i] {
        let corners = gpui::Corners { top_left: radius - px(width), top_right: radius - px(width), ..Default::default() };
        window.paint_quad(gpui::fill(Bounds { origin: point(px(x + width), px(y + width)), size: size(px(w - 2.0 * width), px(head - width)) }, color(band)).corner_radii(corners));
        lenz_gpui::fill(window, x + width, y + head, w - 2.0 * width, 1.0, mix(fill, edge, 0.6));
    }
    let line_h = (pen.size * 1.4).round();
    let m = lenz_gpui::Metrics { font: pen.font, font_size: pen.size, line_h, num_w: char_w };
    let bold = gpui::Font { weight: FontWeight::BOLD, ..pen.font.clone() };
    let mb = lenz_gpui::Metrics { font: &bold, ..m };
    let room = (d.size(i).0 / CHAR - 2).max(0) as usize;
    // The heading: the schema, then the name; the arrow at its right.
    let name = cut(&t.name, room.saturating_sub(if t.columns.is_empty() { 0 } else { 3 }));
    let head_ink = if look.found && !look.quiet { pal.ink(pal.found_bg) } else { ink };
    let (schema, short) = name.rfind('.').map_or(("", &*name), |dot| name.split_at(dot + 1));
    let ty = y + (head - line_h) / 2.0;
    lenz_gpui::text(window, cx, m, x + char_w, ty, schema, head_ink.secondary);
    lenz_gpui::text(window, cx, mb, x + char_w * (1 + schema.chars().count()) as f32, ty, short, head_ink.strong);
    if !t.columns.is_empty() {
        let arrow = if d.collapsed[i] { glyphs::CHEVRON_RIGHT } else { glyphs::CHEVRON_DOWN };
        pen.ui.icon(window, cx, x + w - char_w * 3.0, y, head, arrow, pen.size * 1.1, if look.hover { head_ink.normal } else { head_ink.secondary });
    }
    if d.collapsed[i] { return; }
    let own = &d.links[d.links.partition_point(|l| l.from < i)..d.links.partition_point(|l| l.from <= i)];
    for (n, (column, kind, key, reference)) in t.columns.iter().take(COLUMNS).enumerate() {
        let ry = y + (HEAD as f32 + 1.0 + ROW as f32 * n as f32) * unit;
        if ry + row_h < top || ry > bottom { continue; }
        let ty = ry + (row_h - line_h) / 2.0;
        if *key {
            pen.ui.icon(window, cx, x + char_w, ry, row_h, glyphs::KEY, pen.size, ink.strong);
        } else if *reference {
            let to = own.iter().find(|l| l.columns.iter().any(|pair| pair.0 == *column)).and_then(|l| d.hue[l.to]).map(|h| pen.hues[h as usize % HUES]);
            pen.ui.icon(window, cx, x + char_w, ry, row_h, glyphs::LINK, pen.size, to.filter(|_| !look.quiet).unwrap_or(ink.secondary));
        }
        let kind_room = kind.chars().count().min(room / 2);
        lenz_gpui::text(window, cx, if *key { mb } else { m }, x + char_w * 3.5, ty, &cut(column, room.saturating_sub(kind_room + 4)), ink.normal);
        let kind = cut(kind, kind_room.max(1));
        lenz_gpui::text(window, cx, m, x + w - char_w * (kind.chars().count() as f32 + 1.0), ty, &kind, ink.secondary);
    }
    if t.columns.len() > COLUMNS {
        let ry = y + (HEAD as f32 + 1.0 + (ROW * COLUMNS as i32) as f32) * unit;
        lenz_gpui::text(window, cx, m, x + char_w * 3.5, ry + (row_h - line_h) / 2.0, &format!("and {} more", t.columns.len() - COLUMNS), ink.secondary);
    }
}
