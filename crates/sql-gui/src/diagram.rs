//! The schema diagram's canvas: each table a box of its columns (a key's marked, a reference's with an arrow), laid
//! out in a grid, and a line per foreign key from its column to the column it references, run between the boxes. The
//! selected table is lit with the lines that touch it; a click selects a table, two open it, the wheel scrolls.
use gpui::{Bounds, Context, FontWeight, MouseButton, MouseDownEvent, Pixels, ScrollEvent, Window, div, point, prelude::*, px, size};
use lenz_content::theme::{Palette, mix};
use lenz_gpui::color;
use sql_core::{Command, Diagram};

use crate::SqlWindow;

/// Where each table's box goes, from the canvas's top left, the lines between them, and the room they take.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Layout {
    /// x, y, width, height.
    pub boxes: Vec<(f32, f32, f32, f32)>,
    /// Each link's corners, from its column's box to the box it references; it runs only between the boxes.
    pub links: Vec<Vec<(f32, f32)>>,
    pub size: (f32, f32),
}

/// The widest a box gets, in characters; longer names are cut.
const BOX_CHARS: usize = 44;

/// A box's characters: its widest row (a column's mark, name and type, or the table's name), within bounds.
fn box_chars(t: &sql_core::DiagramTable) -> usize {
    t.columns.iter().map(|(name, ty, ..)| name.chars().count() + ty.chars().count() + 5)
        .chain([t.name.chars().count() + 2 + if t.view { 7 } else { 0 }]).max().unwrap_or(14).clamp(14, BOX_CHARS)
}

/// The middle of a box's row for `column`, from the box's top; its header's when the column is not there.
fn row_middle(t: &sql_core::DiagramTable, column: &str, line_h: f32) -> f32 {
    t.columns.iter().position(|c| c.0 == column).map_or(line_h * 0.625, |n| line_h * (n as f32 + 1.75))
}

/// The boxes in a grid, left to right and as many beside each other as fit in `width`: a column as wide as its widest
/// box and a row as tall as its tallest, so the gaps between them are clear all the way through for the links.
pub(crate) fn layout(d: &Diagram, width: f32, char_w: f32, line_h: f32) -> Layout {
    let (gap_x, gap_y) = (char_w * 8.0, line_h * 1.5);
    let sizes: Vec<(f32, f32)> = d.tables.iter().map(|t| (box_chars(t) as f32 * char_w + 2.0 * char_w, line_h * (t.columns.len() as f32 + 1.5))).collect();
    let widths = |n: usize| -> Vec<f32> { (0..n).map(|c| sizes.iter().skip(c).step_by(n).fold(0.0, |w, s| s.0.max(w))).collect() };
    // No box is narrower than this, so no more columns than that are worth a try.
    let most = ((width + gap_x) / (16.0 * char_w + gap_x)).floor().max(1.0) as usize;
    let across = (1..=most.min(sizes.len().max(1))).rev().find(|&n| n == 1 || widths(n).iter().sum::<f32>() + gap_x * (n as f32 - 1.0) <= width).unwrap_or(1);
    // Each column's left edge and each row's top, and where the next one would be.
    let mut lefts = vec![0.0];
    for w in widths(across) { lefts.push(lefts.last().copied().unwrap_or(0.0) + w + gap_x); }
    let mut tops = vec![0.0];
    for row in sizes.chunks(across) { tops.push(tops.last().copied().unwrap_or(0.0) + row.iter().fold(0.0, |h, s| s.1.max(h)) + gap_y); }
    let boxes: Vec<_> = sizes.iter().enumerate().map(|(i, &(w, h))| (lefts[i % across], tops[i / across], w, h)).collect();

    // Each link's way: out of a side of its box into the gap beside it and, when the other box is not at the same gap,
    // along the gap under a row to the gap beside that box. Gap `g` is left of column `g`.
    struct Way { from: (f32, f32), to: (f32, f32), gaps: (usize, usize), under: Option<usize> }
    let ways: Vec<Option<Way>> = d.links.iter().map(|((a, from), (b, to))| {
        let (&(ax, ay, aw, _), &(bx, by, bw, _)) = (boxes.get(*a)?, boxes.get(*b)?);
        let (ca, cb) = (a % across, b % across);
        // The sides facing each other; within one column both leave by the same side, the last column's by its left.
        let (right_a, right_b) = match ca.cmp(&cb) {
            std::cmp::Ordering::Less => (true, false),
            std::cmp::Ordering::Greater => (false, true),
            std::cmp::Ordering::Equal => { let right = ca == 0 || ca + 1 < across; (right, right) }
        };
        let gaps = (ca + usize::from(right_a), cb + usize::from(right_b));
        Some(Way {
            from: (if right_a { ax + aw } else { ax }, ay + row_middle(&d.tables[*a], from, line_h)),
            to: (if right_b { bx + bw } else { bx }, by + row_middle(&d.tables[*b], to, line_h)),
            gaps, under: (gaps.0 != gaps.1).then_some((a / across).min(b / across)),
        })
    }).collect();
    // Links sharing a gap run beside each other in it.
    let (mut beside, mut below) = (vec![0usize; across + 1], vec![0usize; tops.len()]);
    for w in ways.iter().flatten() {
        beside[w.gaps.0] += 1;
        if let Some(row) = w.under { beside[w.gaps.1] += 1; below[row] += 1; }
    }
    let (all_beside, all_below) = (beside.clone(), below.clone());
    let mut lane = |g: usize| { let n = beside[g]; beside[g] -= 1; lefts[g] - gap_x * n as f32 / (all_beside[g] as f32 + 1.0) };
    let mut links = Vec::with_capacity(ways.len());
    for w in ways {
        let Some(w) = w else { links.push(Vec::new()); continue };
        let x = lane(w.gaps.0);
        links.push(match w.under {
            None => vec![w.from, (x, w.from.1), (x, w.to.1), w.to],
            Some(row) => {
                let y = tops[row + 1] - gap_y * below[row] as f32 / (all_below[row] as f32 + 1.0);
                below[row] -= 1;
                let last = lane(w.gaps.1);
                vec![w.from, (x, w.from.1), (x, y), (last, y), (last, w.to.1), w.to]
            }
        });
    }
    // The room the boxes and the lines outside them take.
    let size = boxes.iter().map(|&(x, y, w, h)| (x + w, y + h)).chain(links.iter().flatten().map(|&(x, y)| (x + char_w, y + char_w)))
        .fold((0.0f32, 0.0f32), |(w, h), (x, y)| (w.max(x), h.max(y)));
    Layout { boxes, links, size }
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
    let quiet = mix(pal.border, pal.dim, 0.5);
    let lit = |((a, _), (b, _)): &((usize, String), (usize, String))| *a == d.selected || *b == d.selected;
    // The selected table's lines last, over the others.
    for on in [false, true] {
        for (_, points) in d.links.iter().zip(&layout.links).filter(|(link, _)| lit(link) == on) {
            let points: Vec<_> = points.iter().map(|&(x, y)| (ox + x, oy + y)).collect();
            let (Some(&start), Some(&end)) = (points.first(), points.last()) else { continue };
            let tone = if on { pal.accent } else { quiet };
            let mut path = gpui::PathBuilder::stroke(px(if on { 2.0 } else { 1.25 }));
            path.move_to(point(px(start.0), px(start.1)));
            for at in points.windows(3) {
                let ((ax, ay), (bx, by), (cx, cy)) = (at[0], at[1], at[2]);
                // Each corner rounded, by no more than half of a side.
                let (before, after) = ((bx - ax).abs() + (by - ay).abs(), (cx - bx).abs() + (cy - by).abs());
                let r = (before / 2.0).min(after / 2.0).min(6.0);
                if r < 0.5 { path.line_to(point(px(bx), px(by))); continue; }
                path.line_to(point(px(bx + (ax - bx) / before * r), px(by + (ay - by) / before * r)));
                path.curve_to(point(px(bx + (cx - bx) / after * r), px(by + (cy - by) / after * r)), point(px(bx), px(by)));
            }
            path.line_to(point(px(end.0), px(end.1)));
            if let Ok(path) = path.build() { window.paint_path(path, color(tone)); }
            // The referenced end: a dot on the box's edge.
            let r = 3.0;
            window.paint_quad(gpui::fill(Bounds { origin: point(px(end.0 - r), px(end.1 - r)), size: size(px(2.0 * r), px(2.0 * r)) }, color(tone)).corner_radii(px(r)));
        }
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
        // The second row's box is under the first of its column, whose width both have.
        let wide = Diagram { tables: vec![table("a", 1), table("b", 1), table(&"x".repeat(20), 1)], ..d.clone() };
        assert_eq!(layout(&wide, 480.0, 10.0, 20.0).boxes.iter().map(|b| (b.0, b.1)).collect::<Vec<_>>(), [(0.0, 0.0), (320.0, 0.0), (0.0, 80.0)]);
        // A long name widens its box, up to a bound.
        let long = Diagram { tables: vec![table(&"x".repeat(80), 1)], ..d };
        assert_eq!(layout(&long, 4000.0, 10.0, 20.0).boxes[0].2, (BOX_CHARS as f32 + 2.0) * 10.0);
    }

    /// No line crosses a box, whatever the tables' sizes, the window's width and the links; each starts at its
    /// column's row and ends at the row it references.
    #[test]
    fn links_run_between_the_boxes_from_column_to_column() {
        let sizes = [5, 4, 9, 1, 3, 12, 2];
        let tables: Vec<_> = sizes.iter().enumerate().map(|(i, &n)| table(&"t".repeat(i * 5 + 1), n)).collect();
        // Every table references every table, itself too.
        let links: Vec<_> = (0..tables.len()).flat_map(|a| (0..sizes.len()).map(move |b| ((a, format!("c{}", sizes[a] - 1)), (b, "c0".to_owned())))).collect();
        let d = Diagram { title: "t".into(), tables, links, selected: 0 };
        let mut across = std::collections::BTreeSet::new();
        for width in [100.0, 500.0, 800.0, 1200.0, 4000.0] {
            let l = layout(&d, width, 10.0, 20.0);
            across.insert(l.boxes.iter().filter(|b| b.1 == 0.0).count());
            for (link, points) in d.links.iter().zip(&l.links) {
                let ((a, _), (b, _)) = link;
                let (from, to) = (l.boxes[*a], l.boxes[*b]);
                let (start, end) = (points[0], points[points.len() - 1]);
                assert!((start.0 == from.0 || start.0 == from.0 + from.2) && start.1 == from.1 + 20.0 * (sizes[*a] as f32 + 0.75), "{link:?} {start:?}");
                assert!((end.0 == to.0 || end.0 == to.0 + to.2) && end.1 == to.1 + 35.0, "{link:?} {end:?}");
                for s in points.windows(2) {
                    assert!(s[0].0 == s[1].0 || s[0].1 == s[1].1, "{link:?} runs straight: {points:?}");
                    let ((x0, x1), (y0, y1)) = ((s[0].0.min(s[1].0), s[0].0.max(s[1].0)), (s[0].1.min(s[1].1), s[0].1.max(s[1].1)));
                    assert!(x0 >= 0.0 && x1 <= l.size.0 && y1 <= l.size.1, "{link:?} stays on the canvas");
                    for (i, &(x, y, w, h)) in l.boxes.iter().enumerate() {
                        assert!(x1 <= x || x0 >= x + w || y1 <= y || y0 >= y + h, "at {width}, {link:?} crosses table {i}: {points:?}");
                    }
                }
            }
        }
        assert!(across.contains(&1) && across.contains(&sizes.len()) && across.len() > 3, "{across:?}");
    }
}
