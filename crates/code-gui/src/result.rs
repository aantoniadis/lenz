//! The tabs a canvas or a Sketch shows in: where they are, their keys, their presses and their wheel. What they show is laid
//! out and painted in [`super::canvas`]; what the keys do comes from the core.
use super::*;

impl ReaderView {
    /// Whether a canvas or a Sketch is at `at`.
    pub(super) fn result_at(&self, at: gpui::Point<Pixels>) -> bool { self.canvas_at(at) }

    /// The place of a result in `pane`: that of its text. None in a pane too short for a title and a row.
    pub(super) fn pane_bounds(&self, pane: u8) -> Option<Bounds<Pixels>> {
        let mut bounds = self.panes.iter().find(|g| g.pane == pane && g.rows >= 2)?.text;
        // The part of a line under the last pane's rows is its own, not a band of another ground.
        let rest = px(self.panel_top.min(self.body_bottom())) - bounds.bottom();
        if rest > px(0.0) && rest < px(line_h()) { bounds.size.height += rest; }
        Some(bounds)
    }

    /// Whether the keys are the result's: its tab is the active one, and no panel, field or terminal has them.
    pub(super) fn result_keys(&self) -> bool {
        self.session.state().result_active() && self.modal.is_none() && !self.panel_focus() && !self.tree_focus && !self.results_focus
            && self.find_focus.is_none() && self.crumb_focus.is_none() && !self.session.state().terminal().focused()
    }

    /// Takes the keys from every panel, field and the terminal, for the active tab.
    pub(super) fn leave_panels(&mut self, cx: &mut Context<Self>) {
        self.blur_terminal(cx);
        self.tree_focus = false; self.results_focus = false; self.log_focus = false; self.chat_focus = false;
        self.find_focus = None; self.crumb_focus = None;
        cx.notify();
    }

    /// Brings the canvas or Sketch used last to the front with the keys, or opens the last closed one; from a canvas, the
    /// chat's next one.
    pub(super) fn show_result(&mut self, cx: &mut Context<Self>) {
        self.dispatch(Command::ShowResult { next: self.result_keys() }, cx);
        self.leave_panels(cx);
    }

    /// A key while the result has them; `false` passes it on to the editor's.
    pub(super) fn result_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.result_keys() { return false; }
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        let plain = !(key.control || key.command || key.alt);
        // A canvas scrolls a page without a step.
        if plain && self.canvas_page(&name, cx) { return true; }
        let command = self.session.canvas_key(&key).or_else(|| {
            let page = self.canvas_layouts(cx).into_iter().find(|l| l.focused)?.sketch?.board.page();
            self.session.sketch_key(&key, page)
        });
        let Some(command) = command else { return false };
        self.dispatch(command, cx);
        true
    }

    /// A press in a result. `false` outside it.
    pub(super) fn result_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool { self.canvas_down(ev, window, cx) }

    /// The pointer over the result: the control under it is raised.
    pub(super) fn result_move(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let hover = if self.modal.is_some() { None } else { self.canvas_hover(at, cx).or_else(|| self.walk_hover(at)) };
        if hover != self.agent_hover { self.agent_hover = hover; cx.notify(); }
    }

    /// The wheel over the result scrolls what is under it. `false` outside it.
    pub(super) fn result_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool { self.canvas_wheel(ev, cx) }
}
