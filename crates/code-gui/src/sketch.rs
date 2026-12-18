//! The Sketch pane above the Activity Log and the Case picker. The pane shows the Case, how each run went, the fade
//! legend, then the Sketch's lines with their values and Origins; a Compare shows both Cases side by side, or unified
//! (`-` and `+`) in narrow windows, as the TUI does. The picker lists the proposed Cases and a typed one. Everything
//! shown comes from the core ([`code_core::agent::sketch`]); clicks, keys and the wheel go through its Sketch
//! commands, and the pane keeps only its scroll and focus.
use super::*;
use code_core::agent::sketch::{Cell, ListRow, Part, Picker, FADE_LEGEND};
use code_core::session::{PickerCommand, SketchCommand};
use gpui::{point, size};

/// The narrowest window, in characters, that shows a Compare side by side; narrower ones show it unified.
const SIDE_BY_SIDE: f32 = 72.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: point(px(x), px(y)), size: size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// What the pane shows and where, computed before painting and for hit-testing.
pub(super) struct SketchLayout {
    pub bounds: Bounds<Pixels>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>,
    pub title: String,
    /// One status line per Case, and whether it failed.
    pub status: Vec<(String, bool)>,
    /// The fade legend shows (once a Sketch is shown).
    pub legend: bool,
    /// The pane's body below its head rows.
    pub body: Bounds<Pixels>,
    /// The shown rows: each one's index in the list and the row.
    pub rows: Vec<(usize, ListRow)>,
    pub selected: Option<(usize, usize)>,
    /// Where Compare's second Case's column starts; `None`: one column.
    pub divider: Option<f32>,
    /// The list's first shown row, its length and how many rows show, for the wheel.
    pub start: usize,
    pub count: usize,
    pub visible: usize,
    /// The run's latest lines while there is no Sketch.
    pub log: Vec<String>,
    pub focused: bool,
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
    /// The pane's height: none without a Sketch or in a window too short for it.
    pub(super) fn sketch_height(&self) -> f32 {
        if self.session.state().sketch().is_some() {
            let available = (self.height - self.status_h() - toolbar_h() - line_h() - self.log_height()).max(0.0);
            if available < 6.0 * line_h() { return 0.0; }
            return (available * 2.0 / 5.0 / line_h()).floor().clamp(4.0, 16.0) * line_h();
        }
        0.0
    }

    pub(super) fn sketch_layout(&mut self) -> Option<SketchLayout> {
        let height = self.sketch_height();
        let state = self.session.state();
        let Some(view) = state.sketch() else {
            self.sketch_focus = false;
            self.sketch_seen = None;
            return None;
        };
        if height == 0.0 { return None; }
        let top = self.height - self.status_h() - self.log_height() - height;
        let bounds = rect(0.0, top, self.width, height);
        // The header's controls from the right, as many as fit beside some of the title.
        let mut right = self.width;
        let mut buttons = Vec::new();
        for (id, label) in view.controls() {
            let width = (lenz_content::wrap::width(label) + 2) as f32 * self.char_w;
            if right - width < 12.0 * self.char_w { break; }
            right -= width;
            buttons.push((rect(right, top, width, line_h()), id, label, self.session.disabled(id).is_none()));
        }
        let title = code_core::chrome::ellipsize(&view.title(), ((right - 8.0) / self.char_w).max(0.0) as usize);
        let status = view.status_lines();
        let legend = view.runs.first().is_some_and(|r| r.sketch.is_some());
        let head = (1 + status.len() + usize::from(legend)) as f32 * line_h();
        let body = rect(0.0, top + head.min(height), self.width, height - head);
        let mut layout = SketchLayout { bounds, buttons, title, status, legend, body, rows: Vec::new(), selected: view.selected, divider: None,
            start: 0, count: 0, visible: 0, log: Vec::new(), focused: self.sketch_focus };
        let visible = (f32::from(body.size.height) / line_h()) as usize;
        let log = view.log();
        if !log.is_empty() {
            layout.log = log.iter().skip(log.len().saturating_sub(visible)).cloned().collect();
            self.sketch_scroll = 0;
            return Some(layout);
        }
        let rows = view.list();
        let visible = visible.max(1);
        // Follow the selection when it changed (a click, a key, a new Case), else keep the user's scroll.
        let seen = (view.selected, view.runs.len());
        if self.sketch_seen != Some(seen) {
            self.sketch_seen = Some(seen);
            if let Some(at) = view.selected_row(&rows) {
                if at < self.sketch_scroll { self.sketch_scroll = at; }
                if at >= self.sketch_scroll + visible { self.sketch_scroll = at + 1 - visible; }
            }
        }
        self.sketch_scroll = self.sketch_scroll.min(rows.len().saturating_sub(visible));
        if rows.iter().any(|r| r.compare) && self.width / self.char_w >= SIDE_BY_SIDE { layout.divider = Some((self.width / 2.0).floor()); }
        (layout.start, layout.count, layout.visible) = (self.sketch_scroll, rows.len(), visible);
        layout.rows = rows.into_iter().enumerate().skip(self.sketch_scroll).take(visible).collect();
        Some(layout)
    }

    /// Selects the cell of list row `index` (clamped): its left cell, or the right one when `right` and it has one;
    /// `None` keeps the side the selection is on.
    fn sketch_select(&mut self, index: impl FnOnce(usize, usize) -> usize, right: Option<bool>, cx: &mut Context<Self>) {
        let Some(view) = self.session.state().sketch() else { return };
        let rows = view.list();
        if rows.is_empty() { return; }
        let at = view.selected_row(&rows).unwrap_or(0);
        let to = index(at, rows.len()).min(rows.len() - 1);
        let Some(row) = rows.get(to) else { return };
        let side = right.unwrap_or_else(|| view.selected.is_some_and(|(run, _)| run == 1));
        let cell = if side { row.right.as_ref().or(row.left.as_ref()) } else { row.left.as_ref().or(row.right.as_ref()) };
        if let Some(Cell { run, line, .. }) = cell { self.dispatch(Command::Sketch(SketchCommand::Select { run: *run, line: *line }), cx); }
    }

    /// A key while the pane has focus; `false` passes it on and the pane lets go.
    pub(super) fn sketch_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.sketch_focus || self.session.state().sketch().is_none() { return false; }
        if self.key_command(ev) == Some(CommandId::FindAction) { self.sketch_focus = false; return false; }
        let page = self.sketch_layout().map_or(1, |l| l.visible.max(1));
        let comparing = self.session.state().sketch().is_some_and(|v| v.runs.len() > 1);
        let another = self.session.state().sketch().map_or(CommandId::SketchCase, |v| v.scope.command());
        let m = &ev.keystroke.modifiers;
        let plain = !m.control && !m.alt && !m.platform;
        match ev.keystroke.key.as_str() {
            "escape" => self.run(CommandId::CloseSketch, window, cx),
            "up" => self.sketch_select(|at, _| at.saturating_sub(1), None, cx),
            "down" => self.sketch_select(|at, _| at + 1, None, cx),
            "pageup" => self.sketch_select(|at, _| at.saturating_sub(page), None, cx),
            "pagedown" => self.sketch_select(|at, _| at + page, None, cx),
            "home" => self.sketch_select(|_, _| 0, None, cx),
            "end" => self.sketch_select(|_, len| len - 1, None, cx),
            "enter" => self.sketch_select(|at, _| at, None, cx),
            "left" => self.sketch_select(|at, _| at, Some(false), cx),
            "right" => self.sketch_select(|at, _| at, Some(true), cx),
            "c" if plain => self.run(if comparing { CommandId::SketchEndCompare } else { CommandId::SketchCompare }, window, cx),
            "n" if plain => self.run(another, window, cx),
            "tab" | "f10" => { self.sketch_focus = false; return false; }
            _ => {}
        }
        cx.notify();
        true
    }

    /// A press in the pane: a control runs, a line is selected (in a Compare, on the side pressed). `false` outside
    /// the pane.
    pub(super) fn sketch_down(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.sketch_layout().filter(|l| l.bounds.contains(&at)) else { return false };
        self.sketch_focus = true;
        self.lineage_focus = false;
        self.log_focus = false;
        if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) {
            self.run(*id, window, cx);
        } else if l.body.contains(&at) {
            let row = ((f32::from(at.y) - f32::from(l.body.origin.y)) / line_h()) as usize;
            let right = l.divider.is_some_and(|x| f32::from(at.x) > x);
            if let Some((index, _)) = l.rows.get(row) {
                let index = *index;
                self.sketch_select(|_, _| index, Some(right), cx);
            }
        }
        cx.notify();
        true
    }

    /// The wheel over the pane scrolls its list, within its rows. `false` outside the pane.
    pub(super) fn sketch_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.sketch_layout().filter(|l| l.bounds.contains(&ev.position)) else { return false };
        let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => -p.y * 3.0 };
        let maximum = l.count.saturating_sub(l.visible);
        self.sketch_scroll = (self.sketch_scroll as f32 + delta).clamp(0.0, maximum as f32) as usize;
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

/// A part's color: the code, its value (accent; a value that differs from the other Case's in the modified color),
/// and dim Origins and marks. A stale line is dim throughout.
fn part_color(part: Part, stale: bool, p: &lenz_content::theme::Palette) -> u32 {
    match part {
        _ if stale => p.dim,
        Part::Text => p.fg,
        Part::Value => p.accent,
        Part::Changed => p.edge[2],
        Part::Dim => p.dim,
    }
}

/// Paints `parts` from `x` on the row at `y`, within `right`.
#[allow(clippy::too_many_arguments)]
fn paint_parts(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, right): (f32, f32, f32), parts: &[(String, Part)], stale: bool, char_w: f32) {
    let mut x = x;
    for (text, part) in parts {
        if x >= right { break; }
        let room = ((right - x) / char_w).max(0.0) as usize;
        let shown = code_core::chrome::ellipsize(text, room);
        lenz_gpui::text(window, cx, m, x, y, &shown, part_color(*part, stale, p));
        x += lenz_content::wrap::width(&shown) as f32 * char_w;
    }
}

/// Paints the pane at the window's origin `(x0, y0)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, m: Metrics<'_>, palette: &lenz_content::theme::Palette, x0: f32, y0: f32, l: &SketchLayout, char_w: f32) {
    let (x, top, w) = (x0 + f32::from(l.bounds.left()), y0 + f32::from(l.bounds.top()), f32::from(l.bounds.size.width));
    lenz_gpui::fill(window, x, top, w, f32::from(l.bounds.size.height), palette.sidebar_bg);
    lenz_gpui::fill(window, x, top, w, line_h(), palette.header_bg);
    lenz_gpui::text(window, cx, m, x + 4.0, top, &l.title, if l.focused { palette.accent } else { palette.fg });
    for (b, _, label, enabled) in &l.buttons {
        lenz_gpui::text(window, cx, m, x0 + f32::from(b.left()) + 3.0, top, label, if *enabled { palette.accent } else { palette.dim });
    }
    let bounds = rect(x, top, w, f32::from(l.bounds.size.height));
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for (i, (text, failed)) in l.status.iter().enumerate() {
            lenz_gpui::text(window, cx, m, x + 6.0, top + (i + 1) as f32 * line_h(), text, if *failed { palette.error } else { palette.dim });
        }
        if l.legend { lenz_gpui::text(window, cx, m, x + 6.0, top + (l.status.len() + 1) as f32 * line_h(), FADE_LEGEND, palette.dim); }
    });
    let body = rect(x0 + f32::from(l.body.left()), y0 + f32::from(l.body.top()), f32::from(l.body.size.width), f32::from(l.body.size.height));
    window.with_content_mask(Some(gpui::ContentMask { bounds: body }), |window| {
        let by = f32::from(body.origin.y);
        for (i, line) in l.log.iter().enumerate() {
            lenz_gpui::text(window, cx, m, x + 6.0, by + i as f32 * line_h(), line, palette.dim);
        }
        let selected_bg = if l.focused { palette.selected_bg } else { palette.fold_bg };
        for (k, (_, row)) in l.rows.iter().enumerate() {
            let y = by + k as f32 * line_h();
            let holds = |cell: Option<&Cell>| cell.is_some_and(|c| Some((c.run, c.line)) == l.selected);
            // A line only the first Case has reads as deleted, one only the second has as inserted, as in a diff.
            let bg = |cell: Option<&Cell>| match (row.compare, row.left.is_some(), row.right.is_some()) {
                _ if holds(cell) => Some(selected_bg),
                (true, true, false) => Some(palette.block[1]),
                (true, false, true) => Some(palette.block[0]),
                _ => None,
            };
            match l.divider {
                Some(divider) => {
                    let mid = x0 + divider;
                    for (cell, from, to) in [(row.left.as_ref(), x, mid), (row.right.as_ref(), mid + 1.0, x + w)] {
                        if let Some(color) = bg(cell) { lenz_gpui::fill(window, from, y, to - from, line_h(), color); }
                        if let Some(cell) = cell { paint_parts(window, cx, m, palette, (from + 4.0, y, to - 4.0), &cell.parts(row.differs), cell.stale, char_w); }
                    }
                    lenz_gpui::fill(window, mid, y, 1.0, line_h(), palette.border);
                }
                None => {
                    let cell = if holds(row.right.as_ref()) { row.right.as_ref() } else { row.first() };
                    if let Some(color) = bg(cell) { lenz_gpui::fill(window, x, y, w, line_h(), color); }
                    paint_parts(window, cx, m, palette, (x + 4.0, y, x + w - 4.0), &row.unified(), row.first().is_some_and(|c| c.stale), char_w);
                }
            }
        }
    });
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
