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
/// Space inside a code block's box around its text, and the height of its header.
const CODE_PAD: f32 = 14.0;
const CODE_BAR: f32 = 30.0;
/// Space between a table's columns.
const CELL_GAP: f32 = 20.0;
/// The outline rail's width and the height of one of its entries.
pub const RAIL: f32 = 240.0;
const RAIL_ROW: f32 = 26.0;
const RAIL_TOP: f32 = 30.0;

/// What a layout is for: a file's preview page (with its title block, code headers and outline), a hover's
/// documentation, or a completion's (which wraps everything to a narrow popup).
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode { Page, Hover, Popup }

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
    /// One line of a table row.
    Table { header: bool },
}

pub struct Row {
    pub y: f32,
    pub h: f32,
    // read by the adapter's tests
    #[allow(dead_code)]
    pub block: usize,
    /// The source line this row shows (approximate inside wrapped paragraphs); never less than an earlier row's.
    pub line: usize,
    pub kind: RowKind,
    pub pieces: Vec<Piece>,
    /// Inline code, tags and highlights as rounded pills behind the text: x from the area's left, width, colour,
    /// and whether it is an outline rather than a fill.
    pub pills: Vec<(f32, f32, u32, bool)>,
    /// Text that is not the document's (a callout's icon or kind, a code block's language, a footnote's number, a
    /// caption, a count): x, rise above the row, shaped. It is not selected or copied.
    pub labels: Vec<(f32, f32, ShapedLine)>,
    /// A task's checkbox: x, and whether it is ticked.
    pub check: Option<(f32, bool)>,
    /// A section's task progress beside its heading: x, and the part done (0 to 1).
    pub meter: Option<(f32, f32)>,
    /// A callout's icon before its title: x, its kind and colour.
    pub icon: Option<(f32, lenz_content::markdown::CalloutKind, u32)>,
}

/// A rounded box under the rows: a code block or a callout.
pub struct Fill {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub color: u32,
    pub border: Option<u32>,
}

/// A code block's Copy button: the block, and where it is (layout coordinates).
pub struct CopyButton {
    pub block: usize,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// A heading in the outline rail: its level, where its section starts, and its name as drawn (plain and current).
pub struct OutlineItem {
    pub level: u8,
    pub y: f32,
    normal: ShapedLine,
    current: ShapedLine,
}

/// The rail's own scroll after the wheel or its thumb moved it (adapter state, like the page's `top`): kept while the
/// page is read in the same section; once the reading moves on, the rail follows the entry being read again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailScroll {
    pub offset: f32,
    pub section: Option<usize>,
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
    /// Boxes behind the rows, and straight rules (x, y, width, thickness, colour), in layout order (by `y`).
    pub fills: Vec<Fill>,
    pub rules: Vec<(f32, f32, f32, f32, u32)>,
    pub copies: Vec<CopyButton>,
    copy_label: Option<[ShapedLine; 2]>,
    /// The document's headings, when the view is wide enough for the outline rail beside the column.
    pub outline: Vec<OutlineItem>,
    pub rail: bool,
    pub height: f32,
}

impl Layout {
    /// Lay `preview` out as a file's page for a view `width` wide; `line_of` maps a source byte to its line.
    pub fn new(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem) -> Self {
        Self::build(preview, width, style, palette, line_of, ts, Mode::Page, &|| true)
    }

    /// A hover's documentation: the page's elements without its title block, code headers or outline.
    pub fn hover(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, ts: &gpui::WindowTextSystem) -> Self {
        Self::build(preview, width, style, palette, &|_| 0, ts, Mode::Hover, &|| true)
    }

    /// Documentation wraps code as well as prose so narrow popups retain every character.
    pub fn popup(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, ts: &gpui::WindowTextSystem, current: &dyn Fn() -> bool) -> Self {
        Self::build(preview, width, style, palette, &|_| 0, ts, Mode::Popup, current)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(preview: Arc<Preview>, width: f32, style: Arc<ReadingStyle>, palette: Arc<Palette>, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem, mode: Mode, current: &dyn Fn() -> bool) -> Self {
        let (page, popup) = (mode == Mode::Page, mode == Mode::Popup);
        let doc = &preview.doc;
        let s = &*style;
        // The outline rail takes the right of a view wide enough for it beside the whole reading column.
        let rail = page && width >= s.column + RAIL + 4.0 * PAD && doc.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Heading(_))).nth(1).is_some();
        let room = if rail { width - RAIL } else { width };
        // A page keeps prose to the reading measure, centred; a popup uses its whole width.
        let column = if popup { (room - 2.0 * PAD).max(1.0) } else { (room - 2.0 * PAD).min(s.column).max(40.0) };
        let left = ((room - column) / 2.0).max(PAD.min(room / 4.0));
        let mut l = Layout {
            preview: preview.clone(), width, style: style.clone(), palette: palette.clone(), left, column, rows: Vec::new(), fills: Vec::new(), rules: Vec::new(),
            copies: Vec::new(), copy_label: None, outline: Vec::new(), rail, height: if page { PAD * 1.5 } else { PAD },
        };
        let mut bold = s.body.clone();
        bold.weight = gpui::FontWeight::SEMIBOLD;
        let small = s.size * 0.81;
        if page { l.copy_label = Some(["Copy", "Copied"].map(|label| lenz_gpui::markdown::shape_label(ts, &s.body, small * 0.92, label, s.heading_color))); }
        let text_of = |r: &Range<usize>| doc.text.get(r.clone()).unwrap_or_default();
        // Front matter leads a page as a line under its title (when a title follows it), else at the top.
        let front = page && doc.blocks.first().is_some_and(|b| matches!(b.kind, BlockKind::Properties) && lenz_content::markdown::properties(text_of(&b.text)).is_some());
        let titled_front = front && doc.blocks.get(1).is_some_and(|b| matches!(b.kind, BlockKind::Heading(1)));
        let mut previous: Option<&BlockKind> = None;
        // The callout being laid out: its id, where its box starts and its tint; and the callouts given a title row
        // (an outer callout resumed after an inner one is not titled again).
        let mut callout: Option<(u32, f32, u32)> = None;
        let mut titled = std::collections::HashSet::new();
        // A table's left edge and column widths, kept for its later rows.
        let mut table: Option<(f32, Vec<f32>)> = None;
        for (b, block) in doc.blocks.iter().enumerate() {
            if !current() { break; }
            if b == 0 && front {
                if !titled_front {
                    l.front_matter(0, line_of, ts);
                    previous = Some(&block.kind);
                }
                continue;
            }
            if callout.is_some_and(|(id, ..)| block.callout.is_none_or(|c| c.id != id)) {
                l.close_callout(&mut callout);
            }
            // A table ends at a block that is not a row of it, or at the header of another table right after it.
            if !matches!(block.kind, BlockKind::TableRow { header: false, .. }) && let Some((start, widths)) = table.take() {
                let right = start + widths.iter().sum::<f32>() + CELL_GAP * widths.len().saturating_sub(1) as f32;
                l.rules.push((start, l.height, right - start, 1.5, s.rule_strong));
                if matches!(block.kind, BlockKind::TableRow { .. }) { l.height += s.size; }
            }
            l.height += s.space_before(&block.kind, previous);
            previous = Some(&block.kind);
            let quoted = quotes(block) > 0 && !popup;
            // A quotation is set in from the text, each level further; a callout pads its box.
            let x = indent(s, left, block) + if quoted { quotes(block) as f32 * s.size * 0.75 } else { 0.0 };
            let right = left + column - if block.callout.is_some() { s.size } else { 0.0 };
            let first = line_of(block.source.start);
            let syntax = preview.syntax.get(&b).map_or(&[][..], Vec::as_slice);
            let mut text = block.text.clone();
            if let Some(c) = block.callout.filter(|c| callout.is_none_or(|(id, ..)| id != c.id)) {
                // A callout's box, then (the first time) its title row: the icon, and the title or else its kind.
                let (tint, ..) = s.callout(&palette, c.kind);
                callout = Some((c.id, l.height, tint));
                l.height += s.size * 0.7;
            }
            if let Some(c) = block.callout.filter(|c| titled.insert(c.id)) {
                let (_, color, _) = s.callout(&palette, c.kind);
                let mut labels = Vec::new();
                let mut pieces = Vec::new();
                if block.runs.first().is_some_and(|r| r.style.callout_title) {
                    let end = text_of(&text).find('\n').map_or(text.end, |n| text.start + n);
                    pieces.push(Piece { x: x + s.size * 1.5, range: text.start..end, shaped: shape(doc, block, text.start..end, s.size * 0.9, s, &palette, ts, &[], None) });
                    text.start = (end + 1).min(text.end);
                } else {
                    labels.push((x + s.size * 1.5, 0.0, lenz_gpui::markdown::shape_label(ts, &bold, s.size * 0.9, c.kind.label(), color)));
                }
                l.push(b, first, s.line * 0.95, RowKind::Text, pieces, labels);
                if let Some(row) = l.rows.last_mut() { row.icon = Some((x, c.kind, color)); }
                if text.is_empty() { continue; }
            }
            match &block.kind {
                BlockKind::Rule => l.push(b, first, s.size, RowKind::Rule, Vec::new(), Vec::new()),
                BlockKind::Image { alt, .. } => match preview.images.as_ref().and_then(|i| i.get(&b)) {
                    Some(Ok(pixels)) => {
                        let (w, h) = (pixels.width() as f32, pixels.height() as f32);
                        let scale = ((right - x) / w).min(1.0);
                        l.push(b, first, h * scale + 4.0, RowKind::Image { block: b, w: w * scale, h: h * scale }, Vec::new(), Vec::new());
                        // Its description as a caption, centred under it.
                        if page && !alt.trim().is_empty() {
                            let caption = lenz_gpui::markdown::shape_label(ts, &s.body, small, alt.trim(), s.muted);
                            let cx = x + ((w * scale - f32::from(caption.width)) / 2.0).max(0.0);
                            l.height += s.size * 0.4;
                            l.push(b, first, small * 1.6, RowKind::Text, Vec::new(), vec![(cx, 0.0, caption)]);
                        }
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
                BlockKind::Properties if lenz_content::markdown::properties(text_of(&text)).is_some() => {
                    l.properties(b, block, text, first, x, line_of, ts);
                }
                BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties => {
                    // In a box, a line per row, wrapped to it: a fenced block starts a line later.
                    let fence = usize::from(matches!(block.kind, BlockKind::Code { .. }) && doc.source[block.source.clone()].trim_start().starts_with(['`', '~']));
                    let (fs, h) = (s.size * 0.85, s.size * 0.85 * 1.6);
                    let top = l.height;
                    let language = match &block.kind { BlockKind::Code { language } => language.as_deref(), _ => None };
                    let mut labels = Vec::new();
                    if page && matches!(block.kind, BlockKind::Code { .. }) {
                        // A header: the language, and Copy at its right.
                        let name = lenz_gpui::markdown::shape_label(ts, &s.mono, s.size * 0.72, language.unwrap_or("text"), s.muted);
                        l.push(b, first, CODE_BAR, RowKind::Text, Vec::new(), vec![(x + CODE_PAD, 0.0, name)]);
                        let w = l.copy_label.as_ref().map_or(0.0, |c| f32::from(c[1].width)) + 18.0;
                        l.copies.push(CopyButton { block: b, x: right - w - 6.0, y: top + 4.0, w, h: CODE_BAR - 8.0 });
                        l.rules.push((x, l.height, right - x, 1.0, s.block_border));
                        l.height += 1.0;
                    } else if let Some(language) = language {
                        let label = lenz_gpui::markdown::shape_label(ts, &s.body, s.size * 0.75, language, s.muted);
                        labels.push((right - 10.0 - f32::from(label.width), CODE_PAD - 3.0, label));
                    }
                    l.height += CODE_PAD - 2.0;
                    let mut at = text.start;
                    for (i, line) in text_of(&text).split('\n').enumerate() {
                        if !current() { break; }
                        let range = at..at + line.len();
                        at = range.end + 1;
                        if range.is_empty() && range.end >= text.end && i > 0 {
                            break; // the final line ending
                        }
                        for (range, shaped) in wrap_rows(doc, block, range, fs, s, &palette, ts, syntax, (right - x - 2.0 * CODE_PAD).max(1.0), None, current) {
                            l.push(b, first + fence + i, h, RowKind::Code, vec![Piece { x: x + CODE_PAD, range, shaped }], std::mem::take(&mut labels));
                        }
                    }
                    l.height += CODE_PAD;
                    l.fills.push(Fill { x, y: top, w: right - x, h: l.height - top, color: s.block_bg, border: Some(s.block_border) });
                }
                BlockKind::TableRow { cells, .. } if popup => {
                    for cell in cells {
                        for (range, shaped) in wrap_rows(doc, block, cell.clone(), s.size, s, &palette, ts, &[], right-x, None, current) {
                            l.push(b, first, s.line, RowKind::Text, vec![Piece{x,range,shaped}], Vec::new());
                        }
                    }
                    if matches!(block.kind, BlockKind::TableRow { header: true, .. }) { l.push(b, first, 2.0, RowKind::Rule, Vec::new(), Vec::new()); }
                }
                BlockKind::TableRow { cells, header, alignment } => {
                    // Ruled, not boxed: a heavy rule opens and closes the table, a lighter one closes its header,
                    // hairlines part its rows.
                    let fs = if *header { small } else { s.size * 0.91 };
                    let opened = table.is_none();
                    let (start, widths) = &*table.get_or_insert_with(|| {
                        // As wide as the text; only a table of many columns may be wider (ten ems a column, up to
                        // the view), centred on the column.
                        let view = if x <= left { (room - 2.0 * PAD).max(column) } else { right - x };
                        let room = lenz_content::markdown::table_room(cells.len(), right - x, view, s.size * 10.0 + CELL_GAP);
                        let widths = column_widths(doc, &doc.blocks[b..], s.size * 0.91, s, &palette, ts, room);
                        let total: f32 = widths.iter().sum::<f32>() + CELL_GAP * widths.len().saturating_sub(1) as f32;
                        (if total > right - x { (left + (column - total) / 2.0).max(PAD.min(left)) } else { x }, widths)
                    });
                    let mut grid = vec![*start];
                    for w in widths { grid.push(grid[grid.len() - 1] + w + CELL_GAP); }
                    let span = grid[grid.len() - 1] - CELL_GAP - grid[0];
                    if opened { l.rules.push((grid[0], l.height, span, 1.5, s.rule_strong)); }
                    let lines: Vec<Vec<(Range<usize>, ShapedLine)>> = cells.iter().zip(widths).map(|(c, w)| wrap_rows(doc, block, c.clone(), fs, s, &palette, ts, &[], *w, header.then_some(s.muted), current)).collect();
                    let (lh, gap) = (s.size * 0.91 * 1.55, s.size * 0.55);
                    let last = doc.blocks.get(b + 1).is_none_or(|n| !matches!(n.kind, BlockKind::TableRow { header: false, .. }));
                    l.height += gap;
                    for i in 0..lines.iter().map(Vec::len).max().unwrap_or(1).max(1) {
                        let pieces = lines.iter().enumerate().filter_map(|(j, cell)| {
                            let (range, shaped) = cell.get(i)?;
                            let extra = widths[j] - f32::from(shaped.width);
                            let before = match alignment.get(j) {
                                Some(TableAlignment::Right) => extra,
                                Some(TableAlignment::Center) => extra / 2.0,
                                _ => 0.0,
                            };
                            Some(Piece { x: grid[j] + before.max(0.0), range: range.clone(), shaped: shaped.clone() })
                        }).collect();
                        l.push(b, first, lh, RowKind::Table { header: *header }, pieces, Vec::new());
                    }
                    l.height += gap;
                    if !last { l.rules.push((grid[0], l.height, span, 1.0, if *header { s.rule_strong } else { s.rule })); }
                }
                kind => {
                    let size = match kind {
                        BlockKind::Heading(n) => s.heading[usize::from(n.clamp(&1, &6) - 1)],
                        _ if quoted => s.size * 1.15,
                        _ => s.size,
                    };
                    let height = match kind { BlockKind::Heading(_) => size * 1.28, _ if quoted => size * 1.5, _ => s.line };
                    let heading_row = l.rows.len();
                    let rows = wrap_rows(doc, block, text.clone(), size, s, &palette, ts, &[], right-x, None, current);
                    let mut end = x;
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
                        end = x + f32::from(shaped.width);
                        l.push(b, line, height, RowKind::Text, vec![Piece { x, range, shaped }], labels);
                        if let Some(row) = l.rows.last_mut() { row.check = check; }
                    }
                    if let (true, BlockKind::Heading(level)) = (page, kind) {
                        // How far its section's tasks have come, beside the heading.
                        let tasks: Vec<bool> = doc.blocks[b + 1..].iter().take_while(|n| !matches!(n.kind, BlockKind::Heading(_))).filter_map(|n| match n.kind { BlockKind::ListItem { checked, .. } => checked, _ => None }).collect();
                        if !tasks.is_empty() && let Some(row) = l.rows.last_mut() {
                            let done = tasks.iter().filter(|d| **d).count();
                            row.meter = Some((end + 14.0, done as f32 / tasks.len() as f32));
                            row.labels.push((end + 14.0 + 54.0 + 10.0, 0.0, lenz_gpui::markdown::shape_label(ts, &s.body, s.size * 0.75, &format!("{done} of {}", tasks.len()), s.muted)));
                        }
                        if rail && let Some(row) = l.rows.get(heading_row) {
                            let name = text_of(&text).lines().next().unwrap_or_default();
                            let label = |color| lenz_gpui::markdown::shape_label(ts, &s.body, small, name, color);
                            l.outline.push(OutlineItem { level: *level, y: row.y, normal: label(s.muted), current: label(s.heading_color) });
                        }
                        if b == 1 && titled_front { l.front_matter(0, line_of, ts); }
                    }
                }
            }
        }
        if let Some((start, widths)) = table.take() {
            let right = start + widths.iter().sum::<f32>() + CELL_GAP * widths.len().saturating_sub(1) as f32;
            l.rules.push((start, l.height, right - start, 1.5, s.rule_strong));
        }
        l.close_callout(&mut callout);
        l.height += PAD;
        l
    }

    /// Front matter on a page: one quiet line (its status and tags as chips, other keys beside their values, the
    /// reading time at its right) over a rule, or the property table when it is too long for a line.
    fn front_matter(&mut self, b: usize, line_of: &dyn Fn(usize) -> usize, ts: &gpui::WindowTextSystem) {
        let (preview, style, palette) = (self.preview.clone(), self.style.clone(), self.palette.clone());
        let (doc, s) = (&preview.doc, &*style);
        let Some(block) = doc.blocks.get(b) else { return };
        let first = line_of(block.source.start);
        let fs = s.size * 0.81;
        let x0 = self.left;
        // Each key with its values, as `properties` reads them: `key: value`, `key: [a, b]` or `- item` lines.
        let mut keys: Vec<(Range<usize>, Vec<Range<usize>>)> = Vec::new();
        let mut at = block.text.start;
        for line in doc.text.get(block.text.clone()).unwrap_or_default().split('\n') {
            let start = at;
            at += line.len() + 1;
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') { continue; }
            let lead = start + line.len() - trimmed.len();
            if let Some(item) = trimmed.strip_prefix("- ") && let Some(key) = keys.last_mut() {
                key.1.push(lead + 2..lead + 2 + item.trim_end().len());
                continue;
            }
            let Some((name, rest)) = line.split_once(':') else { continue };
            let from = start + name.len() + 1 + (rest.len() - rest.trim_start().len());
            let value = rest.trim();
            let mut values = Vec::new();
            if let Some(list) = value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                // Slicing a flow list by its commas keeps each item's own range.
                let mut item = from + 1;
                for part in list.split(',') {
                    let trimmed = part.trim().trim_matches(['"', '\'']);
                    let offset = part.find(trimmed).unwrap_or(0);
                    if !trimmed.is_empty() { values.push(item + offset..item + offset + trimmed.len()); }
                    item += part.len() + 1;
                }
            } else if !value.is_empty() {
                values.push(from..from + value.len());
            }
            keys.push((start..start + name.len(), values));
        }
        let words = doc.text.split_whitespace().count();
        let time = lenz_gpui::markdown::shape_label(ts, &s.body, fs, &format!("{} min read", words.div_ceil(200).max(1)), s.muted);
        let (mut pieces, mut pills, mut x) = (Vec::new(), Vec::new(), x0);
        for (key, values) in &keys {
            let name = doc.text.get(key.clone()).unwrap_or_default().trim();
            let chips = name == "tags" || name == "status";
            if !chips {
                let shaped = shape(doc, block, key.clone(), fs, s, &palette, ts, &[], Some(s.muted));
                x += f32::from(shaped.width) + 6.0;
                pieces.push(Piece { x: x - f32::from(shaped.width) - 6.0, range: key.clone(), shaped });
            }
            for value in values {
                let shaped = shape(doc, block, value.clone(), fs, s, &palette, ts, &[], Some(if chips { s.text } else { s.muted }));
                let w = f32::from(shaped.width);
                if chips {
                    pills.push((x, w + 16.0, if name == "status" { s.rule_strong } else { s.tag_bg }, name == "status"));
                    pieces.push(Piece { x: x + 8.0, range: value.clone(), shaped });
                    x += w + 16.0 + 8.0;
                } else {
                    pieces.push(Piece { x, range: value.clone(), shaped });
                    x += w + 8.0;
                }
            }
            x += 6.0;
        }
        if keys.len() > 6 || x + f32::from(time.width) + 16.0 > x0 + self.column {
            self.height += s.size * 0.9;
            return self.properties(b, block, block.text.clone(), first, x0, line_of, ts);
        }
        self.height += s.size * 0.75;
        let right = x0 + self.column - f32::from(time.width);
        self.push(b, first, fs * 1.9, RowKind::Text, pieces, vec![(right, 0.0, time)]);
        if let Some(row) = self.rows.last_mut() { row.pills = pills; }
        self.height += s.size * 1.0;
        self.push(b, first, 1.0, RowKind::Rule, Vec::new(), Vec::new());
        self.height += s.size * 0.4;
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
                if tags { pills.push((vx - 6.0, w + 12.0, s.tag_bg, false)); }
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
            self.height += self.style.size * 0.8;
            self.fills.push(Fill { x: self.left, y: top, w: self.column, h: self.height - top, color: tint, border: Some(self.style.callout_border) });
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
                    pills.push((piece.x + ax - pad, zx - ax + 2.0 * pad, color, false));
                }
            }
        }
        self.rows.push(Row { y: self.height, h, block, line, kind, pieces, pills, labels, check: None, meter: None, icon: None });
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
            // The first row: the page's top, with the space above it.
            (Some(_), None) => 0.0,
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

    /// The code block whose Copy button is at a point (`x` from the area's left, `y` in layout coordinates).
    pub fn copy_at(&self, x: f32, y: f32) -> Option<usize> {
        self.copies.iter().find(|c| x >= c.x && x < c.x + c.w && y >= c.y && y < c.y + c.h).map(|c| c.block)
    }

    /// The outline entry a view `h` tall scrolled to `top` is reading: the last heading at or above a little below
    /// its top; at the page's end, where a short last section cannot reach the top, the last heading in view.
    pub fn section_at(&self, top: f32, h: f32) -> Option<usize> {
        let reach = if top > 0.0 && top + h >= self.height - 1.0 { top + h } else { top + self.style.line * 1.5 };
        self.outline.iter().rposition(|o| o.y <= reach).or((!self.outline.is_empty()).then_some(0))
    }

    /// The rail's whole list, in pixels.
    fn rail_total(&self) -> f32 {
        RAIL_TOP + self.outline.len() as f32 * RAIL_ROW + PAD
    }

    /// How far the rail's own list is scrolled in a view `h` tall scrolled to `top`: where the wheel or the thumb put
    /// it while the page is still read in the same section, else so the entry being read stays in view.
    pub fn rail_scroll(&self, top: f32, h: f32, manual: Option<RailScroll>) -> f32 {
        let most = (self.rail_total() - h).max(0.0);
        let section = self.section_at(top, h);
        if let Some(m) = manual.filter(|m| m.section == section) { return m.offset.clamp(0.0, most); }
        let current = section.unwrap_or(0) as f32 * RAIL_ROW;
        (current - (h - RAIL_ROW) / 2.0).clamp(0.0, most)
    }

    /// The rail scrolled to `offset` (clamped), held while the page stays in its current section.
    pub fn rail_scrolled(&self, top: f32, h: f32, offset: f32) -> RailScroll {
        RailScroll { offset: offset.clamp(0.0, (self.rail_total() - h).max(0.0)), section: self.section_at(top, h) }
    }

    /// The list's extent for the shared scrollbar, in whole pixels.
    fn rail_list(&self, scroll: f32, h: f32) -> lenz_gpui::popup::Scrolled {
        lenz_gpui::popup::Scrolled { total: self.rail_total().ceil() as usize, first: scroll.round() as usize, visible: h.floor().max(0.0) as usize }
    }

    /// The rail's scrollbar thumb (`x`, `y`, height, from the area's origin) when its headings overflow a view `h`
    /// tall: the popups' thumb, at the rail's right edge.
    pub fn rail_thumb(&self, top: f32, h: f32, manual: Option<RailScroll>) -> Option<(f32, f32, f32)> {
        if !self.rail { return None; }
        lenz_gpui::popup::thumb(self.width - RAIL, 0.0, RAIL, h, self.rail_list(self.rail_scroll(top, h, manual), h))
    }

    /// Whether (`x`, `y`) is on the rail's thumb, a little wider than drawn so it is easy to take.
    pub fn on_rail_thumb(&self, x: f32, y: f32, top: f32, h: f32, manual: Option<RailScroll>) -> Option<f32> {
        let (tx, ty, th) = self.rail_thumb(top, h, manual)?;
        (x >= tx - 4.0 && x <= self.width && y >= ty && y <= ty + th).then_some(y - ty)
    }

    /// The rail's offset when its thumb's top is dragged to `thumb_y` in a view `h` tall.
    pub fn rail_offset_at(&self, thumb_y: f32, top: f32, h: f32, manual: Option<RailScroll>) -> f32 {
        let list = self.rail_list(self.rail_scroll(top, h, manual), h);
        lenz_gpui::popup::first_at(thumb_y, h, list) as f32
    }

    /// The outline entry at a point of the rail (`x`, `y` from the area's origin), in a view `h` tall scrolled to `top`.
    pub fn outline_at(&self, x: f32, y: f32, top: f32, h: f32, manual: Option<RailScroll>) -> Option<&OutlineItem> {
        if !self.rail || x < self.width - RAIL { return None; }
        let i = ((y + self.rail_scroll(top, h, manual) - RAIL_TOP) / RAIL_ROW).floor();
        (i >= 0.0).then(|| self.outline.get(i as usize)).flatten()
    }

    /// Whether `x` (from the area's origin) is over the outline rail.
    pub fn on_rail(&self, x: f32) -> bool {
        self.rail && x >= self.width - RAIL && x < self.width
    }

    /// Paint the rows meeting the view, scrolled by `top`, inside `area`, with `selection` (rendered-text bytes) over
    /// their text. `image` paints block `b`'s texture.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&self, window: &mut Window, cx: &mut App, area: Bounds<Pixels>, top: f32, selection: Option<Range<usize>>, copied: Option<usize>, mut image: impl FnMut(&mut Window, usize, Bounds<Pixels>)) {
        let (x0, y0, h) = (f32::from(area.origin.x), f32::from(area.origin.y), f32::from(area.size.height));
        let (s, p) = (&*self.style, &*self.palette);
        let doc = &self.preview.doc;
        for f in self.fills.iter().filter(|f| f.y < top + h && f.y + f.h > top) {
            lenz_gpui::markdown::panel(window, x0 + f.x, y0 + f.y - top, f.w, f.h, 8.0, f.color, f.border);
        }
        for &(x, y, w, thickness, color) in self.rules.iter().filter(|r| r.1 < top + h && r.1 + r.3 > top) {
            lenz_gpui::fill(window, x0 + x, y0 + y - top, w, thickness, color);
        }
        for c in self.copies.iter().filter(|c| c.y < top + h && c.y + c.h > top) {
            lenz_gpui::markdown::rounded(window, x0 + c.x, y0 + c.y - top, c.w, c.h, 4.0, s.code_bg);
            if let Some(labels) = &self.copy_label {
                let label = &labels[usize::from(copied == Some(c.block))];
                let _ = label.paint(point(px(x0 + c.x + (c.w - f32::from(label.width)) / 2.0), px(y0 + c.y - top)), px(c.h), TextAlign::Left, None, window, cx);
            }
        }
        for row in self.visible(top, h) {
            let y = y0 + row.y - top;
            match &row.kind {
                RowKind::Rule => lenz_gpui::fill(window, x0 + self.left, y + (row.h / 2.0).floor(), self.column, 1.0, s.rule),
                RowKind::Image { block, w, h } => {
                    let x = x0 + indent(s, self.left, &doc.blocks[*block]);
                    let at = Bounds { origin: point(px(x), px(y + 2.0)), size: gpui::size(px(*w), px(*h)) };
                    lenz_gpui::image::checker(window, area, (x, y + 2.0, *w, *h));
                    image(window, *block, at);
                }
                RowKind::Text | RowKind::Code | RowKind::Table { .. } => {}
            }
            let bh = (row.h * 0.8).min(s.line * 0.84);
            for &(x, w, color, outlined) in &row.pills {
                let (px0, py0) = (x0 + x, y + (row.h - bh) / 2.0);
                if outlined {
                    lenz_gpui::markdown::panel(window, px0, py0, w, bh, bh / 2.0, p.bg, Some(color));
                } else {
                    lenz_gpui::markdown::rounded(window, px0, py0, w, bh, if row.kind == RowKind::Text && row.h < s.line { bh / 2.0 } else { 4.0 }, color);
                }
            }
            if let Some((x, done)) = row.meter {
                let my = y + row.h / 2.0;
                lenz_gpui::markdown::rounded(window, x0 + x, my, 54.0, 4.0, 2.0, s.code_bg);
                lenz_gpui::markdown::rounded(window, x0 + x, my, 54.0 * done, 4.0, 2.0, s.check);
            }
            for (x, rise, label) in &row.labels {
                let lh = if *rise > 0.0 { s.size } else { row.h };
                let _ = label.paint(point(px(x0 + x), px(y - rise)), px(lh), TextAlign::Left, None, window, cx);
            }
            if let Some((x, done)) = row.check {
                let side = (s.size * 0.95).round();
                lenz_gpui::markdown::checkbox(window, s, p.bg, x0 + x, y + (row.h - side) / 2.0, side, done);
            }
            if let Some((x, kind, color)) = row.icon {
                let side = (s.size * 0.9).round();
                lenz_gpui::markdown::callout_icon(window, kind, x0 + x, y + (row.h - side) / 2.0, side, color);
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

    /// The outline rail at the view's right, when the layout has one: the headings, the one being read marked, a bar
    /// beside those whose sections are in view, and a scrollbar when they overflow it.
    pub fn paint_rail(&self, window: &mut Window, cx: &mut App, area: Bounds<Pixels>, top: f32, manual: Option<RailScroll>) {
        if !self.rail { return; }
        let (x0, y0, h) = (f32::from(area.origin.x) + self.width - RAIL, f32::from(area.origin.y), f32::from(area.size.height));
        let (s, p) = (&*self.style, &*self.palette);
        let rail = Bounds { origin: point(px(x0), px(y0)), size: gpui::size(px(RAIL), px(h)) };
        lenz_gpui::fill(window, x0, y0, RAIL, h, p.bg);
        lenz_gpui::fill(window, x0, y0, 1.0, h, s.rule);
        let scroll = self.rail_scroll(top, h, manual);
        let current = self.section_at(top, h);
        let least = self.outline.iter().map(|o| o.level).min().unwrap_or(1);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rail }), |window| {
            for (i, item) in self.outline.iter().enumerate() {
                let y = y0 + RAIL_TOP + i as f32 * RAIL_ROW - scroll;
                if y + RAIL_ROW < y0 || y > y0 + h { continue; }
                // In view: its section starts above the view's bottom and the next one starts below its top.
                let next = self.outline.get(i + 1).map_or(self.height, |n| n.y);
                if item.y < top + h && next > top { lenz_gpui::fill(window, x0, y, 2.0, RAIL_ROW, s.heading_color); }
                let now = current == Some(i);
                if now { lenz_gpui::markdown::rounded(window, x0 + 8.0, y + 1.0, RAIL - 20.0, RAIL_ROW - 2.0, 5.0, s.code_bg); }
                let label = if now { &item.current } else { &item.normal };
                let x = x0 + 18.0 + f32::from(item.level.saturating_sub(least).min(3)) * 14.0;
                let mask = Bounds { origin: point(px(x), px(y)), size: gpui::size(px((x0 + RAIL - 16.0 - x).max(0.0)), px(RAIL_ROW)) };
                window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
                    let _ = label.paint(point(px(x), px(y)), px(RAIL_ROW), TextAlign::Left, None, window, cx);
                });
            }
        });
        lenz_gpui::popup::scrollbar(window, x0, y0, RAIL, h, self.rail_list(scroll, h), p);
    }
}

/// The column widths of the table starting at `rows[0]` (its consecutive rows), fitted to `room` with the space
/// between columns: whole cells when they fit, else wrapped by [`lenz_content::markdown::table_widths`].
#[allow(clippy::too_many_arguments)]
fn column_widths(doc: &lenz_content::markdown::MarkdownDocument, rows: &[Block], fs: f32, s: &ReadingStyle, p: &Palette, ts: &gpui::WindowTextSystem, room: f32) -> Vec<f32> {
    let (mut natural, mut minimum) = (Vec::<f32>::new(), Vec::<f32>::new());
    for (i, block) in rows.iter().enumerate() {
        let BlockKind::TableRow { cells, header, .. } = &block.kind else { break };
        // another table's header: this one's rows are over
        if *header && i > 0 { break; }
        natural.resize(natural.len().max(cells.len()), 0.0);
        minimum.resize(natural.len(), 0.0);
        for (j, cell) in cells.iter().enumerate() {
            let shaped = shape(doc, block, cell.clone(), fs, s, p, ts, &[], None);
            natural[j] = natural[j].max(f32::from(shaped.width));
            minimum[j] = minimum[j].max(lenz_gpui::markdown::longest_word(doc.text.get(cell.clone()).unwrap_or_default(), &shaped));
        }
    }
    let gaps = CELL_GAP * natural.len().saturating_sub(1) as f32;
    lenz_content::markdown::table_widths(&natural, &minimum, (room - gaps).max(natural.len() as f32))
}

/// A block's text wrapped at word boundaries into rows `width` wide: each row's range and shaped text. Each
/// source line is shaped once to choose wrap boundaries, then only its row-sized pieces.
#[allow(clippy::too_many_arguments)]
fn wrap_rows(doc: &lenz_content::markdown::MarkdownDocument, block: &Block, range: Range<usize>, size: f32, s: &ReadingStyle, p: &Palette, ts: &gpui::WindowTextSystem, syntax: &[(Range<usize>, lenz_content::highlight::Capture)], width: f32, color: Option<u32>, current: &dyn Fn() -> bool) -> Vec<(Range<usize>, ShapedLine)> {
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
        let whole=shape(doc,block,at..end,size,s,p,ts,syntax,color);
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
                let mut shaped=shape(doc,block,part.clone(),size,s,p,ts,syntax,color);
                if f32::from(shaped.width)>width {
                    // Standalone shaping can change kerning or bidi advances at a wrap boundary.
                    let mut low=boundaries.partition_point(|b|*b<=start);
                    let mut high=boundaries.partition_point(|b|*b<=stop).saturating_sub(1);
                    while low<high&&current() {
                        let mid=low+(high-low).div_ceil(2);
                        let end=boundaries.get(mid).copied().unwrap_or(stop);
                        let trial=shape(doc,block,at+start..at+end,size,s,p,ts,syntax,color);
                        if f32::from(trial.width)<=width {low=mid;} else {high=mid-1;}
                    }
                    stop=boundaries.get(low).copied().unwrap_or(stop);
                    part=at+start..at+stop;
                    shaped=shape(doc,block,part.clone(),size,s,p,ts,syntax,color);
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
