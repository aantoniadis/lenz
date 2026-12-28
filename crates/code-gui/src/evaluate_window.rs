//! The Evaluate window, as RubyMine's: a code fragment (an expression, or a method pasted and called) above its
//! answer, a tree to open. It stands at the window's foot, over the Debug window, so the code it asks about stays in
//! view; its code box grows with what is typed. Enter evaluates, Shift+Enter starts a new line, Tab moves between the code and the answer,
//! Escape closes. The core holds the code and the answer; the caret is kept here.
use super::*;
use code_core::chrome::multiline;
use code_core::session::{DebugCommand, PaneRow};
use lenz_content::field_edit::Cursor;

#[derive(Clone)]
pub(super) struct EvaluateLayout {
    pub bounds: Bounds<Pixels>,
    pub code: Bounds<Pixels>,
    pub rows: Vec<(Bounds<Pixels>, usize, PaneRow, bool)>,
    pub buttons: [(Bounds<Pixels>, &'static str); 2],
    text: String,
    cursor: Cursor,
    pub first_line: usize,
    code_lines: usize,
    result_focus: bool,
    char_w: f32,
    /// The answer's first row shown, how many fit, and the selected row.
    pub first: usize,
    fits: usize,
    pub at: Option<usize>,
    /// The frame the code is evaluated in.
    place: String,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

impl ReaderView {
    /// Open or close the window with the core's.
    pub(super) fn sync_evaluate_window(&mut self) {
        let open = self.session.state().evaluate_window().is_some();
        match (open, &self.modal) {
            (true, None) => {
                // Back from a row's right-click menu as it was; else opened afresh.
                self.modal = Some(match self.evaluate_under.take() {
                    Some((cursor, result_focus)) => Modal::Evaluate { cursor, result_focus },
                    None => {
                        let text = self.session.state().evaluate_window().map(|w| w.text.clone()).unwrap_or_default();
                        Modal::Evaluate { cursor: Cursor::at(None, true, &text), result_focus: false }
                    }
                });
            }
            (false, Some(Modal::Context { .. })) => self.evaluate_under = None,
            (false, Some(Modal::Evaluate { .. })) => self.modal = None,
            _ => {}
        }
    }

    fn window_text(&self) -> String {
        self.session.state().evaluate_window().map(|w| w.text.clone()).unwrap_or_default()
    }

    /// Edit the code: what the shared field path does, with the lines kept (a pasted method stays one).
    pub(super) fn evaluate_text_command(&mut self, command: lenz_content::field_edit::Command, cx: &mut Context<Self>) -> bool {
        let Some(Modal::Evaluate { cursor, result_focus: false }) = self.modal.as_ref() else { return false };
        let mut cursor = *cursor;
        let mut text = self.window_text();
        let outcome = multiline::execute(&mut cursor, &mut text, command);
        if let Some(Modal::Evaluate { cursor: c, .. }) = &mut self.modal { *c = cursor }
        self.field_native_notify |= if outcome.changed { 3 } else { 2 };
        if let Some(copy) = outcome.copy { self.dispatch(Command::CopyText(copy), cx) }
        if outcome.changed { self.dispatch(Command::Debug(DebugCommand::SetWindowText(text)), cx) }
        cx.notify();
        true
    }

    /// The window's own keys (Enter, Shift+Enter, the line moves, Tab, Escape); the rest edit the code.
    pub(super) fn evaluate_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(Modal::Evaluate { cursor, result_focus }) = self.modal.clone() else { return false };
        let k = &ev.keystroke;
        let key = k.key.as_str();
        let set = |v: &mut Self, c: Cursor, r: bool| if let Some(Modal::Evaluate { cursor, result_focus }) = &mut v.modal { *cursor = c; *result_focus = r };
        match key {
            "escape" => { self.dispatch(Command::Debug(DebugCommand::CloseEvaluate), cx); return true }
            "tab" => { set(self, cursor, !result_focus); if !result_focus && self.session.state().evaluate_window().is_some_and(|w| w.at.is_none()) { self.dispatch(Command::Debug(DebugCommand::WindowSelect(0)), cx) } cx.notify(); return true }
            _ => {}
        }
        if result_focus {
            let n = self.session.state().evaluate_rows().len();
            let at = self.session.state().evaluate_window().and_then(|w| w.at);
            let row = at.and_then(|a| self.session.state().evaluate_rows().get(a).cloned());
            let fold = match &row { Some(PaneRow::Variable { fold, .. }) => Some(*fold), _ => None };
            let primary = if self.mac_keys { k.modifiers.platform } else { k.modifiers.control };
            match key {
                "c" | "insert" if primary => self.copy_debug_value(cx),
                "up" => self.dispatch(Command::Debug(DebugCommand::WindowSelect(at.map_or(0, |a| a.saturating_sub(1)))), cx),
                "down" => self.dispatch(Command::Debug(DebugCommand::WindowSelect(at.map_or(0, |a| (a + 1).min(n.saturating_sub(1))))), cx),
                "enter" => if let Some(a) = at { self.dispatch(Command::Debug(DebugCommand::WindowActivate(a)), cx) },
                "right" if fold == Some(code_core::debug::Fold::Closed) => if let Some(a) = at { self.dispatch(Command::Debug(DebugCommand::WindowActivate(a)), cx) },
                "left" if fold == Some(code_core::debug::Fold::Open) => if let Some(a) = at { self.dispatch(Command::Debug(DebugCommand::WindowActivate(a)), cx) },
                _ => {}
            }
            cx.notify();
            return true;
        }
        let text = self.window_text();
        let caret = cursor.caret(&text);
        let shift = k.modifiers.shift;
        let moved = |at: usize| Cursor { caret: Some(at), anchor: if shift { Some(cursor.anchor.unwrap_or(caret)) } else { None } };
        match key {
            "enter" if shift => { self.evaluate_text_command(lenz_content::field_edit::Command::Insert("\n".into()), cx); }
            "enter" => { self.dispatch(Command::Debug(DebugCommand::EvaluateWindow), cx); }
            "up" | "down" => {
                match multiline::vertical(&text, caret, key == "down") {
                    Some(at) => set(self, moved(at), false),
                    None if key == "down" => { set(self, cursor, true); self.dispatch(Command::Debug(DebugCommand::WindowSelect(0)), cx) }
                    None => {}
                }
            }
            "home" | "end" if !k.modifiers.control && !k.modifiers.platform => set(self, moved(multiline::line_edge(&text, caret, key == "end")), false),
            _ => return false,
        }
        cx.notify();
        true
    }

    pub(super) fn evaluate_layout(&self) -> Option<EvaluateLayout> {
        // Under a row's right-click menu it is still drawn, as it was.
        let (cursor, result_focus) = match (&self.modal, self.evaluate_under) {
            (Some(Modal::Evaluate { cursor, result_focus }), _) => (*cursor, *result_focus),
            (Some(Modal::Context { .. }), Some(under)) => under,
            _ => return None,
        };
        let state = self.session.state();
        let window = state.evaluate_window()?;
        // The interface's font and sizes for its frame, the code's for the code and the answer.
        let (k, ui_h) = (ui_scale(1.0), pop_h());
        let lh = line_h();
        let row_h = debug_panel::pane_row_h();
        let cw = self.char_w.max(1.0);
        let w = (self.width - 24.0).clamp(0.0, 720.0 * k);
        let most = (self.height - 24.0).max(0.0);
        let pad = (if most < 300.0 { 8.0 } else { 16.0 }) * k;
        let footer_h = (28.0 * k).max(ui_h + 6.0);
        let header = ui_h + 10.0 * k;
        // Around the code and the answer: the title, the code box's edges, the answer's heading and the buttons.
        let around = 2.0 * pad + header + 12.0 * k + 12.0 * k + ui_h + 4.0 * k + 12.0 * k + footer_h;
        let wanted = window.text.split('\n').count().clamp(3, 12);
        let h = (around + wanted as f32 * lh + 8.0 * row_h).min(most);
        let (x, y) = ((self.width - w) / 2.0, ((self.height - h) / 2.0).max(self.height - self.status_h() - h - 16.0 * k));
        // In a low window the code gets two-fifths of the room, the answer the rest.
        let code_lines = wanted.min((((h - around) * 0.4) / lh).floor().max(1.0) as usize);
        let code_top = y + pad + header;
        let code = rect(x + pad, code_top, w - 2.0 * pad, code_lines as f32 * lh + 12.0 * k);
        let (line, _) = multiline::line_col(&window.text, cursor.caret(&window.text));
        let first_line = line.saturating_sub(code_lines.saturating_sub(1));
        let rows_top = code_top + code_lines as f32 * lh + 12.0 * k + 12.0 * k + ui_h + 4.0 * k;
        let footer_y = y + h - pad - footer_h;
        let fits = (((footer_y - 12.0 * k - rows_top) / row_h + 0.01).floor().max(0.0)) as usize;
        let at = window.at;
        let all = state.evaluate_rows();
        // The wheel's place, kept within the answer; a newly selected row comes into view.
        let first = self.evaluate_scroll.0.min(all.len().saturating_sub(fits.max(1)));
        let first = match at.filter(|_| at != self.evaluate_scroll.1) {
            Some(a) if a < first => a,
            Some(a) if fits > 0 && a >= first + fits => a + 1 - fits,
            _ => first,
        };
        let rows = all.into_iter().enumerate().skip(first).take(fits).map(|(i, r)| (rect(x + pad - 4.0 * k, rows_top + (i - first) as f32 * row_h, w - 2.0 * pad + 8.0 * k, row_h), i, r, Some(i) == at)).collect();
        let bw = |label: &str, strong: bool| (self.ui.width(label, ui_size(), strong) + 28.0 * k).max(80.0 * k);
        let place = state.debug_headline().map(|(_, place)| place).unwrap_or_default();
        let (ew, cwid) = (bw("Evaluate", true), bw("Close", false));
        let buttons = [(rect(x + w - pad - cwid - 8.0 * k - ew, footer_y, ew, footer_h), "Evaluate"), (rect(x + w - pad - cwid, footer_y, cwid, footer_h), "Close")];
        Some(EvaluateLayout { bounds: rect(x, y, w, h), code, rows, buttons, text: window.text.clone(), cursor, first_line, code_lines, result_focus, char_w: cw, first, fits, at, place })
    }

    /// The wheel in the window scrolls the answer, a line at a time from a trackpad's pixels: true when it is open.
    pub(super) fn evaluate_wheel(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) -> bool {
        if !matches!(self.modal, Some(Modal::Evaluate { .. })) { return false }
        let Some(l) = self.evaluate_layout() else { return false };
        self.evaluate_scroll.2 += match ev.delta { gpui::ScrollDelta::Pixels(p) => -f32::from(p.y) / debug_panel::pane_row_h(), gpui::ScrollDelta::Lines(l) => -l.y * 3.0 };
        let lines = self.evaluate_scroll.2.trunc();
        self.evaluate_scroll.2 -= lines;
        let last = self.session.state().evaluate_rows().len().saturating_sub(l.fits.max(1));
        self.evaluate_scroll.0 = (l.first as f32 + lines).clamp(0.0, last as f32) as usize;
        self.evaluate_scroll.1 = l.at;
        cx.notify();
        true
    }

    /// A right-click on one of the answer's rows: it is selected and its menu opens over the window (Copy Value,
    /// Copy Name, Evaluate Variable…, Add to Watches). True when the window is open.
    pub(super) fn evaluate_right_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(Modal::Evaluate { cursor, .. }) = self.modal.clone() else { return false };
        let Some(l) = self.evaluate_layout() else { return false };
        if let Some((_, i, PaneRow::Variable { .. }, _)) = l.rows.iter().find(|(b, ..)| b.contains(&ev.position)) {
            self.dispatch(Command::Debug(DebugCommand::WindowSelect(*i)), cx);
            self.evaluate_under = Some((cursor, true));
            let entries = self.session.state().debug_value_menu();
            self.modal = Some(Modal::Context { entries, at: 0, x: f32::from(ev.position.x), y: f32::from(ev.position.y), scroll: 0.0 });
        }
        cx.notify();
        true
    }

    /// A click in the window: true when it is open.
    pub(super) fn evaluate_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if !matches!(self.modal, Some(Modal::Evaluate { .. })) { return false }
        let Some(l) = self.evaluate_layout() else { return false };
        let point = ev.position;
        if let Some((_, label)) = l.buttons.iter().find(|(b, _)| b.contains(&point)) {
            self.dispatch(Command::Debug(if *label == "Close" { DebugCommand::CloseEvaluate } else { DebugCommand::EvaluateWindow }), cx);
            return true;
        }
        if l.code.contains(&point) {
            let (lh, k) = (line_h(), ui_scale(1.0));
            let line = l.first_line + ((f32::from(point.y) - f32::from(l.code.origin.y) - 6.0 * k) / lh).floor().max(0.0) as usize;
            let column = ((f32::from(point.x) - f32::from(l.code.origin.x) - 10.0 * k) / l.char_w).round().max(0.0) as usize;
            let at = match multiline::line_at(&l.text, line) {
                Some((start, text)) => start + text.char_indices().nth(column).map_or(text.len(), |(i, _)| i),
                None => l.text.len(),
            };
            // As the app's other fields: one click places the caret (Shift extends), two take the word, three all.
            let command = l.cursor.click(&l.text, at, ev.click_count, ev.modifiers.shift);
            if let Some(Modal::Evaluate { result_focus, .. }) = &mut self.modal { *result_focus = false }
            self.evaluate_text_command(command, cx);
            return true;
        }
        if let Some((b, i, row, _)) = l.rows.iter().find(|(b, ..)| b.contains(&point)) {
            if let Some(Modal::Evaluate { result_focus, .. }) = &mut self.modal { *result_focus = true }
            let on_chevron = matches!(row, PaneRow::Variable { depth, .. } if {
                let (from, width) = debug_panel::chevron_span(*depth as usize);
                let dx = f32::from(point.x) - f32::from(b.origin.x);
                dx >= from - 2.0 && dx < from + width + 2.0
            });
            self.dispatch(Command::Debug(if on_chevron || ev.click_count >= 2 { DebugCommand::WindowActivate(*i) } else { DebugCommand::WindowSelect(*i) }), cx);
            return true;
        }
        true
    }
}

impl EvaluateLayout {
    /// The caret's line in the code, in the window: where the platform's text input places its window.
    pub(super) fn caret_line_bounds(&self) -> Bounds<Pixels> {
        let k = ui_scale(1.0);
        let (line, _) = multiline::line_col(&self.text, self.cursor.caret(&self.text));
        let row = line.saturating_sub(self.first_line).min(self.code_lines.saturating_sub(1));
        rect(f32::from(self.code.origin.x) + 10.0 * k, f32::from(self.code.origin.y) + 6.0 * k + row as f32 * line_h(), (f32::from(self.code.size.width) - 20.0 * k).max(0.0), line_h())
    }

    /// Drawn as the app's dialogs: its title, hint, labels and buttons in the interface's font; the code and the
    /// answer in the code's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        let lh = line_h();
        let cw = self.char_w;
        let (k, size, small, ui_h) = (ui_scale(1.0), ui_size(), ui_scale(12.0), pop_h());
        let b = |r: &Bounds<Pixels>| (x0 + f32::from(r.origin.x), y0 + f32::from(r.origin.y), f32::from(r.size.width), f32::from(r.size.height));
        let (x, y, w, h) = b(&self.bounds);
        let (bg, border) = p.raised();
        let ink = p.ink(bg);
        let pad = (f32::from(self.code.origin.x) - f32::from(self.bounds.origin.x)).max(0.0);
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            ui.text(window, cx, x + pad, y + pad, ui_h, "Evaluate", size, true, ink.strong);
            let at = x + pad + ui.width("Evaluate", size, true) + 10.0 * k;
            ui.text(window, cx, at, y + pad, ui_h, &ui.fit(&self.place, small, false, x + w - pad - at), small, false, ink.secondary);
            // The code: a field in the code's font, its selection and caret.
            let (cx0, cy0, cwid, chei) = b(&self.code);
            lenz_gpui::popup::field(window, cx0, cy0, cwid, chei, if self.result_focus { border } else { p.accent }, p.bg);
            let caret = self.cursor.caret(&self.text);
            let selection = self.cursor.selection(&self.text);
            let (tx0, ty0) = (cx0 + 10.0 * k, cy0 + 6.0 * k);
            let mut start = 0;
            for (n, line) in self.text.split('\n').enumerate() {
                let end = start + line.len();
                if n >= self.first_line && n < self.first_line + self.code_lines {
                    let ly = ty0 + (n - self.first_line) as f32 * lh;
                    let bounds = rect(tx0, ly, (cwid - 20.0 * k).max(0.0), lh);
                    if let Some(sel) = selection.clone().filter(|s| s.start <= end && s.end >= start) {
                        let (from, to) = (sel.start.max(start) - start, sel.end.min(end) - start);
                        let col = |b: usize| line.get(..b).map_or(0, |t| t.chars().count()) as f32;
                        lenz_gpui::fill(window, tx0 + col(from) * cw, ly, ((col(to) - col(from)) * cw).max(if sel.end > end { cw / 2.0 } else { 0.0 }), lh, p.selected_bg);
                    }
                    let here = caret >= start && caret <= end && !self.result_focus;
                    let cursor = if here { Cursor { caret: Some(caret - start), anchor: None } } else { Cursor::at(Some(0), false, line) };
                    lenz_gpui::field::paint(lenz_gpui::field::View { text: line, cursor, bounds, char_w: cw, active: here }, window, cx, m, p);
                }
                start = end + 1;
            }
            // The answer: a small heading, then its tree, drawn as the debug view's variables.
            ui.text(window, cx, cx0, cy0 + chei + 12.0 * k, ui_h, "Result", small, true, ink.secondary);
            if self.rows.is_empty() {
                ui.text(window, cx, cx0, cy0 + chei + 12.0 * k + ui_h + 4.0 * k, ui_h, &ui.fit("Nothing evaluated yet: Enter evaluates the code above", size, false, cwid), size, false, ink.secondary);
            }
            for (r, _, row, selected) in &self.rows {
                debug_panel::paint_pane_row(window, cx, ui, m, cw, p, bg, b(r), row, selected.then_some(self.result_focus));
            }
            // The keys, left of the buttons where they fit.
            let (ex, ey, _, eh) = b(&self.buttons[0].0);
            let hint = "Enter evaluates · Shift+Enter new line · Tab to the result";
            if x + pad + ui.width(hint, small, false) + 12.0 * k < ex { ui.text(window, cx, x + pad, ey, eh, hint, small, false, ink.secondary); }
            for (i, (r, label)) in self.buttons.iter().enumerate() {
                let (bx, by, bw, bh) = b(r);
                lenz_gpui::ui::dialog_button(ui, window, cx, p, rect(bx, by, bw, bh), label, size, if i == 0 { lenz_gpui::ui::Press::Main } else { lenz_gpui::ui::Press::Plain });
            }
        });
    }
}
