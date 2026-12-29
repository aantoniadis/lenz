//! Viewport-only diagnostic labels, value chips and inline blame, painted separately from source text and its
//! input geometry.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

/// The room between a value chip's edges and its text, and from the line's text to the chip.
const CHIP_PAD: f32 = 8.0;
const CHIP_GAP: f32 = 16.0;

/// A chip's text is a size smaller than the code it stands beside.
fn chip_metrics(m: Metrics<'_>) -> Metrics<'_> { Metrics { font_size: m.font_size * 12.0 / 13.0, ..m } }

#[derive(Clone)]
pub(super) struct Annotation {
    pub line: usize,
    pub row: f32,
    pub x: f32,
    pub width: f32,
    pub text: String,
    pub color: u32,
    /// A value chip's fill, how many bytes of the text lead its value, and their colour.
    pub chip: Option<(u32, usize, u32)>,
    pub sticky: bool,
}

impl ReaderView {
    pub(super) fn inline_annotations(&self, frame: &PaneFrame, window: &Window) -> Vec<Annotation> {
        if frame.csv.is_some() || frame.picture.is_some() || frame.markdown.is_some() || frame.pending { return Vec::new(); }
        let state = self.session.state();
        let Some(tab) = state.presentation_shown(frame.geom.pane) else { return Vec::new() };
        let Some(view) = state.presentation_view(tab.id()) else { return Vec::new() };
        if state.view(tab.id()).is_none_or(|base| base.snapshot().key() != view.snapshot().key()) { return Vec::new(); }
        // Inline blame: the caret line's commit, faint, where no problem is labelled on that line.
        let blame = state.caret_blame(tab.id());
        if blame.is_none() && state.host_notes(tab).is_empty() && !state.has_inline_debug(tab.id()) && frame.agent.chips.is_empty() && state.diagnostics(tab.id()).is_none_or(|found| found.items.is_empty()) { return Vec::new(); }
        let logical = view.layout_rows(frame.geom.rows, state.wrap_cols(tab)).rows;
        let band = frame.sticky.iter().map(|(row, _)| row.y + 1.0).reduce(f32::max).unwrap_or(0.0);
        let annotation = |row: &TextRow, logical: &code_core::layout::Row, parts: &[(std::ops::Range<usize>, f32)], sticky: bool| {
            if parts.is_empty() || !logical.last { return None; }
            use code_core::semantics::diagnostics::Severity;
            let palette = state.palette();
            let (label, color, chip) = match (state.inline_problem(tab.id(), logical.line), frame.agent.chip(logical.line)) {
                (Some(problem), _) => {
                    let count = if problem.other_count == 0 { String::new() } else { format!(" (+{})", problem.other_count) };
                    let color = match problem.severity { Severity::Error => palette.error, Severity::Warning => palette.accent, Severity::Information | Severity::Hint => palette.dim };
                    (format!("{}: {}{count}", problem.severity.label(), problem.message), color, None)
                }
                // While stopped, the values a line names (the debugger's inline values), then an agent's chip, then
                // the caret's blame.
                (None, chip) => match (state.inline_debug_values(tab.id(), logical.line).filter(|_| !sticky), chip) {
                    // Muted: values, not code.
                    (Some(values), _) => (values, code_core::session::debug_text::inline_value_color(palette), None),
                    (None, Some(chip)) => (format!("{}{}", chip.lead, chip.text), chip.fg, Some(chip)),
                    (None, None) => if let Some(note) = state.host_note(tab, logical.line) {
                        (note.text.clone(), if note.loud { palette.accent } else { palette.dim }, None)
                    } else { (blame.as_ref().filter(|(line, _)| *line == logical.line)?.1.clone(), palette.dim, None) },
                },
            };
            if !self.source_row(tab, logical)?.complete() { return None; }
            let x = (lenz_gpui::text_x(frame.geom.metrics(&self.font), 0.0, frame.hscroll)
                + native_x(window, self.metrics(), row, parts, row.text.len()) + if chip.is_some() { CHIP_GAP + CHIP_PAD } else { 2.0 * self.char_w })
                .max(frame.geom.gutter() + 8.0);
            #[cfg(feature = "ai")]
            let buttons = if sticky { 0.0 } else { walk::buttons_room(window, &frame.geom, &self.font, &frame.agent.walk, logical.line) };
            #[cfg(not(feature = "ai"))]
            let buttons = 0.0;
            let width = (f32::from(frame.geom.text.size.width) - buttons - x - if chip.is_some() { 4.0 + CHIP_PAD } else { 4.0 }).max(0.0);
            let label = display::cap_marks(&label);
            let label = display::show_bidi(&label);
            let text = fit(window, if chip.is_some() { chip_metrics(self.metrics()) } else { self.metrics() }, &label, width);
            if text.is_empty() { return None; }
            // Cut inside its lead, nothing of it is the value.
            let chip = chip.map(|c| (c.fill, if text.starts_with(c.lead) { c.lead.len() } else { text.len() }, c.quiet));
            Some(Annotation { line: logical.line, row: row.y, x, width, text, color, chip, sticky })
        };
        let mut annotations = Vec::new();
        for (i, row) in frame.rows.iter().enumerate().filter(|(_, row)| row.y >= band) {
            if let Some(logical) = logical.get(row.y as usize)
                && let Some(annotation) = annotation(row, logical, frame.row_parts.get(i).map_or(&[], Vec::as_slice), false) {
                annotations.push(annotation);
            }
        }
        for (i, (row, _)) in frame.sticky.iter().enumerate() {
            if row.number == 0 { continue; }
            if let code_core::layout::Query::Ready(Some(logical)) = view.layout_row(row.number as usize - 1, 0, state.wrap_cols(tab))
                && let Some(annotation) = annotation(row, &logical, frame.sticky_parts.get(i).map_or(&[], Vec::as_slice), true) {
                annotations.push(annotation);
            }
        }
        annotations
    }
}

fn shape(window: &Window, metrics: Metrics<'_>, text: &str) -> gpui::ShapedLine {
    let run = gpui::TextRun { len: text.len(), font: metrics.font.clone(), color: gpui::Hsla::default(), background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text.to_owned().into(), px(metrics.font_size), &[run], None)
}

/// Where an annotation ends as it is painted, from the text's left.
#[cfg(feature = "ai")]
pub(super) fn end(window: &Window, metrics: Metrics<'_>, a: &Annotation) -> f32 {
    let (pad, metrics) = if a.chip.is_some() { (CHIP_PAD, chip_metrics(metrics)) } else { (0.0, metrics) };
    a.x + f32::from(shape(window, metrics, &a.text).width) + pad
}

/// Where a value chip is painted; None for every other annotation.
pub(super) fn chip(window: &Window, metrics: Metrics<'_>, area: Bounds<Pixels>, a: &Annotation) -> Option<Bounds<Pixels>> {
    a.chip?;
    let width = f32::from(shape(window, chip_metrics(metrics), &a.text).width) + 2.0 * CHIP_PAD;
    let origin = gpui::point(area.origin.x + px(a.x - CHIP_PAD), area.origin.y + px(a.row * metrics.line_h + 1.5));
    Some(Bounds { origin, size: gpui::size(px(width), px(metrics.line_h - 3.0)) })
}

fn fit(window: &Window, metrics: Metrics<'_>, text: &str, width: f32) -> String {
    if width <= 0.0 { return String::new(); }
    let shape = |text: &str| shape(window, metrics, text);
    let shaped = shape(text);
    if f32::from(shaped.width) <= width { return text.to_owned(); }
    let room = width - f32::from(shape("…").width);
    if room < 0.0 { return String::new(); }
    let end = text.grapheme_indices(true).rev().map(|(at, _)| at)
        .find(|&at| f32::from(shaped.x_for_index(at)) <= room).unwrap_or(0);
    format!("{}…", text.get(..end).unwrap_or_default())
}

pub(super) fn paint(window: &mut Window, cx: &mut App, metrics: Metrics<'_>, area: Bounds<Pixels>, annotations: &[Annotation], sticky: bool) {
    for annotation in annotations.iter().filter(|annotation| annotation.sticky == sticky) {
        let x = f32::from(area.origin.x) + annotation.x;
        let y = f32::from(area.origin.y) + annotation.row * metrics.line_h;
        let chip = chip(window, metrics, area, annotation);
        let (pad, metrics) = if chip.is_some() { (CHIP_PAD, chip_metrics(metrics)) } else { (0.0, metrics) };
        let mask = Bounds { origin: gpui::point(px(x - pad), px(y)), size: gpui::size(px(annotation.width + 2.0 * pad), px(metrics.line_h)) };
        window.with_content_mask(Some(gpui::ContentMask { bounds: mask }), |window| {
            let lead = annotation.chip.zip(chip).map(|((fill, lead, quiet), chip)| {
                window.paint_quad(gpui::fill(chip, rgb(fill)).corner_radii(px(4.0)));
                (0..lead, quiet)
            });
            lenz_gpui::colored_text(window, cx, metrics, annotation.color, x, y, &annotation.text, lead.as_slice(), &[]);
        });
    }
}

#[cfg(feature = "test-support")]
pub(super) type PaintedUnderlines = std::rc::Rc<std::cell::RefCell<Vec<(u8, Bounds<Pixels>, u32)>>>;
