//! The Lineage in its tab: how the run goes or the step it is on, with the value's path, then what happens at that step,
//! the code around it, and the indented tree from the asked value (the TUI's stand-in for the GUI's cards) or Replay's
//! steps beside the values so far. What is said, which rows and columns it takes
//! ([`code_core::agent::lineage::panel`]) and what the keys do come from the core; the adapter keeps only scroll.
use super::*;
use super::result::light;
use super::sketch::parts_at;
use code_core::agent::chat::rows::{self, legible, lift, quiet};
use code_core::agent::lineage::panel::{self, Badge};

impl App {
    pub(super) fn draw_lineage(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, p: &Palette) {
        let state = self.session.state();
        if state.lineage().is_none() { self.lineage_seen = None; }
        let Some((view, area)) = state.lineage().zip(self.result_area(geometry)) else { return };
        geometry.lineage = area;
        let buf = frame.buffer_mut();
        let (dim, failed) = (quiet(p, p.sidebar_bg), legible(p, p.error, p.sidebar_bg));
        fill(buf, area, style(p.fg, p.sidebar_bg));
        let inner = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 1);
        let cols = usize::from(inner.width);
        self.result_header(buf, geometry, area, &view.title(), view.controls(self.session.recording(), cols, "Tree"), self.result_keys(), p);

        let plan = view.plan(cols, usize::from(area.height));
        let mut y = inner.y;
        if let Some((status, bad)) = &plan.status {
            let (at, status) = (Rect::new(inner.x, y, inner.width, 1), code_core::chrome::ellipsize(status, cols));
            if plan.live { light(buf, at, &status, p.sidebar_bg, view.wait.since().elapsed(), p); } else { line(buf, at, &status, style(if *bad { failed } else { dim }, p.sidebar_bg)); }
            if let Some((from, crumb)) = &plan.crumb { line(buf, Rect::new(inner.x + *from as u16, y, inner.width - *from as u16, 1), crumb, style(p.fg, p.sidebar_bg)); }
            y += 1;
        }
        if let Some(told) = view.narration(cols, plan.narration) {
            let ground = lift(p);
            let badge = format!(" {} ", told.badge.label());
            line(buf, Rect::new(inner.x, y, (badge.width() as u16).min(inner.width), 1), &badge, style(told.badge.color(p, ground), ground));
            let from = (told.from as u16).min(inner.width);
            line(buf, Rect::new(inner.x + from, y, inner.width - from, 1), &told.name, style(p.fg, p.sidebar_bg).add_modifier(Modifier::BOLD));
            for (n, row) in told.rows.iter().enumerate() {
                let lead = if n == 0 { told.lead as u16 } else { 0 };
                line(buf, Rect::new(inner.x + lead, y + n as u16, inner.width - lead, 1), row, style(p.fg, p.sidebar_bg));
            }
        }
        y += plan.narration as u16;
        // The code around the step, under a row that says where it is.
        if let Some(code) = view.code.as_ref().filter(|_| plan.strip > 0) {
            geometry.lineage_code = Rect::new(area.x, y, area.width, plan.strip as u16 + 1);
            fill(buf, geometry.lineage_code, style(p.fg, p.bg));
            line(buf, Rect::new(inner.x, y, inner.width, 1), &code_core::chrome::ellipsize(&code.place(), cols), style(quiet(p, p.bg), p.bg));
            let shown = code.rows(plan.strip);
            let digits = shown.last().map_or(1, |r| r.0.to_string().len());
            for (n, (number, text, own)) in shown.into_iter().enumerate() {
                let (row, on) = (y + 1 + n as u16, if own { rows::lit(p, p.bg) } else { p.bg });
                fill(buf, Rect::new(area.x, row, area.width, 1), style(p.fg, on));
                let gutter = (digits as u16 + 2).min(inner.width);
                line(buf, Rect::new(inner.x, row, gutter, 1), &format!("{number:>digits$}"), style(if own { legible(p, p.accent, on) } else { quiet(p, on) }, on));
                line(buf, Rect::new(inner.x + gutter, row, inner.width - gutter, 1), text, style(if own { p.fg } else { quiet(p, on) }, on));
            }
            y = geometry.lineage_code.bottom();
        }
        let bottom = area.bottom() - u16::from(!plan.footer.is_empty());
        // The columns: `split` cells for the left one, the last of them the divider.
        let divider = plan.split.map(|wide| inner.x + wide as u16 - 1);
        let steps = divider.map_or(inner, |d| Rect { width: d.saturating_sub(inner.x + 1), ..inner });
        let values = divider.map(|d| Rect { x: d + 2, width: inner.right().saturating_sub(d + 2), ..inner });
        for y in y..bottom { if let Some(x) = divider { line(buf, Rect::new(x, y, 1, 1), "│", style(p.border, p.sidebar_bg)); } }
        if let Some(heads) = plan.heads {
            for (head, column) in heads.iter().zip([Some(steps), values].into_iter().flatten()) {
                line(buf, Rect { y, height: 1, ..column }, &code_core::chrome::ellipsize(head, usize::from(column.width)), style(dim, p.sidebar_bg));
            }
            y += 1;
        }
        let list = Rect::new(area.x, y.min(bottom), divider.map_or(area.width, |d| d - area.x), bottom.saturating_sub(y));
        geometry.lineage_list = list;
        let visible = usize::from(list.height);
        let mut x = inner.x;
        for (text, badge) in &plan.footer {
            let width = inner.right().saturating_sub(x);
            let text = code_core::chrome::ellipsize(text, usize::from(width));
            let fg = if *badge == Some(Badge::Claimed) { Badge::Claimed.color(p, p.sidebar_bg) } else { dim };
            line(buf, Rect::new(x, bottom, width, 1), &text, style(fg, p.sidebar_bg));
            x = (x + text.width() as u16 + 3).min(inner.right());
        }

        if view.graph.is_none() {
            for (n, (text, bad)) in plan.notes.iter().skip(plan.notes.len().saturating_sub(visible)).enumerate() {
                line(buf, Rect::new(inner.x, list.y + n as u16, inner.width, 1), text, style(if *bad { failed } else { dim }, p.sidebar_bg));
            }
            self.lineage_scroll = 0;
            return;
        }
        // Follow the selection when it changed (a click, a key, a menu's Next), else keep the user's scroll.
        let steps_rows = view.rows();
        let selected = view.selected_row(&steps_rows);
        let list_rows = view.list(&steps_rows, usize::from(steps.width));
        let seen = (view.request, view.selected, view.view);
        if self.lineage_seen != Some(seen) {
            self.lineage_seen = Some(seen);
            let own = |(i, _): &(usize, Vec<(String, code_core::agent::sketch::Part)>)| Some(*i) == selected;
            if let Some(at) = list_rows.iter().position(own) { self.lineage_scroll = panel::reveal(self.lineage_scroll, at..at + list_rows.iter().filter(|r| own(r)).count(), visible); }
        }
        geometry.lineage_count = list_rows.len();
        self.lineage_scroll = self.lineage_scroll.min(list_rows.len().saturating_sub(visible));
        for (n, (i, parts)) in list_rows.into_iter().skip(self.lineage_scroll).take(visible).enumerate() {
            let Some(step) = steps_rows.get(i) else { continue };
            let at = Rect { y: list.y + n as u16, height: 1, ..list };
            let bg = if selected != Some(i) { p.sidebar_bg } else if self.result_keys() { p.selected_bg } else { p.fold_bg };
            fill(buf, at, style(p.fg, bg));
            parts_at(buf, Rect { y: at.y, height: 1, ..steps }, parts, view.recedes(step), bg, p);
            geometry.lineage_rows.push((at, step.node));
        }
        let Some((values, d)) = values.zip(divider) else { return };
        let ledger: Vec<_> = view.ledger().into_iter().flat_map(|e| panel::spread(e.parts(), usize::from(values.width)).into_iter().map(move |parts| (e.node, e.current, parts))).collect();
        let first = ledger.iter().position(|e| e.1).map_or(0, |at| panel::reveal(0, at..at + ledger.iter().filter(|e| e.1).count(), visible));
        for (n, (node, current, parts)) in ledger.into_iter().skip(first).take(visible).enumerate() {
            let y = list.y + n as u16;
            let bg = if current { lift(p) } else { p.sidebar_bg };
            let rect = Rect::new(d + 1, y, area.right() - d - 1, 1);
            fill(buf, rect, style(p.fg, bg));
            parts_at(buf, Rect { y, height: 1, ..values }, parts, false, bg, p);
            geometry.lineage_values.push((rect, node));
        }
    }
}
