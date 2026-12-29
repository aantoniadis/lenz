//! The Language Tools page: the core's [`code_core::session::ToolsPage`] drawn as the app's other dialogs, a row for each
//! tool with its state and button, and under them what is said about the row in use. Only scroll positions are kept here.
use super::*;
use code_core::{session::{ToolsCommand, first_row}, tools::{ToolButton, ToolState}};
use lenz_gpui::popup::Scrolled;
use run_dialog::{bx, rect};

/// The page's text, the width it was cut for, and its lines.
pub(super) type CutText = (String, f32, Arc<Vec<String>>);

pub(super) struct ToolRow {
    pub bounds: Bounds<Pixels>,
    /// Where its state is written.
    pub text: Bounds<Pixels>,
    index: usize,
    pub on: bool,
    /// Its language, on the first row of it in view.
    pub heading: Option<String>,
    pub role: &'static str,
    pub name: String,
    pub says: String,
    pub button: Option<(Bounds<Pixels>, ToolButton)>,
    failed: bool,
    /// There is nothing to do about it.
    settled: bool,
}

/// What is said about the row in use, in lines.
pub(super) struct DetailLayout {
    pub bounds: Bounds<Pixels>,
    pub lines: Arc<Vec<String>>,
    pub first: usize,
    pub visible: usize,
}

pub(super) struct ToolsLayout {
    pub bounds: Bounds<Pixels>,
    /// Its room in the head; none where the tabs take it.
    title_w: f32,
    /// Each with whether it is for all languages, and whether it is on.
    pub tabs: Vec<(Bounds<Pixels>, bool, bool)>,
    pub close: Bounds<Pixels>,
    list: Bounds<Pixels>,
    pub rows: Vec<ToolRow>,
    pub scroll: Scrolled,
    /// Where role, name and state start in a row of one line; none in rows of two.
    columns: Option<[f32; 3]>,
    /// In place of the rows.
    empty: Option<&'static str>,
    pub detail: Option<DetailLayout>,
    reading: bool,
    pad: f32,
}

fn tab_label(all: bool) -> &'static str { if all { "All languages" } else { "This project" } }

impl ReaderView {
    /// Open or close the page with the core's, and what it runs on over it.
    pub(super) fn sync_tools_page(&mut self) {
        let state = self.session.state();
        match (state.tools().is_some(), &self.modal) {
            (true, None | Some(Modal::Tools { .. })) if state.server_runtime().is_some() => {
                let path = state.server_runtime().and_then(|m| m.configured.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
                self.modal = Some(Modal::ServerRuntime { path, at: 0 });
            }
            (true, None) => self.modal = Some(Modal::Tools { top: None, line: 0 }),
            (false, Some(Modal::Tools { .. })) => { self.modal = None; self.tools_lines.take(); }
            _ => {}
        }
    }

    pub(super) fn tools_layout(&self) -> Option<ToolsLayout> {
        let Some(Modal::Tools { top, line }) = self.modal else { return None };
        let page = self.session.state().tools()?;
        let (size, small, k, lh) = (ui_size(), ui_scale(12.0), ui_scale(1.0), pop_h());
        let compact = self.height < 320.0 * k;
        let margin = if compact { 8.0 } else { 24.0 };
        let w = (self.width - margin).clamp(0.0, 820.0 * k);
        let h = (self.height - margin).clamp(0.0, 560.0 * k);
        let (x, y) = ((self.width - w) / 2.0, (self.height - h) / 2.0);
        let pad = (if compact { 4.0 } else { 18.0 } * k).min(w / 8.0);
        let fit = |rx: f32, ry: f32, rw: f32, rh: f32| {
            let left = rx.clamp(x, x + w); let top = ry.clamp(y, y + h);
            rect(left, top, (rx + rw).clamp(left, x + w) - left, (ry + rh).clamp(top, y + h) - top)
        };
        // The head: the title, whose lists there are, and what closes it.
        let head_h = lh + if compact { 0.0 } else { 6.0 * k };
        let close = fit(x + w - pad - head_h, y + pad, head_h, head_h);
        let mut right = bx(&close).0 - 6.0 * k;
        let mut tabs = Vec::new();
        for all in [true, false] {
            let tw = (self.ui.width(tab_label(all), size, true) + 20.0 * k).min((bx(&close).0 - x - pad) / 2.0);
            right -= tw;
            tabs.push((fit(right, y + pad, tw, head_h), all, page.all == all));
        }
        tabs.reverse();
        let title_w = right - x - pad - 12.0 * k;
        // The rows, and under them the text, which a low window shows in their place.
        let body_y = y + pad + head_h + if compact { 4.0 } else { 12.0 * k };
        let body_h = (y + h - pad - body_y).max(0.0);
        let wide = w >= 560.0 * k;
        let row_h = if wide { (30.0 * k).max(lh + 8.0) } else { 2.0 * lh + 6.0 };
        let gap = 10.0 * k;
        // A third for the text, and up to half where the rows leave it.
        let detail_h = (body_h - gap - page.rows.len() as f32 * row_h).min(body_h / 2.0).max(body_h / 3.0).max(3.0 * lh + 12.0);
        let both = body_h - detail_h - gap >= 2.0 * row_h;
        let list_h = if both { body_h - detail_h - gap } else { body_h };
        let list = fit(x + pad / 2.0, body_y, w - pad, if both || !page.reading { list_h } else { 0.0 });
        let visible = if both || !page.reading { ((list_h / row_h + 0.01) as usize).max(1) } else { 0 };
        let (total, at) = (page.rows.len(), page.at.min(page.rows.len().saturating_sub(1)));
        let first = first_row(at, top, total, visible);
        let button_w = [ToolButton::Install, ToolButton::Update, ToolButton::Cancel, ToolButton::Retry, ToolButton::HowTo, ToolButton::Runtime].iter()
            .filter(|b| page.rows.iter().any(|row| row.button() == Some(**b))).map(|b| self.ui.width(b.label(), size, true) + 20.0 * k).fold(0.0, f32::max);
        let named = |row: &code_core::tools::Row| match &row.version { Some(version) => format!("{} {version}", row.tool.name), None => row.tool.name.to_owned() };
        let widest = |texts: &mut dyn Iterator<Item = String>| texts.map(|t| self.ui.width(&t, size, false)).fold(0.0, f32::max) + 18.0 * k;
        // The rows end before the scrollbar.
        let (lx, _, lw, _) = bx(&list);
        let lw = lw - if total > visible { 10.0 * k } else { 0.0 };
        let columns = wide.then(|| {
            let role = (8.0 * k + widest(&mut page.rows.iter().map(|r| r.heading()))).min(lw * 0.28);
            let name = role + widest(&mut ["Debugger".to_owned()].into_iter());
            [role, name, name + widest(&mut page.rows.iter().map(named)).min(lw * 0.34)]
        });
        let rows = page.rows.iter().enumerate().skip(first).take(visible).map(|(i, row)| {
            let top = body_y + (i - first) as f32 * row_h;
            let bounds = fit(lx, top, lw, row_h);
            let button = row.button().map(|b| {
                let high = if wide { row_h - 6.0 } else { lh + 2.0 };
                let bw = if wide { button_w } else { (self.ui.width(b.label(), small, true) + 14.0 * k).min(lw * 0.6) };
                (fit(lx + lw - bw - 4.0 * k, top + if wide { 3.0 } else { 2.0 }, bw, high), b)
            });
            let heading = (i == first || page.rows.get(i - 1).is_none_or(|before| before.heading() != row.heading())).then(|| row.heading());
            let says = if wide { row.says() } else { format!("{} · {}", row.says(), row.heading()) };
            let end = button.as_ref().filter(|_| wide).map_or(lx + lw - 8.0 * k, |(b, _)| bx(b).0 - 8.0 * k);
            let text = match columns { Some([.., state]) => fit(lx + state, top, end - lx - state, row_h), None => fit(lx + 8.0 * k, top + lh + 3.0, end - lx - 8.0 * k, lh) };
            ToolRow {
                bounds, text, index: i, on: i == at, heading, role: row.tool.role.label(), name: named(row), says, button, failed: row.failed.is_some(),
                settled: matches!(row.state, ToolState::Own(_) | ToolState::Chosen(_) | ToolState::Installed | ToolState::Found(_)),
            }
        }).collect();
        let empty = (total == 0).then_some(if page.looking { "Looking for tools…" } else { "No language here has a tool that Lenz knows. All languages lists them." });
        let detail = (both || page.reading).then(|| {
            let bounds = if both { fit(x + pad, body_y + list_h + gap, w - 2.0 * pad, detail_h) } else { fit(x + pad, body_y, w - 2.0 * pad, body_h) };
            let (_, _, dw, dh) = bx(&bounds);
            let inset = if both { 10.0 * k } else { 4.0 };
            let lines = self.tools_lines(&page.detail, (dw - 2.0 * inset - 8.0 * k).max(1.0));
            let visible = (((dh - if both { 12.0 } else { 0.0 }) / lh + 0.01) as usize).max(1).min(lines.len());
            DetailLayout { bounds, first: line.min(lines.len() - visible), visible, lines }
        });
        Some(ToolsLayout { bounds: rect(x, y, w, h), title_w, tabs, close, list, rows, scroll: Scrolled { total, first, visible }, columns, empty, detail, reading: page.reading, pad })
    }

    /// `text` in lines of `room`, kept until either changes: an install's output is long.
    fn tools_lines(&self, text: &str, room: f32) -> Arc<Vec<String>> {
        let mut kept = self.tools_lines.borrow_mut();
        if let Some((_, _, lines)) = kept.as_ref().filter(|(of, at, _)| of == text && *at == room) { return lines.clone() }
        let lines = Arc::new(text.split('\n').flat_map(|line| self.wrap_prose(line, room)).collect::<Vec<_>>());
        *kept = Some((text.to_owned(), room, lines.clone()));
        lines
    }

    fn tools(&mut self, command: ToolsCommand, cx: &mut Context<Self>) {
        // Another row's text starts at its beginning, and the row comes into view.
        if matches!(command, ToolsCommand::Select(_) | ToolsCommand::All(_)) && let Some(Modal::Tools { top, line }) = &mut self.modal { (*top, *line) = (None, 0) }
        self.dispatch(Command::Tools(command), cx);
        cx.notify();
    }

    pub(super) fn tools_wheel(&mut self, ev: &gpui::ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.tools_layout() else { return false };
        let rows = self.modal_wheel.get() + match ev.delta { gpui::ScrollDelta::Pixels(p) => -f32::from(p.y) / pop_h(), gpui::ScrollDelta::Lines(l) => -l.y * 3.0 };
        self.modal_wheel.set(rows.fract());
        let by = rows.trunc() as isize;
        if let Some(Modal::Tools { top, line }) = &mut self.modal {
            match l.detail.filter(|d| d.bounds.contains(&ev.position)) {
                Some(d) => *line = d.first.saturating_add_signed(by).min(d.lines.len() - d.visible),
                None => *top = Some(l.scroll.first.saturating_add_signed(by).min(l.scroll.total.saturating_sub(l.scroll.visible))),
            }
        }
        cx.notify();
        true
    }

    /// Keys for the page: true when they were its.
    pub(super) fn tools_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let (Some(l), Some(page)) = (self.tools_layout(), self.session.state().tools()) else { return false };
        let key = ev.keystroke.key.as_str();
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        let (reading, all) = (page.reading, page.all);
        let (at, last, step) = match l.detail.as_ref().filter(|_| reading) {
            Some(d) => (d.first, d.lines.len() - d.visible, d.visible),
            None => (page.at, l.scroll.total.saturating_sub(1), l.scroll.visible.max(1)),
        };
        let to = match key {
            "up" => Some(at.saturating_sub(1)),
            "down" => Some((at + 1).min(last)),
            "pageup" => Some(at.saturating_sub(step)),
            "pagedown" => Some((at + step).min(last)),
            "home" => Some(0),
            "end" => Some(last),
            _ => None,
        };
        match (to, key) {
            (Some(to), _) if reading => if let Some(Modal::Tools { line, .. }) = &mut self.modal { *line = to },
            (Some(to), _) => self.tools(ToolsCommand::Select(to), cx),
            (_, "c") if ctrl => if let Some(page) = self.session.state().tools() { cx.write_to_clipboard(ClipboardItem::new_string(page.detail.clone())) },
            _ if ctrl || ev.is_held => {}
            (_, "enter") => self.tools(ToolsCommand::Press, cx),
            (_, "c") => self.tools(ToolsCommand::Cancel, cx),
            (_, "a") => self.tools(ToolsCommand::All(!all), cx),
            (_, "r") => self.tools(ToolsCommand::Runtime, cx),
            (_, "tab") => self.tools(ToolsCommand::Read(!reading), cx),
            (_, "escape") if reading => self.tools(ToolsCommand::Read(false), cx),
            (_, "escape") => self.close_modal(cx),
            _ => {}
        }
        cx.notify();
        true
    }

    pub(super) fn tools_click(&mut self, point: gpui::Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.tools_layout() else { return false };
        if !l.bounds.contains(&point) || l.close.contains(&point) { self.close_modal(cx) }
        else if let Some((_, all, _)) = l.tabs.iter().find(|(b, ..)| b.contains(&point)) { self.tools(ToolsCommand::All(*all), cx) }
        else if let Some(row) = l.rows.iter().find(|row| row.bounds.contains(&point)) {
            self.tools(ToolsCommand::Read(false), cx);
            if !row.on { self.tools(ToolsCommand::Select(row.index), cx) }
            if let Some(Modal::Tools { top, .. }) = &mut self.modal { *top = Some(l.scroll.first) }
            if row.button.as_ref().is_some_and(|(b, _)| b.contains(&point)) { self.tools(ToolsCommand::Press, cx) }
        }
        else if l.detail.is_some_and(|d| d.bounds.contains(&point)) { self.tools(ToolsCommand::Read(true), cx) }
        true
    }
}

impl ToolsLayout {
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, ui: &lenz_gpui::ui::Ui, p: &lenz_content::theme::Palette, x0: f32, y0: f32) {
        use lenz_content::theme::mix;
        let o = |b: &Bounds<Pixels>| { let (x, y, w, h) = bx(b); (x0 + x, y0 + y, w, h) };
        let at = |b: &Bounds<Pixels>| { let (x, y, w, h) = o(b); rect(x, y, w, h) };
        let (x, y, w, h) = o(&self.bounds);
        let (bg, border) = p.raised();
        let ink = p.ink(bg);
        let (size, small, k, lh) = (ui_size(), ui_scale(12.0), ui_scale(1.0), pop_h());
        let mouse = window.mouse_position();
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, y, w, h) }), |window| {
            let (cx0, cy, cw, ch) = o(&self.close);
            if self.title_w > 60.0 * k { ui.text(window, cx, x + self.pad, cy, ch, &ui.fit("Language Tools", size, true, self.title_w), size, true, ink.strong) }
            for (b, all, on) in &self.tabs {
                let (tx, ty, tw, th) = o(b);
                if *on || at(b).contains(&mouse) { lenz_gpui::ui::round(window, tx, ty, tw, th, 5.0, if *on { p.menu_selected(bg) } else { mix(bg, p.fg, 0.06) }) }
                let label = ui.fit(tab_label(*all), size, *on, tw - 8.0 * k);
                ui.text(window, cx, tx + (tw - ui.width(&label, size, *on)) / 2.0, ty, th, &label, size, *on, if *on { ink.strong } else { ink.secondary });
            }
            if at(&self.close).contains(&mouse) { lenz_gpui::ui::round(window, cx0, cy, cw, ch, 5.0, mix(bg, p.fg, 0.10)) }
            ui.icon(window, cx, cx0 + (cw - 14.0 * k) / 2.0, cy, ch, lenz_gpui::icons::CLOSE, 14.0 * k, ink.secondary);
            let (lx, ly, lw, lh0) = o(&self.list);
            for row in &self.rows {
                let (rx, ry, rw, rh) = o(&row.bounds);
                let ground = match row.on { true if self.reading => mix(bg, p.fg, 0.10), true => p.menu_selected(bg), false if at(&row.bounds).contains(&mouse) => mix(bg, p.fg, 0.06), false => bg };
                if ground != bg { lenz_gpui::popup::row(window, rx, ry, rw, rh, ground) }
                let ink = p.ink(ground);
                let (tx, ty, tw, th) = o(&row.text);
                let tint = if row.failed { p.readable_on(p.error, ground) } else if row.settled { ink.secondary } else { ink.normal };
                match self.columns {
                    Some([role, name, state]) => {
                        if let Some(heading) = &row.heading { ui.text(window, cx, rx + 8.0 * k, ry, rh, &ui.fit(heading, size, true, role - 14.0 * k), size, true, ink.strong) }
                        ui.text(window, cx, rx + role, ry, rh, row.role, small, false, ink.secondary);
                        ui.text(window, cx, rx + name, ry, rh, &ui.fit(&row.name, size, false, state - name - 10.0 * k), size, false, ink.strong);
                        ui.text(window, cx, tx, ty, th, &ui.fit(&row.says, size, false, tw), size, false, tint);
                    }
                    None => {
                        let end = row.button.as_ref().map_or(rx + rw, |(b, _)| o(b).0);
                        ui.text(window, cx, rx + 8.0 * k, ry + 2.0, lh, &ui.fit(&row.name, size, true, end - rx - 14.0 * k), size, true, ink.strong);
                        ui.text(window, cx, tx, ty, th, &ui.fit(&row.says, small, false, tw), small, false, tint);
                    }
                }
                if let Some((b, button)) = &row.button {
                    let press = if row.on && *button != ToolButton::Cancel { lenz_gpui::ui::Press::Main } else { lenz_gpui::ui::Press::Plain };
                    lenz_gpui::ui::dialog_button(ui, window, cx, p, at(b), button.label(), if self.columns.is_some() { size } else { small }, press);
                }
            }
            if let Some(empty) = self.empty.filter(|_| lh0 > 0.0) { ui.text(window, cx, lx + 8.0 * k, ly, lh, &ui.fit(empty, size, false, lw - 16.0 * k), size, false, ink.secondary) }
            lenz_gpui::popup::scrollbar(window, lx, ly, lw, lh0, self.scroll, p);
            if let Some(d) = &self.detail {
                let (dx, dy, dw, dh) = o(&d.bounds);
                lenz_gpui::popup::field(window, dx, dy, dw, dh, if self.reading { p.accent } else { border }, p.bg);
                let inset = if dh > d.visible as f32 * lh + 8.0 { 10.0 * k } else { 4.0 };
                let ink = p.ink(p.bg);
                window.with_content_mask(Some(gpui::ContentMask { bounds: at(&d.bounds) }), |window| {
                    for (i, line) in d.lines.iter().skip(d.first).take(d.visible).enumerate() {
                        ui.text(window, cx, dx + inset, dy + ((dh - d.visible as f32 * lh) / 2.0).clamp(0.0, 6.0) + i as f32 * lh, lh, line.trim_end(), size, false, if d.first + i == 0 { ink.strong } else { ink.normal });
                    }
                });
                lenz_gpui::popup::scrollbar(window, dx, dy, dw, dh, Scrolled { total: d.lines.len(), first: d.first, visible: d.visible }, p);
            }
        });
    }
}
