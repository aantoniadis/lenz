//! The AI Agents dialog: the core's sheet ([`code_core::chrome::agents::sheet`]) laid out in pixels and painted, and
//! its keys and clicks sent back as core commands. Pages, fields, validation and file writes are the core's.
use super::*;
use code_core::chrome::agents::{self as shared, Entry, Sheet, Tone};

pub(super) struct AgentsLayout {
    pub bounds: Bounds<Pixels>,
    pub sheet: Sheet,
    notice: Vec<String>,
    notice_error: bool,
    notice_y: f32,
    pub first: usize,
    pub visible: usize,
    pub max_scroll: usize,
    body_y: f32,
    /// Columns of the label column (0: label and value share the line, narrow windows).
    label_cols: usize,
    cols: usize,
    /// Each button's bounds and its index in [`Sheet::buttons`].
    pub buttons: Vec<(Bounds<Pixels>, usize)>,
    keys: Option<(String, f32)>,
    pad: f32,
    char_w: f32,
    /// The focused typed field as painted, with its caret.
    field: Option<(String, lenz_content::field_edit::Cursor)>,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

impl ReaderView {
    /// Opens the dialog: the core reads `agents.toml`; the modal shows while the core keeps the dialog.
    pub(super) fn open_agents(&mut self, cx: &mut Context<Self>) {
        self.dispatch(Command::OpenAgents, cx);
        if self.session.state().agents().is_some() {
            self.modal_scroll.set(0);
            self.modal = Some(Modal::Agents);
        }
        cx.notify();
    }

    /// The core closed the dialog (Close, Escape from its list): so does the modal.
    fn sync_agents(&mut self, cx: &mut Context<Self>) {
        if matches!(self.modal, Some(Modal::Agents)) && self.session.state().agents().is_none() {
            self.modal = None;
            self.modal_seen.set(None);
        }
        cx.notify();
    }

    pub(super) fn agents_command(&mut self, command: shared::Command, cx: &mut Context<Self>) {
        self.dispatch(Command::Agents(command), cx);
        self.sync_agents(cx);
    }

    pub(super) fn agents_layout(&self) -> Option<AgentsLayout> {
        if !matches!(self.modal, Some(Modal::Agents)) { return None; }
        let sheet = self.session.state().agents_sheet()?;
        let field = self.session.state().agents().and_then(|d| shared::field_view(d, self.session.state().agents_cursor()));
        let lh = line_h();
        let w = (self.width - 16.0).clamp(0.0, 760.0);
        let compact = self.height <= 240.0;
        let pad = (if compact { 4.0_f32 } else { 16.0 }).min(w / 4.0);
        let cols = self.columns(w - 2.0 * pad).max(1);
        let (notice, notice_error) = sheet.notice.as_ref().map_or((Vec::new(), false), |(text, error)| (wrap(text, cols), *error));
        let widest = sheet.lines.iter().map(|l| lenz_content::wrap::width(&l.label)).max().unwrap_or(0);
        let label_cols = if cols >= 48 && widest > 0 { (widest + 2).min(cols / 3) } else { 0 };
        // Buttons flow into rows that fit the dialog's width.
        let button_h = lh + if compact { 0.0 } else { 8.0 };
        let inner = (w - 2.0 * pad).max(0.0);
        let mut rows: Vec<Vec<(usize, f32)>> = vec![Vec::new()];
        let mut used = 0.0;
        for (i, b) in sheet.buttons.iter().enumerate() {
            let bw = ((lenz_content::wrap::width(b.label) + 4) as f32 * self.char_w).min(inner);
            if used > 0.0 && used + bw > inner && let Some(last) = rows.last() && !last.is_empty() { rows.push(Vec::new()); used = 0.0; }
            if let Some(row) = rows.last_mut() { row.push((i, bw)); }
            used += bw + 8.0;
        }
        let footer_h = rows.len() as f32 * button_h + rows.len().saturating_sub(1) as f32 * 6.0;
        let keys_h = if compact { 0.0 } else { lh + 4.0 };
        let title_h = lh + if compact { 0.0 } else { 8.0 };
        let notice_h = notice.len() as f32 * lh + if notice.is_empty() || compact { 0.0 } else { 4.0 };
        let needed = pad + title_h + notice_h + sheet.lines.len().max(1) as f32 * lh + 8.0 + keys_h + footer_h + pad;
        let h = needed.min((self.height - 16.0).max(0.0));
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let fit = |rx: f32, ry: f32, rw: f32, rh: f32| {
            let left = rx.clamp(x, x + w); let top = ry.clamp(y, y + h);
            rect(left, top, (rx + rw).clamp(left, x + w) - left, (ry + rh).clamp(top, y + h) - top)
        };
        let footer_y = (y + h - pad - footer_h).max(y);
        let mut buttons = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            let mut bx = x + pad;
            let by = footer_y + r as f32 * (button_h + 6.0);
            for &(i, bw) in row { buttons.push((fit(bx, by, bw, button_h), i)); bx += bw + 8.0; }
        }
        let keys_y = footer_y - keys_h;
        let body_y = (y + pad + title_h + notice_h).min(keys_y);
        let visible = (((keys_y - 4.0 - body_y).max(0.0) / lh).floor() as usize).min(sheet.lines.len());
        let focus = sheet.focus.unwrap_or(0);
        let first = self.modal_first(focus, focus..focus + 1, sheet.lines.len(), visible);
        let keys = (!compact).then(|| (code_core::chrome::ellipsize(sheet.keys, cols), keys_y));
        Some(AgentsLayout { bounds: rect(x, y, w, h), max_scroll: sheet.lines.len().saturating_sub(visible), sheet, notice, notice_error, notice_y: y + pad + title_h, first, visible, body_y,
            label_cols, cols, buttons, keys, pad, char_w: self.char_w, field })
    }

    /// A click in the dialog: a button runs (a disabled one says why), a line selects or focuses, a double click opens.
    /// Clicks outside it do nothing: the form keeps what was typed.
    pub(super) fn agents_click(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(l) = self.agents_layout() else { return };
        if let Some(&(_, i)) = l.buttons.iter().find(|(b, _)| b.contains(&ev.position)) {
            if let Some(button) = l.sheet.buttons.get(i) { self.agents_command(button.command.clone(), cx); }
            return;
        }
        let y = f32::from(ev.position.y);
        if !l.bounds.contains(&ev.position) || y < l.body_y { return; }
        let row = ((y - l.body_y) / line_h()).floor() as usize;
        if row >= l.visible { return; }
        let Some(line) = l.sheet.lines.get(l.first + row) else { return };
        let target = line.target;
        if let Some(command) = target.command() { self.agents_command(command, cx); }
        if ev.click_count >= 2 && let Some(command) = target.open() { self.agents_command(command, cx); }
    }

    /// The dialog's keys, mapped by the core; a paste brings the clipboard's text.
    pub(super) fn agents_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        let Some(command) = self.session.agents_key(&key) else { return };
        let command = match command {
            Command::AgentsEdit(lenz_content::field_edit::Command::Paste) => match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                Some(text) => Command::AgentsEdit(lenz_content::field_edit::Command::Insert(text)),
                None => return,
            },
            other => other,
        };
        self.dispatch(command, cx);
        self.sync_agents(cx);
    }
}

impl AgentsLayout {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        let (x, y, w, h) = (x0 + f32::from(self.bounds.origin.x), y0 + f32::from(self.bounds.origin.y), f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let (pad, lh) = (self.pad, line_h());
        let (bg, border) = p.raised();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            let bold = Font { weight: gpui::FontWeight::BOLD, ..m.font.clone() };
            let title = code_core::chrome::ellipsize(self.sheet.title, self.cols);
            lenz_gpui::text(window, cx, Metrics { font: &bold, ..m }, x + pad, y + pad, &title, p.fg);
            let notice_color = if self.notice_error { p.readable_on(p.error, bg) } else { p.dim };
            for (i, line) in self.notice.iter().enumerate() {
                lenz_gpui::text(window, cx, m, x + pad, y0 + self.notice_y + i as f32 * lh, line, notice_color);
            }
            let value_x = x + pad + self.label_cols as f32 * self.char_w;
            for (i, line) in self.sheet.lines.iter().skip(self.first).take(self.visible).enumerate() {
                let ly = y0 + self.body_y + i as f32 * lh;
                if line.selected { lenz_gpui::fill(window, x + pad / 2.0, ly, w - pad, lh, p.menu_selected(bg)); }
                let color = match line.tone { Tone::Normal | Tone::Heading => p.fg, Tone::Dim => p.dim, Tone::Error => p.readable_on(p.error, bg) };
                let metrics = if line.tone == Tone::Heading { Metrics { font: &bold, ..m } } else { m };
                let editing = line.selected && matches!(line.entry, Entry::Text | Entry::Secret) && self.field.is_some();
                if self.label_cols == 0 {
                    let text = if line.label.is_empty() || editing { line.value.clone() } else { format!("{}: {}", line.label, line.value) };
                    if !editing { lenz_gpui::text(window, cx, metrics, x + pad, ly, &code_core::chrome::ellipsize(&text, self.cols), color); }
                } else {
                    let label = code_core::chrome::ellipsize(&line.label, self.label_cols.saturating_sub(2));
                    lenz_gpui::text(window, cx, m, x + pad, ly, &label, if line.entry == Entry::None { p.fg } else { p.dim });
                    let start = if line.label.is_empty() { x + pad } else { value_x };
                    let room = ((x + w - pad - start) / self.char_w).max(0.0) as usize;
                    if !editing { lenz_gpui::text(window, cx, metrics, start, ly, &code_core::chrome::ellipsize(&line.value, room), color); }
                }
                if editing && let Some((text, cursor)) = &self.field {
                    let fx = if self.label_cols == 0 { x + pad } else { value_x };
                    let fw = (x + w - pad - fx).max(0.0);
                    lenz_gpui::popup::field(window, fx - 4.0, ly, fw + 4.0, lh, p.accent, p.bg);
                    lenz_gpui::field::paint(lenz_gpui::field::View { text, cursor: *cursor, bounds: rect(fx, ly, (fw - 8.0).max(0.0), lh), char_w: self.char_w, active: true }, window, cx, m, p);
                }
            }
            lenz_gpui::popup::scrollbar(window, x, y0 + self.body_y, w, self.visible as f32 * lh,
                lenz_gpui::popup::Scrolled { total: self.sheet.lines.len(), first: self.first, visible: self.visible }, p);
            if let Some((keys, ky)) = &self.keys { lenz_gpui::text(window, cx, m, x + pad, y0 + ky + 2.0, keys, p.dim); }
            for (b, i) in &self.buttons {
                let Some(button) = self.sheet.buttons.get(*i) else { continue };
                let (bx, by, bw, bh) = (x0 + f32::from(b.origin.x), y0 + f32::from(b.origin.y), f32::from(b.size.width), f32::from(b.size.height));
                let enabled = button.enabled.is_ok();
                let hover = enabled && rect(bx, by, bw, bh).contains(&window.mouse_position());
                lenz_gpui::popup::field(window, bx, by, bw, bh, if enabled { border } else { p.dim }, if hover { p.menu_selected(bg) } else { bg });
                let shown = code_core::chrome::ellipsize(button.label, ((bw - 16.0) / self.char_w).max(0.0) as usize);
                let tx = bx + ((bw - lenz_content::wrap::width(&shown) as f32 * self.char_w) / 2.0).max(0.0);
                window.with_content_mask(Some(gpui::ContentMask { bounds: rect(bx, by, bw, bh) }), |window| {
                    lenz_gpui::text(window, cx, m, tx, by + ((bh - lh) / 2.0).max(0.0), &shown, if enabled { p.fg } else { p.dim });
                });
            }
        });
    }
}
