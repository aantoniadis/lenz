//! The Lineage pane above the Activity Log: the question and its controls, how the run is going, the breadcrumb, then
//! the diagram (boxes in columns from origin to target, Verified edges solid and Claimed ones dashed) or, in Replay
//! and in windows too narrow for the diagram, the list the TUI shows. Clicks, keys and the wheel go through the core's
//! Lineage commands; the pane keeps only its scroll and focus.
use super::*;
#[cfg(feature = "ai")]
use code_core::agent::lineage::{self as shared, LineageView, Status, Support, View};
#[cfg(feature = "ai")]
use code_core::session::LineageCommand;
use gpui::{point, size, PathBuilder};

/// The rows above the pane's body: the header, the status line and the breadcrumb.
#[cfg(feature = "ai")]
const HEAD: f32 = 3.0;
/// A diagram box's width and the gap between columns, in characters.
#[cfg(feature = "ai")]
const BOX_CHARS: f32 = 26.0;
#[cfg(feature = "ai")]
const GAP_CHARS: f32 = 5.0;
/// The narrowest box the diagram draws, in characters; narrower windows show the list.
#[cfg(feature = "ai")]
const MIN_BOX_CHARS: f32 = 10.0;

/// A diagram box: its node, bounds (relative to the window), text lines and whether it is selected or stale.
#[cfg_attr(not(feature = "ai"), allow(dead_code))]
pub(super) struct NodeBox {
    pub node: usize,
    pub bounds: Bounds<Pixels>,
    pub label: String,
    pub value: String,
    pub selected: bool,
    pub stale: bool,
}

/// An edge between two boxes: its ends and whether the language server confirms it (solid) or only the Agent says
/// so (dashed).
#[cfg_attr(not(feature = "ai"), allow(dead_code))]
pub(super) struct Wire {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub verified: bool,
}

/// What the pane shows and where, computed before painting and for hit-testing.
#[cfg_attr(not(feature = "ai"), allow(dead_code))]
pub(super) struct LineageLayout {
    pub bounds: Bounds<Pixels>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>,
    pub title: String,
    pub status: String,
    pub failed: bool,
    pub crumb: Option<String>,
    /// The pane's body below its head rows.
    pub body: Bounds<Pixels>,
    /// The list's shown rows: node, text, selected, dim.
    pub rows: Vec<(usize, String, bool, bool)>,
    /// The list's first shown row and its length, for the wheel.
    pub start: usize,
    pub count: usize,
    pub visible: usize,
    pub boxes: Vec<NodeBox>,
    pub wires: Vec<Wire>,
    /// The run's latest lines while there is no graph.
    pub log: Vec<String>,
    pub focused: bool,
}

impl ReaderView {
    /// The pane's height: none without a Lineage or in a window too short for it.
    pub(super) fn lineage_height(&self) -> f32 {
        #[cfg(feature = "ai")]
        if self.session.state().lineage().is_some() {
            let available = (self.height - self.status_h() - toolbar_h() - line_h() - self.log_height()).max(0.0);
            if available < 6.0 * line_h() { return 0.0; }
            return (available * 2.0 / 5.0 / line_h()).floor().clamp(HEAD + 1.0, 16.0) * line_h();
        }
        0.0
    }

    #[cfg(not(feature = "ai"))]
    pub(super) fn lineage_layout(&mut self) -> Option<LineageLayout> { None }

    #[cfg(feature = "ai")]
    pub(super) fn lineage_layout(&mut self) -> Option<LineageLayout> {
        let height = self.lineage_height();
        let state = self.session.state();
        let Some(view) = state.lineage() else {
            self.lineage_focus = false;
            self.lineage_seen = None;
            return None;
        };
        if height == 0.0 { return None; }
        let top = self.height - self.status_h() - self.log_height() - height;
        let bounds = Bounds { origin: point(px(0.0), px(top)), size: size(px(self.width), px(height)) };
        // The header's controls from the right, as many as fit beside some of the title.
        let mut controls: Vec<(CommandId, &'static str)> = vec![(CommandId::CloseLineage, "Close")];
        if view.status.running() { controls.push((CommandId::CancelLineage, "Cancel")); }
        // Recording: Record on a shown Lineage, Stop while one is under way, and the selected step's hits.
        if self.session.recording() { controls.push((CommandId::CancelRecording, "Stop Recording")); }
        else if view.graph.is_some() && !view.status.running() { controls.push((CommandId::RecordValues, "Record")); }
        if view.selected.and_then(|n| view.recorded(n)).is_some_and(|r| r.hits.len() > 1) {
            controls.extend([(CommandId::RecordingNextHit, "Hit ›"), (CommandId::RecordingPreviousHit, "‹ Hit")]);
        }
        if view.graph.is_some() {
            controls.push((CommandId::LineageReplay, if view.view == View::Replay { "Diagram" } else { "Replay" }));
            if view.view == View::Replay {
                controls.extend([(CommandId::LineageLast, "Last"), (CommandId::LineageNext, "Next"), (CommandId::LineageBack, "Back"), (CommandId::LineageFirst, "First")]);
            }
        }
        let mut right = self.width;
        let mut buttons = Vec::new();
        for (id, label) in controls {
            let width = (label.len() + 2) as f32 * self.char_w;
            if right - width < 12.0 * self.char_w { break; }
            right -= width;
            buttons.push((Bounds { origin: point(px(right), px(top)), size: size(px(width), px(line_h())) }, id, label, self.session.disabled(id).is_none()));
        }
        let title = code_core::chrome::ellipsize(&view.title(), ((right - 8.0) / self.char_w).max(0.0) as usize);
        let body = Bounds { origin: point(px(0.0), px(top + HEAD * line_h())), size: size(px(self.width), px((height - HEAD * line_h()).max(0.0))) };
        let mut layout = LineageLayout { bounds, buttons, title, status: view.status_line(), failed: matches!(view.status, Status::Failed(_)), crumb: view.breadcrumb(),
            body, rows: Vec::new(), start: 0, count: 0, visible: 0, boxes: Vec::new(), wires: Vec::new(), log: Vec::new(), focused: self.lineage_focus };
        if view.graph.is_none() {
            let lines = (f32::from(body.size.height) / line_h()) as usize;
            let log: Vec<String> = view.log.iter().chain(view.report.as_ref()).cloned().collect();
            layout.log = log.iter().skip(log.len().saturating_sub(lines)).cloned().collect();
            self.lineage_scroll = 0;
            return Some(layout);
        }
        let seen = (view.request, view.selected, view.view == View::Replay);
        let follow = self.lineage_seen != Some(seen);
        self.lineage_seen = Some(seen);
        if view.view == View::Diagram && diagram(self.char_w, &mut self.lineage_scroll, view, &mut layout, follow) { return Some(layout); }
        // The list: Replay's steps, or the tree where the diagram does not fit.
        let rows = view.rows();
        let visible = ((f32::from(body.size.height) / line_h()) as usize).max(1);
        let selected = view.selected_row(&rows);
        if follow && let Some(at) = selected {
            if at < self.lineage_scroll { self.lineage_scroll = at; }
            if at >= self.lineage_scroll + visible { self.lineage_scroll = at + 1 - visible; }
        }
        self.lineage_scroll = self.lineage_scroll.min(rows.len().saturating_sub(visible));
        let current = view.current().map(|(n, _)| n);
        let order = |n: usize| view.graph.as_ref().and_then(|g| g.steps.iter().position(|&s| s == n));
        layout.rows = rows.iter().enumerate().skip(self.lineage_scroll).take(visible).map(|(i, row)| {
            let ahead = view.view == View::Replay && current.is_some_and(|c| order(row.node) > order(c));
            (row.node, row_text(view, row, i), selected == Some(i), view.stale(row.node) || ahead || row.repeat)
        }).collect();
        (layout.start, layout.count, layout.visible) = (self.lineage_scroll, rows.len(), visible);
        Some(layout)
    }

    /// Selects the list's row `index` (clamped) from the row now selected, which opens its code.
    #[cfg(feature = "ai")]
    fn lineage_select(&mut self, index: impl FnOnce(usize, usize) -> usize, cx: &mut Context<Self>) {
        let Some(view) = self.session.state().lineage() else { return };
        let rows = view.rows();
        if rows.is_empty() { return; }
        let at = view.selected_row(&rows).unwrap_or(0);
        let to = index(at, rows.len()).min(rows.len() - 1);
        if let Some(row) = rows.get(to) { self.dispatch(Command::Lineage(LineageCommand::Select(row.node)), cx); }
    }

    /// A key while the pane has focus; `false` passes it on and the pane lets go.
    #[cfg(feature = "ai")]
    pub(super) fn lineage_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.lineage_focus || self.session.state().lineage().is_none() { return false; }
        if self.key_command(ev) == Some(CommandId::FindAction) { self.lineage_focus = false; return false; }
        let page = self.lineage_layout().map_or(1, |l| l.visible.max(1));
        let replay = self.session.state().lineage().is_some_and(|v| v.view == View::Replay);
        let m = &ev.keystroke.modifiers;
        match ev.keystroke.key.as_str() {
            "escape" => self.run(CommandId::CloseLineage, window, cx),
            "up" => self.lineage_select(|at, _| at.saturating_sub(1), cx),
            "down" => self.lineage_select(|at, _| at + 1, cx),
            "pageup" => self.lineage_select(|at, _| at.saturating_sub(page), cx),
            "pagedown" => self.lineage_select(|at, _| at + page, cx),
            "home" => self.lineage_select(|_, _| 0, cx),
            "end" => self.lineage_select(|_, len| len - 1, cx),
            "enter" => self.lineage_select(|at, _| at, cx),
            "left" if replay => self.run(CommandId::LineageBack, window, cx),
            "right" if replay => self.run(CommandId::LineageNext, window, cx),
            "r" if !m.control && !m.alt && !m.platform => self.run(CommandId::LineageReplay, window, cx),
            "tab" | "f10" => { self.lineage_focus = false; return false; }
            _ => {}
        }
        cx.notify();
        true
    }
    #[cfg(not(feature = "ai"))]
    pub(super) fn lineage_key(&mut self, _: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) -> bool { false }

    /// A press in the pane: a control runs, a box or row is selected. `false` outside the pane.
    #[cfg(feature = "ai")]
    pub(super) fn lineage_down(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.lineage_layout().filter(|l| l.bounds.contains(&at)) else { return false };
        self.lineage_focus = true;
        self.log_focus = false;
        if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) {
            self.run(*id, window, cx);
        } else if let Some(node) = l.boxes.iter().find(|b| b.bounds.contains(&at) && l.body.contains(&at)).map(|b| b.node) {
            self.dispatch(Command::Lineage(LineageCommand::Select(node)), cx);
        } else if l.body.contains(&at) && l.boxes.is_empty() {
            let index = ((f32::from(at.y) - f32::from(l.body.origin.y)) / line_h()) as usize;
            if let Some((node, ..)) = l.rows.get(index) { self.dispatch(Command::Lineage(LineageCommand::Select(*node)), cx); }
        }
        cx.notify();
        true
    }
    #[cfg(not(feature = "ai"))]
    pub(super) fn lineage_down(&mut self, _: gpui::Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> bool { false }

    /// The wheel over the pane scrolls its list or diagram, within its rows. `false` outside the pane.
    pub(super) fn lineage_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.lineage_layout().filter(|l| l.bounds.contains(&ev.position)) else { return false };
        let delta = match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => -p.y * 3.0 };
        let maximum = l.count.saturating_sub(l.visible);
        self.lineage_scroll = (self.lineage_scroll as f32 + delta).clamp(0.0, maximum as f32) as usize;
        cx.notify();
        true
    }
}

/// Places the diagram's boxes and wires; `false` where the window is too narrow for it.
#[cfg(feature = "ai")]
fn diagram(char_w: f32, scroll: &mut usize, view: &LineageView, layout: &mut LineageLayout, follow: bool) -> bool {
    let Some(graph) = &view.graph else { return false };
    let columns = view.columns();
    let count = columns.iter().max().map_or(0, |c| c + 1);
    if count == 0 { return false; }
    let room = f32::from(layout.body.size.width) - 2.0 * char_w;
    let gap = GAP_CHARS * char_w;
    let width = ((room - gap * (count - 1) as f32) / count as f32).min(BOX_CHARS * char_w);
    if width < MIN_BOX_CHARS * char_w { return false; }
    // Each column's nodes in Replay's order, a band of two lines and a half each.
    let mut slots = vec![0usize; graph.nodes.len()];
    let mut filled = vec![0usize; count];
    for &node in &graph.steps {
        let column = columns.get(node).copied().unwrap_or(0);
        if let (Some(slot), Some(n)) = (slots.get_mut(node), filled.get_mut(column)) { *slot = *n; *n += 1; }
    }
    let band = 2.5 * line_h();
    let tallest = filled.iter().copied().max().unwrap_or(0);
    let visible = ((f32::from(layout.body.size.height) / band) as usize).max(1);
    if follow && let Some(slot) = view.selected.and_then(|n| slots.get(n)).copied() {
        if slot < *scroll { *scroll = slot; }
        if slot >= *scroll + visible { *scroll = slot + 1 - visible; }
    }
    *scroll = (*scroll).min(tallest.saturating_sub(visible));
    let left = f32::from(layout.body.origin.x) + char_w;
    let top = f32::from(layout.body.origin.y) + 0.25 * line_h() - *scroll as f32 * band;
    let place = |node: usize| {
        let x = left + columns.get(node).copied().unwrap_or(0) as f32 * (width + gap);
        let y = top + slots.get(node).copied().unwrap_or(0) as f32 * band;
        Bounds { origin: point(px(x), px(y)), size: size(px(width), px(2.0 * line_h())) }
    };
    let chars = (width / char_w) as usize;
    layout.boxes = graph.nodes.iter().enumerate().map(|(i, node)| NodeBox {
        node: i,
        bounds: place(i),
        label: code_core::chrome::ellipsize(&node.label, chars.saturating_sub(1)),
        value: code_core::chrome::ellipsize(&shared::value_text(node).unwrap_or_else(|| shared::kind_label(node.kind).to_owned()), chars.saturating_sub(1)),
        selected: view.selected == Some(i),
        stale: view.stale(i),
    }).collect();
    layout.wires = graph.edges.iter().map(|e| {
        let (a, b) = (place(e.from), place(e.to));
        let mid = |b: Bounds<Pixels>| f32::from(b.origin.y) + f32::from(b.size.height) / 2.0;
        Wire { from: (f32::from(a.right()), mid(a)), to: (f32::from(b.left()), mid(b)), verified: e.support == Support::Verified }
    }).collect();
    (layout.start, layout.count, layout.visible) = (*scroll, tallest, visible);
    true
}

/// A list row's text, as the TUI's: indentation and the edge into it, or Replay's step number, then the summary.
#[cfg(feature = "ai")]
fn row_text(view: &LineageView, row: &shared::Row, index: usize) -> String {
    let lead = if view.view == View::Replay {
        let current = view.current().map(|(n, _)| n) == Some(row.node);
        format!("{}{:>2}. ", if current { "▶ " } else { "  " }, index + 1)
    } else {
        let indent = "  ".repeat(row.depth.saturating_sub(1));
        match row.edge {
            None => String::new(),
            Some((kind, Support::Verified)) => format!("{indent}└─ {} · ", shared::edge_label(kind)),
            Some((kind, Support::Claimed)) => format!("{indent}└┄ {} · ", shared::edge_label(kind)),
        }
    };
    let repeat = if row.repeat { "  (shown above)" } else { "" };
    format!("{lead}{}{repeat}", view.describe(row.node).unwrap_or_default())
}

/// Paints the pane at the window's origin `(x0, y0)`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, m: Metrics<'_>, palette: &lenz_content::theme::Palette, x0: f32, y0: f32, l: &LineageLayout) {
    let (x, top, w) = (x0 + f32::from(l.bounds.left()), y0 + f32::from(l.bounds.top()), f32::from(l.bounds.size.width));
    lenz_gpui::fill(window, x, top, w, f32::from(l.bounds.size.height), palette.sidebar_bg);
    lenz_gpui::fill(window, x, top, w, line_h(), palette.header_bg);
    lenz_gpui::text(window, cx, m, x + 4.0, top, &l.title, if l.focused { palette.accent } else { palette.fg });
    for (b, _, label, enabled) in &l.buttons {
        lenz_gpui::text(window, cx, m, x0 + f32::from(b.left()) + 3.0, top, label, if *enabled { palette.accent } else { palette.dim });
    }
    let bounds = Bounds { origin: point(px(x), px(top)), size: l.bounds.size };
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        lenz_gpui::text(window, cx, m, x + 6.0, top + line_h(), &l.status, if l.failed { palette.error } else { palette.dim });
        if let Some(crumb) = &l.crumb { lenz_gpui::text(window, cx, m, x + 6.0, top + 2.0 * line_h(), crumb, palette.fg); }
    });
    let body = Bounds { origin: point(px(x0 + f32::from(l.body.left())), px(y0 + f32::from(l.body.top()))), size: l.body.size };
    window.with_content_mask(Some(gpui::ContentMask { bounds: body }), |window| {
        let by = f32::from(body.origin.y);
        for (i, line) in l.log.iter().enumerate() {
            lenz_gpui::text(window, cx, m, x + 6.0, by + i as f32 * line_h(), line, palette.dim);
        }
        for (i, (_, text, selected, dim)) in l.rows.iter().enumerate() {
            let y = by + i as f32 * line_h();
            if *selected { lenz_gpui::fill(window, x, y, w, line_h(), if l.focused { palette.selected_bg } else { palette.fold_bg }); }
            lenz_gpui::text(window, cx, m, x + 6.0, y, text, if *dim { palette.dim } else { palette.fg });
        }
        for wire in &l.wires {
            let color = if wire.verified { palette.fg } else { palette.dim };
            curve(window, (x0 + wire.from.0, y0 + wire.from.1), (x0 + wire.to.0, y0 + wire.to.1), !wire.verified, color);
        }
        for b in &l.boxes {
            let (bx, by) = (x0 + f32::from(b.bounds.left()), y0 + f32::from(b.bounds.top()));
            let (bw, bh) = (f32::from(b.bounds.size.width), f32::from(b.bounds.size.height));
            let border = if b.selected { palette.accent } else { palette.border };
            window.paint_quad(gpui::quad(Bounds { origin: point(px(bx), px(by)), size: size(px(bw), px(bh)) }, px(4.0), rgb(if b.selected { palette.selected_bg } else { palette.bg }),
                px(if b.selected { 2.0 } else { 1.0 }), rgb(border), Default::default()));
            let fg = if b.stale { palette.dim } else { palette.fg };
            lenz_gpui::text(window, cx, m, bx + 5.0, by, &b.label, fg);
            lenz_gpui::text(window, cx, m, bx + 5.0, by + line_h(), &b.value, palette.dim);
        }
    });
}

/// An edge from a box's right side to the next box's left side, curved, dashed when only claimed, with an arrowhead.
fn curve(window: &mut Window, from: (f32, f32), to: (f32, f32), dashed: bool, color: u32) {
    let at = |t: f32| {
        let (dx, s) = ((to.0 - from.0) / 2.0, 1.0 - t);
        let (c1, c2) = ((from.0 + dx, from.1), (to.0 - dx, to.1));
        (s * s * s * from.0 + 3.0 * s * s * t * c1.0 + 3.0 * s * t * t * c2.0 + t * t * t * to.0,
         s * s * s * from.1 + 3.0 * s * s * t * c1.1 + 3.0 * s * t * t * c2.1 + t * t * t * to.1)
    };
    let steps = 24;
    let mut path = PathBuilder::stroke(px(1.2));
    for i in 0..steps {
        let (a, b) = (at(i as f32 / steps as f32), at((i + 1) as f32 / steps as f32));
        if dashed && i % 2 == 1 { continue; }
        path.move_to(point(px(a.0), px(a.1)));
        path.line_to(point(px(b.0), px(b.1)));
    }
    path.move_to(point(px(to.0 - 5.0), px(to.1 - 4.0)));
    path.line_to(point(px(to.0), px(to.1)));
    path.line_to(point(px(to.0 - 5.0), px(to.1 + 4.0)));
    if let Ok(path) = path.build() { window.paint_path(path, gpui::Hsla::from(rgb(color))); }
}
