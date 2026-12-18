//! The Lineage panel at the bottom: the question and its controls, how the run is going, the breadcrumb, and the
//! indented tree from the asked value (the TUI's stand-in for the GUI's diagram) or Replay's steps in order.
use super::*;
use code_core::agent::lineage::{self, LineageView, Support, View};
use code_core::session::LineageCommand;
use crate::app::key_press;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

/// The panel's rows above its list: the header, the status line and the breadcrumb.
const HEAD: u16 = 3;

/// A list row's text: indentation and the edge into it (solid when the language server confirms it, dashed when
/// only the Agent says so), or Replay's step number, then the step's summary.
pub(crate) fn row_text(view: &LineageView, row: &lineage::Row, index: usize) -> String {
    let lead = if view.view == View::Replay {
        let current = view.current().map(|(n, _)| n) == Some(row.node);
        format!("{}{:>2}. ", if current { "▶ " } else { "  " }, index + 1)
    } else {
        let indent = "  ".repeat(row.depth.saturating_sub(1));
        match row.edge {
            None => String::new(),
            Some((kind, Support::Verified)) => format!("{indent}└─ {} · ", lineage::edge_label(kind)),
            Some((kind, Support::Claimed)) => format!("{indent}└┄ {} · ", lineage::edge_label(kind)),
        }
    };
    let text = view.describe(row.node).unwrap_or_default();
    let repeat = if row.repeat { "  (shown above)" } else { "" };
    format!("{lead}{text}{repeat}")
}

impl App {
    /// Rows the list shows at once, as last drawn.
    fn lineage_page(&self) -> usize { (self.layout.lineage_list.height as usize).max(1) }

    /// Selects the list's row `index` (clamped), which opens its code.
    fn lineage_select(&mut self, index: impl FnOnce(usize, usize) -> usize) {
        let Some(view) = self.session.state().lineage() else { return };
        let rows = view.rows();
        if rows.is_empty() { return; }
        let at = view.selected_row(&rows).unwrap_or(0);
        let to = index(at, rows.len()).min(rows.len() - 1);
        if let Some(row) = rows.get(to) { self.dispatch(Command::Lineage(LineageCommand::Select(row.node))); }
    }

    /// A key while the Lineage list has focus. `false` passes it on: it leaves the panel.
    pub(crate) fn lineage_key(&mut self, key: KeyEvent) -> bool {
        if key_press(key).and_then(|press| self.session.key_command(&press)) == Some(CommandId::FindAction) {
            self.lineage_focus = false;
            return false;
        }
        let page = self.lineage_page();
        let replay = self.session.state().lineage().is_some_and(|v| v.view == View::Replay);
        match key.code {
            KeyCode::Esc => self.run(CommandId::CloseLineage),
            KeyCode::Up => self.lineage_select(|at, _| at.saturating_sub(1)),
            KeyCode::Down => self.lineage_select(|at, _| at + 1),
            KeyCode::PageUp => self.lineage_select(|at, _| at.saturating_sub(page)),
            KeyCode::PageDown => self.lineage_select(|at, _| at + page),
            KeyCode::Home => self.lineage_select(|_, _| 0),
            KeyCode::End => self.lineage_select(|_, len| len - 1),
            KeyCode::Enter => self.lineage_select(|at, _| at),
            KeyCode::Left if replay => self.run(CommandId::LineageBack),
            KeyCode::Right if replay => self.run(CommandId::LineageNext),
            KeyCode::Char('r') if key.modifiers.difference(KeyModifiers::SHIFT).is_empty() => self.run(CommandId::LineageReplay),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::F(10) => {
                self.lineage_focus = false;
                return false;
            }
            _ => {}
        }
        true
    }

    /// A pointer event over the Lineage panel: a control runs, a row is selected, the wheel scrolls.
    pub(crate) fn lineage_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        let list = self.layout.lineage_list;
        let rows = self.session.state().lineage().map_or(0, |v| v.rows().len());
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.lineage_focus = true;
                self.log_focus = false;
                if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
                if let Some((id, _)) = self.layout.controls.iter().find(|(_, rect)| rect.contains(point)) { return self.run(*id); }
                if list.contains(point) {
                    let index = self.lineage_scroll + usize::from(event.row - list.y);
                    if index < rows { self.lineage_select(|_, _| index); }
                }
            }
            MouseEventKind::ScrollUp => self.lineage_scroll = self.lineage_scroll.saturating_sub(3),
            MouseEventKind::ScrollDown => self.lineage_scroll = (self.lineage_scroll + 3).min(rows.saturating_sub(list.height as usize)),
            _ => {}
        }
    }

    pub(super) fn draw_lineage(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, body: &mut Rect, p: &Palette) {
        let Some(view) = self.session.state().lineage() else {
            self.lineage_focus = false;
            self.lineage_seen = None;
            return;
        };
        let height = (body.height * 2 / 5).min(14);
        let area = Rect::new(body.x, body.bottom().saturating_sub(height), body.width, height);
        body.height = body.height.saturating_sub(height);
        geometry.lineage = area;
        if area.is_empty() { return; }
        let buf = frame.buffer_mut();
        fill(buf, area, style(p.fg, p.sidebar_bg));
        // The header: the question, then the controls from the right, as many as fit.
        let mut controls: Vec<(CommandId, &str)> = vec![(CommandId::CloseLineage, "Close")];
        if view.status.running() { controls.push((CommandId::CancelLineage, "Cancel")); }
        // Recording: Record on a shown Lineage, Stop while one is under way, and the selected step's hits.
        if self.session.recording() { controls.push((CommandId::CancelRecording, "Stop")); }
        else if view.graph.is_some() && !view.status.running() { controls.push((CommandId::RecordValues, "Record")); }
        if view.selected.and_then(|n| view.recorded(n)).is_some_and(|r| r.hits.len() > 1) {
            controls.extend([(CommandId::RecordingNextHit, "hit›"), (CommandId::RecordingPreviousHit, "‹hit")]);
        }
        if view.graph.is_some() {
            controls.push((CommandId::LineageReplay, if view.view == View::Replay { "Tree" } else { "Replay" }));
            if view.view == View::Replay {
                controls.extend([(CommandId::LineageLast, ">|"), (CommandId::LineageNext, ">"), (CommandId::LineageBack, "<"), (CommandId::LineageFirst, "|<")]);
            }
        }
        let mut x = area.right();
        for (id, label) in controls {
            let width = label.chars().count() as u16 + 2;
            if x.saturating_sub(area.x) < width + 8 { break; }
            x -= width;
            let rect = Rect::new(x, area.y, width, 1);
            let fg = if self.session.disabled(id).is_some() { p.dim } else { p.accent };
            line(buf, rect, &format!(" {label} "), style(fg, p.header_bg));
            geometry.controls.push((id, rect));
        }
        let focus = if self.lineage_focus { p.accent } else { p.fg };
        line(buf, Rect::new(area.x, area.y, x - area.x, 1), &format!(" {}", view.title()), style(focus, p.header_bg));
        // The status line, then the breadcrumb.
        if area.height > 1 {
            let status = view.status_line();
            let fg = if matches!(view.status, code_core::agent::lineage::Status::Failed(_)) { p.error } else { p.dim };
            line(buf, Rect::new(area.x + 1, area.y + 1, area.width.saturating_sub(2), 1), &status, style(fg, p.sidebar_bg));
        }
        if area.height > 2 && let Some(crumb) = view.breadcrumb() {
            line(buf, Rect::new(area.x + 1, area.y + 2, area.width.saturating_sub(2), 1), &crumb, style(p.fg, p.sidebar_bg));
        }
        let list = Rect::new(area.x, area.y.saturating_add(HEAD).min(area.bottom()), area.width, area.height.saturating_sub(HEAD));
        geometry.lineage_list = list;
        let rows = view.rows();
        let visible = list.height as usize;
        if rows.is_empty() {
            // No graph yet: the run's latest progress lines and how it ended.
            let lines: Vec<&str> = view.log.iter().map(String::as_str).chain(view.report.as_deref()).collect();
            for (i, text) in lines.iter().skip(lines.len().saturating_sub(visible)).enumerate() {
                line(buf, Rect::new(list.x + 1, list.y + i as u16, list.width.saturating_sub(2), 1), text, style(p.dim, p.sidebar_bg));
            }
            self.lineage_scroll = 0;
            return;
        }
        // Follow the selection when it changed (a click, a key, a menu's Next), else keep the user's scroll.
        let selected = view.selected_row(&rows);
        let seen = (view.request, view.selected, view.view);
        let maximum = rows.len().saturating_sub(visible);
        if self.lineage_seen != Some(seen) {
            self.lineage_seen = Some(seen);
            if let Some(at) = selected {
                if at < self.lineage_scroll { self.lineage_scroll = at; }
                if visible > 0 && at >= self.lineage_scroll + visible { self.lineage_scroll = at + 1 - visible; }
            }
        }
        self.lineage_scroll = self.lineage_scroll.min(maximum);
        let current = view.current().map(|(n, _)| n);
        for (i, row) in rows.iter().enumerate().skip(self.lineage_scroll).take(visible) {
            let y = list.y + (i - self.lineage_scroll) as u16;
            let rect = Rect::new(list.x, y, list.width, 1);
            let chosen = selected == Some(i);
            let ahead = view.view == View::Replay && current.is_some_and(|c| view.graph.as_ref().is_some_and(|g| {
                let at = |n| g.steps.iter().position(|&s| s == n);
                at(row.node) > at(c)
            }));
            let fg = if view.stale(row.node) || ahead || row.repeat { p.dim } else { p.fg };
            let bg = if chosen { if self.lineage_focus { p.selected_bg } else { p.fold_bg } } else { p.sidebar_bg };
            fill(buf, rect, style(fg, bg));
            line(buf, Rect::new(list.x + 1, y, list.width.saturating_sub(2), 1), &row_text(view, row, i), style(fg, bg));
        }
    }
}
