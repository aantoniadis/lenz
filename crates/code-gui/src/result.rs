//! The tab a Lineage or a Sketch shows in: where it is, its keys, its presses and its wheel. What it shows is laid out
//! and painted in [`super::lineage`] and [`super::sketch`]; what the keys do comes from the core.
use super::*;
use super::sketch::{rect, PAD};
use code_core::agent::sketch::{ChipState, SketchView};
use code_core::session::{LineageCommand, SketchCommand};

/// A result's controls: where each one is, its command, its label and whether it runs now.
pub(super) type Buttons = Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>;

impl ReaderView {
    /// The place of the open Lineage or Sketch: the text of the pane that shows its tab. None behind another tab, or
    /// in a pane too short for its title and a row.
    pub(super) fn result_bounds(&self) -> Option<Bounds<Pixels>> {
        let pane = self.session.state().result_pane()?;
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

    /// Brings the open Lineage or Sketch to the front with the keys, or the last closed one the chat has a card of.
    pub(super) fn show_result(&mut self, cx: &mut Context<Self>) {
        let state = self.session.state();
        if state.lineage().is_none() && state.sketch().is_none() {
            if let Some((kind, view)) = state.chat_closed() { self.open_card(kind, view, cx); }
            return;
        }
        self.dispatch(Command::ShowResult, cx);
        self.leave_panels(cx);
    }

    /// The header's controls in `bounds`, from the right, as many as fit beside some of the title, and the columns left
    /// for the title.
    pub(super) fn result_controls(&self, bounds: Bounds<Pixels>, controls: Vec<(CommandId, &'static str)>) -> (Buttons, usize) {
        let char_w = self.char_w;
        let left = f32::from(bounds.left()) + PAD;
        let mut right = f32::from(bounds.right()) - PAD + char_w;
        let mut buttons = Vec::new();
        for (id, label) in controls {
            let width = (lenz_content::wrap::width(label) + 2) as f32 * char_w;
            if right - width < left + 12.0 * char_w { break; }
            right -= width;
            buttons.push((rect(right, f32::from(bounds.top()), width, line_h()), id, label, self.session.disabled(id).is_none()));
        }
        (buttons, ((right - left) / char_w).max(0.0) as usize)
    }

    /// A key while the result has them; `false` passes it on to the editor's.
    pub(super) fn result_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.result_keys() { return false; }
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        let plain = !(key.control || key.command || key.alt);
        let command = if let Some(l) = self.lineage_layout() {
            // The cards scroll a page without a step of their own.
            if plain && !l.cards.is_empty() && matches!(name.as_str(), "pageup" | "pagedown") {
                let page = l.visible.saturating_sub(2).max(1);
                self.lineage_scroll = if name == "pageup" { l.start.saturating_sub(page) } else { (l.start + page).min(l.count.saturating_sub(l.visible)) };
                cx.notify();
                return true;
            }
            self.session.lineage_key(&key, l.visible.max(1), !l.cards.is_empty())
        } else {
            self.sketch_layout().and_then(|l| self.session.sketch_key(&key, l.visible))
        };
        let Some(command) = command else { return false };
        self.dispatch(command, cx);
        true
    }

    /// A press in the result: a control, a chip or the code above the steps runs, a step or a line is selected, and a
    /// second press on it opens its code. `false` outside it.
    pub(super) fn result_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let at = ev.position;
        if !self.result_bounds().is_some_and(|b| b.contains(&at)) { return false; }
        if let Some(pane) = self.session.state().result_pane().filter(|pane| *pane != self.session.state().focused_pane()) { self.dispatch(Command::FocusPane(pane), cx); }
        let again = ev.click_count == 2;
        if let Some(l) = self.lineage_layout() {
            if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) { self.run(*id, window, cx); }
            else if l.strip.as_ref().is_some_and(|s| s.bounds.contains(&at)) { self.run(CommandId::OpenResultCode, window, cx); }
            else if let Some(node) = l.node_at(at) {
                self.dispatch(Command::Lineage(LineageCommand::Select(node)), cx);
                if again { self.dispatch(Command::OpenResultCode, cx); }
            }
        } else if let Some(l) = self.sketch_layout() {
            if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) { self.run(*id, window, cx); }
            else if let Some((_, chip, _)) = l.chips.iter().find(|(b, ..)| b.contains(&at)) { self.dispatch(Command::Sketch(SketchCommand::Pick(chip.pick)), cx); }
            else if let Some((index, right)) = l.row_at(at) {
                let command = self.session.state().sketch().and_then(|v| v.select_row(&v.list(), index, right));
                if let Some(command) = command { self.dispatch(Command::Sketch(command), cx); }
                if again { self.dispatch(Command::OpenResultCode, cx); }
            }
        }
        cx.notify();
        true
    }

    /// The pointer over the result: the control under it is raised.
    pub(super) fn result_move(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let over = self.modal.is_none() && self.result_bounds().is_some_and(|b| b.contains(&at));
        let hover = if !over { None } else {
            self.lineage_layout().and_then(|l| l.control_at(at)).or_else(|| self.sketch_layout().and_then(|l| {
                l.buttons.iter().filter(|b| b.3).map(|b| b.0).chain(l.chips.iter().filter(|c| c.1.state != ChipState::Off).map(|c| c.0)).find(|b| b.contains(&at))
            }))
        };
        if hover != self.agent_hover { self.agent_hover = hover; cx.notify(); }
    }

    /// The wheel over the result scrolls the column under it, within its rows. `false` outside it.
    pub(super) fn result_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        if !self.result_bounds().is_some_and(|b| b.contains(&ev.position)) { return false; }
        let lines = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => -p.y * 3.0 };
        // A touchpad's small steps add up to a row.
        let mut left = self.agent_wheel;
        let mut moved = |scroll: usize, by: f32, count: usize, visible: usize| {
            let whole = (left + by).trunc();
            left += by - whole;
            (scroll as f32 + whole).clamp(0.0, count.saturating_sub(visible) as f32) as usize
        };
        if let Some(l) = self.lineage_layout() {
            self.lineage_scroll = moved(self.lineage_scroll, if l.cards.is_empty() { lines } else { 2.0 * lines }, l.count, l.visible);
        } else if let Some(l) = self.sketch_layout() {
            let length = self.session.state().sketch().map_or(0, SketchView::original_len);
            if l.original.is_some_and(|b| b.contains(&ev.position)) { self.sketch_lines = moved(self.sketch_lines, lines, length, l.visible); }
            else { self.sketch_scroll = moved(self.sketch_scroll, lines, l.count, l.visible); }
        }
        self.agent_wheel = left;
        cx.notify();
        true
    }
}
