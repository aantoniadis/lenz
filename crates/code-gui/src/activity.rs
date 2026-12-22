use super::*;
use gpui::{point, size};

pub(super) struct ActivityLayout {
    pub bounds: Bounds<Pixels>,
    pub header: f32,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str)>,
    pub rows: std::sync::Arc<Vec<String>>,
    pub start: usize,
    pub visible: usize,
}
impl ReaderView {
    /// The Activity Log's height, above the status bar.
    pub(super) fn activity_height(&self) -> f32 {
        if !self.session.state().activity_log_shown() { return 0.0; }
        let available = (self.height - self.status_h() - self.body_y()).max(0.0);
        let rows = ((available / 3.0 - tabs_h()) / line_h()).floor().min(8.0).max(if available >= tabs_h() + 2.0 * line_h() { 1.0 } else { 0.0 });
        if rows > 0.0 { tabs_h() + rows * line_h() } else { 0.0 }
    }
    pub(super) fn activity_layout(&mut self) -> Option<ActivityLayout> {
        let height = self.activity_height();
        if height == 0.0 { return None; }
        let top = self.height - self.status_h() - height;
        let bounds = Bounds { origin: point(px(0.0), px(top)), size: size(px(self.width), px(height)) };
        let buttons = self.heading_buttons(0.0, self.width, top, vec![(CommandId::CopyActivityLog, self.copy_label("Copy")), (CommandId::ClearActivityLog, "Clear"), (CommandId::ToggleActivityLog, "Hide")]);
        let rows = self.session.state().activity_log_rows(self.columns(self.width - 2.0 * ui_scale(12.0)));
        let visible = ((height - tabs_h()) / line_h() + 0.01).max(0.0) as usize;
        let maximum = rows.len().saturating_sub(visible);
        self.log_scroll = self.log_scroll.min(maximum);
        Some(ActivityLayout { bounds, header: tabs_h(), buttons, rows, start: maximum - self.log_scroll, visible })
    }
    pub(super) fn activity_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.log_focus || !self.session.state().activity_log_shown() { return false; }
        if self.key_command(ev) == Some(CommandId::FindAction) { self.log_focus = false; return false; }
        let l = self.activity_layout();
        let page = l.as_ref().map_or(1, |l| l.visible.max(1));
        let maximum = l.as_ref().map_or(0, |l| l.rows.len().saturating_sub(l.visible));
        match ev.keystroke.key.as_str() {
            "escape" => self.run(CommandId::ToggleActivityLog, window, cx),
            "c" if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform => self.run(CommandId::CopyActivityLog, window, cx),
            "up" => self.log_scroll = self.log_scroll.saturating_add(1).min(maximum),
            "pageup" => self.log_scroll = self.log_scroll.saturating_add(page).min(maximum),
            "down" => self.log_scroll = self.log_scroll.saturating_sub(1),
            "pagedown" => self.log_scroll = self.log_scroll.saturating_sub(page),
            "home" => self.log_scroll = maximum,
            "end" => self.log_scroll = 0,
            "tab" | "f10" => { self.log_focus = false; return false; }
            _ => {}
        }
        cx.notify();
        true
    }
}
