//! The Sketch panel above the Activity Log and the Case picker. The panel shows the unit's Cases as chips, the
//! original beside the Sketch (its lines that cannot run faded, those the picked line came from lit), or a Compare's
//! two Cases; narrow windows show the Sketch alone and a Compare unified (`-` and `+`), as the TUI does. `Other…`
//! opens the picker, which lists the proposed Cases and a typed one. What is shown, which rows and columns it takes
//! ([`code_core::agent::sketch::panel`]) and what the keys do come from the core; the panel keeps only its scrolls,
//! its focus and the control under the pointer.
use super::*;
use code_core::agent::chat::rows::{legible, lift, quiet};
use code_core::agent::sketch::panel::{self, Footer, Head};
use code_core::agent::sketch::{fade_mark, Cell, Chip, ChipState, ListRow, OriginalLine, Part, Pick, Picker, SketchView, Tint};
use code_core::session::{PickerCommand, SketchCommand};
use gpui::{point, size};

/// The space at an Agent panel's sides, and between its rows of chips and its parts.
pub(super) const PAD: f32 = 8.0;
pub(super) const GAP: f32 = 4.0;

pub(super) fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// What the panel shows and where, computed before painting and for hit-testing.
pub(super) struct SketchLayout {
    pub bounds: Bounds<Pixels>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>,
    pub title: String,
    /// What the panel is, beside its title: where it starts, when there is room.
    pub badge: Option<f32>,
    /// What the chips choose, before them; none once the keys moved past it.
    pub lead: Option<(Bounds<Pixels>, String)>,
    /// Each chip, and whether the keys are on it.
    pub chips: Vec<(Bounds<Pixels>, Chip, bool)>,
    /// What stands over the left column (or the only one) and over the right one, from this y.
    pub heads: (f32, Vec<[Option<Head>; 2]>),
    /// The Original column while it shows, its shown lines, the first one's index and how many there are.
    pub original: Option<Bounds<Pixels>>,
    pub lines: Vec<OriginalLine>,
    pub lines_first: usize,
    pub lines_count: usize,
    /// The list, below the heads: the right column beside the original, both columns in a Compare.
    pub body: Bounds<Pixels>,
    /// The shown rows: each one's index in the list and the row.
    pub rows: Vec<(usize, ListRow)>,
    pub selected: Option<(usize, usize)>,
    /// Where the right column starts; `None`: one column.
    pub divider: Option<f32>,
    /// The list's first shown row, its length and how many rows show, for the wheel.
    pub start: usize,
    pub count: usize,
    pub visible: usize,
    /// What the list says while there is no Sketch.
    pub notes: Vec<Head>,
    pub footer: Option<(f32, Footer)>,
    pub focused: bool,
}

impl SketchLayout {
    /// The control at `at`, for a press and for the pointer's hover.
    fn control_at(&self, at: gpui::Point<Pixels>) -> Option<Bounds<Pixels>> {
        self.buttons.iter().filter(|b| b.3).map(|b| b.0).chain(self.chips.iter().filter(|c| c.1.state != ChipState::Off).map(|c| c.0)).find(|b| b.contains(&at))
    }
}

/// The Case picker as laid out: its box, the proposal rows (`None`: the typed Case's row) and the buttons.
pub(super) struct PickerLayout {
    pub bounds: Bounds<Pixels>,
    pub title: String,
    pub heading: String,
    pub rows: Vec<(Bounds<Pixels>, Option<usize>)>,
    pub labels: Vec<String>,
    pub selected: usize,
    pub typed: String,
    /// The typed row's label: `Other Case: `, `Other State: `.
    pub typed_label: &'static str,
    pub cursor: lenz_content::field_edit::Cursor,
    /// Where the typed Case's field starts on its row.
    pub field_x: f32,
    pub keys: Option<f32>,
    pub buttons: Vec<(Bounds<Pixels>, PickerCommand, &'static str, bool)>,
    pub first: usize,
    pub visible: usize,
    pub max_scroll: usize,
    pub pad: f32,
    pub char_w: f32,
}

impl ReaderView {
    /// The panel's height: none without a Sketch or in a window too short for it.
    pub(super) fn sketch_height(&self) -> f32 { if self.session.state().sketch().is_some() { self.agent_panel_height() } else { 0.0 } }

    /// A Lineage's or a Sketch's height: none in a window too short for it.
    pub(super) fn agent_panel_height(&self) -> f32 {
        let available = (self.height - self.status_h() - toolbar_h() - line_h() - self.log_height()).max(0.0);
        match panel::height((available / line_h()) as usize) { 0 => 0.0, rows => rows as f32 * line_h() + 4.0 * GAP }
    }

    /// An Agent panel's header at `top`: its controls from the right, as many as fit beside some of the title, and the
    /// columns left for the title.
    #[allow(clippy::type_complexity)]
    pub(super) fn panel_controls(&self, top: f32, controls: Vec<(CommandId, &'static str)>) -> (Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>, usize) {
        let char_w = self.char_w;
        let mut right = self.width - PAD + char_w;
        let mut buttons = Vec::new();
        for (id, label) in controls {
            let width = (lenz_content::wrap::width(label) + 2) as f32 * char_w;
            if right - width < 12.0 * char_w { break; }
            right -= width;
            buttons.push((rect(right, top, width, line_h()), id, label, self.session.disabled(id).is_none()));
        }
        (buttons, ((right - PAD) / char_w).max(0.0) as usize)
    }

    pub(super) fn sketch_layout(&mut self) -> Option<SketchLayout> {
        let height = self.sketch_height();
        let state = self.session.state();
        let view = state.sketch();
        // Not on screen: the keys go back to the text, never to a panel nobody sees.
        let Some(view) = view.filter(|_| height > 0.0) else {
            self.sketch_focus = false;
            if view.is_none() { self.sketch_seen = None; }
            return None;
        };
        let char_w = self.char_w;
        let top = self.height - self.status_h() - self.log_height() - height;
        let bounds = rect(0.0, top, self.width, height);
        let cols = ((self.width - 2.0 * PAD) / char_w).max(1.0) as usize;
        let (buttons, room) = self.panel_controls(top, view.controls());
        let title = code_core::chrome::ellipsize(&view.title(), room);
        let wide = lenz_content::wrap::width(&title) + 2;
        let badge = (wide + lenz_content::wrap::width(SketchView::BADGE) < room).then_some(PAD + wide as f32 * char_w);

        let strip = view.strip();
        let lines = state.sketch_original(0, 1).is_some();
        let plan = view.plan(&strip, cols, ((height - 4.0 * GAP) / line_h()) as usize, lines);
        let strip_top = top + line_h() + GAP;
        let at = |row: usize, columns: &std::ops::Range<usize>| rect(PAD + columns.start as f32 * char_w, strip_top + row as f32 * (line_h() + GAP), columns.len() as f32 * char_w, line_h());
        let lead = plan.lead.map(|wide| (at(0, &(0..wide)), code_core::chrome::ellipsize(&strip.lead, wide)));
        let keys_on = view.chip.filter(|_| self.sketch_focus);
        let chips = plan.chips.iter().filter_map(|p| Some((at(p.row, &p.columns), strip.chips.get(p.chip)?.clone(), keys_on == Some(p.chip)))).collect();
        let heads_top = strip_top + plan.strip as f32 * (line_h() + GAP);
        let bottom = top + height - if plan.footer.is_some() { line_h() } else { 0.0 };
        let body_top = heads_top + plan.heads.len() as f32 * line_h() + if plan.heads.is_empty() { 0.0 } else { GAP };
        let divider = plan.split.map(|wide| (PAD + wide as f32 * char_w).floor());
        let compare = view.comparison.is_some();
        let body = rect(divider.filter(|_| !compare).unwrap_or(0.0), body_top, self.width - divider.filter(|_| !compare).unwrap_or(0.0), bottom - body_top);
        let visible = ((f32::from(body.size.height) / line_h()) as usize).max(1);

        let rows = view.list();
        // Follow the selection when it changed (a click, a key, a new Case), else keep the user's scrolls.
        let seen = (view.id, view.selected, view.runs.len());
        if self.sketch_seen != Some(seen) {
            if self.sketch_seen.is_none_or(|(id, ..)| id != view.id) { (self.sketch_scroll, self.sketch_lines) = (0, 0); }
            self.sketch_seen = Some(seen);
            if let Some(row) = view.selected_row(&rows) { self.sketch_scroll = panel::reveal(self.sketch_scroll, row..row + 1, visible); }
            if let Some(lit) = view.lit_rows() { self.sketch_lines = panel::reveal(self.sketch_lines, lit, visible); }
        }
        self.sketch_scroll = self.sketch_scroll.min(rows.len().saturating_sub(visible));
        self.sketch_lines = self.sketch_lines.min(view.original_len().saturating_sub(visible));
        let original = divider.filter(|_| !compare).map(|x| rect(0.0, body_top, x, bottom - body_top));
        let lines = original.and_then(|_| state.sketch_original(self.sketch_lines, visible)).unwrap_or_default();
        let notes = if rows.is_empty() { plan.notes.iter().skip(plan.notes.len().saturating_sub(visible)).cloned().collect() } else { Vec::new() };
        Some(SketchLayout {
            bounds, buttons, title, badge, lead, chips, heads: (heads_top, plan.heads), original, lines, lines_first: self.sketch_lines, lines_count: view.original_len(), body,
            selected: view.selected, divider, start: self.sketch_scroll, count: rows.len(), visible,
            rows: rows.into_iter().enumerate().skip(self.sketch_scroll).take(visible).collect(),
            notes, footer: plan.footer.map(|f| (bottom, f)), focused: self.sketch_focus,
        })
    }

    /// Gives the open Lineage or Sketch panel the keys, taking them from every other panel and the terminal. Only one
    /// that is on screen: a key must not reach (and Escape close) one that is not.
    pub(super) fn focus_agent_panel(&mut self, cx: &mut Context<Self>) {
        let (lineage, sketch) = (self.lineage_layout().is_some(), self.sketch_layout().is_some());
        if !lineage && !sketch {
            let state = self.session.state();
            if state.lineage().is_none() && state.sketch().is_none() && let Some((kind, view)) = state.chat_closed() { self.open_card(kind, view, cx); }
            return;
        }
        self.blur_terminal(cx);
        (self.lineage_focus, self.sketch_focus) = (lineage, sketch);
        self.tree_focus = false; self.results_focus = false; self.log_focus = false; self.chat_focus = false;
        self.find_focus = None; self.crumb_focus = None;
        cx.notify();
    }

    /// A key while the panel has focus; `false` passes it on and the panel lets go.
    pub(super) fn sketch_key(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.sketch_focus { return false; }
        let Some(l) = self.sketch_layout() else { return false };
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        if self.key_command(ev) == Some(CommandId::FindAction) || matches!(name.as_str(), "tab" | "f10") { self.sketch_focus = false; return false; }
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        if let Some(command) = self.session.sketch_key(&key, l.visible) { self.dispatch(command, cx); }
        cx.notify();
        true
    }

    /// A press in the panel: a control or a chip runs, a line is selected (in a Compare, on the side pressed).
    /// `false` outside the panel.
    pub(super) fn sketch_down(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.sketch_layout().filter(|l| l.bounds.contains(&at)) else { return false };
        self.focus_agent_panel(cx);
        let row = |b: &Bounds<Pixels>| ((f32::from(at.y) - f32::from(b.origin.y)) / line_h()) as usize;
        if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) {
            self.run(*id, window, cx);
        } else if let Some((_, chip, _)) = l.chips.iter().find(|(b, ..)| b.contains(&at)) {
            self.dispatch(Command::Sketch(SketchCommand::Pick(chip.pick)), cx);
        } else if l.body.contains(&at) && let Some((index, _)) = l.rows.get(row(&l.body)) {
            let right = l.original.is_none() && l.divider.is_some_and(|x| f32::from(at.x) > x);
            let command = self.session.state().sketch().and_then(|v| v.select_row(&v.list(), *index, right));
            if let Some(command) = command { self.dispatch(Command::Sketch(command), cx); }
        }
        cx.notify();
        true
    }

    /// The pointer over the open Lineage or Sketch: the control under it is raised.
    pub(super) fn agent_panel_move(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let hover = if self.modal.is_some() { None } else {
            self.sketch_layout().and_then(|l| l.control_at(at)).or_else(|| self.lineage_layout().and_then(|l| l.control_at(at)))
        };
        if hover != self.agent_hover { self.agent_hover = hover; cx.notify(); }
    }

    /// The wheel over the panel scrolls the column under it, within its rows. `false` outside the panel.
    pub(super) fn sketch_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.sketch_layout().filter(|l| l.bounds.contains(&ev.position)) else { return false };
        let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => -p.y * 3.0 };
        let length = self.session.state().sketch().map_or(0, SketchView::original_len);
        let (scroll, count) = if l.original.is_some_and(|b| b.contains(&ev.position)) { (&mut self.sketch_lines, length) } else { (&mut self.sketch_scroll, l.count) };
        *scroll = (*scroll as f32 + delta).clamp(0.0, count.saturating_sub(l.visible) as f32) as usize;
        cx.notify();
        true
    }

    /// The core opened or closed the Case picker: so does the modal. Once a Case is asked, the pane takes the keys.
    pub(super) fn sync_case_picker(&mut self) {
        match (self.session.state().case_picker().is_some(), &self.modal) {
            (true, None) => {
                self.modal_scroll.set(0);
                self.modal = Some(Modal::CasePicker);
            }
            (false, Some(Modal::CasePicker)) => {
                self.modal = None;
                self.modal_seen.set(None);
                if self.session.state().sketch().is_some() {
                    self.sketch_focus = true;
                    self.lineage_focus = false;
                    self.log_focus = false;
                }
            }
            _ => {}
        }
    }

    pub(super) fn picker_layout(&self) -> Option<PickerLayout> {
        if !matches!(self.modal, Some(Modal::CasePicker)) { return None; }
        let picker = self.session.state().case_picker()?;
        let lh = line_h();
        let w = (self.width - 16.0).clamp(0.0, 640.0);
        let compact = self.height <= 240.0;
        let pad = (if compact { 4.0_f32 } else { 16.0 }).min(w / 4.0);
        let title_h = lh + if compact { 0.0 } else { 8.0 };
        let button_h = lh + if compact { 0.0 } else { 8.0 };
        let keys_h = if compact { 0.0 } else { lh + 4.0 };
        // The heading, the proposals, the typed Case's row, the keys, then the buttons.
        let needed = pad + title_h + lh + (picker.proposals.len() + 1) as f32 * lh + 8.0 + keys_h + button_h + pad;
        let h = needed.min((self.height - 16.0).max(0.0));
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let footer_y = (y + h - pad - button_h).max(y);
        let keys_y = footer_y - keys_h;
        let heading_y = y + pad + title_h;
        let body_y = (heading_y + lh).min(keys_y);
        let rows_room = (((keys_y - 4.0 - body_y).max(0.0) / lh).floor() as usize).saturating_sub(1);
        let visible = rows_room.min(picker.proposals.len());
        let selected = picker.selected.min(picker.proposals.len().saturating_sub(1));
        let first = self.modal_first(picker.selected, selected..selected + 1, picker.proposals.len(), visible);
        let clip = |ry: f32| ry + lh <= y + h;
        let mut rows = Vec::new();
        for i in 0..visible {
            let ry = body_y + i as f32 * lh;
            if clip(ry) { rows.push((rect(x + pad / 2.0, ry, w - pad, lh), Some(first + i))); }
        }
        let typed_y = body_y + visible as f32 * lh;
        if typed_y + lh <= keys_y.max(body_y + lh) && clip(typed_y) { rows.push((rect(x + pad / 2.0, typed_y, w - pad, lh), None)); }
        let (choose, enabled) = picker.choose();
        let mut buttons = Vec::new();
        let mut bx = x + pad;
        for (label, command, enabled) in [(choose, PickerCommand::Choose, enabled.is_ok()), ("Cancel", PickerCommand::Dismiss, true)] {
            let bw = ((lenz_content::wrap::width(label) + 4) as f32 * self.char_w).min((x + w - pad - bx).max(0.0));
            if bw > 0.0 && clip(footer_y) { buttons.push((rect(bx, footer_y, bw, button_h), command, label, enabled)); }
            bx += bw + 8.0;
        }
        Some(PickerLayout { bounds: rect(x, y, w, h), title: picker.title(), heading: picker.heading(), rows, labels: picker.rows(), selected: picker.selected,
            typed: picker.typed.clone(), typed_label: picker.typed_label(), cursor: picker.cursor,
            field_x: x + pad + lenz_content::wrap::width(picker.typed_label()) as f32 * self.char_w,
            keys: (!compact).then_some(keys_y), buttons, first, visible, max_scroll: picker.proposals.len().saturating_sub(visible), pad, char_w: self.char_w })
    }

    /// A click in the picker: a button runs, a row is selected, and a click on the selected proposal (or a double
    /// click) asks it. Clicks outside keep the picker and what was typed.
    pub(super) fn picker_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(l) = self.picker_layout() else { return };
        if let Some((_, command, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&ev.position)) {
            self.dispatch(Command::Sketch(SketchCommand::Picker(command.clone())), cx);
            return cx.notify();
        }
        let Some(&(_, index)) = l.rows.iter().find(|(b, _)| b.contains(&ev.position)) else { return };
        let row = index.unwrap_or(l.labels.len());
        let again = l.selected == row || ev.click_count >= 2;
        self.dispatch(Command::Sketch(SketchCommand::Picker(PickerCommand::Row(row))), cx);
        if again && index.is_some() { self.dispatch(Command::Sketch(SketchCommand::Picker(PickerCommand::Choose)), cx); }
        cx.notify();
    }

    /// The picker's keys, mapped by the core; a paste brings the clipboard's text.
    pub(super) fn picker_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        let Some(command) = self.session.case_picker_key(&key) else { return };
        let paste = Command::Sketch(SketchCommand::Picker(PickerCommand::Edit(lenz_content::field_edit::Command::Paste)));
        let command = if command == paste {
            match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                Some(text) => Command::Sketch(SketchCommand::Picker(PickerCommand::Edit(lenz_content::field_edit::Command::Insert(text)))),
                None => return,
            }
        } else { command };
        self.dispatch(command, cx);
        cx.notify();
    }
}

/// An Agent panel's ground and its header: the panel's bounds, its title, its controls and whether it has the keys.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub(super) fn paint_header(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, char_w: f32, (x0, y0): (f32, f32),
    (bounds, title, buttons, focused): (Bounds<Pixels>, &str, &[(Bounds<Pixels>, CommandId, &'static str, bool)], bool), hot: Option<Bounds<Pixels>>) {
    let (x, top, w) = (x0 + f32::from(bounds.left()), y0 + f32::from(bounds.top()), f32::from(bounds.size.width));
    lenz_gpui::fill(window, x, top, w, f32::from(bounds.size.height), p.sidebar_bg);
    lenz_gpui::fill(window, x, top, w, line_h(), p.header_bg);
    lenz_gpui::fill(window, x, top, w, 1.0, p.border);
    lenz_gpui::text(window, cx, m, x + PAD, top, title, if focused { legible(p, p.accent, p.header_bg) } else { p.fg });
    for (b, _, label, enabled) in buttons {
        let (bx, by) = (x0 + f32::from(b.left()), y0 + f32::from(b.top()));
        if hot == Some(*b) { rounded(window, rect(bx, by + 2.0, f32::from(b.size.width), f32::from(b.size.height) - 4.0), p.menu_selected(p.header_bg)); }
        lenz_gpui::text(window, cx, m, bx + char_w, by, label, if *enabled { p.fg } else { quiet(p, p.header_bg) });
    }
}

fn rounded(window: &mut Window, bounds: Bounds<Pixels>, color: u32) { window.paint_quad(gpui::fill(bounds, rgb(color)).corner_radii(px(4.0))); }

/// A row's parts between `from` and `to` on the ground `bg`: a value sits on a chip of its own; a stale row is dim
/// throughout.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_parts(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, char_w: f32, (from, to): (f32, f32), y: f32, parts: Vec<(String, Part)>, stale: bool, bg: u32) {
    let mut x = from;
    for (text, part) in panel::fit(parts, ((to - from) / char_w).max(0.0) as usize) {
        let width = lenz_content::wrap::width(&text) as f32 * char_w;
        let value = matches!(part, Part::Value | Part::Changed);
        let on = if value && bg != p.selected_bg { lift(p) } else { bg };
        if on != bg { rounded(window, rect(x - 3.0, y + 1.0, width + 6.0, line_h() - 2.0), on); }
        let color = match part {
            _ if stale => quiet(p, on),
            Part::Text => p.fg,
            Part::Value => legible(p, p.accent, on),
            Part::Changed => legible(p, p.edge[2], on),
            Part::Dim | Part::Note | Part::Origins => quiet(p, on),
        };
        lenz_gpui::text(window, cx, m, x, y, &text, color);
        x += width;
    }
}

/// Paints the panel at the window's origin `(x0, y0)`; `hot` is the control under the pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, x0: f32, y0: f32, l: &SketchLayout, char_w: f32, hot: Option<Bounds<Pixels>>) {
    let at = |b: &Bounds<Pixels>| (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let cut = |text: &str, width: f32| code_core::chrome::ellipsize(text, (width / char_w).max(0.0) as usize);
    let (x, top, w, _) = at(&l.bounds);
    let (ground, raised, dim) = (lift(p), p.menu_selected(p.sidebar_bg), quiet(p, p.sidebar_bg));
    let failed = legible(p, p.error, p.sidebar_bg);
    paint_header(window, cx, m, p, char_w, (x0, y0), (l.bounds, &l.title, &l.buttons, l.focused), hot);
    if let Some(from) = l.badge { lenz_gpui::text(window, cx, m, x0 + from, top, SketchView::BADGE, quiet(p, p.header_bg)); }
    // The strip: a Case is filled, the shown one outlined in the accent, the one the keys are on raised; the controls
    // after the Cases are outlines.
    if let Some((b, lead)) = &l.lead { lenz_gpui::text(window, cx, m, x0 + f32::from(b.left()), y0 + f32::from(b.top()), lead, dim); }
    for (b, chip, keys) in &l.chips {
        let (bx, by, bw, bh) = at(b);
        let lifted = *keys || hot == Some(*b);
        let fill = if lifted { raised } else if matches!(chip.pick, Pick::Case(_)) || chip.state == ChipState::Shown { ground } else { p.sidebar_bg };
        let edge = if *keys || chip.state == ChipState::Shown { p.accent } else { p.border };
        lenz_gpui::popup::field(window, bx, by, bw, bh, edge, fill);
        let text = cut(&chip.text(), bw - 2.0 * char_w + 0.5);
        let label = lenz_content::wrap::width(&chip.label).min(lenz_content::wrap::width(&text));
        let (name, note) = text.split_at(text.char_indices().scan(0, |used, (i, c)| { let from = *used; *used += lenz_content::wrap::width(c.encode_utf8(&mut [0; 4])); Some((i, from)) })
            .find(|(_, from)| *from >= label).map_or(text.len(), |(i, _)| i));
        lenz_gpui::text(window, cx, m, bx + char_w, by, name, if chip.state == ChipState::Off { quiet(p, fill) } else { p.fg });
        lenz_gpui::text(window, cx, m, bx + (1 + label) as f32 * char_w, by, note, quiet(p, fill));
    }
    let columns = |right: bool| match (l.divider, right) {
        (Some(d), false) => (x + PAD, x0 + d - PAD),
        (Some(d), true) => (x0 + d + PAD, x + w - PAD),
        (None, _) => (x + PAD, x + w - PAD),
    };
    for (n, pair) in l.heads.1.iter().enumerate() {
        for (right, head) in pair.iter().enumerate() {
            let Some((text, bad)) = head else { continue };
            let (from, to) = columns(right == 1);
            lenz_gpui::text(window, cx, m, from, y0 + l.heads.0 + n as f32 * line_h(), &cut(text, to - from), if *bad { failed } else { dim });
        }
    }
    let (body_x, body_y, body_w, body_h) = at(&l.body);
    if let Some(d) = l.divider {
        let from = y0 + l.heads.0;
        lenz_gpui::fill(window, x0 + d, from, 1.0, body_y + body_h - from, p.border);
    }
    if let Some(b) = &l.original {
        let (ox, oy, ow, oh) = at(b);
        let digits = l.lines.last().map_or(1, |line| line.number.to_string().len());
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(ox, oy, ow, oh) }), |window| {
            for (n, line) in l.lines.iter().enumerate() {
                let y = oy + n as f32 * line_h();
                if line.lit { lenz_gpui::fill(window, ox, y, ow, line_h(), ground); }
                let on = if line.lit { ground } else { p.sidebar_bg };
                let number = format!("{:>digits$} {}", line.number, line.fade.map_or(" ", fade_mark));
                lenz_gpui::text(window, cx, m, ox + PAD, y, &number, if line.lit { legible(p, p.accent, on) } else { quiet(p, on) });
                lenz_gpui::text(window, cx, m, ox + PAD + (digits + 3) as f32 * char_w, y, &line.text, if line.fade.is_some() { quiet(p, on) } else { p.fg });
            }
        });
        lenz_gpui::popup::scrollbar(window, ox, oy, ow, oh, lenz_gpui::popup::Scrolled { total: l.lines_count, first: l.lines_first, visible: l.visible }, p);
    }
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(body_x, body_y, body_w, body_h) }), |window| {
        let (from, _) = columns(l.original.is_some());
        for (n, (text, bad)) in l.notes.iter().enumerate() {
            lenz_gpui::text(window, cx, m, from, body_y + n as f32 * line_h(), text, if *bad { failed } else { dim });
        }
        let picked = if l.focused && !l.chips.iter().any(|(_, _, keys)| *keys) { p.selected_bg } else { p.fold_bg };
        for (k, (_, row)) in l.rows.iter().enumerate() {
            let y = body_y + k as f32 * line_h();
            let holds = |cell: Option<&Cell>| cell.is_some_and(|c| Some((c.run, c.line)) == l.selected);
            // A line only the first Case has reads as deleted, one only the second has as inserted, as in a diff.
            let bg = |cell: Option<&Cell>| match (row.compare, row.left.is_some(), row.right.is_some()) {
                _ if cell.is_none() => p.sidebar_bg,
                _ if holds(cell) => picked,
                (true, true, false) => Tint::First.colors(p).0,
                (true, false, true) => Tint::Second.colors(p).0,
                _ => p.sidebar_bg,
            };
            let mut side = |cell: Option<&Cell>, parts: Vec<(String, Part)>, (from, to): (f32, f32)| {
                let (bg, stale) = (bg(cell), cell.is_some_and(|c| c.stale));
                if bg != p.sidebar_bg { lenz_gpui::fill(window, from - PAD, y, to - from + 2.0 * PAD, line_h(), bg); }
                paint_parts(window, cx, m, p, char_w, (from, to), y, parts, stale, bg);
            };
            if l.divider.is_some() && l.original.is_none() {
                for (cell, right) in [(row.left.as_ref(), false), (row.right.as_ref(), true)] {
                    side(cell, row.side(right), columns(right));
                }
            } else {
                let cell = if holds(row.right.as_ref()) { row.right.as_ref() } else { row.first() };
                side(cell, row.unified(), columns(l.original.is_some()));
            }
        }
    });
    if !l.rows.is_empty() {
        lenz_gpui::popup::scrollbar(window, body_x, body_y, body_w, body_h, lenz_gpui::popup::Scrolled { total: l.count, first: l.start, visible: l.visible }, p);
    }
    if let Some((y, footer)) = &l.footer {
        let (mut x, y, right) = (x + PAD, y0 + y, x + w - PAD);
        let text = cut(&footer.text, right - x);
        lenz_gpui::text(window, cx, m, x, y, &text, dim);
        x += (lenz_content::wrap::width(&text) + 2) as f32 * char_w;
        for (which, text) in &footer.tints {
            let width = (lenz_content::wrap::width(text) + 2) as f32 * char_w;
            if x + width > right { break; }
            let (bg, fg) = which.colors(p);
            if bg != p.sidebar_bg { rounded(window, rect(x, y + 1.0, width, line_h() - 2.0), bg); }
            lenz_gpui::text(window, cx, m, x + char_w, y, text, fg);
            x += width + char_w;
        }
    }
}

impl PickerLayout {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        let (x, y, w, h) = (x0 + f32::from(self.bounds.origin.x), y0 + f32::from(self.bounds.origin.y), f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let (pad, lh) = (self.pad, line_h());
        let (bg, border) = p.raised();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        let cols = ((w - 2.0 * pad) / self.char_w).max(0.0) as usize;
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            let bold = Font { weight: gpui::FontWeight::BOLD, ..m.font.clone() };
            lenz_gpui::text(window, cx, Metrics { font: &bold, ..m }, x + pad, y + pad, &code_core::chrome::ellipsize(&self.title, cols), p.fg);
            let heading_y = self.rows.first().map_or(y + pad + lh, |(b, _)| y0 + f32::from(b.origin.y) - lh);
            lenz_gpui::text(window, cx, m, x + pad, heading_y, &code_core::chrome::ellipsize(&self.heading, cols), p.dim);
            for (b, index) in &self.rows {
                let (rx, ry, rw) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width));
                let row = index.unwrap_or(self.labels.len());
                let selected = row == self.selected;
                if selected { lenz_gpui::fill(window, rx, ry, rw, lh, p.menu_selected(bg)); }
                match index {
                    Some(i) => {
                        let label = self.labels.get(*i).map_or("", String::as_str);
                        lenz_gpui::text(window, cx, m, x + pad, ry, &code_core::chrome::ellipsize(label, cols), p.fg);
                    }
                    None => {
                        lenz_gpui::text(window, cx, m, x + pad, ry, self.typed_label, p.dim);
                        let fw = (x + w - pad - self.field_x).max(0.0);
                        if selected {
                            lenz_gpui::popup::field(window, self.field_x - 4.0, ry, fw + 4.0, lh, p.accent, p.bg);
                            lenz_gpui::field::paint(lenz_gpui::field::View { text: &self.typed, cursor: self.cursor, bounds: rect(self.field_x, ry, (fw - 8.0).max(0.0), lh), char_w: self.char_w, active: true }, window, cx, m, p);
                        } else {
                            let (text, color) = if self.typed.is_empty() { ("subject = value", p.dim) } else { (self.typed.as_str(), p.fg) };
                            lenz_gpui::text(window, cx, m, self.field_x, ry, text, color);
                        }
                    }
                }
            }
            if let Some((b, _)) = self.rows.iter().find(|(_, i)| i.is_some()) {
                lenz_gpui::popup::scrollbar(window, x, y0 + f32::from(b.origin.y), w, self.visible as f32 * lh,
                    lenz_gpui::popup::Scrolled { total: self.labels.len(), first: self.first, visible: self.visible }, p);
            }
            if let Some(ky) = self.keys { lenz_gpui::text(window, cx, m, x + pad, y0 + ky + 2.0, &code_core::chrome::ellipsize(Picker::KEYS, cols), p.dim); }
            for (b, _, label, enabled) in &self.buttons {
                let (bx, by, bw, bh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                let hover = *enabled && rect(bx, by, bw, bh).contains(&window.mouse_position());
                lenz_gpui::popup::field(window, bx, by, bw, bh, if *enabled { border } else { p.dim }, if hover { p.menu_selected(bg) } else { bg });
                let tx = bx + ((bw - lenz_content::wrap::width(label) as f32 * self.char_w) / 2.0).max(0.0);
                window.with_content_mask(Some(gpui::ContentMask { bounds: rect(bx, by, bw, bh) }), |window| {
                    lenz_gpui::text(window, cx, m, tx, by + ((bh - lh) / 2.0).max(0.0), label, if *enabled { p.fg } else { p.dim });
                });
            }
        });
    }
}
