//! The debug view's second column's cells; its keys and clicks are in `crate::debug_panel`.
use super::*;
use crate::debug_panel::{DebugFocus, DebugPaneGeometry};
use code_core::session::{DebugTab, PaneRow, VarSource};
use lenz_content::field_edit::Cursor;

/// A window's tabs (each with its label and whether it is the one shown) from the left of `row`, with a cell to click each. As
/// Search Everywhere's: the shown one on the selection's fill, with `keys` its key dim after it.
pub(crate) fn window_tabs<'a, T>(buf: &mut Buffer, row: Rect, tabs: impl IntoIterator<Item = (T, &'a str, bool)>, keys: bool, p: &Palette) -> Vec<(Rect, T)> {
    let (mut drawn, mut x, dim) = (Vec::new(), row.x + 1, style(p.dim, p.sidebar_bg));
    if row.height == 0 { return drawn }
    for (n, (tab, label, on)) in tabs.into_iter().enumerate() {
        let (label, key) = (format!(" {label} "), if keys { format!(" Alt+{}", n + 1) } else { String::new() });
        let w = ((label.width() + key.len()) as u16).min(row.right().saturating_sub(x));
        if w == 0 { break }
        let r = Rect::new(x, row.y, w, 1);
        let end = lenz_terminal_ui::frame::text(buf, x, row.y, r.right(), &label, if on { lenz_terminal_ui::frame::on(p).add_modifier(Modifier::BOLD) } else { dim });
        lenz_terminal_ui::frame::text(buf, end, row.y, r.right(), &key, dim);
        drawn.push((r, tab));
        x += w + 2;
    }
    drawn
}

impl App {
    /// The Debug window's row of tabs across it (`narrow`: one column, Frames a tab of its own).
    pub(super) fn draw_debug_tabs(&self, frame: &mut ratatui::Frame, row: Rect, narrow: bool, p: &Palette) -> Vec<(Rect, DebugTab)> {
        let state = self.session.state();
        let current = state.debug().map_or(DebugTab::Breakpoints, |d| d.tab);
        let bg = p.sidebar_bg;
        fill(frame.buffer_mut(), row, style(p.fg, bg));
        let current = match current { DebugTab::Frames if !narrow => DebugTab::Variables, DebugTab::TestDetails if !narrow => DebugTab::Tests, tab => tab };
        window_tabs(frame.buffer_mut(), row, state.debug_tabs(!narrow).into_iter().map(|t| (t, t.label(), t == current)), row.width >= 70, p)
    }

    /// Draw what the Debug window's tab shows beside the frames or across it, in `area`: the evaluate line and the
    /// variables, the console or the breakpoints.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_debug_pane(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, narrow: bool, tab_row: Rect, tabs: Vec<(Rect, DebugTab)>, p: &Palette) {
        let mut g = DebugPaneGeometry { area, narrow, tab_row, tabs, ..Default::default() };
        if area.height == 0 || area.width == 0 { geometry.debug_pane = g; return }
        let state = self.session.state();
        let current = state.debug().map_or(DebugTab::Breakpoints, |d| d.tab);
        let focused = self.focus == Focus::Results;
        let bg = p.sidebar_bg;
        fill(frame.buffer_mut(), area, style(p.fg, bg));
        let mut top = area.y;
        let variables = state.debug().is_some() && (current == DebugTab::Variables || current == DebugTab::Frames);
        if variables && top < area.bottom() {
            let r = Rect::new(area.x + 1, top, area.width.saturating_sub(2), 1);
            let active = focused && self.debug_focus == DebugFocus::Evaluate;
            let text = state.debug().map(|d| d.evaluate.clone()).unwrap_or_default();
            let hint = "Evaluate an expression · Alt+Enter adds a watch";
            if active {
                // The app's field: its icon, the text and caret, the hint while empty.
                let cursor = self.debug_eval.unwrap_or_else(|| Cursor::at(None, false, &text));
                lenz_terminal_ui::frame::field(frame, r, "›", hint, (&text, cursor), p);
                lenz_terminal_ui::frame::mark(frame.buffer_mut(), r.x, r.y, p);
            } else {
                frame.buffer_mut().set_style(r, style(p.fg, p.bg));
                let x = lenz_terminal_ui::frame::text(frame.buffer_mut(), r.x + 1, r.y, r.right(), "›", style(p.dim, p.bg)) + 1;
                lenz_terminal_ui::frame::text(frame.buffer_mut(), x + 1, r.y, r.right(), if text.is_empty() { hint } else { &text }, style(if text.is_empty() { p.dim } else { p.fg }, p.bg));
            }
            g.evaluate = Some(r);
            top += 1;
        }
        let rows_area = Rect::new(area.x, top, area.width, area.bottom().saturating_sub(top));
        let pane = state.debug_pane();
        let at = state.debug().and_then(|d| d.pane_at);
        let fits = rows_area.height as usize;
        // A newly selected row comes into view; otherwise the wheel's place stays.
        if let Some(a) = at.filter(|_| at != self.debug_pane_revealed) {
            if a < self.debug_pane_top { self.debug_pane_top = a }
            if fits > 0 && a >= self.debug_pane_top + fits { self.debug_pane_top = a + 1 - fits }
        }
        self.debug_pane_revealed = at;
        self.debug_pane_top = self.debug_pane_top.min(pane.len().saturating_sub(fits.max(1)));
        for (i, row) in pane.iter().enumerate().skip(self.debug_pane_top).take(fits) {
            let r = Rect::new(rows_area.x, rows_area.y + (i - self.debug_pane_top) as u16, rows_area.width, 1);
            let selected = (Some(i) == at).then_some(focused && self.debug_focus == DebugFocus::Pane);
            let depth = draw_pane_row(frame.buffer_mut(), r, row, selected, bg, p);
            g.rows.push((r, i, depth));
        }
        geometry.debug_pane = g;
    }
}

/// One row of a variables tree (the debug view's, the Evaluate window's), drawn the same in both: the chevron, a
/// watch's ◉, the name, `=`, its type dim and its value; the selected one on the selection's fill, with the keyboard's
/// bar where the keys are. Returns its depth.
pub(super) fn draw_pane_row(buf: &mut Buffer, r: Rect, row: &PaneRow, selected: Option<bool>, ground: u32, p: &Palette) -> u16 {
    let rbg = match selected { Some(_) => p.selected_bg, None => ground };
    buf.set_style(r, style(p.fg, rbg));
    let mut depth = 0;
    let mut spans: Vec<(String, Style)> = Vec::new();
    match row {
        PaneRow::Variable { depth: d, name, value, kind, fold, source, tidy, .. } => {
            depth = *d;
            let indent = "  ".repeat(*d as usize);
            let chevron = match fold { code_core::debug::Fold::Closed => "▸", code_core::debug::Fold::Open => "▾", code_core::debug::Fold::Loading => "…", code_core::debug::Fold::Leaf => " " };
            let lead = match source { VarSource::Evaluated if *d == 0 => "› ", VarSource::Watch(_) if *d == 0 => "◉ ", _ => "" };
            let error = kind.as_deref() == Some(code_core::debug::FAILED);
            spans.push((format!(" {indent}{chevron} {lead}"), style(p.dim, rbg)));
            if value.is_empty() && kind.is_none() {
                spans.push((name.clone(), style(p.fg, rbg).add_modifier(Modifier::BOLD)));
            } else {
                spans.push((name.clone(), style(p.fg, rbg).add_modifier(Modifier::BOLD)));
                spans.push((" = ".into(), style(p.dim, rbg)));
                use code_core::session::debug_text;
                if let Some(k) = debug_text::shown_type(kind.as_deref(), value) { spans.push((format!("{{{k}}} "), style(p.dim, rbg))) }
                spans.push((debug_text::plain_value(value, *tidy), style(if error { p.readable_on(p.error, rbg) } else { p.readable_on(debug_text::value_color(value, p).unwrap_or(p.fg), rbg) }, rbg)));
            }
        }
        PaneRow::Console { kind, text } => {
            let (lead, fg) = match kind {
                code_core::debug::ConsoleKind::Input => ("› ", p.fg),
                code_core::debug::ConsoleKind::Error => ("! ", p.readable_on(p.error, rbg)),
                code_core::debug::ConsoleKind::Info => ("· ", p.dim),
                _ => ("  ", p.fg),
            };
            spans.push((format!(" {lead}"), style(p.dim, rbg)));
            spans.push((text.clone(), style(fg, rbg)));
        }
        PaneRow::Breakpoint { place, code, text, enabled, used, .. } => {
            let live = *enabled && *used;
            spans.push((format!(" {} ", if *enabled { "●" } else { "○" }), style(if live { p.error } else { p.dim }, rbg)));
            spans.push((place.clone(), style(if live { p.fg } else { p.dim }, rbg)));
            for part in [code, text] { if !part.is_empty() { spans.push((format!("  {part}"), style(if part == code { p.dim } else { p.fg }, rbg))) } }
        }
        PaneRow::Note(text) => spans.push((format!(" {text}"), style(p.dim, rbg))),
    }
    let mut cx = r.x;
    for (text, st) in spans {
        if cx >= r.right() { break }
        cx = lenz_terminal_ui::frame::text(buf, cx, r.y, r.right(), &text, st);
    }
    if selected == Some(true) { lenz_terminal_ui::frame::mark(buf, r.x, r.y, p); }
    depth
}
