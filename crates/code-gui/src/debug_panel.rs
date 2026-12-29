//! The debug view's second column, as RubyMine's debugger draws it beside the frames: tabs (Threads & Variables,
//! Console, Breakpoints), the evaluate line at the top of the variables (Enter evaluates into the first row, Shift+Enter
//! watches), and the variables tree with the watches and the frame's scopes. The first column is the results list
//! (the thread and its whole stack). The core holds the tab, the line's text and the selected row; the caret and which
//! part has the keys are kept here.
use super::*;
use code_core::session::{debug_text, DebugCommand, DebugListRow, DebugTab, PaneRow, VarSource};
use lenz_content::field_edit::Cursor;

/// What has the keys in the debug panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum DebugFocus {
    #[default]
    List,
    Evaluate,
    Pane,
}

#[derive(Clone)]
pub(super) struct DebugPaneLayout {
    /// The window's tabs, in their row across it.
    pub tabs: Vec<(Bounds<Pixels>, DebugTab, bool)>,
    pub tab_row: Bounds<Pixels>,
    pub evaluate: Option<Bounds<Pixels>>,
    pub rows: Vec<(Bounds<Pixels>, usize, PaneRow, bool)>,
    pub area: Bounds<Pixels>,
    /// The first row shown, how many fit, and the selected row it was laid out for.
    pub first: usize,
    pub fits: usize,
    pub at: Option<usize>,
    /// Rows below the shown ones.
    pub below: usize,
    text: String,
    cursor: Cursor,
    focus: DebugFocus,
    focused: bool,
    char_w: f32,
}

/// The tabs' row, in the interface's size.
fn tab_row_h() -> f32 { ui_scale(30.0).max(pop_h() + 8.0) }
/// The Debug window's row of tabs under its heading.
pub(super) fn window_tabs_h() -> f32 { tab_row_h() }
/// A variables row: a code line and a little air.
pub(super) fn pane_row_h() -> f32 { line_h() + ui_scale(4.0) }
/// The room above the Debug window's list, so its first row's box is level with the evaluate line and the rows below it
/// with the variables.
pub(super) fn list_head() -> f32 { ui_scale(18.0) }

/// The colour of what the debugged program is doing: stopped, stopped by an exception, running, or ended.
pub(super) fn state_color(g: &code_core::debug::Debugger, p: &lenz_content::theme::Palette) -> u32 {
    use code_core::debug::Status;
    match g.status() {
        Status::Stopped if g.stop().is_some_and(|s| s.reason == "exception") => p.error,
        Status::Stopped => p.accent,
        Status::Starting | Status::Running => p.status[0],
        Status::Ended => p.ink(p.sidebar_bg).disabled,
    }
}

/// A row of the Debug window's list: the thread shown (a list to open where there are more), the others below it, and
/// its stack, each method and then where it is. The frame whose variables show has the gutter's pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_list_row(window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, code: Metrics, cw: f32, p: &lenz_content::theme::Palette, (x, y, w, h): (f32, f32, f32, f32), row: &DebugListRow, selected: Option<bool>, first: bool) {
    use lenz_gpui::icons as glyphs;
    let (k, size, small) = (ui_scale(1.0), ui_size(), ui_scale(12.0));
    let ground = p.sidebar_bg;
    let ink = p.ink(ground);
    // The first row stands in the evaluate line's row, a little taller than the list's.
    let (hy, hh) = if first { (y - 12.0 * k, line_h() + 10.0 * k) } else { (y, h) };
    let fill = |window: &mut Window, current: bool| {
        let color = match selected { Some(true) => p.menu_selected(ground), Some(false) => lenz_content::theme::mix(ground, p.fg, 0.08), None if current => lenz_content::theme::mix(ground, p.fg, 0.08), None => return };
        lenz_gpui::popup::row(window, x, y, w, h, color);
    };
    let name_x = x + 28.0 * k;
    match row {
        DebugListRow::Threads { name, detail, open } => {
            let more = !detail.is_empty();
            let (bx, bw) = (x + 8.0 * k, (w - 16.0 * k).max(0.0));
            let field = p.ink(p.bg);
            if more { lenz_gpui::popup::field(window, bx, hy, bw, hh, if selected == Some(true) { p.accent } else { p.border }, p.bg) }
            let mut end = bx + bw - 10.0 * k;
            if more {
                ui.icon(window, cx, end - 14.0 * k, hy, hh, if *open { glyphs::CHEVRON_UP } else { glyphs::CHEVRON_DOWN }, 14.0 * k, field.secondary);
                end -= 22.0 * k;
                let tw = ui.width(detail, small, false);
                if bw > tw + 140.0 * k { ui.text(window, cx, end - tw, hy, hh, detail, small, false, field.secondary); end -= tw + 12.0 * k; }
            }
            let from = bx + if more { 10.0 * k } else { 2.0 * k };
            let label = ui.fit("Thread", size, false, end - from);
            ui.text(window, cx, from, hy, hh, &label, size, false, field.secondary);
            let at = from + ui.width(&label, size, false) + 6.0 * k;
            ui.text(window, cx, at, hy, hh, &ui.fit(name, size, false, end - at), size, false, field.strong);
        }
        DebugListRow::Thread { name, stopped } => {
            fill(window, false);
            let ink = if selected == Some(true) { p.ink(p.menu_selected(ground)) } else { ink };
            let label = ui.fit(name, size, false, x + w - name_x - 8.0 * k);
            ui.text(window, cx, name_x, y, h, &label, size, false, ink.normal);
            if *stopped {
                let at = name_x + ui.width(&label, size, false) + 10.0 * k;
                ui.text(window, cx, at, y, h, &ui.fit("stopped here", small, false, x + w - at - 8.0 * k), small, false, ink.secondary);
            }
        }
        DebugListRow::Frame { name, place, current, library } => {
            fill(window, *current);
            let ink = if selected == Some(true) { p.ink(p.menu_selected(ground)) } else { ink };
            if *current { paint_debug_mark(window, x + 17.0 * k, y + h / 2.0, code.line_h * 0.85, code_core::session::DebugMark::Execution { on_breakpoint: false }, p.accent, p.error); }
            let shown = code_core::chrome::ellipsize(name, ((x + w - name_x - 8.0 * k) / cw).max(0.0) as usize);
            lenz_gpui::text(window, cx, code, name_x, y + (h - code.line_h) / 2.0, &shown, if *library { ink.secondary } else if *current { ink.strong } else { ink.normal });
            let at = name_x + shown.chars().count() as f32 * cw + 12.0 * k;
            ui.text(window, cx, at, y, h, &ui.fit(place, small, false, x + w - at - 8.0 * k), small, false, ink.secondary);
        }
        DebugListRow::MoreFrames(n) => {
            fill(window, false);
            ui.text(window, cx, name_x, y, h, &ui.fit(&format!("{n} more frames (Enter loads them)"), size, false, x + w - name_x - 8.0 * k), size, false, ink.secondary);
        }
        DebugListRow::Note(text) => { ui.text(window, cx, x + 12.0 * k, hy, hh, &ui.fit(text, size, false, w - 20.0 * k), size, false, ink.secondary); }
        // Only a list without a debug session has them, and then the Breakpoints tab shows instead.
        DebugListRow::Breakpoint => {}
    }
}

/// Where a variables row's chevron is, from the row's left: its depth's indent, then the chevron's 16.
pub(super) fn chevron_span(depth: usize) -> (f32, f32) {
    let k = ui_scale(1.0);
    (6.0 * k + depth as f32 * 16.0 * k, 16.0 * k)
}

/// One row of a variables tree (the debug view's, the Evaluate window's), drawn the same in both: the chevron and a
/// watch's eye as icons, the name, type and value in the code's font (they are data), headings in the interface's. A
/// literal has the editor's colour; an object or a list, whose parts open below it, is quieter.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_pane_row(window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, code: Metrics, cw: f32, p: &lenz_content::theme::Palette, ground: u32, (x, y, w, h): (f32, f32, f32, f32), row: &PaneRow, selected: Option<bool>) {
    use lenz_gpui::icons as glyphs;
    let k = ui_scale(1.0);
    let ground = match selected {
        Some(focused) => {
            let fill = if focused { p.menu_selected(ground) } else { lenz_content::theme::mix(ground, p.fg, 0.08) };
            lenz_gpui::popup::row(window, x, y, w, h, fill);
            fill
        }
        None => ground,
    };
    let ink = p.ink(ground);
    let text_y = y + (h - code.line_h) / 2.0;
    let fit = |s: &str, room: f32| code_core::chrome::ellipsize(s, (room / cw).max(0.0) as usize);
    let icon = 14.0 * k;
    match row {
        PaneRow::Variable { depth, name, value, kind, fold, source, tidy, .. } => {
            let (cx0, cwid) = chevron_span(*depth as usize);
            let glyph = match fold { code_core::debug::Fold::Closed => Some(glyphs::CHEVRON_RIGHT), code_core::debug::Fold::Open => Some(glyphs::CHEVRON_DOWN), code_core::debug::Fold::Loading => Some(glyphs::LOADING), code_core::debug::Fold::Leaf => None };
            if let Some(g) = glyph { ui.icon(window, cx, x + cx0 + (cwid - icon) / 2.0, y, h, g, icon, ink.secondary) }
            let mut tx = x + cx0 + cwid + 4.0 * k;
            // A watch: an eye; an evaluation: the arrow of a prompt.
            let lead = match source { VarSource::Watch(_) if *depth == 0 => Some(glyphs::EYE), VarSource::Evaluated if *depth == 0 => Some(glyphs::ARROW_RIGHT), _ => None };
            if let Some(g) = lead { ui.icon(window, cx, tx, y, h, g, icon, ink.secondary); tx += icon + 6.0 * k; }
            // A scope's heading has no value: its name alone, as a heading.
            if value.is_empty() && kind.is_none() {
                ui.text(window, cx, tx, y, h, &ui.fit(name, ui_size(), true, x + w - tx), ui_size(), true, ink.strong);
                return;
            }
            let error = kind.as_deref() == Some(code_core::debug::FAILED);
            let name_shown = fit(name, (w * 0.4).max(cw));
            lenz_gpui::text(window, cx, code, tx, text_y, &name_shown, ink.strong);
            tx += (name_shown.chars().count() as f32 + 1.0) * cw;
            lenz_gpui::text(window, cx, code, tx, text_y, "=", ink.secondary);
            tx += 2.0 * cw;
            if let Some(kd) = debug_text::shown_type(kind.as_deref(), value) {
                let shown = format!("{{{kd}}}");
                lenz_gpui::text(window, cx, code, tx, text_y, &shown, ink.secondary);
                tx += (shown.chars().count() as f32 + 1.0) * cw;
            }
            let color = match debug_text::value_color(value, p) {
                _ if error => p.readable_on(p.error, ground),
                Some(color) => p.readable_on(color, ground),
                None if value.starts_with(['#', '[', '{']) || value.ends_with([']', '}']) => ink.secondary,
                None => ink.normal,
            };
            let room = ((x + w - tx - 4.0 * k) / cw).max(0.0) as usize;
            lenz_gpui::text(window, cx, code, tx, text_y, &debug_text::brief_value(value, room, *tidy), color);
        }
        PaneRow::Console { kind, text } => {
            let tx = x + 6.0 * k;
            let (glyph, color, text_color) = match kind {
                code_core::debug::ConsoleKind::Input => (Some(glyphs::ARROW_RIGHT), ink.secondary, ink.strong),
                code_core::debug::ConsoleKind::Error => (Some(glyphs::ERROR), p.readable_on(p.error, ground), p.readable_on(p.error, ground)),
                code_core::debug::ConsoleKind::Info => (Some(glyphs::INFO), ink.secondary, ink.secondary),
                _ => (None, ink.normal, ink.normal),
            };
            if let Some(g) = glyph { ui.icon(window, cx, tx, y, h, g, icon, color) }
            let at = tx + icon + 6.0 * k;
            lenz_gpui::text(window, cx, code, at, text_y, &fit(text, x + w - at), text_color);
        }
        PaneRow::Breakpoint { place, code: line, text, enabled, used, .. } => {
            // The gutter's own mark, then where, its code, and what it does besides stopping.
            let mark = code_core::session::DebugMark::Breakpoint { verified: None, conditional: !text.is_empty(), enabled: *enabled, muted: !used };
            paint_debug_mark(window, x + 6.0 * k + icon / 2.0, y + h / 2.0, code.line_h, mark, mark.color(p), p.error);
            let mut tx = x + 6.0 * k + icon + 8.0 * k;
            for (part, color) in [(place.as_str(), if *enabled && *used { ink.strong } else { ink.secondary }), (line.as_str(), ink.secondary), (text.as_str(), ink.normal)] {
                if part.is_empty() || tx >= x + w { continue }
                let shown = fit(part, x + w - tx);
                lenz_gpui::text(window, cx, code, tx, text_y, &shown, color);
                tx += (shown.chars().count() as f32 + 3.0) * cw;
            }
        }
        PaneRow::Note(text) => { ui.text(window, cx, x + 8.0 * k, y, h, &ui.fit(text, ui_size(), false, w - 16.0 * k), ui_size(), false, ink.secondary); }
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

impl ReaderView {
    /// Whether the results panel shows the debug view.
    pub(super) fn debug_panel_shown(&self) -> bool {
        self.session.state().results().is_some_and(|r| r.is_debug())
    }

    /// The Debug window's tabs in `tab_row`, and what its tab shows beside the frames or across the window in `area`
    /// (empty where the frames or the program's output take the whole body).
    pub(super) fn debug_pane_layout(&self, tab_row: Bounds<Pixels>, area: Bounds<Pixels>, two_columns: bool) -> Option<DebugPaneLayout> {
        if !self.debug_panel_shown() { return None }
        let state = self.session.state();
        let cw = self.char_w.max(1.0);
        let (x, y, w, h) = (f32::from(area.origin.x), f32::from(area.origin.y), f32::from(area.size.width), f32::from(area.size.height));
        let current = state.debug().map_or(DebugTab::Breakpoints, |d| d.tab);
        let k = ui_scale(1.0);
        let (tab_y, tab_h) = (f32::from(tab_row.origin.y), f32::from(tab_row.size.height));
        let mut tx = f32::from(tab_row.origin.x) + 6.0 * k;
        let tabs = state.debug_tabs(two_columns).into_iter().map(|t| {
            let tw = self.ui.width(t.label(), ui_size(), false) + 24.0 * k;
            let b = rect(tx, tab_y, tw, tab_h);
            tx += tw;
            (b, t, t == current || two_columns && matches!((current, t), (DebugTab::Frames, DebugTab::Variables) | (DebugTab::TestDetails, DebugTab::Tests)))
        }).collect();
        let mut top = y + 6.0 * k;
        let lh = pane_row_h();
        let shows_variables = h > 0.0 && (state.debug().is_some() && matches!(current, DebugTab::Variables) || current == DebugTab::Frames && two_columns && state.debug().is_some());
        let evaluate = shows_variables.then(|| { let b = rect(x + 8.0 * k, top, (w - 16.0 * k).max(0.0), line_h() + 10.0 * k); top += line_h() + 16.0 * k; b });
        let pane = state.debug_pane();
        let at = state.debug().and_then(|d| d.pane_at);
        let fits = (((y + h - top) / lh).floor().max(0.0)) as usize;
        let first = self.debug_pane_scroll.min(pane.len().saturating_sub(fits.max(1)));
        // A newly selected row comes into view; otherwise the wheel's place stays.
        let first = match at.filter(|_| at != self.debug_pane_revealed) {
            Some(a) if a < first => a,
            Some(a) if fits > 0 && a >= first + fits => a + 1 - fits,
            _ => first,
        };
        let total = pane.len();
        let rows: Vec<_> = pane.into_iter().enumerate().skip(first).take(fits).map(|(i, row)| {
            (rect(x + 4.0 * k, top + (i - first) as f32 * lh, (w - 8.0 * k).max(0.0), lh), i, row, Some(i) == at)
        }).collect();
        let below = total.saturating_sub(first + rows.len());
        let text = state.debug().map(|d| d.evaluate.clone()).unwrap_or_default();
        let (rows, fits) = if h > 0.0 { (rows, fits) } else { (Vec::new(), 0) };
        Some(DebugPaneLayout { tabs, tab_row, evaluate, rows, area, first, fits, at, below, cursor: self.debug_eval_cursor, text, focus: self.debug_focus, focused: self.results_focus, char_w: cw })
    }

    /// The wheel over the variables (and the console, the breakpoints): they scroll, a line at a time from a
    /// trackpad's pixels. True when it was there.
    pub(super) fn debug_pane_wheel(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.debug_pane_drawn.as_ref().filter(|l| l.area.contains(&ev.position)) else { return false };
        let (first, fits) = (l.first, l.fits);
        self.debug_pane_wheel += match ev.delta { gpui::ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), gpui::ScrollDelta::Lines(l) => -l.y * 3.0 };
        let lines = self.debug_pane_wheel.trunc();
        self.debug_pane_wheel -= lines;
        let last = self.session.state().debug_pane().len().saturating_sub(fits.max(1));
        self.debug_pane_scroll = (first as f32 + lines).clamp(0.0, last as f32) as usize;
        cx.notify();
        true
    }

    /// Give the evaluate line the keys (Show Debugger), its text selected.
    pub(super) fn focus_debug_evaluate(&mut self, cx: &mut Context<Self>) {
        self.results_focus = true;
        self.tree_focus = false;
        let variables = self.session.state().debug().is_some_and(|d| matches!(d.tab, DebugTab::Variables | DebugTab::Frames));
        if !variables { self.debug(DebugCommand::Tab(DebugTab::Variables), cx) }
        self.debug_focus = DebugFocus::Evaluate;
        self.debug_eval_cursor = Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str()));
        cx.notify();
    }

    fn debug(&mut self, command: DebugCommand, cx: &mut Context<Self>) {
        self.dispatch(Command::Debug(command), cx);
    }

    /// The evaluate line's text and caret, when it has the keys: the native text input's field.
    pub(super) fn debug_evaluate_field(&self) -> Option<(&str, Cursor)> {
        if !self.results_focus || self.debug_focus != DebugFocus::Evaluate || !self.debug_panel_shown() { return None }
        let d = self.session.state().debug()?;
        Some((d.evaluate.as_str(), self.debug_eval_cursor))
    }

    /// Edit the evaluate line (keys and the platform's text input alike).
    pub(super) fn debug_evaluate_command(&mut self, command: lenz_content::field_edit::Command, cx: &mut Context<Self>) -> bool {
        let Some((text, cursor)) = self.debug_evaluate_field() else { return false };
        let mut text = text.to_owned();
        let mut cursor = cursor;
        let outcome = cursor.execute(&mut text, command.first_line());
        self.debug_eval_cursor = cursor;
        self.field_native_notify |= if outcome.changed { 3 } else { 2 };
        if let Some(copy) = outcome.copy { self.dispatch(Command::CopyText(copy), cx) }
        if outcome.changed { self.debug(DebugCommand::SetEvaluate(text), cx) }
        cx.notify();
        true
    }

    pub(super) fn debug_tab_keys(&mut self, key: &str, alt: bool, cx: &mut Context<Self>) -> bool {
        if !alt { return false }
        // As the window lays itself out: frames beside the variables from 520 px on.
        let tabs = self.session.state().debug_tabs(self.width >= 520.0);
        let Some(i) = key.parse::<usize>().ok().filter(|i| (1..=tabs.len()).contains(i)) else { return false };
        self.debug(DebugCommand::Tab(tabs[i - 1]), cx);
        true
    }

    /// Keys while the debug panel has focus: true when they were its. The list keeps its own (arrows, Enter).
    pub(super) fn debug_panel_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.debug_panel_shown() { return false }
        let k = &ev.keystroke;
        let key = k.key.as_str();
        if self.debug_tab_keys(key, k.modifiers.alt, cx) { return true }
        let variables = self.session.state().debug().is_some_and(|d| matches!(d.tab, DebugTab::Variables | DebugTab::Frames));
        if key == "tab" {
            let order: Vec<DebugFocus> = [DebugFocus::List, DebugFocus::Evaluate, DebugFocus::Pane].into_iter().filter(|f| *f != DebugFocus::Evaluate || variables).collect();
            let i = order.iter().position(|f| *f == self.debug_focus).unwrap_or(0);
            // Past the last part (or before the first), Tab does what it does elsewhere in the results panel.
            if !k.modifiers.shift && i + 1 == order.len() || k.modifiers.shift && i == 0 { self.debug_focus = DebugFocus::List; return false }
            self.debug_focus = order[if k.modifiers.shift { i - 1 } else { i + 1 }];
            if self.debug_focus == DebugFocus::Evaluate { self.debug_eval_cursor = Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str())) }
            if self.debug_focus == DebugFocus::Pane && self.session.state().debug().is_some_and(|d| d.pane_at.is_none()) { self.debug(DebugCommand::PaneSelect(0), cx) }
            cx.notify();
            return true;
        }
        match self.debug_focus {
            DebugFocus::List => false,
            DebugFocus::Evaluate => {
                match key {
                    "enter" => { self.debug(if k.modifiers.shift { DebugCommand::WatchLine } else { DebugCommand::EvaluateLine }, cx); self.debug_eval_cursor = Cursor::at(None, true, self.session.state().debug().map_or("", |d| d.evaluate.as_str())); }
                    "escape" => { self.debug_focus = DebugFocus::List; cx.notify(); }
                    "down" => { self.debug_focus = DebugFocus::Pane; self.debug(DebugCommand::PaneSelect(0), cx); }
                    _ => {
                        if let Some(command) = lenz_gpui::field::command(ev, cx) { self.debug_evaluate_command(command, cx); }
                    }
                }
                true
            }
            DebugFocus::Pane => {
                let n = self.session.state().debug_pane().len();
                let at = self.session.state().debug().and_then(|d| d.pane_at);
                match key {
                    "up" if at == Some(0) && variables => { self.debug_focus = DebugFocus::Evaluate; cx.notify(); }
                    "up" => self.debug(DebugCommand::PaneSelect(at.map_or(0, |a| a.saturating_sub(1))), cx),
                    "down" => self.debug(DebugCommand::PaneSelect(at.map_or(0, |a| (a + 1).min(n.saturating_sub(1)))), cx),
                    "enter" | "right" | "left" => if let Some(a) = at {
                        let row = self.session.state().debug_pane().get(a).cloned();
                        let open = matches!(&row, Some(PaneRow::Variable { fold: code_core::debug::Fold::Open, .. }));
                        let closed = matches!(&row, Some(PaneRow::Variable { fold: code_core::debug::Fold::Closed, .. }));
                        if key == "enter" || key == "right" && closed || key == "left" && open { self.debug(DebugCommand::PaneActivate(a), cx) }
                    },
                    "c" | "insert" if if self.mac_keys { k.modifiers.platform } else { k.modifiers.control } => self.copy_debug_value(cx),
                    "delete" | "backspace" => if self.session.disabled(CommandId::RemoveWatch).is_none()
                        && let code_core::actions::CatalogAction::Command(c) = self.session.action(CommandId::RemoveWatch) { self.dispatch(c, cx) },
                    "escape" => { self.debug_focus = DebugFocus::List; cx.notify(); }
                    _ => return false,
                }
                true
            }
        }
    }

    /// Whether a variables list (the debug view's, the Evaluate window's answer) has the keys on a selected row.
    pub(super) fn debug_value_has_keys(&self) -> bool {
        match &self.modal {
            Some(Modal::Evaluate { result_focus, .. }) => *result_focus,
            None => self.results_focus && self.debug_focus == DebugFocus::Pane && self.debug_panel_shown(),
            _ => false,
        }
    }

    /// A right-click on a variable's row in the debug view: it is selected and its menu opens. True when it was there.
    pub(super) fn debug_pane_right_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.debug_pane_drawn.as_ref() else { return false };
        let Some(i) = l.rows.iter().find(|(b, _, row, _)| b.contains(&ev.position) && matches!(row, PaneRow::Variable { .. })).map(|(_, i, ..)| *i) else { return false };
        self.results_focus = true;
        self.tree_focus = false;
        self.debug_focus = DebugFocus::Pane;
        self.debug(DebugCommand::PaneSelect(i), cx);
        let entries = self.session.state().debug_value_menu();
        self.modal = Some(Modal::Context { entries, at: 0, x: f32::from(ev.position.x), y: f32::from(ev.position.y), scroll: 0.0 });
        cx.notify();
        true
    }

    /// Copy Value: the selected variable's whole value, as the core gives it (the rows cut it to their width).
    pub(super) fn copy_debug_value(&mut self, cx: &mut Context<Self>) {
        match self.session.action(CommandId::CopyDebugValue) {
            code_core::actions::CatalogAction::Command(c) => self.dispatch(c, cx),
            _ => cx.notify(),
        }
    }

    /// A click in the second column: true when it was there.
    pub(super) fn debug_pane_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.debug_pane_drawn.take() else { return false };
        let point = ev.position;
        let hit = l.area.contains(&point) || l.tab_row.contains(&point);
        let result = (|| {
            if !hit { return false }
            self.results_focus = true;
            self.tree_focus = false;
            if let Some((_, t, _)) = l.tabs.iter().find(|(b, _, _)| b.contains(&point)) { self.debug(DebugCommand::Tab(*t), cx); return true }
            if l.tab_row.contains(&point) { cx.notify(); return true }
            if let Some(b) = l.evaluate.filter(|b| b.contains(&point)) {
                self.debug_focus = DebugFocus::Evaluate;
                let k = ui_scale(1.0);
                let view = lenz_gpui::field::View { text: &l.text, cursor: Cursor::at(None, false, &l.text), bounds: rect(f32::from(b.origin.x) + 30.0 * k, f32::from(b.origin.y) + 5.0 * k, (f32::from(b.size.width) - 38.0 * k).max(0.0), line_h()), char_w: l.char_w, active: true };
                let at = lenz_gpui::field::hit_test(view, point, window, self.metrics());
                self.debug_eval_cursor = Cursor { caret: Some(at), anchor: None };
                cx.notify();
                return true;
            }
            if let Some((b, i, row, _)) = l.rows.iter().find(|(b, ..)| b.contains(&point)) {
                self.debug_focus = DebugFocus::Pane;
                // The chevron opens or closes; a double-click does too, or opens a breakpoint's line.
                let on_chevron = match row { PaneRow::Variable { depth, .. } => {
                    let (from, width) = chevron_span(*depth as usize);
                    let dx = f32::from(point.x) - f32::from(b.origin.x);
                    dx >= from - 2.0 && dx < from + width + 2.0
                } _ => false };
                if on_chevron || ev.click_count >= 2 { self.debug(DebugCommand::PaneActivate(*i), cx) } else { self.debug(DebugCommand::PaneSelect(*i), cx) }
                return true;
            }
            cx.notify();
            true
        })();
        self.debug_pane_drawn = Some(l);
        result
    }
}

impl DebugPaneLayout {
    /// Drawn at the view's origin `x0, y0` (the layout is in the view's own coordinates).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        let at = |b: &Bounds<Pixels>| Bounds { origin: b.origin + gpui::point(px(x0), px(y0)), size: b.size };
        use lenz_gpui::icons as glyphs;
        let cw = self.char_w;
        let k = ui_scale(1.0);
        let ink = p.ink(p.bg);
        let area = at(&self.area);
        let (ax, ay, aw, ah) = (f32::from(area.origin.x), f32::from(area.origin.y), f32::from(area.size.width), f32::from(area.size.height));
        // The window's tabs across it: the interface's font, the shown one strong over an accent line, the pointer's on
        // a hover fill; a line below the row.
        let tab_row = at(&self.tab_row);
        let (rx, ry, rw, rh) = (f32::from(tab_row.origin.x), f32::from(tab_row.origin.y), f32::from(tab_row.size.width), f32::from(tab_row.size.height));
        window.with_content_mask(Some(gpui::ContentMask { bounds: tab_row }), |window| {
            let mouse = window.mouse_position();
            for (b, tab, current) in &self.tabs {
                let b = &at(b);
                let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                if !*current && b.contains(&mouse) { lenz_gpui::ui::round(window, x + 2.0 * k, y + 3.0 * k, w - 4.0 * k, h - 6.0 * k, 5.0, lenz_content::theme::mix(p.bg, p.fg, 0.08)) }
                if *current { lenz_gpui::fill(window, x + 8.0 * k, y + h - 2.0, w - 16.0 * k, 2.0, p.accent) }
                ui.text(window, cx, x + 12.0 * k, y, h, tab.label(), ui_size(), *current, if *current { ink.strong } else { ink.secondary });
            }
            lenz_gpui::fill(window, rx, ry + rh - 1.0, rw, 1.0, p.border);
        });
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(ax, ay, aw, ah) }), |window| {
            // The evaluate line: a field as the app's others, a search icon, the expression in the code's font.
            if let Some(b) = self.evaluate.map(|b| at(&b)) {
                let (x, y, w, h) = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                let active = self.focused && self.focus == DebugFocus::Evaluate;
                lenz_gpui::popup::field(window, x, y, w, h, if active { p.accent } else { p.border }, p.bg);
                ui.icon(window, cx, x + 9.0 * k, y, h, glyphs::ARROW_RIGHT, 14.0 * k, ink.secondary);
                let inner = rect(x + 30.0 * k, y + (h - m.line_h) / 2.0, (w - 38.0 * k).max(0.0), m.line_h);
                if self.text.is_empty() && !active {
                    let hint = "Evaluate an expression · Shift+Enter adds a watch";
                    ui.text(window, cx, x + 30.0 * k, y, h, &ui.fit(hint, ui_size(), false, w - 40.0 * k), ui_size(), false, ink.secondary);
                } else {
                    lenz_gpui::field::paint(lenz_gpui::field::View { text: &self.text, cursor: if active { self.cursor } else { Cursor::at(Some(0), false, &self.text) }, bounds: inner, char_w: cw, active }, window, cx, m, p);
                }
            }
            let focused = self.focused && self.focus == DebugFocus::Pane;
            for (b, _, row, selected) in &self.rows {
                let b = &at(b);
                let bounds = (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                paint_pane_row(window, cx, ui, m, cw, p, p.sidebar_bg, bounds, row, selected.then_some(focused));
            }
            // More rows than shown: a scrollbar as the app's lists have.
            if let Some((first, _)) = self.rows.first().map(|(b, i, ..)| (*i, b)) {
                let top = f32::from(self.rows[0].0.origin.y) + y0;
                let total = self.first + self.rows.len() + self.below;
                lenz_gpui::popup::scrollbar(window, ax, top, aw, ay + ah - top, lenz_gpui::popup::Scrolled { total, first, visible: self.rows.len() }, p);
            }
        });
    }
}
