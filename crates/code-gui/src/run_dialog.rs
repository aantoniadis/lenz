//! The Run/Debug Configurations dialog: the core's [`code_core::session::RunDialog`] drawn as RubyMine draws it, a
//! tree of configurations by kind with its +, − and copy tools on the left, the selected one's labelled fields on the
//! right, and Run, Debug, Cancel, Apply and OK. The caret of the focused field is the only state kept here.
use super::*;
use code_core::run_config::Kind;
use code_core::session::{DialogButton, DialogCommand, FieldId, FieldInput, FieldView, TreeRow};
use lenz_content::field_edit::Cursor;

/// What has the keys in the dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunFocus {
    Tree,
    Field(FieldId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Add,
    Remove,
    Copy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Import,
    OpenFile,
}

pub(super) struct FieldSlot {
    pub view: FieldView,
    pub field: Bounds<Pixels>,
    /// The ▾ of a choice field.
    pub choice: Option<Bounds<Pixels>>,
}

pub(super) struct RunDialogLayout {
    pub bounds: Bounds<Pixels>,
    tree_pane: Bounds<Pixels>,
    pub tree: Vec<(Bounds<Pixels>, TreeRow, bool)>,
    pub tools: Vec<(Bounds<Pixels>, Tool, bool)>,
    pub fields: Vec<FieldSlot>,
    pub buttons: Vec<(Bounds<Pixels>, DialogButton, Option<String>)>,
    pub links: Vec<(Bounds<Pixels>, Link)>,
    pub kinds: Vec<(Bounds<Pixels>, Kind)>,
    /// A field's open list: its box, its filter row (folders), and its rows (row, index among those shown).
    pub picker: Option<PickerLayout>,
    heading: Option<(f32, f32, String)>,
    command_line: Option<(f32, f32, String)>,
    status: Option<(f32, f32, String, bool)>,
    focus: RunFocus,
    cursor: Cursor,
    adding: Option<usize>,
    char_w: f32,
    /// The code font's advance, for the command line.
    code_w: f32,
    pad: f32,
    label_w: f32,
    /// Fields above and below the shown ones.
    pub hidden: (usize, usize),
}

/// A field's open list, laid out.
pub(super) struct PickerLayout {
    pub bounds: Bounds<Pixels>,
    pub filter: Option<Bounds<Pixels>>,
    pub rows: Vec<(Bounds<Pixels>, usize, code_core::session::FieldOption)>,
    at: usize,
    filter_text: String,
    folders: bool,
}

/// The dialog's height from `y` (the list may reach its bottom, no further).
fn h_total(_h: f32, y: f32, bounds: &Bounds<Pixels>) -> f32 { f32::from(bounds.origin.y) + f32::from(bounds.size.height) - y }

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

fn bx(b: &Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (f32::from(b.origin.x), f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height))
}

impl ReaderView {
    /// Open or close the dialog with the core's.
    pub(super) fn sync_run_dialog(&mut self) {
        let open = self.session.state().run_dialog().is_some();
        match (open, &self.modal) {
            (true, None) => {
                let focus = if self.session.state().run_dialog().is_some_and(|d| d.selected().is_some()) { RunFocus::Field(FieldId::Name) } else { RunFocus::Tree };
                let cursor = self.run_field_cursor(focus, true);
                self.modal = Some(Modal::RunDialog { focus, cursor, adding: None, scroll: 0 });
            }
            (false, Some(Modal::RunDialog { .. })) => self.modal = None,
            _ => {}
        }
    }

    fn run_field_value(&self, id: FieldId) -> String {
        self.session.state().run_dialog().and_then(|d| d.fields().into_iter().find(|f| f.id == id)).map(|f| f.value).unwrap_or_default()
    }

    fn run_field_cursor(&self, focus: RunFocus, selected: bool) -> Cursor {
        match focus {
            RunFocus::Field(id) => Cursor::at(None, selected, &self.run_field_value(id)),
            RunFocus::Tree => Cursor::default(),
        }
    }

    /// The tab order: the tree, then the fields.
    fn run_focus_order(&self) -> Vec<RunFocus> {
        let mut order = vec![RunFocus::Tree];
        if let Some(d) = self.session.state().run_dialog() { order.extend(d.fields().into_iter().map(|f| RunFocus::Field(f.id))) }
        order
    }

    pub(super) fn run_dialog_layout(&self) -> Option<RunDialogLayout> {
        let Some(Modal::RunDialog { focus, cursor, adding, scroll }) = self.modal.clone() else { return None };
        let d = self.session.state().run_dialog()?;
        // The interface's font and sizes, as the app's other dialogs: rows of 24, fields of 28, buttons of 30.
        let (size, k) = (ui_size(), ui_scale(1.0));
        let lh = pop_h();
        let cw = self.pop_w().max(1.0);
        let w = (self.width - 24.0).clamp(0.0, 1040.0 * k);
        let h = (self.height - 24.0).clamp(0.0, 660.0 * k);
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let pad = (if h < 320.0 { 8.0 } else { 18.0 } * k).min(w / 8.0);
        let bounds = rect(x, y, w, h);
        let fit = |r: Bounds<Pixels>| {
            let (rx, ry, rw, rh) = bx(&r);
            let left = rx.clamp(x, x + w); let top = ry.clamp(y, y + h);
            rect(left, top, (rx + rw).clamp(left, x + w) - left, (ry + rh).clamp(top, y + h) - top)
        };
        // Footer: Run, Debug, Cancel, Apply and OK at the right; Import and the file at the left where they fit.
        let button_h = (30.0 * k).max(lh + 6.0);
        let footer_y = y + h - pad - button_h;
        let button_w = |label: &str, strong: bool| (self.ui.width(label, size, strong) + 28.0 * k).max(72.0 * k);
        let mut buttons = Vec::new();
        let mut right = x + w - pad;
        for b in DialogButton::ALL.iter().rev() {
            let bw = button_w(b.label(), *b == DialogButton::Ok);
            right -= bw;
            buttons.push((fit(rect(right, footer_y, bw, button_h)), *b, d.disabled(*b)));
            right -= 8.0 * k;
        }
        buttons.reverse();
        let mut links = Vec::new();
        let mut left = x + pad;
        for (label, link) in [("Import from RubyMine…", Link::Import), ("Open run.toml", Link::OpenFile)] {
            let lw = button_w(label, false);
            if left + lw > right - 16.0 * k { break }
            links.push((rect(left, footer_y, lw, button_h), link));
            left += lw + 8.0 * k;
        }
        // The tree column: its title and tools, then the configurations by kind.
        let title_h = lh + 14.0 * k;
        let body_y = y + pad + title_h;
        let body_bottom = footer_y - 14.0 * k;
        let tree_w = if w < 560.0 * k { (w * 0.38).max(0.0) } else { (w * 0.3).clamp(200.0 * k, 300.0 * k) };
        let tool = 26.0 * k;
        let tools: Vec<_> = [Tool::Add, Tool::Remove, Tool::Copy].iter().enumerate().map(|(i, t)| {
            let enabled = *t == Tool::Add || d.selected().is_some();
            (fit(rect(x + pad + i as f32 * (tool + 2.0 * k), body_y, tool, tool)), *t, enabled)
        }).collect();
        let tree_pane = fit(rect(x, body_y + tool + 8.0 * k, tree_w, (body_bottom - body_y - tool - 8.0 * k).max(0.0)));
        let (_, ty, _, th) = bx(&tree_pane);
        let row_h = (24.0 * k).max(lh + 2.0);
        let rows = d.tree();
        let fits = ((th / row_h).floor() as usize).max(1);
        let at = rows.iter().position(|r| r.entry.is_some() && r.entry == d.selected()).unwrap_or(0);
        let first = at.saturating_sub(fits.saturating_sub(1));
        let tree = rows.into_iter().enumerate().skip(first).take(fits).map(|(i, r)| {
            let selected = r.entry.is_some() && r.entry == d.selected();
            (rect(x + pad / 2.0, ty + (i - first) as f32 * row_h, tree_w - pad, row_h), r, selected)
        }).collect();
        // The fields, right of the tree, scrolled to keep the focused one in view.
        let fx = x + tree_w + pad;
        let fw = (x + w - pad - fx).max(0.0);
        let label_w = (fw * 0.3).clamp(0.0, 170.0 * k);
        let heading = d.kind().map(|k| (fx, body_y + (tool - lh) / 2.0, format!("{} configuration", k.label())));
        let mut views = d.fields();
        let field_h = (28.0 * k).max(lh + 6.0);
        let fields_top = body_y + tool + 12.0 * k;
        let reserve = 2.0 * lh + 20.0 * k;
        let fields_h = (body_bottom - reserve - fields_top).max(0.0);
        let row = |v: &FieldView| field_h + 8.0 * k + if v.error.is_some() { lh } else { 0.0 };
        let focused = views.iter().position(|v| focus == RunFocus::Field(v.id)).unwrap_or(0);
        let mut first = scroll.min(focused).min(views.len().saturating_sub(1));
        while first < focused && views[first..=focused].iter().map(row).sum::<f32>() > fields_h { first += 1 }
        let mut fields = Vec::new();
        let mut fy = fields_top;
        let mut shown_to = first;
        for v in views.drain(..).skip(first) {
            if fy + row(&v) > fields_top + fields_h + 0.5 && !fields.is_empty() { break }
            let field = fit(rect(fx + label_w, fy, fw - label_w, field_h));
            let choice = (!matches!(v.input, FieldInput::Text)).then(|| fit(rect(fx + fw - field_h, fy, field_h, field_h)));
            fy += row(&v);
            fields.push(FieldSlot { field, choice, view: v });
            shown_to += 1;
        }
        let total = d.fields().len();
        let command_line = d.command_line().map(|c| (fx, fy.min(body_bottom - reserve) + 6.0 * k, c));
        let status = d.error.clone().map(|e| (e, true)).or_else(|| d.notice.clone().map(|n| (n, false)))
            .map(|(t, e)| (fx, body_bottom - lh, t, e));
        let kinds = match adding {
            Some(_) => Kind::ALL.iter().enumerate().map(|(i, k)| (fit(rect(x + pad, body_y + tool + 4.0 + i as f32 * row_h, (tree_w - pad).max(180.0), row_h)), *k)).collect(),
            None => Vec::new(),
        };
        // A field's open list, under it (over it where the dialog's bottom is near), ten rows at most.
        let picker = d.picker.as_ref().and_then(|p| {
            let slot = fields.iter().find(|s| s.view.id == p.field)?;
            let (sx, sy, sw, sh) = bx(&slot.field);
            let shown = p.shown();
            let filter_h = row_h + 6.0 * k;
            let visible = shown.len().clamp(1, 10);
            let h = filter_h + visible as f32 * row_h + 8.0 * k;
            let below = sy + sh + 4.0 * k;
            let top = if below + h <= y + h_total(h, y, &bounds) { below } else { (sy - 4.0 * k - h).max(y) };
            let first = p.at.saturating_sub(visible - 1);
            let rows = shown.into_iter().enumerate().skip(first).take(visible).map(|(i, o)| (rect(sx, top + 4.0 * k + filter_h + (i - first) as f32 * row_h, sw, row_h), i, o)).collect();
            Some(PickerLayout { bounds: rect(sx, top, sw, h), filter: (filter_h > 0.0).then(|| rect(sx + 6.0 * k, top + 4.0 * k, sw - 12.0 * k, row_h)), rows, at: p.at, filter_text: p.filter.clone(), folders: p.field == FieldId::Cwd })
        });
        Some(RunDialogLayout {
            bounds, tree_pane, tree, tools, fields, buttons, links, kinds, picker, heading, command_line, status, focus, cursor, adding,
            char_w: cw, code_w: self.char_w.max(1.0), pad, label_w, hidden: (first, total.saturating_sub(shown_to)),
        })
    }

    fn run_dialog(&mut self, command: DialogCommand, cx: &mut Context<Self>) {
        self.dispatch(Command::RunDialog(command), cx);
    }

    /// Move the keys to `focus`, its text selected.
    fn run_focus(&mut self, focus: RunFocus) {
        let cursor = self.run_field_cursor(focus, true);
        if let Some(Modal::RunDialog { focus: f, cursor: c, .. }) = &mut self.modal { *f = focus; *c = cursor; }
    }

    /// Keys for the dialog: true when they were its.
    pub(super) fn run_dialog_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(Modal::RunDialog { focus, adding, .. }) = self.modal.clone() else { return false };
        let k = &ev.keystroke;
        let key = k.key.as_str();
        let ctrl = k.modifiers.control || k.modifiers.platform;
        // The kind menu of +: arrows choose, Enter adds, Escape closes it.
        if let Some(at) = adding {
            let set = |v: &mut Self, at: Option<usize>| if let Some(Modal::RunDialog { adding, .. }) = &mut v.modal { *adding = at };
            match key {
                "up" => set(self, Some(at.saturating_sub(1))),
                "down" => set(self, Some((at + 1).min(Kind::ALL.len() - 1))),
                "enter" => { set(self, None); self.run_dialog(DialogCommand::Add(Kind::ALL[at]), cx); self.run_focus(RunFocus::Field(FieldId::Name)); }
                "escape" => set(self, None),
                _ => {}
            }
            cx.notify();
            return true;
        }
        // A field's open list: the arrows move, Enter sets, Escape closes; typing narrows it (through the field path).
        if let Some(p) = self.session.state().run_dialog().and_then(|d| d.picker.clone()) {
            let n = p.shown().len();
            match key {
                "up" => self.run_dialog(DialogCommand::PickerSelect(p.at.saturating_sub(1)), cx),
                "down" => self.run_dialog(DialogCommand::PickerSelect((p.at + 1).min(n.saturating_sub(1))), cx),
                "pageup" => self.run_dialog(DialogCommand::PickerSelect(p.at.saturating_sub(9)), cx),
                "pagedown" => self.run_dialog(DialogCommand::PickerSelect((p.at + 9).min(n.saturating_sub(1))), cx),
                "enter" if !ev.is_held => self.run_dialog(DialogCommand::PickerChoose(None), cx),
                "escape" | "tab" => self.run_dialog(DialogCommand::ClosePicker, cx),
                _ => {}
            }
            self.run_focus(focus);
            cx.notify();
            return true;
        }
        match key {
            "escape" => { self.run_dialog(DialogCommand::Press(DialogButton::Cancel), cx); return true }
            "enter" if !ev.is_held => { self.run_dialog(DialogCommand::Press(DialogButton::Ok), cx); return true }
            "tab" => {
                let order = self.run_focus_order();
                let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                let next = if k.modifiers.shift { (i + order.len() - 1) % order.len() } else { (i + 1) % order.len() };
                self.run_focus(order[next]);
                cx.notify();
                return true;
            }
            "insert" if k.modifiers.alt => { if let Some(Modal::RunDialog { adding, .. }) = &mut self.modal { *adding = Some(0) } cx.notify(); return true }
            "n" if ctrl => { if let Some(Modal::RunDialog { adding, .. }) = &mut self.modal { *adding = Some(0) } cx.notify(); return true }
            "d" if ctrl => { self.run_dialog(DialogCommand::Copy, cx); self.run_focus(RunFocus::Field(FieldId::Name)); return true }
            _ => {}
        }
        match focus {
            RunFocus::Tree => {
                let Some(d) = self.session.state().run_dialog() else { return true };
                let entries: Vec<usize> = d.tree().into_iter().filter_map(|r| r.entry).collect();
                let at = entries.iter().position(|e| Some(*e) == d.selected());
                match key {
                    "up" | "down" => {
                        let next = match (at, key) {
                            (Some(a), "up") => a.saturating_sub(1),
                            (Some(a), _) => (a + 1).min(entries.len().saturating_sub(1)),
                            (None, _) => 0,
                        };
                        if let Some(&e) = entries.get(next) { self.run_dialog(DialogCommand::Select(e), cx) }
                    }
                    "delete" | "backspace" => self.run_dialog(DialogCommand::Remove, cx),
                    _ => {}
                }
            }
            RunFocus::Field(id) => {
                let listed = self.session.state().run_dialog().and_then(|d| d.fields().into_iter().find(|f| f.id == id)).is_some_and(|f| !matches!(f.input, FieldInput::Text));
                if listed && k.modifiers.alt && key == "down" {
                    self.run_dialog(DialogCommand::OpenPicker(id), cx);
                    self.run_focus(focus);
                    return true;
                }
                if key == "up" || key == "down" {
                    let order = self.run_focus_order();
                    let i = order.iter().position(|f| *f == focus).unwrap_or(0);
                    let next = if key == "up" { i.saturating_sub(1).max(1) } else { (i + 1).min(order.len() - 1) };
                    self.run_focus(order[next]);
                    cx.notify();
                    return true;
                }
                // Text goes through the popup field path (keys and the platform's text input alike).
            }
        }
        cx.notify();
        true
    }

    /// A click in the dialog: true when it was there.
    pub(super) fn run_dialog_click(&mut self, point: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.run_dialog_layout() else { return false };
        if l.adding.is_some() {
            let hit = l.kinds.iter().find(|(b, _)| b.contains(&point)).map(|(_, k)| *k);
            if let Some(Modal::RunDialog { adding, .. }) = &mut self.modal { *adding = None }
            if let Some(kind) = hit { self.run_dialog(DialogCommand::Add(kind), cx); self.run_focus(RunFocus::Field(FieldId::Name)); }
            cx.notify();
            return true;
        }
        if let Some(p) = &l.picker {
            if let Some((_, i, _)) = p.rows.iter().find(|(b, ..)| b.contains(&point)) { self.run_dialog(DialogCommand::PickerChoose(Some(*i)), cx); return true }
            if p.bounds.contains(&point) { return true }
            self.run_dialog(DialogCommand::ClosePicker, cx);
        }
        if let Some((_, b, disabled)) = l.buttons.iter().find(|(b, _, _)| b.contains(&point)) {
            if disabled.is_none() || *b == DialogButton::Apply { self.run_dialog(DialogCommand::Press(*b), cx) }
            return true;
        }
        if let Some((_, link)) = l.links.iter().find(|(b, _)| b.contains(&point)) {
            self.run_dialog(match link { Link::Import => DialogCommand::ImportRubyMine, Link::OpenFile => DialogCommand::OpenFile }, cx);
            return true;
        }
        if let Some((_, tool, enabled)) = l.tools.iter().find(|(b, _, _)| b.contains(&point)) {
            match (tool, enabled) {
                (Tool::Add, _) => if let Some(Modal::RunDialog { adding, .. }) = &mut self.modal { *adding = Some(0) },
                (Tool::Remove, true) => self.run_dialog(DialogCommand::Remove, cx),
                (Tool::Copy, true) => { self.run_dialog(DialogCommand::Copy, cx); self.run_focus(RunFocus::Field(FieldId::Name)) }
                _ => {}
            }
            cx.notify();
            return true;
        }
        if let Some((_, row, _)) = l.tree.iter().find(|(b, _, _)| b.contains(&point)) {
            if let Some(e) = row.entry { self.run_dialog(DialogCommand::Select(e), cx) }
            self.run_focus(RunFocus::Tree);
            cx.notify();
            return true;
        }
        for slot in &l.fields {
            if slot.choice.is_some_and(|b| b.contains(&point)) {
                self.run_dialog(DialogCommand::OpenPicker(slot.view.id), cx);
                self.run_focus(RunFocus::Field(slot.view.id));
                cx.notify();
                return true;
            }
            if slot.field.contains(&point) {
                let text = slot.view.value.clone();
                let (fx, fy, fw, _) = bx(&slot.field);
                let (k, lh) = (ui_scale(1.0), pop_h());
                let view = lenz_gpui::field::View { text: &text, cursor: Cursor::at(None, false, &text), bounds: rect(fx + 10.0 * k, fy + (bx(&slot.field).3 - lh) / 2.0, (fw - 20.0 * k).max(0.0), lh), char_w: l.char_w, active: true };
                let at = lenz_gpui::field::hit_test(view, point, window, popup_metrics(&self.ui));
                if let Some(Modal::RunDialog { focus, cursor, .. }) = &mut self.modal {
                    *focus = RunFocus::Field(slot.view.id);
                    *cursor = Cursor { caret: Some(at), anchor: None };
                }
                cx.notify();
                return true;
            }
        }
        // Inside, nothing to do; outside, the dialog stays as RubyMine's does: Cancel closes it.
        let _ = l.bounds.contains(&point);
        true
    }
}

impl RunDialogLayout {
    /// Drawn as the app's other dialogs: the interface's font, its fields and buttons; the command it runs in the code's.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, code: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        use lenz_gpui::icons as glyphs;
        let o = |b: &Bounds<Pixels>| { let (x, y, w, h) = bx(b); (x0 + x, y0 + y, w, h) };
        let (x, y, w, h) = o(&self.bounds);
        let (bg, border) = p.raised();
        let ink = p.ink(bg);
        let (size, small, k) = (ui_size(), ui_scale(12.0), ui_scale(1.0));
        let m = popup_metrics(ui);
        let lh = m.line_h;
        let pad = self.pad;
        let mouse = window.mouse_position();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            ui.text(window, cx, x + pad, y + pad, lh, &ui.fit("Run/Debug Configurations", size, true, w - 2.0 * pad), size, true, ink.strong);
            // The tree column: a second layer, its tools above it.
            let (px0, py0, pw, ph) = o(&self.tree_pane);
            let column = lenz_content::theme::mix(bg, p.bg, 0.45);
            let top = o(&self.tools[0].0).1 - 8.0 * k;
            lenz_gpui::fill(window, x, top, pw, py0 + ph - top, column);
            lenz_gpui::fill(window, x + pw, top, 1.0, py0 + ph - top, border);
            for (b, tool, enabled) in &self.tools {
                let (tx, ty, tw, th) = o(b);
                let hover = *enabled && rect(tx, ty, tw, th).contains(&mouse);
                if hover { lenz_gpui::ui::round(window, tx, ty, tw, th, 5.0, lenz_content::theme::mix(column, p.fg, 0.10)) }
                let glyph = match tool { Tool::Add => glyphs::ADD, Tool::Remove => glyphs::TRASH, Tool::Copy => glyphs::COPY };
                let icon = 16.0 * k;
                ui.icon(window, cx, tx + (tw - icon) / 2.0, ty, th, glyph, icon, if *enabled { ink.normal } else { ink.disabled });
            }
            let tree_ink = p.ink(column);
            window.with_content_mask(Some(gpui::ContentMask { bounds: rect(px0, py0, pw, ph) }), |window| {
                for (b, row, selected) in &self.tree {
                    let (rx, ry, rw, rh) = o(b);
                    if *selected {
                        let fill = if self.focus == RunFocus::Tree { p.menu_selected(column) } else { lenz_content::theme::mix(column, p.fg, 0.10) };
                        lenz_gpui::ui::round(window, rx, ry + 1.0, rw, rh - 2.0, 5.0, fill);
                    }
                    if row.depth == 0 {
                        // A kind: a small heading over its configurations.
                        ui.text(window, cx, rx + 8.0 * k, ry, rh, &ui.fit(&row.label, small, true, rw - 16.0 * k), small, true, tree_ink.secondary);
                        continue;
                    }
                    let indent = 18.0 * k;
                    let mut name = row.label.clone();
                    if row.changed { name.push_str(" •") }
                    let name = ui.fit(&name, size, false, rw - indent - 8.0 * k);
                    ui.text(window, cx, rx + indent, ry, rh, &name, size, false, if row.found { tree_ink.secondary } else { tree_ink.strong });
                    if row.found {
                        let after = rx + indent + ui.width(&name, size, false) + 8.0 * k;
                        ui.text(window, cx, after, ry, rh, &ui.fit("detected", small, false, rx + rw - after - 4.0 * k), small, false, tree_ink.secondary);
                    }
                }
                if self.tree.is_empty() {
                    ui.text(window, cx, px0 + 16.0 * k, py0, lh, &ui.fit("No configurations yet: + adds one", size, false, pw - 24.0 * k), size, false, tree_ink.secondary);
                }
            });
            // The fields.
            if let Some((hx, hy, heading)) = &self.heading {
                ui.text(window, cx, x0 + hx, y0 + hy, lh, &ui.fit(heading, size, true, x + w - pad - (x0 + hx)), size, true, ink.strong);
            }
            for slot in &self.fields {
                let (fx, fy, fw, fh) = o(&slot.field);
                let focused = self.focus == RunFocus::Field(slot.view.id);
                let label = ui.fit(slot.view.label, size, false, self.label_w - 12.0 * k);
                ui.text(window, cx, fx - self.label_w, fy, fh, &label, size, false, if slot.view.error.is_some() { p.readable_on(p.error, bg) } else { ink.normal });
                let edge = if slot.view.error.is_some() { p.error } else if focused { p.accent } else { border };
                lenz_gpui::popup::field(window, fx, fy, fw, fh, edge, p.bg);
                let text_w = (fw - 20.0 * k - if slot.choice.is_some() { fh } else { 0.0 }).max(0.0);
                let text_y = fy + (fh - lh) / 2.0;
                if slot.view.value.is_empty() && !focused {
                    ui.text(window, cx, fx + 10.0 * k, fy, fh, &ui.fit(slot.view.placeholder, size, false, text_w), size, false, p.ink(p.bg).disabled);
                } else {
                    let cursor = if focused { self.cursor } else { Cursor::at(Some(0), false, &slot.view.value) };
                    lenz_gpui::field::paint(lenz_gpui::field::View { text: &slot.view.value, cursor, bounds: rect(fx + 10.0 * k, text_y, text_w, lh), char_w: self.char_w, active: focused }, window, cx, m, p);
                }
                if let Some(c) = &slot.choice {
                    let (cx0, cy, cw0, ch) = o(c);
                    let icon = 14.0 * k;
                    if c.contains(&mouse) { lenz_gpui::ui::round(window, cx0 + 2.0, cy + 2.0, cw0 - 4.0, ch - 4.0, 4.0, lenz_content::theme::mix(p.bg, p.fg, 0.10)) }
                    let glyph = if matches!(slot.view.input, FieldInput::Folder) { glyphs::FOLDER_OPENED } else { glyphs::CHEVRON_DOWN };
                    ui.icon(window, cx, cx0 + (cw0 - icon) / 2.0, cy, ch, glyph, icon, p.ink(p.bg).secondary);
                }
                if let Some(e) = slot.view.error {
                    ui.text(window, cx, fx, fy + fh + 2.0, lh, &ui.fit(e, small, false, fw), small, false, p.readable_on(p.error, bg));
                }
            }
            if (self.hidden.0 > 0 || self.hidden.1 > 0)
                && let Some(last) = self.fields.last() {
                    let (fx, fy, fw, fh) = o(&last.field);
                    let n = self.hidden.0 + self.hidden.1;
                    let more = format!("{n} more field{} · Tab", if n == 1 { "" } else { "s" });
                    let mw = ui.width(&more, small, false);
                    ui.text(window, cx, fx + fw - mw, fy + fh + 2.0 + if last.view.error.is_some() { lh } else { 0.0 }, lh, &more, small, false, ink.secondary);
                }
            // What it runs: a label, then the command in the code's font.
            if let Some((cx0, cy, line)) = &self.command_line {
                let (lx, ly) = (x0 + cx0, y0 + cy);
                ui.text(window, cx, lx, ly, lh, "Command", small, true, ink.secondary);
                let at = lx + self.label_w;
                let cols = ((x + w - pad - at) / self.code_w).max(0.0) as usize;
                let shown = code_core::chrome::ellipsize(line, cols);
                lenz_gpui::text(window, cx, code, at, ly + (lh - code.line_h) / 2.0, &shown, ink.normal);
            }
            if let Some((sx, sy, text, error)) = &self.status {
                let color = if *error { p.readable_on(p.error, bg) } else { ink.secondary };
                ui.text(window, cx, x0 + sx, y0 + sy, lh, &ui.fit(text, size, false, x + w - pad - (x0 + sx)), size, false, color);
            }
            // Footer: a line above it, Import and the file at the left, the dialog's buttons at the right.
            if let Some((b, _, _)) = self.buttons.first() {
                let line_y = o(b).1 - 14.0 * k;
                lenz_gpui::fill(window, x, line_y, w, 1.0, border);
            }
            for (b, link) in &self.links {
                let label = match link { Link::Import => "Import from RubyMine…", Link::OpenFile => "Open run.toml" };
                let (lx, ly, lw, lh2) = o(b);
                lenz_gpui::ui::dialog_button(ui, window, cx, p, rect(lx, ly, lw, lh2), label, size, lenz_gpui::ui::Press::Plain);
            }
            for (b, button, disabled) in &self.buttons {
                let (bx0, by, bw, bh) = o(b);
                let press = match (*button, disabled.is_none()) {
                    (_, false) => lenz_gpui::ui::Press::Disabled,
                    (DialogButton::Ok, true) => lenz_gpui::ui::Press::Main,
                    _ => lenz_gpui::ui::Press::Plain,
                };
                lenz_gpui::ui::dialog_button(ui, window, cx, p, rect(bx0, by, bw, bh), button.label(), size, press);
            }
            // A field's open list: a menu as the app's others, folders indented under their parents.
            if let Some(pk) = &self.picker {
                let (lx, ly, lw, lh2) = o(&pk.bounds);
                lenz_gpui::popup::surface(window, lx, ly, lw, lh2, p);
                if let Some(f) = &pk.filter {
                    let (fx, fy, fw, fh) = o(f);
                    lenz_gpui::popup::field(window, fx, fy, fw, fh, p.accent, p.bg);
                    ui.icon(window, cx, fx + 8.0 * k, fy, fh, glyphs::SEARCH, 13.0 * k, p.ink(p.bg).secondary);
                    let hint = if pk.folders { "Type to filter the folders" } else { "Type to filter" };
                    let (shown, tint) = if pk.filter_text.is_empty() { (hint, p.ink(p.bg).disabled) } else { (pk.filter_text.as_str(), p.ink(p.bg).strong) };
                    ui.text(window, cx, fx + 28.0 * k, fy, fh, &ui.fit(shown, size, false, fw - 36.0 * k), size, false, tint);
                }
                for (b, i, opt) in &pk.rows {
                    let (rx, ry, rw, rh) = o(b);
                    if *i == pk.at || rect(rx, ry, rw, rh).contains(&mouse) { lenz_gpui::popup::row(window, rx, ry, rw, rh, p.menu_selected(bg)) }
                    let mut tx = rx + 12.0 * k + opt.depth as f32 * 14.0 * k;
                    if pk.folders && !opt.value.is_empty() {
                        ui.icon(window, cx, tx, ry, rh, glyphs::FOLDER, 14.0 * k, ink.secondary);
                        tx += 20.0 * k;
                    }
                    let tone = if opt.value.is_empty() { ink.secondary } else { ink.strong };
                    ui.text(window, cx, tx, ry, rh, &ui.fit(&opt.label, size, false, rx + rw - tx - 8.0 * k), size, false, tone);
                }
                if pk.rows.is_empty() {
                    ui.text(window, cx, lx + 12.0 * k, ly + lh2 - pop_h() - 6.0 * k, pop_h(), if pk.folders { "No folder holds that" } else { "Nothing holds that" }, size, false, ink.secondary);
                }
            }
            // The kind menu of +: a menu as the app's others.
            if let Some(at) = self.adding && let Some((first, _)) = self.kinds.first() {
                let (mx, my, mw, rh) = o(first);
                let mh = self.kinds.len() as f32 * rh;
                lenz_gpui::popup::surface(window, mx, my, mw, mh + 8.0 * k, p);
                for (i, (b, kind)) in self.kinds.iter().enumerate() {
                    let (rx, ry, rw, rh) = o(b);
                    let ry = ry + 4.0 * k;
                    if i == at || rect(rx, ry, rw, rh).contains(&mouse) { lenz_gpui::popup::row(window, rx, ry, rw, rh, p.menu_selected(bg)) }
                    ui.text(window, cx, rx + 12.0 * k, ry, rh, &ui.fit(kind.label(), size, false, rw - 20.0 * k), size, false, ink.strong);
                }
            }
        });
    }
}
