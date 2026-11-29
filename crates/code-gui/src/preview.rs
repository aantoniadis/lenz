//! The Markdown preview: one document's blocks in a reading column, styled and shaped by Lenz's shared reading
//! style, wrapped to the view and scrolled in pixels. Each row keeps its source line: scrolling reports the reading
//! location to the core, and switching to the source keeps the place. Layouts are shaped off the UI thread.

use std::{ops::Range, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

use gpui::{App, Bounds, Pixels, ShapedLine, TextAlign, Window, point, px};
use lenz_content::{
    markdown::{Block, BlockKind, TableAlignment},
    theme::Palette,
};
use lenz_gpui::markdown::{ReadingStyle, indent, quotes, shape};
use code_core::markdown::Preview;

/// Space around the reading column.
pub const PAD: f32 = 24.0;
/// Space inside a code block's box around its text.
const CODE_PAD: f32 = 12.0;
/// Space inside a table cell left and right of its text.
const CELL_PAD: f32 = 10.0;

pub struct Piece {
    pub x: f32,
    pub range: Range<usize>,
    pub shaped: ShapedLine,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    Text,
    /// A code block's or literal block's line, inside its box.
    Code,
    Rule,
    /// A local image drawn at this size.
    Image { block: usize, w: f32, h: f32 },
    /// One line of a table row (or the padding above or below it): the column edges, whether it is the header's,
    /// and whether a separator is drawn under it.
    Table { grid: Vec<f32>, header: bool, border: bool },
}

pub struct Row {
    pub y: f32,
    pub h: f32,
    pub block: usize,
    /// The source line this row shows (approximate inside wrapped paragraphs); never less than an earlier row's.
    pub line: usize,
    pub kind: RowKind,
    pub pieces: Vec<Piece>,
    /// Inline code, tags and highlights as rounded pills behind the text: x from the area's left, width, colour.
    pub pills: Vec<(f32, f32, u32)>,
    /// Text that is not the document's (a callout's icon or kind, the front matter's label, a code block's
    /// language, a footnote's number): x, rise above the row, shaped. It is not selected or copied.
    pub labels: Vec<(f32, f32, ShapedLine)>,
    /// A task's checkbox: x, and whether it is ticked.
    pub check: Option<(f32, bool)>,
}

/// A rounded box under the rows: a code block, a callout or a table's header.
pub struct Fill {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
}

pub struct Layout {
    pub preview: Arc<Preview>,
    pub width: f32,
    pub style: Arc<ReadingStyle>,
    pub palette: Arc<Palette>,
    /// The reading column: left edge and width.
    pub left: f32,
    pub column: f32,
    pub rows: Vec<Row>,
    /// Boxes behind the rows, in layout order (by `y`).
    pub fills: Vec<Fill>,
    pub height: f32,
}

impl Layout {
    /// Lay `preview` out for a view `width` wide; `line_of` maps a source byte to its line.
    pub fn new(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem) -> Self {
        Self::build(preview, width, style, palette, line_of, ts, false, &|| true)
    }

    /// Documentation wraps code as well as prose so narrow popups retain every character.
    pub fn popup(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, ts: &gpui::WindowTextSystem, current: &dyn Fn() -> bool) -> Self {
        Self::build(preview, width, style, palette, &|_| 0, ts, true, current)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem, popup: bool, current: &dyn Fn() -> bool) -> Self {
        // A page keeps prose to the reading measure, centred; a popup uses its whole width.
        let column = if popup { (width - 2.0 * PAD).max(1.0) } else { (width - 2.0 * PAD).min(style.column).max(40.0) };
        let left = ((width - column) / 2.0).max(PAD.min(width / 4.0));
        let mut l = Layout { preview: preview.clone(), width, style: style.clone(), palette: palette.clone(), left, column, rows: Vec::new(), fills: Vec::new(), height: PAD };
        let doc = &preview.doc;
        let s = &*style;
        let mut bold = s.body.clone();
        bold.weight = gpui::FontWeight::BOLD;
        let mut previous: Option<&BlockKind> = None;
        // The callout being laid out: its id, where its box starts and its tint.
        let mut callout: Option<(u32, f32, u32)> = None;
        // A table's column widths, kept for its later rows.
        let mut table: Option<(f32, Vec<f32>)> = None;
        for (b, block) in doc.blocks.iter().enumerate() {
            if !current() { break; }
            if callout.is_some_and(|(id, ..)| block.callout.is_none_or(|c| c.id != id)) {
                l.close_callout(&mut callout);
            }
            if !matches!(block.kind, BlockKind::TableRow { .. }) { table = None; }
            l.height += s.space_before(&block.kind, previous);
            previous = Some(&block.kind);
            let x = indent(s, left, block);
            let right = left + column - if block.callout.is_some() { s.size } else { 0.0 };
            let first = line_of(block.source.start);
            let syntax = preview.syntax.get(&b).map_or(&[][..], Vec::as_slice);
            let mut text = block.text.clone();
            if let Some(c) = block.callout.filter(|c| callout.is_none_or(|(id, ..)| id != c.id)) {
                // A callout's box, then its title row: the icon, and the title (or else the kind's name).
                let (tint, color, icon) = s.callout(&palette, c.kind);
                callout = Some((c.id, l.height, tint));
                l.height += s.size * 0.6;
                let mut labels = vec![(x, 0.0, lenz_gpui::markdown::shape_label(ts, &bold, s.size, icon, color))];
                let mut pieces = Vec::new();
                if block.runs.first().is_some_and(|r| r.style.callout_title) {
                    let end = doc.text.get(text.clone()).unwrap_or_default().find('\n').map_or(text.end, |n| text.start + n);
                    pieces.push(Piece { x: x + s.size * 1.5, range: text.start..end, shaped: shape(doc, block, text.start..end, s.size, s, &palette, ts, &[], None) });
                    text.start = (end + 1).min(text.end);
                } else {
                    labels.push((x + s.size * 1.5, 0.0, lenz_gpui::markdown::shape_label(ts, &bold, s.size, c.kind.label(), color)));
                }
                l.push(b, first, s.line, RowKind::Text, pieces, labels);
                if text.is_empty() { continue; }
            }
            match &block.kind {
                BlockKind::Rule => l.push(b, first, s.size, RowKind::Rule, Vec::new(), Vec::new()),
                BlockKind::Image { alt, .. } => match preview.images.as_ref().and_then(|i| i.get(&b)) {
                    Some(Ok(pixels)) => {
                        let (w, h) = (pixels.width() as f32, pixels.height() as f32);
                        let scale = ((right - x) / w).min(1.0);
                        l.push(b, first, h * scale + 4.0, RowKind::Image { block: b, w: w * scale, h: h * scale }, Vec::new(), Vec::new());
                    }
                    found => {
                        let why = match found {
                            Some(Err(why)) => why,
                            _ if preview.images.is_some() => "not shown",
                            _ => "loading…",
                        };
                        let label = format!("[image: {alt}] — {why}");
                        let len = label.len();
                        let shaped = ts.shape_line(label.into(), px(s.size), &[run(s.body.clone(), s.muted, len)], None);
                        l.push(b, first, s.line, RowKind::Text, vec![Piece { x, range: block.text.clone(), shaped }], Vec::new());
                    }
                },
                BlockKind::Properties if lenz_content::markdown::properties(doc.text.get(text.clone()).unwrap_or_default()).is_some() => {
                    l.properties(b, block, text, first, x, line_of, ts);
                }
                BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties => {
                    // In a box, a line per row, wrapped to it: a fenced block starts a line later.
                    let fence = usize::from(matches!(block.kind, BlockKind::Code { .. }) && doc.source[block.source.clone()].trim_start().starts_with(['`', '~']));
                    let (fs, h) = (s.size * 0.87, s.size * 0.87 * 1.55);
                    let top = l.height;
                    l.height += CODE_PAD;
                    let mut labels = Vec::new();
                    if let BlockKind::Code { language: Some(language) } = &block.kind {
                        let label = lenz_gpui::markdown::shape_label(ts, &s.body, s.size * 0.75, language, s.muted);
                        labels.push((right - 10.0 - f32::from(label.width), CODE_PAD - 1.0, label));
                    }
                    let mut at = text.start;
                    for (i, line) in doc.text.get(text.clone()).unwrap_or_default().split('\n').enumerate() {
                        if !current() { break; }
                        let range = at..at + line.len();
                        at = range.end + 1;
                        if range.is_empty() && range.end >= text.end && i > 0 {
                            break; // the final line ending
                        }
                        for (range, shaped) in wrap_rows(doc, block, range, fs, s, &palette, ts, syntax, (right - x - 2.0 * CODE_PAD).max(1.0), current) {
                            l.push(b, first + fence + i, h, RowKind::Code, vec![Piece { x: x + CODE_PAD, range, shaped }], std::mem::take(&mut labels));
                        }
                    }
                    l.height += CODE_PAD;
                    l.fills.push(Fill { x, y: top, w: right - x, h: l.height - top, color: s.code_bg });
                }
                BlockKind::TableRow { cells, .. } if popup => {
                    for cell in cells {
                        for (range, shaped) in wrap_rows(doc, block, cell.clone(), s.size, s, &palette, ts, &[], right-x, current) {
                            l.push(b, first, s.line, RowKind::Text, vec![Piece{x,range,shaped}], Vec::new());
                        }
                    }
                    if matches!(block.kind, BlockKind::TableRow { header: true, .. }) { l.push(b, first, 2.0, RowKind::Rule, Vec::new(), Vec::new()); }
                }
                BlockKind::TableRow { cells, header, alignment } => {
                    let fs = s.size * 0.93;
                    let (start, widths) = &*table.get_or_insert_with(|| {
                        // Wider than the measure when it needs to be (up to the view), centred on the column.
                        let room = if x <= left { (width - 2.0 * PAD).max(column) } else { right - x };
                        let widths = column_widths(doc, &doc.blocks[b..], fs, s, &palette, ts, room);
                        let total: f32 = widths.iter().sum::<f32>() + 2.0 * CELL_PAD * widths.len() as f32;
                        (if total > right - x { (left + (column - total) / 2.0).max(PAD.min(left)) } else { x }, widths)
                    });
                    let mut grid = vec![*start];
                    for w in widths { grid.push(grid[grid.len() - 1] + w + 2.0 * CELL_PAD); }
                    let lines: Vec<Vec<(Range<usize>, ShapedLine)>> = cells.iter().zip(widths).map(|(c, w)| wrap_rows(doc, block, c.clone(), fs, s, &palette, ts, &[], *w, current)).collect();
                    let (lh, gap) = (fs * 1.5, fs * 0.3);
                    let last = doc.blocks.get(b + 1).is_none_or(|n| !matches!(n.kind, BlockKind::TableRow { .. }));
                    let kind = |border| RowKind::Table { grid: grid.clone(), header: *header, border };
                    let top = l.height;
                    l.push(b, first, gap, kind(false), Vec::new(), Vec::new());
                    for i in 0..lines.iter().map(Vec::len).max().unwrap_or(1).max(1) {
                        let pieces = lines.iter().enumerate().filter_map(|(j, cell)| {
                            let (range, shaped) = cell.get(i)?;
                            let extra = widths[j] - f32::from(shaped.width);
                            let before = match alignment.get(j) {
                                Some(TableAlignment::Right) => extra,
                                Some(TableAlignment::Center) => extra / 2.0,
                                _ => 0.0,
                            };
                            Some(Piece { x: grid[j] + CELL_PAD + before.max(0.0), range: range.clone(), shaped: shaped.clone() })
                        }).collect();
                        l.push(b, first, lh, kind(false), pieces, Vec::new());
                    }
                    l.push(b, first, gap, kind(!last && !*header), Vec::new(), Vec::new());
                    if *header {
                        l.fills.push(Fill { x: grid[0], y: top, w: grid[grid.len() - 1] - grid[0], h: l.height - top, color: s.code_bg });
                    }
                }
                kind => {
                    let size = match kind {
                        BlockKind::Heading(n) => s.heading[usize::from(n.clamp(&1, &6) - 1)],
                        _ => s.size,
                    };
                    let height = match kind { BlockKind::Heading(_) => size * 1.3, _ => (size * 1.6).max(s.line) };
                    let rows = wrap_rows(doc, block, text.clone(), size, s, &palette, ts, &[], right-x, current);
                    for (i, (range, shaped)) in rows.into_iter().enumerate() {
                        // Lines of a wrapped paragraph: the source line its text starts on.
                        let line = if i == 0 { first } else { source_byte(doc, range.start).map_or(first, line_of) };
                        let mut labels = Vec::new();
                        if let BlockKind::Footnote { label } = kind && i == 0 {
                            labels.push((x - s.size * 1.6, 0.0, lenz_gpui::markdown::shape_label(ts, &s.body, s.size * 0.88, &format!("{label}."), s.muted)));
                        }
                        let check = match kind {
                            // In the bullet's place: the hidden bullet and `[ ] ` leave room before the text.
                            BlockKind::ListItem { checked: Some(done), .. } if range.start == block.text.start => Some((x, *done)),
                            _ => None,
                        };
                        l.push(b, line, height, RowKind::Text, vec![Piece { x, range, shaped }], labels);
                        if let Some(row) = l.rows.last_mut() { row.check = check; }
                    }
                }
            }
        }
        l.close_callout(&mut callout);
        l.height += PAD;
        l
    }

    /// Front matter as a property table: a label, then each key (muted) beside its values (tags as chips).
    #[allow(clippy::too_many_arguments)]
    fn properties(&mut self, b: usize, block: &lenz_content::markdown::Block, text: Range<usize>, first: usize, x: f32, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem) {
        let (preview, style, palette) = (self.preview.clone(), self.style.clone(), self.palette.clone());
        let (doc, s) = (&preview.doc, &*style);
        let fs = s.size * 0.9;
        let label = lenz_gpui::markdown::shape_label(ts, &s.body, s.size * 0.8, "Properties", s.muted);
        self.push(b, first, fs * 1.6, RowKind::Text, Vec::new(), vec![(x, 0.0, label)]);
        let mut rows: Vec<(usize, Piece, bool, Vec<Range<usize>>)> = Vec::new();
        let mut at = text.start;
        for line in doc.text.get(text.clone()).unwrap_or_default().split('\n') {
            let start = at;
            at += line.len() + 1;
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') { continue; }
            let lead = start + line.len() - trimmed.len();
            if let Some(item) = trimmed.strip_prefix("- ") && let Some(row) = rows.last_mut() {
                row.3.push(lead + 2..lead + 2 + item.trim_end().len());
                continue;
            }
            let Some((name, rest)) = line.split_once(':') else { continue };
            let key = start..start + name.len();
            let tags = name.trim() == "tags";
            let shaped = shape(doc, block, key.clone(), fs, s, &palette, ts, &[], Some(s.muted));
            let value = rest.trim();
            let from = key.end + 1 + (rest.len() - rest.trim_start().len());
            let values: Vec<Range<usize>> = (!value.is_empty()).then_some(from..from + value.len()).into_iter().collect();
            rows.push((source_byte(doc, start).map_or(first, line_of), Piece { x, range: key, shaped }, tags, values));
        }
        let keys = rows.iter().map(|r| f32::from(r.1.shaped.width)).fold(0.0, f32::max) + s.size * 1.6;
        for (line, key, tags, values) in rows {
            let mut pieces = vec![key];
            let mut pills = Vec::new();
            let mut vx = x + keys.max(s.size * 6.0);
            for range in values {
                let shaped = shape(doc, block, range.clone(), fs, s, &palette, ts, &[], tags.then_some(s.tag_fg));
                let w = f32::from(shaped.width);
                if tags { pills.push((vx - 6.0, w + 12.0, s.tag_bg)); }
                pieces.push(Piece { x: vx, range, shaped });
                vx += w + if tags { 18.0 } else { 14.0 };
            }
            self.push(b, line, fs * 1.6, RowKind::Text, pieces, Vec::new());
            if let Some(row) = self.rows.last_mut() { row.pills.extend(pills); }
        }
    }

    /// End the callout being laid out: space under its last row, and its box.
    fn close_callout(&mut self, callout: &mut Option<(u32, f32, u32)>) {
        if let Some((_, top, tint)) = callout.take() {
            self.height += self.style.size * 0.6;
            self.fills.push(Fill { x: self.left, y: top, w: self.column, h: self.height - top, color: tint });
        }
    }

    fn push(&mut self, block: usize, line: usize, h: f32, kind: RowKind, pieces: Vec<Piece>, labels: Vec<(f32, f32, ShapedLine)>) {
        // Rows keep source order, which finding a line's row relies on.
        let line = line.max(self.rows.last().map_or(0, |r| r.line));
        let doc = &self.preview.doc;
        let s = &*self.style;
        let mut pills = Vec::new();
        let b = &doc.blocks[block];
        if !matches!(b.kind, BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties) {
            for piece in &pieces {
                let at = b.runs.partition_point(|r| r.text.end <= piece.range.start);
                for r in b.runs[at..].iter().take_while(|r| r.text.start < piece.range.end) {
                    let color = if r.style.code { s.code_bg } else if r.style.tag { s.tag_bg } else if r.style.highlight { s.highlight } else { continue };
                    let (a, z) = (r.text.start.max(piece.range.start) - piece.range.start, r.text.end.min(piece.range.end) - piece.range.start);
                    let (ax, zx) = (f32::from(piece.shaped.x_for_index(a)), f32::from(piece.shaped.x_for_index(z)));
                    let pad = if r.style.highlight { 1.0 } else { 3.0 };
                    pills.push((piece.x + ax - pad, zx - ax + 2.0 * pad, color));
                }
            }
        }
        self.rows.push(Row { y: self.height, h, block, line, kind, pieces, pills, labels, check: None });
        self.height += h;
    }

    /// The row at `y` (clamped to the rows).
    pub fn row_at(&self, y: f32) -> Option<&Row> {
        let i = self.rows.partition_point(|r| r.y + r.h <= y);
        self.rows.get(i.min(self.rows.len().saturating_sub(1)))
    }

    /// Where source line `line` is: the top of the first row showing it or a later line.
    pub fn y_of_line(&self, line: usize) -> f32 {
        let i = self.rows.partition_point(|r| r.line < line);
        match (self.rows.get(i), i.checked_sub(1).and_then(|p| self.rows.get(p))) {
            // Inside a block whose rows start before it: that block's row.
            (Some(r), Some(p)) if r.line > line && p.line <= line => p.y,
            (Some(r), _) => r.y,
            (None, _) => self.rows.last().map_or(0.0, |r| r.y),
        }
    }

    /// The rows meeting `top..top + h`.
    pub fn visible(&self, top: f32, h: f32) -> &[Row] {
        let start = self.rows.partition_point(|r| r.y + r.h <= top);
        let end = self.rows.partition_point(|r| r.y < top + h);
        &self.rows[start..end.max(start)]
    }

    /// The rendered-text byte nearest a point (`x` from the area's left, `y` in layout coordinates: from the top of
    /// the layout), on the row there; `None` where no row holds text.
    pub fn byte_at(&self, x: f32, y: f32) -> Option<usize> {
        let row = self.row_at(y)?;
        let piece = row.pieces.iter().rev().find(|p| p.x <= x).or(row.pieces.first())?;
        let i = piece.shaped.closest_index_for_x(px(x - piece.x)).min(piece.range.len());
        Some(piece.range.start + i)
    }

    /// The rendered text of `r`: each block's part, blocks joined by line breaks (list markers are part of the text).
    pub fn text_of(&self, r: Range<usize>) -> String {
        let doc = &self.preview.doc;
        let parts: Vec<&str> = doc.blocks.iter().filter(|b| b.text.start < r.end && b.text.end > r.start).filter_map(|b| doc.text.get(b.text.start.max(r.start)..b.text.end.min(r.end))).collect();
        parts.join("\n")
    }

    /// Paint the rows meeting the view, scrolled by `top`, inside `area`, with `selection` (rendered-text bytes) over
    /// their text. `image` paints block `b`'s texture.
    pub fn paint(&self, window: &mut Window, cx: &mut App, area: Bounds<Pixels>, top: f32, selection: Option<Range<usize>>, mut image: impl FnMut(&mut Window, usize, Bounds<Pixels>)) {
        let (x0, y0, h) = (f32::from(area.origin.x), f32::from(area.origin.y), f32::from(area.size.height));
        let (s, p) = (&*self.style, &*self.palette);
        let doc = &self.preview.doc;
        for f in self.fills.iter().filter(|f| f.y < top + h && f.y + f.h > top) {
            lenz_gpui::markdown::rounded(window, x0 + f.x, y0 + f.y - top, f.w, f.h, 6.0, f.color);
        }
        for row in self.visible(top, h) {
            let y = y0 + row.y - top;
            let block = &doc.blocks[row.block];
            let pad = if block.callout.is_some() { s.size } else { 0.0 };
            for q in 0..quotes(block) {
                lenz_gpui::fill(window, x0 + self.left + pad + q as f32 * s.size + 2.0, y, 3.0, row.h, s.quote_bar);
            }
            match &row.kind {
                RowKind::Rule => lenz_gpui::fill(window, x0 + self.left, y + row.h / 2.0, self.column, 1.0, s.rule),
                RowKind::Table { grid, border, .. } => {
                    for gx in &grid[1..grid.len() - 1] {
                        lenz_gpui::fill(window, x0 + gx, y, 1.0, row.h, s.rule);
                    }
                    if *border {
                        lenz_gpui::fill(window, x0 + grid[0], y + row.h - 1.0, grid[grid.len() - 1] - grid[0], 1.0, s.rule);
                    }
                }
                RowKind::Image { block, w, h } => {
                    let x = x0 + indent(s, self.left, &doc.blocks[*block]);
                    let at = Bounds { origin: point(px(x), px(y + 2.0)), size: gpui::size(px(*w), px(*h)) };
                    lenz_gpui::image::checker(window, area, (x, y + 2.0, *w, *h));
                    image(window, *block, at);
                }
                RowKind::Text | RowKind::Code => {}
            }
            let bh = row.h * 0.8;
            for &(x, w, color) in &row.pills {
                lenz_gpui::markdown::rounded(window, x0 + x, y + (row.h - bh) / 2.0, w, bh, 4.0, color);
            }
            for (x, rise, label) in &row.labels {
                let lh = if *rise > 0.0 { s.size } else { row.h };
                let _ = label.paint(point(px(x0 + x), px(y - rise)), px(lh), TextAlign::Left, None, window, cx);
            }
            if let Some((x, done)) = row.check {
                let side = (s.size * 0.95).round();
                lenz_gpui::markdown::checkbox(window, cx, s, p.bg, x0 + x, y + (row.h - side) / 2.0, side, done);
            }
            for piece in &row.pieces {
                let at = point(px(x0 + piece.x), px(y));
                if let Some(sel) = selection.as_ref().filter(|s| s.start < piece.range.end && s.end > piece.range.start) {
                    let (a, b) = (sel.start.max(piece.range.start) - piece.range.start, sel.end.min(piece.range.end) - piece.range.start);
                    let (xa, xb) = (f32::from(piece.shaped.x_for_index(a)), f32::from(piece.shaped.x_for_index(b)));
                    lenz_gpui::fill(window, x0 + piece.x + xa, y, (xb - xa).max(2.0), row.h, p.sel_bg);
                }
                let _ = piece.shaped.paint(at, px(row.h), TextAlign::Left, None, window, cx);
            }
        }
    }
}

/// The column widths of the table starting at `rows[0]` (its consecutive rows), fitted to `room` with each cell's
/// padding: whole cells when they fit, else wrapped by [`lenz_content::markdown::table_widths`].
#[allow(clippy::too_many_arguments)]
fn column_widths(doc: &lenz_content::markdown::MarkdownDocument, rows: &[Block], fs: f32, s: &ReadingStyle, p: &Palette, ts: &gpui::WindowTextSystem, room: f32) -> Vec<f32> {
    let (mut natural, mut minimum) = (Vec::<f32>::new(), Vec::<f32>::new());
    for block in rows {
        let BlockKind::TableRow { cells, .. } = &block.kind else { break };
        natural.resize(natural.len().max(cells.len()), 0.0);
        minimum.resize(natural.len(), 0.0);
        for (j, cell) in cells.iter().enumerate() {
            let shaped = shape(doc, block, cell.clone(), fs, s, p, ts, &[], None);
            natural[j] = natural[j].max(f32::from(shaped.width));
            minimum[j] = minimum[j].max(longest_word(doc.text.get(cell.clone()).unwrap_or_default(), &shaped));
        }
    }
    let pads = 2.0 * CELL_PAD * natural.len() as f32;
    lenz_content::markdown::table_widths(&natural, &minimum, (room - pads).max(natural.len() as f32))
}

/// The widest space-separated word of `text` as `shaped` draws it.
fn longest_word(text: &str, shaped: &ShapedLine) -> f32 {
    let (mut longest, mut start) = (0.0f32, Some(0.0f32));
    for g in shaped.runs.iter().flat_map(|r| &r.glyphs) {
        let x = f32::from(g.position.x);
        if text.as_bytes().get(g.index) == Some(&b' ') {
            if let Some(a) = start.take() { longest = longest.max(x - a); }
        } else if start.is_none() {
            start = Some(x);
        }
    }
    start.map_or(longest, |a| longest.max(f32::from(shaped.width) - a))
}

/// A block's text wrapped at word boundaries into rows `width` wide: each row's range and shaped text. Each
/// source line is shaped once to choose wrap boundaries, then only its row-sized pieces.
#[allow(clippy::too_many_arguments)]
fn wrap_rows(doc: &lenz_content::markdown::MarkdownDocument, block: &Block, range: Range<usize>, size: f32, s: &ReadingStyle, p: &Palette, ts: &gpui::WindowTextSystem, syntax: &[(Range<usize>, lenz_content::highlight::Capture)], width: f32, current: &dyn Fn() -> bool) -> Vec<(Range<usize>, ShapedLine)> {
    let mut rows=Vec::new(); let mut at=range.start;
    while at<=range.end && current() {
        // Bound shaping to 4 KiB except one oversized grapheme, which must remain whole.
        let mut boundaries=vec![0]; let mut newline=0;
        let mut graphemes=doc.text.get(at..range.end).unwrap_or_default().grapheme_indices(true);
        while current() {
            let Some((offset,grapheme))=graphemes.next() else {break};
            if !current() {return rows;}
            if grapheme.contains('\n') {newline=grapheme.len();break;}
            let end=offset+grapheme.len();
            if end>4096&&offset>0 {break;}
            boundaries.push(end);
            if end>=4096 {break;}
        }
        if !current() {return rows;}
        let end=at+boundaries.last().copied().unwrap_or(0);
        let continued=newline==0&&end<range.end;
        let mut consumed=end;
        let text=doc.text.get(at..end).unwrap_or_default();
        let whole=shape(doc,block,at..end,size,s,p,ts,syntax,None);
        if f32::from(whole.width)<=width || text.is_empty() {rows.push((at..end,whole));}
        else {
            // GPUI's coordinate helpers scan glyphs; prefix maxima make repeated wraps logarithmic.
            let (mut index,mut x)=(0, f32::NEG_INFINITY);
            let glyphs:Vec<_>=whole.runs.iter().flat_map(|run|&run.glyphs).map(|glyph|{
                let gx=f32::from(glyph.position.x); index=index.max(glyph.index); x=x.max(gx); (index,x,glyph.index,gx)
            }).collect();
            let x_at=|byte|glyphs.get(glyphs.partition_point(|g|g.0<byte)).map_or(f32::from(whole.width),|g|g.3);
            let byte_at=|x:f32|{
                let i=glyphs.partition_point(|g|g.1<x);
                let Some(g)=glyphs.get(i) else{return text.len()};
                let (previous,px)=i.checked_sub(1).and_then(|i|glyphs.get(i)).map_or((0,0.0),|g|(g.2,g.3));
                if g.3-x<x-px {g.2}else{previous}
            };
            let mut start=0;
            while start<text.len() && current() {
                let limit=x_at(start)+width.max(0.0);
                let target=byte_at(limit).min(text.len()).max(start);
                let mut boundary=boundaries.partition_point(|b|*b<=target).saturating_sub(1);
                let mut stop=boundaries.get(boundary).copied().unwrap_or(start);
                while stop>start&&x_at(stop)>limit {boundary=boundary.saturating_sub(1);stop=boundaries.get(boundary).copied().unwrap_or(start);}
                if let Some(space)=text.get(start..stop).unwrap_or_default().rfind(' ').filter(|&n|n>0 && (stop<text.len() || continued)) {
                    stop=boundaries.get(boundaries.partition_point(|b|*b<=start+space+1).saturating_sub(1)).copied().unwrap_or(start);
                }
                if stop<=start {stop=boundaries.get(boundaries.partition_point(|b|*b<=start)).copied().unwrap_or(text.len());}
                // Shape the unfinished last wrap with its continuation in the next bounded chunk.
                if continued && stop==text.len() && start>0 {consumed=at+start;break;}
                let mut part=at+start..at+stop;
                let mut shaped=shape(doc,block,part.clone(),size,s,p,ts,syntax,None);
                if f32::from(shaped.width)>width {
                    // Standalone shaping can change kerning or bidi advances at a wrap boundary.
                    let mut low=boundaries.partition_point(|b|*b<=start);
                    let mut high=boundaries.partition_point(|b|*b<=stop).saturating_sub(1);
                    while low<high&&current() {
                        let mid=low+(high-low).div_ceil(2);
                        let end=boundaries.get(mid).copied().unwrap_or(stop);
                        let trial=shape(doc,block,at+start..at+end,size,s,p,ts,syntax,None);
                        if f32::from(trial.width)<=width {low=mid;} else {high=mid-1;}
                    }
                    stop=boundaries.get(low).copied().unwrap_or(stop);
                    part=at+start..at+stop;
                    shaped=shape(doc,block,part.clone(),size,s,p,ts,syntax,None);
                }
                rows.push((part,shaped));
                start=stop;
            }
        }
        if newline>0 {at=end+newline;} else if consumed<range.end {at=consumed;} else {break;}
    }
    rows
}

/// The source byte rendered text byte `at` comes from, when it maps directly.
fn source_byte(doc: &lenz_content::markdown::MarkdownDocument, at: usize) -> Option<usize> {
    let seg = doc.segments.get(doc.segments.partition_point(|s| s.text.end <= at))?;
    match &seg.origin {
        lenz_content::markdown::Origin::Direct(src) | lenz_content::markdown::Origin::Normalized(src) if seg.text.start <= at => Some(src.start + (at - seg.text.start).min(src.len())),
        _ => None,
    }
}

fn run(font: gpui::Font, color: u32, len: usize) -> gpui::TextRun {
    gpui::TextRun { len, font, color: gpui::rgb(color).into(), background_color: None, underline: None, strikethrough: None }
}
