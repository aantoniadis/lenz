//! The Lineage panel at the bottom: how the run goes or the step it is on, with the value's path, then what happens at
//! that step, then the indented tree from the asked value (the TUI's stand-in for the GUI's diagram) or Replay's steps
//! beside the values so far. What is said, which rows and columns it takes ([`code_core::agent::lineage::panel`]) and
//! what the keys do come from the core; the adapter keeps only scroll and focus.
use super::*;
use super::sketch::parts_at;
use code_core::agent::chat::rows::{legible, lift, quiet};
use code_core::agent::lineage::panel::{self, Badge};
use code_core::session::LineageCommand;
use crate::app::{core_key, key_press};
use crossterm::event::{KeyCode, KeyEvent, MouseButton, MouseEvent, MouseEventKind};

impl App {
    /// A key while the Lineage panel has focus. `false` passes it on: it leaves the panel.
    pub(crate) fn lineage_key(&mut self, key: KeyEvent) -> bool {
        if key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::FindAction)
            || matches!(key.code, KeyCode::Tab | KeyCode::BackTab | KeyCode::F(10))
        {
            self.lineage_focus = false;
            return false;
        }
        let page = usize::from(self.layout.lineage_list.height).max(1);
        if let Some(Some(command)) = core_key(key, |press| self.session.lineage_key(press, page)) { self.dispatch(command); }
        true
    }

    /// A pointer event over the Lineage panel: a control runs, a row or a value's step is selected, the wheel scrolls.
    pub(crate) fn lineage_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        let list = self.layout.lineage_list;
        let Some(view) = self.session.state().lineage() else { return };
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let row = self.lineage_scroll + usize::from(event.row.saturating_sub(list.y));
                let value = self.layout.lineage_values.iter().find(|(rect, _)| rect.contains(point)).map(|(_, node)| *node);
                let node = value.or_else(|| view.rows().get(row).filter(|_| list.contains(point)).map(|r| r.node));
                self.focus_agent_panel();
                if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(point)) { return self.run(*id); }
                if let Some(node) = node { self.dispatch(Command::Lineage(LineageCommand::Select(node))); }
            }
            MouseEventKind::ScrollUp => self.lineage_scroll = self.lineage_scroll.saturating_sub(3),
            MouseEventKind::ScrollDown => self.lineage_scroll = (self.lineage_scroll + 3).min(view.rows().len().saturating_sub(usize::from(list.height))),
            _ => {}
        }
    }

    pub(super) fn draw_lineage(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, body: &mut Rect, p: &Palette) {
        let state = self.session.state();
        let height = panel::height(usize::from(body.height)) as u16;
        geometry.agent_room = height > 0 && body.width > 2;
        // Not on screen: the keys go back to the text, never to a panel nobody sees.
        let Some(view) = state.lineage().filter(|_| height > 0 && body.width > 2) else {
            self.lineage_focus = false;
            if state.lineage().is_none() { self.lineage_seen = None; }
            return;
        };
        let area = Rect::new(body.x, body.bottom().saturating_sub(height), body.width, height);
        body.height = body.height.saturating_sub(height);
        geometry.lineage = area;
        let buf = frame.buffer_mut();
        let (dim, failed) = (quiet(p, p.sidebar_bg), legible(p, p.error, p.sidebar_bg));
        fill(buf, area, style(p.fg, p.sidebar_bg));
        let inner = Rect::new(area.x + 1, area.y + 1, area.width - 2, area.height - 1);
        let cols = usize::from(inner.width);
        self.panel_header(buf, geometry, area, &view.title(), view.controls(self.session.recording(), cols, "Tree"), self.lineage_focus, p);

        let plan = view.plan(cols, usize::from(height));
        let mut y = inner.y;
        if let Some((status, bad)) = &plan.status {
            line(buf, Rect::new(inner.x, y, inner.width, 1), &code_core::chrome::ellipsize(status, cols), style(if *bad { failed } else { dim }, p.sidebar_bg));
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
        let rows = view.rows();
        let selected = view.selected_row(&rows);
        let seen = (view.request, view.selected, view.view);
        if self.lineage_seen != Some(seen) {
            self.lineage_seen = Some(seen);
            if let Some(at) = selected { self.lineage_scroll = panel::reveal(self.lineage_scroll, at..at + 1, visible); }
        }
        self.lineage_scroll = self.lineage_scroll.min(rows.len().saturating_sub(visible));
        for (n, (i, row)) in rows.iter().enumerate().skip(self.lineage_scroll).take(visible).enumerate() {
            let y = list.y + n as u16;
            let bg = if selected != Some(i) { p.sidebar_bg } else if self.lineage_focus { p.selected_bg } else { p.fold_bg };
            fill(buf, Rect { y, height: 1, ..list }, style(p.fg, bg));
            parts_at(buf, Rect { y, height: 1, ..steps }, view.row_parts(row, i, usize::from(steps.width)), view.recedes(row), bg, p);
        }
        let Some((values, d)) = values.zip(divider) else { return };
        let ledger = view.ledger();
        let first = ledger.iter().position(|e| e.current).map_or(0, |at| panel::reveal(0, at..at + 1, visible));
        for (n, entry) in ledger.iter().skip(first).take(visible).enumerate() {
            let y = list.y + n as u16;
            let bg = if entry.current { lift(p) } else { p.sidebar_bg };
            let rect = Rect::new(d + 1, y, area.right() - d - 1, 1);
            fill(buf, rect, style(p.fg, bg));
            parts_at(buf, Rect { y, height: 1, ..values }, entry.parts(), false, bg, p);
            geometry.lineage_values.push((rect, entry.node));
        }
    }
}
