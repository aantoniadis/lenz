//! The schema diagram's canvas: each table a box of its columns (a key's marked, a reference's with an arrow), laid
//! out in rows, and a curve per foreign key from its column to the column it references. The selected table is lit
//! with the lines that touch it; a click selects a table, two open it, the wheel scrolls.
use gpui::{Bounds, Context, FontWeight, MouseButton, MouseDownEvent, Pixels, ScrollEvent, Window, div, point, prelude::*, px, size};
use lenz_content::theme::{Palette, mix};
use lenz_gpui::color;
use sql_core::{Command, Diagram};

use crate::SqlWindow;

/// Where each table's box goes, from the canvas's top left, and the room they take.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    /// x, y, width, height.
    pub boxes: Vec<(f32, f32, f32, f32)>,
    pub size: (f32, f32),
}

/// The widest a box gets, in characters; longer names are cut.
const BOX_CHARS: usize = 44;

/// A box's characters: its widest row (a column's mark, name and type, or the table's name), within bounds.
fn box_chars(t: &sql_core::DiagramTable) -> usize {
    t.columns.iter().map(|(name, ty, ..)| name.chars().count() + ty.chars().count() + 5)
        .chain([t.name.chars().count() + 2 + if t.view { 7 } else { 0 }]).max().unwrap_or(14).clamp(14, BOX_CHARS)
}

/// The boxes left to right, a new row when the next one does not fit in `width`; a row as tall as its tallest box.
pub(crate) fn layout(d: &Diagram, width: f32, char_w: f32, line_h: f32) -> Layout {
    let (gap_x, gap_y) = (char_w * 8.0, line_h * 1.5);
    let mut boxes = Vec::with_capacity(d.tables.len());
    let (mut x, mut y, mut row_h, mut wide) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for t in &d.tables {
        let w = box_chars(t) as f32 * char_w + 2.0 * char_w;
        let h = line_h * (t.columns.len() as f32 + 1.5);
        if x > 0.0 && x + w > width {
            (x, y) = (0.0, y + row_h + gap_y);
            row_h = 0.0;
        }
        boxes.push((x, y, w, h));
        wide = wide.max(x + w);
        x += w + gap_x;
        row_h = row_h.max(h);
    }
    Layout { boxes, size: (wide, y + row_h) }
}

/// The table whose box holds `at` (from the canvas's top left, scroll included).
pub(crate) fn table_at(layout: &Layout, at: (f32, f32)) -> Option<usize> {
    layout.boxes.iter().position(|&(x, y, w, h)| at.0 >= x && at.0 < x + w && at.1 >= y && at.1 < y + h)
}

/// `text` cut to `chars` characters with an ellipsis.
fn cut(text: &str, chars: usize) -> String {
    if text.chars().count() <= chars { return text.to_owned(); }
    let mut out: String = text.chars().take(chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

impl SqlWindow {
    /// The diagram's dialog: its title and counts, the canvas, and the keys.
    pub(crate) fn diagram_view(&mut self, d: &Diagram, palette: &Palette, width: f32, height: f32, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let (char_w, line_h) = (lenz_gpui::cell_w(self.font_size), self.line_h());
        let layout = layout(d, (width - 2.0 * char_w).max(char_w * 20.0), char_w, line_h);
        // The selected table stays in view when it changed.
        if self.diagram_seen != Some(d.selected) && let Some(&(x, y, w, h)) = layout.boxes.get(d.selected) {
            let (sx, sy) = &mut self.diagram_scroll;
            let (view_w, view_h) = (width - 2.0 * char_w, height);
            if x < *sx { *sx = x; } else if x + w > *sx + view_w { *sx = (x + w - view_w).min(x); }
            if y < *sy { *sy = y; } else if y + h > *sy + view_h { *sy = (y + h - view_h).min(y); }
            self.diagram_seen = Some(d.selected);
        }
        let (max_x, max_y) = ((layout.size.0 - width + 2.0 * char_w + char_w).max(0.0), (layout.size.1 - height + line_h).max(0.0));
        self.diagram_scroll = (self.diagram_scroll.0.clamp(0.0, max_x), self.diagram_scroll.1.clamp(0.0, max_y));
        let scroll = self.diagram_scroll;
        let at = self.diagram_at.clone();
        let (font, font_size, pal, diagram, painted) = (self.font.clone(), self.font_size, *palette, d.clone(), layout.clone());
        let canvas = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            at.set(bounds);
            window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
                paint(window, cx, &diagram, &painted, bounds, scroll, (&font, font_size, line_h), &pal);
            });
        }).size_full();
        let hint = format!("{} tables · {} references · ↑↓ select · Enter or a double click opens a table · the wheel scrolls", d.tables.len(), d.links.len());
        div()
            .id("diagram")
            .debug_selector(|| "diagram".into())
            .flex()
            .flex_col()
            .child(Self::title(d.title.clone()))
            .child(div()
                .id("diagram-canvas")
                .debug_selector(|| "diagram-canvas".into())
                .mx_2()
                .h(px(height))
                .flex_none()
                .rounded_md()
                .border_1()
                .border_color(color(palette.border))
                .bg(color(mix(palette.bg, palette.fg, 0.03)))
                .overflow_hidden()
                .child(canvas)
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    let delta = ev.delta.pixel_delta(px(this.line_h()));
                    let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
                    // Shift turns the wheel sideways.
                    let (dx, dy) = if ev.modifiers.shift && dx == 0.0 { (dy, 0.0) } else { (dx, dy) };
                    this.diagram_scroll = ((this.diagram_scroll.0 - dx).max(0.0), (this.diagram_scroll.1 - dy).max(0.0));
                    cx.stop_propagation();
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let origin = this.diagram_at.get().origin;
                    let at = (f32::from(ev.position.x - origin.x) + this.diagram_scroll.0, f32::from(ev.position.y - origin.y) + this.diagram_scroll.1);
                    let Some(i) = table_at(&layout, at) else { return };
                    // Selecting it here keeps the scroll where it is.
                    this.diagram_seen = Some(i);
                    this.command(if ev.click_count >= 2 { Command::MenuPick(i) } else { Command::MenuSelect(i) }, window, cx);
                })))
            .child(div().px_3().py_1().text_size(px(self.font_size * 0.9)).text_color(color(palette.dim)).child(hint))
    }
}

/// Paints the links, then the boxes over them.
#[allow(clippy::too_many_arguments)]
fn paint(window: &mut Window, cx: &mut gpui::App, d: &Diagram, layout: &Layout, bounds: Bounds<Pixels>, scroll: (f32, f32),
    (font, font_size, line_h): (&gpui::Font, f32, f32), pal: &Palette) {
    let char_w = lenz_gpui::cell_w(font_size);
    let (ox, oy) = (f32::from(bounds.origin.x) + char_w - scroll.0, f32::from(bounds.origin.y) + line_h * 0.5 - scroll.1);
    let m = lenz_gpui::Metrics { font, font_size, line_h, num_w: char_w };
    let bold = gpui::Font { weight: FontWeight::BOLD, ..font.clone() };
    let mb = lenz_gpui::Metrics { font: &bold, ..m };
    // A column's row's middle, by its table and name; the header's when it is not there.
    let row_y = |t: usize, column: &str| {
        let (_, y, ..) = layout.boxes[t];
        let n = d.tables[t].columns.iter().position(|c| c.0 == column).map_or(0.0, |n| n as f32 + 1.0);
        oy + y + line_h * (n + 0.5) + line_h * 0.25
    };
    let quiet = mix(pal.border, pal.dim, 0.5);
    for ((a, from), (b, to)) in &d.links {
        let (Some(&(ax, _, aw, _)), Some(&(bx, _, bw, _))) = (layout.boxes.get(*a), layout.boxes.get(*b)) else { continue };
        let lit = *a == d.selected || *b == d.selected;
        let tone = if lit { pal.accent } else { quiet };
        let (sy, ty) = (row_y(*a, from), row_y(*b, to));
        // Out of the side facing the other box; a table referencing itself loops out of its right side and back.
        let (sx, tx, out, back) = if a == b { (ax + aw, bx + bw, 1.0, 1.0) }
            else if bx + bw / 2.0 >= ax + aw / 2.0 { (ax + aw, bx, 1.0, -1.0) } else { (ax, bx + bw, -1.0, 1.0) };
        let (sx, tx) = (ox + sx, ox + tx);
        let reach = ((tx - sx).abs() / 2.0).max(char_w * 4.0);
        let mut path = gpui::PathBuilder::stroke(px(if lit { 2.0 } else { 1.25 }));
        path.move_to(point(px(sx), px(sy)));
        let mid = point(px((sx + out * reach + tx + back * reach) / 2.0), px((sy + ty) / 2.0));
        path.curve_to(mid, point(px(sx + out * reach), px(sy)));
        path.curve_to(point(px(tx), px(ty)), point(px(tx + back * reach), px(ty)));
        if let Ok(path) = path.build() { window.paint_path(path, color(tone)); }
        // The referenced end: a dot on the box's edge.
        let r = 3.0;
        window.paint_quad(gpui::fill(Bounds { origin: point(px(tx - r), px(ty - r)), size: size(px(2.0 * r), px(2.0 * r)) }, color(tone)).corner_radii(px(r)));
    }
    for (i, (t, &(x, y, w, h))) in d.tables.iter().zip(&layout.boxes).enumerate() {
        let (x, y) = (ox + x, oy + y);
        let on = i == d.selected;
        let at = Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) };
        // A soft shadow under each box, then the box, its header band and a line under it.
        window.paint_quad(gpui::fill(Bounds { origin: point(px(x + 1.0), px(y + 2.0)), ..at }, gpui::hsla(0.0, 0.0, 0.0, 0.18)).corner_radii(px(6.0)));
        window.paint_quad(gpui::quad(at, px(6.0), color(pal.bg), px(if on { 2.0 } else { 1.0 }), color(if on { pal.accent } else { pal.border }), Default::default()));
        let band = Bounds { origin: point(px(x + 1.0), px(y + 1.0)), size: size(px(w - 2.0), px(line_h * 1.25 - 1.0)) };
        let corners = gpui::Corners { top_left: px(5.0), top_right: px(5.0), ..Default::default() };
        window.paint_quad(gpui::fill(band, color(mix(pal.bg, pal.accent, if on { 0.32 } else { 0.14 }))).corner_radii(corners));
        lenz_gpui::fill(window, x + 1.0, y + line_h * 1.25, w - 2.0, 1.0, pal.border);
        let room = ((w / char_w) as usize).saturating_sub(2);
        let name = if t.view { format!("{} (view)", t.name) } else { t.name.clone() };
        lenz_gpui::text(window, cx, mb, x + char_w, y + line_h * 0.125, &cut(&name, room), if t.view { pal.syntax.type_ } else { pal.fg });
        for (n, (column, ty, key, reference)) in t.columns.iter().enumerate() {
            let ry = y + line_h * (n as f32 + 1.25) + line_h * 0.125;
            // A key's column: a filled mark in the accent and its name bold; a reference's: an arrow.
            if *key {
                let s = char_w * 0.7;
                window.paint_quad(gpui::fill(Bounds { origin: point(px(x + char_w * 0.65), px(ry + (line_h - s) / 2.0)), size: size(px(s), px(s)) }, color(pal.accent)).corner_radii(px(2.0)));
            } else if *reference {
                lenz_gpui::text(window, cx, m, x + char_w * 0.5, ry, "→", pal.syntax.type_);
            }
            let type_chars = ty.chars().count().min(room / 2);
            let name_room = room.saturating_sub(type_chars + 3);
            lenz_gpui::text(window, cx, if *key { mb } else { m }, x + char_w * 2.0, ry, &cut(column, name_room), pal.fg);
            let ty = cut(ty, type_chars.max(1));
            lenz_gpui::text(window, cx, m, x + w - char_w * (ty.chars().count() as f32 + 1.0), ry, &ty, pal.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sql_core::DiagramTable;

    fn table(name: &str, columns: usize) -> DiagramTable {
        DiagramTable { name: name.into(), table: None, view: false, columns: (0..columns).map(|n| (format!("c{n}"), "integer".into(), n == 0, false)).collect() }
    }

    #[test]
    fn boxes_fill_rows_then_wrap_and_a_click_finds_its_table() {
        let d = Diagram { title: "t".into(), tables: vec![table("a", 2), table("b", 5), table("c", 1)], links: Vec::new(), selected: 0 };
        // Each box is 16 characters (14 and its padding) of 10 pixels; two fit in 400 with the 8 between them.
        let l = layout(&d, 400.0, 10.0, 20.0);
        assert_eq!(l.boxes[0], (0.0, 0.0, 160.0, 70.0));
        assert_eq!(l.boxes[1], (240.0, 0.0, 160.0, 130.0));
        assert_eq!(l.boxes[2], (0.0, 160.0, 160.0, 50.0), "the third wraps under the taller of the first row");
        assert_eq!(l.size, (400.0, 210.0));
        assert_eq!((table_at(&l, (250.0, 100.0)), table_at(&l, (200.0, 10.0)), table_at(&l, (5.0, 170.0))), (Some(1), None, Some(2)));
        // A long name widens its box, up to a bound.
        let long = Diagram { tables: vec![table(&"x".repeat(80), 1)], ..d };
        assert_eq!(layout(&long, 4000.0, 10.0, 20.0).boxes[0].2, (BOX_CHARS as f32 + 2.0) * 10.0);
    }
}
