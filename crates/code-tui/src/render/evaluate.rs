//! The Evaluate window's cells; its keys and clicks are in `crate::evaluate_window`.
use super::*;
use crate::app::Modal;
use crate::evaluate_window::EvaluateGeometry;
use code_core::chrome::multiline;
use lenz_content::field_edit::Cursor;

impl App {
    pub(super) fn draw_evaluate(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        // Under a row's right-click menu it is still drawn, its answer with the keys.
        let (result_focus, cursor) = match (self.modal.as_ref(), self.evaluate_under) {
            (Some(Modal { kind: Prompt::Evaluate { result_focus }, editors, .. }), _) => (*result_focus, editors[0]),
            (Some(Modal { kind: Prompt::Context { .. }, .. }), Some(cursor)) => (true, cursor),
            _ => return,
        };
        let under_menu = !matches!(self.modal.as_ref().map(|m| &m.kind), Some(Prompt::Evaluate { .. }));
        let state = self.session.state();
        let Some(window) = state.evaluate_window() else { return };
        let screen = frame.area();
        let area = centered(screen, screen.width.saturating_sub(2).min(100), screen.height.saturating_sub(2).min(30));
        if !under_menu { geometry.modal = area; }
        let mut g = EvaluateGeometry::default();
        if area.is_empty() { geometry.evaluate = g; return }
        lenz_terminal_ui::frame::dialog(frame.buffer_mut(), area, "Evaluate", p);
        let content = inner(area);
        if content.height < 3 || content.width < 4 { geometry.evaluate = g; return }
        // The keys, as the app's popups show them: the key, then what it does dim.
        lenz_terminal_ui::frame::hints(frame.buffer_mut(), Rect::new(content.x + 1, content.y, content.width.saturating_sub(1), 1), &[("Enter", "evaluates"), ("Ctrl+O", "adds a line"), ("Tab", "the result"), ("Esc", "closes")], p);
        let body = content.height.saturating_sub(3);
        let code_h = (body * 2 / 5).clamp(1, 10).min(body.max(1));
        let code = Rect::new(content.x, content.y + 1, content.width, code_h);
        fill(frame.buffer_mut(), code, style(p.fg, p.bg));
        let text = &window.text;
        let cursor = cursor.unwrap_or_else(|| Cursor::at(None, false, text));
        let caret = cursor.caret(text);
        let (caret_line, _) = multiline::line_col(text, caret);
        let first_line = caret_line.saturating_sub((code_h as usize).saturating_sub(1));
        let mut start = 0;
        for (n, l) in text.split('\n').enumerate() {
            let end = start + l.len();
            if n >= first_line && n < first_line + code_h as usize {
                let r = Rect::new(code.x, code.y + (n - first_line) as u16, code.width, 1);
                let here = !result_focus && caret >= start && caret <= end;
                if here {
                    let local = Cursor { caret: Some(caret - start), anchor: cursor.anchor.filter(|a| *a >= start && *a <= end).map(|a| a - start) };
                    lenz_terminal_ui::paint(frame, lenz_terminal_ui::Field { text: l, cursor: local, area: r, active: true }, style(p.fg, p.bg), style(p.fg, p.selected_bg));
                } else {
                    line(frame.buffer_mut(), r, l, style(p.fg, p.bg));
                }
            }
            start = end + 1;
        }
        g.code = code;
        g.first_line = first_line;
        let result_y = code.bottom();
        if result_y < content.bottom() {
            lenz_terminal_ui::frame::section(frame.buffer_mut(), Rect::new(content.x, result_y, content.width, 1), "Result", p);
        }
        let footer_y = content.bottom().saturating_sub(1);
        let rows_area = Rect::new(content.x, result_y + 1, content.width, footer_y.saturating_sub(result_y + 1));
        let rows = state.evaluate_rows();
        let at = window.at;
        let fits = rows_area.height as usize;
        // A newly selected row comes into view; otherwise the wheel's place stays.
        if let Some(a) = at.filter(|_| at != self.evaluate_top.1) {
            if a < self.evaluate_top.0 { self.evaluate_top.0 = a }
            if fits > 0 && a >= self.evaluate_top.0 + fits { self.evaluate_top.0 = a + 1 - fits }
        }
        self.evaluate_top = (self.evaluate_top.0.min(rows.len().saturating_sub(fits.max(1))), at);
        let first = self.evaluate_top.0;
        for (i, row) in rows.iter().enumerate().skip(first).take(fits) {
            let r = Rect::new(rows_area.x, rows_area.y + (i - first) as u16, rows_area.width, 1);
            let selected = (Some(i) == at).then_some(result_focus);
            let depth = super::debug_pane::draw_pane_row(frame.buffer_mut(), r, row, selected, p.status_bg, p);
            g.rows.push((r, i, depth));
        }
        // Close and Evaluate, as the app's dialog buttons with their keys; Evaluate the main one.
        use lenz_terminal_ui::frame::Button;
        let cells = lenz_terminal_ui::frame::buttons(frame.buffer_mut(), Rect::new(content.x + 1, footer_y, content.width.saturating_sub(2), 1), &[("Close", "Esc", Button::Plain), ("Evaluate", "Enter", Button::Main)], p);
        for (cell, close) in cells.into_iter().zip([true, false]) { if cell.width > 0 { g.buttons.push((cell, close)) } }
        geometry.evaluate = g;
    }
}
