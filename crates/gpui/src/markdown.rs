//! Single Markdown documents presented with GPUI, shared by Lenz's Preview and the code reader: the reading
//! style (Obsidian's layout and element styling, coloured from the theme), a block's text shaped with its inline
//! styles and code blocks' syntax colours, and block indentation. Each product lays out rows, scrolls and
//! decorates on top (Lenz pairs two documents for its comparisons).

use std::ops::Range;

use gpui::{Font, ShapedLine, TextRun, px, rgb};
use lenz_content::{
    highlight::Capture,
    markdown::{Block, BlockKind, CalloutKind, MarkdownDocument},
    theme::{self, Palette},
};


/// The reading fonts Lenz embeds (unmodified, SIL OFL 1.1; see `LICENSE-FONTS`): the default sans and the serif
/// offered beside it.
pub const READING_SANS: &str = "IBM Plex Sans";
pub const READING_SERIF: &str = "Literata";

/// The embedded reading fonts' files, registered by [`register_reading_font`] when a reading view first needs them.
const READING_FONT_FILES: [[&[u8]; 4]; 2] = [
    [
        include_bytes!("../../../assets/fonts/IBMPlexSans-Regular.ttf"),
        include_bytes!("../../../assets/fonts/IBMPlexSans-Italic.ttf"),
        include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBold.ttf"),
        include_bytes!("../../../assets/fonts/IBMPlexSans-SemiBoldItalic.ttf"),
    ],
    [
        include_bytes!("../../../assets/fonts/Literata-Regular.ttf"),
        include_bytes!("../../../assets/fonts/Literata-Italic.ttf"),
        include_bytes!("../../../assets/fonts/Literata-SemiBold.ttf"),
        include_bytes!("../../../assets/fonts/Literata-SemiBoldItalic.ttf"),
    ],
];

/// Give the text system embedded reading family `family`, once per process and only when a reading view first uses
/// it: startup neither parses nor holds the fonts, and the family not chosen is never loaded.
pub fn register_reading_font(family: &str, text_system: &gpui::TextSystem) {
    static DONE: [std::sync::Once; 2] = [std::sync::Once::new(), std::sync::Once::new()];
    let Some(i) = [READING_SANS, READING_SERIF].iter().position(|name| *name == family) else { return };
    DONE[i].call_once(|| {
        let _ = text_system.add_fonts(READING_FONT_FILES[i].iter().map(|bytes| std::borrow::Cow::Borrowed(*bytes)).collect());
    });
}

/// The reading font for a view about to be laid out; an embedded family is registered when it is the one chosen.
pub fn reading_font(configured: Option<&str>, text_system: &gpui::WindowTextSystem) -> Font {
    // Only a configured family that is not embedded needs the list of installed ones.
    let installed = if configured.is_some_and(|name| name != READING_SANS && name != READING_SERIF) { text_system.all_font_names() } else { Vec::new() };
    let family = sans_family(configured, &installed);
    register_reading_font(family, text_system);
    gpui::font(family.to_string())
}

/// The reading font: the configured family when it is installed or embedded, else the embedded sans.
pub fn sans_family<'a>(configured: Option<&'a str>, installed: &'a [String]) -> &'a str {
    configured
        .filter(|name| *name == READING_SANS || *name == READING_SERIF || installed.iter().any(|f| f == name))
        .unwrap_or(READING_SANS)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReadingStyle {
    pub body: Font,
    pub mono: Font,
    /// Body text size and line height in pixels.
    pub size: f32,
    pub line: f32,
    /// The widest reading column.
    pub column: f32,
    /// Heading sizes, `#` to `######`.
    pub heading: [f32; 6],
    pub text: u32,
    pub heading_color: u32,
    /// Every link, internal or external: one colour, underlined.
    pub link: u32,
    pub external: u32,
    /// Inline code's chip, and its text.
    pub code_bg: u32,
    pub code_fg: u32,
    /// A code block's box and its edge.
    pub block_bg: u32,
    pub block_border: u32,
    /// Secondary text (labels, captions, list markers); `faint` is for marks that are not read.
    pub muted: u32,
    pub faint: u32,
    /// Hairlines, and the heavier rules that open and close a table.
    pub rule: u32,
    pub rule_strong: u32,
    pub tag_bg: u32,
    pub tag_fg: u32,
    pub highlight: u32,
    pub quote_bar: u32,
    pub check: u32,
    /// A callout's panel and its edge (its title carries the kind's colour).
    pub callout_bg: u32,
    pub callout_border: u32,
    pub added: u32,
    pub modified: u32,
    pub removed: u32,
}

impl ReadingStyle {
    /// `base` is the configured code font size; body text is three pixels larger (the serif a little more: its
    /// letters are smaller for their size). Colours are the shared [`theme::ReadingColors`].
    pub fn new(p: &Palette, mono: Font, body: Font, base: f32) -> Self {
        let size = (base + 3.) * if body.family.as_ref() == READING_SERIF { 1.05 } else { 1. };
        let c = theme::ReadingColors::new(p);
        ReadingStyle {
            body,
            mono,
            size,
            line: size * 1.65,
            // about 72 characters of proportional text
            column: size * 42.5,
            heading: [2.25, 1.5625, 1.16, 1.06, 1.0, 1.0].map(|k| k * size),
            text: c.text,
            heading_color: c.heading,
            link: c.link,
            external: c.link,
            code_bg: c.chip_bg,
            code_fg: c.chip_fg,
            block_bg: c.block_bg,
            block_border: c.block_border,
            muted: c.muted,
            faint: c.faint,
            rule: c.rule,
            rule_strong: c.rule_strong,
            tag_bg: c.chip_bg,
            tag_fg: c.text,
            highlight: c.highlight,
            quote_bar: c.rule_strong,
            check: c.text,
            callout_bg: c.callout_bg,
            callout_border: c.callout_border,
            added: p.status[0],
            removed: theme::removed_color(p),
            modified: p.status[2],
        }
    }

    /// This style for a popup's documentation: smaller text and a flatter heading scale, the same colours.
    pub fn compact(&self) -> Self {
        let size = self.size - 2.;
        Self { size, line: size * 1.5, heading: [1.4, 1.22, 1.1, 1.0, 1.0, 1.0].map(|k| k * size), ..self.clone() }
    }

    /// A callout's panel colour, title colour (its kind's, made readable on the panel) and icon.
    pub fn callout(&self, p: &Palette, kind: CalloutKind) -> (u32, u32, &'static str) {
        (self.callout_bg, theme::ReadingColors::new(p).callout_title(p, kind), theme::callout_icon(kind))
    }

    /// Space above a block given the block before it on the same side (`None` at the top).
    pub fn space_before(&self, kind: &BlockKind, previous: Option<&BlockKind>) -> f32 {
        let Some(previous) = previous else { return 0. };
        let em = match (previous, kind) {
            (_, BlockKind::Heading(1)) => 1.5,
            (_, BlockKind::Heading(2)) => 2.9,
            (_, BlockKind::Heading(3)) => 1.9,
            (_, BlockKind::Heading(_)) => 1.5,
            (BlockKind::Heading(_), _) => 0.6,
            (BlockKind::ListItem { .. }, BlockKind::ListItem { .. }) => 0.25,
            (BlockKind::TableRow { .. }, BlockKind::TableRow { .. }) => 0.,
            (BlockKind::Footnote { .. }, BlockKind::Footnote { .. }) => 0.3,
            (_, BlockKind::Footnote { .. }) => 2.,
            (_, BlockKind::Rule) | (BlockKind::Rule, _) => 1.6,
            _ => 1.,
        };
        em * self.size
    }
}

/// A rounded rectangle filled with `color`.
pub fn rounded(window: &mut gpui::Window, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32) {
    window.paint_quad(gpui::quad(
        gpui::Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.)), px(h.max(0.))) },
        px(radius),
        gpui::Hsla::from(rgb(color)),
        px(0.),
        gpui::transparent_black(),
        Default::default(),
    ));
}

/// A rounded rectangle filled with `color`, with a one-pixel edge when `border` is given.
#[allow(clippy::too_many_arguments)]
pub fn panel(window: &mut gpui::Window, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, border: Option<u32>) {
    window.paint_quad(gpui::quad(
        gpui::Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.)), px(h.max(0.))) },
        px(radius),
        gpui::Hsla::from(rgb(color)),
        px(if border.is_some() { 1. } else { 0. }),
        border.map_or(gpui::transparent_black(), |b| gpui::Hsla::from(rgb(b))),
        Default::default(),
    ));
}

/// A rounded rectangle's outline in `color`, dashed or solid.
#[allow(clippy::too_many_arguments)]
pub fn outline(window: &mut gpui::Window, x: f32, y: f32, w: f32, h: f32, radius: f32, color: u32, dashed: bool) {
    window.paint_quad(gpui::quad(
        gpui::Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.)), px(h.max(0.))) },
        px(radius),
        gpui::transparent_black(),
        px(1.5),
        gpui::Hsla::from(rgb(color)),
        if dashed { gpui::BorderStyle::Dashed } else { gpui::BorderStyle::Solid },
    ));
}

/// Text that is not the document's (a label, an icon), shaped in one font and colour.
pub fn shape_label(text_system: &gpui::WindowTextSystem, font: &Font, size: f32, label: &str, color: u32) -> ShapedLine {
    let run = TextRun { len: label.len(), font: font.clone(), color: rgb(color).into(), background_color: None, underline: None, strikethrough: None };
    text_system.shape_line(label.to_string().into(), px(size), &[run], None)
}

/// A stroked line through `points` (fractions of a `size` square at `x, y`), drawn rather than set in a font so it
/// looks the same whichever fonts are installed.
fn stroke(window: &mut gpui::Window, x: f32, y: f32, size: f32, points: &[(f32, f32)], color: u32) {
    let mut path = gpui::PathBuilder::stroke(px((size / 9.).clamp(1.2, 2.)));
    for (i, (fx, fy)) in points.iter().enumerate() {
        let at = gpui::point(px(x + fx * size), px(y + fy * size));
        if i == 0 { path.move_to(at) } else { path.line_to(at) }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, rgb(color));
    }
}

/// A ring filling a `size` square, as an icon's frame.
fn ring(window: &mut gpui::Window, x: f32, y: f32, size: f32, color: u32) {
    window.paint_quad(gpui::quad(
        gpui::Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(size), px(size)) },
        px(size / 2.),
        gpui::transparent_black(),
        px((size / 9.).clamp(1.2, 2.)),
        gpui::Hsla::from(rgb(color)),
        Default::default(),
    ));
}

/// A callout's icon in a `size` square at `x, y`: one drawn shape per family of kinds.
pub fn callout_icon(window: &mut gpui::Window, kind: CalloutKind, x: f32, y: f32, size: f32, color: u32) {
    use CalloutKind::*;
    let dot = |window: &mut gpui::Window, fx: f32, fy: f32| {
        let d = (size / 7.).max(1.6);
        rounded(window, x + fx * size - d / 2., y + fy * size - d / 2., d, d, d / 2., color);
    };
    match kind {
        Note | Info => {
            ring(window, x, y, size, color);
            stroke(window, x, y, size, &[(0.5, 0.46), (0.5, 0.74)], color);
            dot(window, 0.5, 0.3);
        }
        Warning => {
            stroke(window, x, y, size, &[(0.5, 0.1), (0.95, 0.88), (0.05, 0.88), (0.5, 0.1)], color);
            stroke(window, x, y, size, &[(0.5, 0.4), (0.5, 0.62)], color);
            dot(window, 0.5, 0.75);
        }
        Tip => stroke(window, x, y, size, &[(0.5, 0.05), (0.62, 0.38), (0.95, 0.5), (0.62, 0.62), (0.5, 0.95), (0.38, 0.62), (0.05, 0.5), (0.38, 0.38), (0.5, 0.05)], color),
        Success | Todo => {
            ring(window, x, y, size, color);
            stroke(window, x, y, size, &[(0.3, 0.52), (0.45, 0.67), (0.71, 0.36)], color);
        }
        Failure | Bug => {
            ring(window, x, y, size, color);
            stroke(window, x, y, size, &[(0.34, 0.34), (0.66, 0.66)], color);
            stroke(window, x, y, size, &[(0.66, 0.34), (0.34, 0.66)], color);
        }
        Danger => stroke(window, x, y, size, &[(0.6, 0.05), (0.25, 0.56), (0.5, 0.56), (0.4, 0.95), (0.75, 0.44), (0.5, 0.44), (0.6, 0.05)], color),
        Question => {
            ring(window, x, y, size, color);
            stroke(window, x, y, size, &[(0.38, 0.4), (0.42, 0.31), (0.5, 0.28), (0.58, 0.31), (0.62, 0.4), (0.57, 0.48), (0.5, 0.53), (0.5, 0.6)], color);
            dot(window, 0.5, 0.73);
        }
        Abstract | Example => {
            for fy in [0.25, 0.5, 0.75] {
                stroke(window, x, y, size, &[(0.12, fy), (0.88, fy)], color);
            }
        }
        Quote => {
            stroke(window, x, y, size, &[(0.3, 0.25), (0.2, 0.7)], color);
            stroke(window, x, y, size, &[(0.7, 0.25), (0.6, 0.7)], color);
        }
    }
}

/// A task's checkbox `side` pixels square at `x, y`: ticked in the check colour, else an outline.
#[allow(clippy::too_many_arguments)]
pub fn checkbox(window: &mut gpui::Window, style: &ReadingStyle, bg: u32, x: f32, y: f32, side: f32, done: bool) {
    if done {
        rounded(window, x, y, side, side, 4., style.check);
        stroke(window, x, y, side, &[(0.25, 0.52), (0.43, 0.7), (0.76, 0.3)], bg);
    } else {
        panel(window, x, y, side, side, 4., bg, Some(style.muted));
    }
}

/// The widest space-separated word of `text` as `shaped` draws it: the narrowest a table column holding it gets
/// before the word itself breaks.
pub fn longest_word(text: &str, shaped: &ShapedLine) -> f32 {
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

/// Quotes that are not callouts.
pub fn quotes(block: &Block) -> u16 {
    block.quote_depth.saturating_sub(u16::from(block.callout.is_some()))
}
/// Where a block's text starts: inside callout padding, quote bars and list levels.
pub fn indent(style: &ReadingStyle, left: f32, block: &Block) -> f32 {
    let pad = if block.callout.is_some() { style.size } else { 0. };
    // a footnote's number hangs in front of its text
    let note = if matches!(block.kind, BlockKind::Footnote { .. }) { style.size * 1.6 } else { 0. };
    left + pad + note + quotes(block) as f32 * style.size + block.list_depth as f32 * LIST_STEP
}
/// Width of one list level.
pub const LIST_STEP: f32 = 22.;
#[allow(clippy::too_many_arguments)]
pub fn shape(
    doc: &MarkdownDocument,
    block: &Block,
    range: Range<usize>,
    font_size: f32,
    style: &ReadingStyle,
    p: &theme::Palette,
    text_system: &gpui::WindowTextSystem,
    syntax: &[(Range<usize>, Capture)],
    color: Option<u32>,
) -> ShapedLine {
    shape_with(doc, block, range, font_size, style, p, text_system, syntax, color, false)
}
/// [`shape`], struck through and muted when `struck` (Inline's removed text).
#[allow(clippy::too_many_arguments)]
pub fn shape_with(
    doc: &MarkdownDocument,
    block: &Block,
    range: Range<usize>,
    font_size: f32,
    style: &ReadingStyle,
    p: &theme::Palette,
    text_system: &gpui::WindowTextSystem,
    syntax: &[(Range<usize>, Capture)],
    color: Option<u32>,
    struck: bool,
) -> ShapedLine {
    // a list item's synthetic marker is muted; a task's `[ ] ` is drawn as a checkbox instead
    let (marker_end, task) = match &block.kind {
        BlockKind::ListItem { marker, checked } => {
            let m = block.text.start + marker.len() + 1;
            (m, checked.map(|_| m..m + 4))
        }
        _ => (block.text.start, None),
    };
    let mut cuts = vec![range.start, range.end];
    for at in [Some(marker_end), task.as_ref().map(|t| t.end)].into_iter().flatten() {
        if range.contains(&at) {
            cuts.push(at);
        }
    }
    let start = block.runs.partition_point(|r| r.text.end <= range.start);
    for run in block.runs[start..]
        .iter()
        .take_while(|r| r.text.start < range.end)
    {
        if run.text.start < range.end && run.text.end > range.start {
            cuts.push(run.text.start.max(range.start));
            cuts.push(run.text.end.min(range.end));
        }
    }
    for (r, _) in syntax
        .iter()
        .skip(syntax.partition_point(|(r, _)| r.end <= range.start))
        .take_while(|(r, _)| r.start < range.end)
    {
        cuts.push(r.start.max(range.start));
        cuts.push(r.end.min(range.end));
    }
    cuts.sort_unstable();
    cuts.dedup();
    let runs: Vec<_> = cuts
        .windows(2)
        .map(|r| {
            let run = block
                .runs
                .get(block.runs.partition_point(|s| s.text.end <= r[0]))
                .filter(|s| s.text.start <= r[0] && s.text.end >= r[1])
                .map(|s| s.style)
                .unwrap_or_default();
            let inline_code = run.code && !matches!(block.kind, BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties);
            let mono = inline_code || matches!(block.kind, BlockKind::Code { .. } | BlockKind::Literal);
            let mut f = if mono { style.mono.clone() } else { style.body.clone() };
            if run.strong
                || run.callout_title
                || run.footnote
                || matches!(block.kind, BlockKind::Heading(_) | BlockKind::TableRow { header: true, .. })
            {
                // the embedded reading fonts carry regular and semibold
                f.weight = gpui::FontWeight::SEMIBOLD;
            }
            // a quotation is set in italic, as its emphasis
            if run.emphasis || (quotes(block) > 0 && !mono) {
                f.style = gpui::FontStyle::Italic;
            }
            let done = matches!(block.kind, BlockKind::ListItem { checked: Some(true), .. });
            let syntax_color = || {
                syntax
                    .get(syntax.partition_point(|(s, _)| s.end <= r[0]))
                    .filter(|(s, _)| s.start <= r[0])
                    .map(|(_, c)| p.syntax_color(*c))
            };
            let color = if let Some(c) = color {
                c
            } else if struck || r[0] < marker_end {
                style.muted
            } else if run.callout_title {
                block.callout.map_or(style.text, |c| style.callout(p, c.kind).1)
            } else if run.tag {
                style.tag_fg
            } else if run.link || run.footnote {
                style.link
            } else if inline_code {
                style.code_fg
            } else if let Some(c) = syntax_color() {
                c
            } else if done || matches!(block.kind, BlockKind::Footnote { .. }) {
                style.muted
            } else if matches!(block.kind, BlockKind::Heading(_)) || quotes(block) > 0 || (run.strong && !mono) {
                style.heading_color
            } else {
                style.text
            };
            TextRun {
                len: r[1] - r[0],
                font: f,
                // a task's checkbox stands in for its bullet too, except in removed (struck) text, which draws no checkbox
                color: if task.as_ref().is_some_and(|t| t.contains(&r[0]) || (!struck && r[0] < marker_end)) || matches!(block.kind, BlockKind::Rule) {
                    gpui::transparent_black()
                } else {
                    rgb(color).into()
                },
                background_color: if run.highlight { Some(rgb(style.highlight).into()) }
                    else { inline_code.then(|| rgb(style.code_bg).into()) },
                // every link is underlined, quietly: colour alone does not mark one
                underline: run.link.then_some(gpui::UnderlineStyle {
                    thickness: px(1.),
                    color: Some(gpui::Hsla { a: 0.5, ..gpui::Hsla::from(rgb(style.link)) }),
                    wavy: false,
                }),
                strikethrough: (struck || run.strike || (done && r[0] >= task.as_ref().map_or(0, |t| t.end))).then_some(gpui::StrikethroughStyle {
                    thickness: px(1.),
                    color: None,
                }),
            }
        })
        .collect();
    text_system.shape_line(
        lenz_content::display::show_bidi(&doc.text[range]).into_owned().into(),
        px(font_size),
        &runs,
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::theme;

    #[test]
    fn reading_style_follows_the_theme_and_scale() {
        for p in [&theme::DARCULA, &theme::LIGHT] {
            let s = ReadingStyle::new(p, gpui::font("monospace"), gpui::font(READING_SANS), 13.);
            assert_eq!(s.size, 16.);
            assert!(s.heading[0] > s.heading[1] && s.heading[1] > s.heading[2] && s.heading[3] > s.size);
            assert!((s.line / s.size - 1.65).abs() < 0.01);
            assert_eq!(s.column, 680., "about 72 characters");
            // One link colour, whether it leaves the document or not; neutral inline code; a code block off the page.
            assert_eq!(s.link, s.external);
            assert_eq!((s.text, s.code_fg, s.link), { let c = theme::ReadingColors::new(p); (c.text, c.chip_fg, c.link) });
            assert_ne!(s.code_bg, p.bg);
            assert_ne!(s.block_bg, p.bg);
            let (panel, title, _) = s.callout(p, CalloutKind::Warning);
            assert_eq!(panel, s.callout_bg, "a callout's panel is neutral: its title carries the kind's colour");
            assert_ne!(s.callout(p, CalloutKind::Note).1, title, "notes and warnings differ");
            assert_ne!(s.added, s.removed);
            assert!(theme::contrast(s.heading_color, p.bg) >= theme::contrast(s.text, p.bg), "headings stand out from body text");
            // The serif is set a little larger, so its letters match the sans; popups are compact.
            let serif = ReadingStyle::new(p, gpui::font("monospace"), gpui::font(READING_SERIF), 13.);
            assert!(serif.size > s.size && serif.size < s.size * 1.1);
            let compact = s.compact();
            assert!(compact.size < s.size && compact.heading[0] < s.heading[0] && compact.text == s.text);
        }
    }

    #[test]
    fn headings_get_more_space_above_than_below() {
        let s = ReadingStyle::new(&theme::DARCULA, gpui::font("monospace"), gpui::font("sans-serif"), 13.);
        let p = BlockKind::Paragraph;
        assert_eq!(s.space_before(&p, None), 0.);
        assert!(s.space_before(&BlockKind::Heading(2), Some(&p)) > s.space_before(&p, Some(&BlockKind::Heading(2))));
        assert!(s.space_before(&p, Some(&p)) >= s.size);
    }

    #[test]
    fn the_reading_font_is_configured_installed_or_a_fallback() {
        let installed = ["DejaVu Sans".to_string(), "Inter".to_string()];
        assert_eq!(sans_family(Some("DejaVu Sans"), &installed), "DejaVu Sans");
        // The embedded fonts need no installation; anything else missing falls back to the embedded sans.
        assert_eq!(sans_family(Some(READING_SERIF), &[]), READING_SERIF);
        assert_eq!(sans_family(Some("Missing"), &installed), READING_SANS);
        assert_eq!(sans_family(None, &[]), READING_SANS);
        // Unmodified upstream files: a TrueType header each, four styles of each family.
        assert!(READING_FONT_FILES.iter().flatten().all(|f| f.starts_with(&[0, 1, 0, 0]) && f.len() > 100_000));
    }
}
