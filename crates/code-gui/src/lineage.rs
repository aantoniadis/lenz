//! The Lineage pane above the Activity Log: how the run goes or the step it is on, with the value's path, then what
//! happens at that step, then the diagram (a card for each step in columns from origin to target, Verified hand-offs
//! solid and Claimed ones dashed), the tree the TUI shows where the diagram does not fit, or Replay's steps beside the
//! values so far. What is said, which rows and columns it takes ([`code_core::agent::lineage::panel`]) and what the
//! keys do come from the core; the pane keeps only its scroll, its focus and the control under the pointer.
use super::*;
use super::sketch::{paint_header, paint_parts, rect, GAP, PAD};
use code_core::agent::chat::rows::{legible, lift, quiet};
use code_core::agent::lineage::panel::{self, Badge, Entry, Narration, Plan};
use code_core::agent::lineage::{edge_label, LineageView, Support, View};
use code_core::agent::sketch::Part;
use code_core::session::LineageCommand;
use gpui::{point, BorderStyle, PathBuilder};

/// A card's width, in characters: at most, and the least the diagram draws; narrower windows show the tree.
const CARD_CHARS: f32 = 30.0;
const MIN_CARD_CHARS: f32 = 14.0;
/// The gap between columns, in characters: wide enough to say how the value moves while cards keep this width.
const NAMED_GAP: f32 = 12.0;
const NAMED_CARD_CHARS: f32 = 18.0;
const GAP_CHARS: f32 = 5.0;
/// The space between two cards of a column, in lines, and a card's own above and below its text.
const BETWEEN: f32 = 0.6;
const CARD_PAD: f32 = 4.0;

/// A step of the diagram: what it is, its name and its value.
pub(super) struct Card {
    pub node: usize,
    pub bounds: Bounds<Pixels>,
    /// None in a pane too short for a third line.
    pub what: Option<String>,
    pub name: String,
    pub value: Option<(String, bool)>,
    pub badge: Badge,
    pub asked: bool,
    pub selected: bool,
}

/// A hand-off between two cards: its ends, whether Lenz confirms it, and how the value moved where there is room.
pub(super) struct Wire {
    pub from: (f32, f32),
    pub to: (f32, f32),
    pub verified: bool,
    pub label: Option<&'static str>,
}

/// A row of the list: its node, its parts, whether it is selected and whether it recedes.
pub(super) struct ListRow {
    pub node: usize,
    pub parts: Vec<(String, Part)>,
    pub selected: bool,
    pub recedes: bool,
}

/// What the pane shows and where, computed before painting and for hit-testing.
pub(super) struct LineageLayout {
    pub bounds: Bounds<Pixels>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId, &'static str, bool)>,
    pub title: String,
    pub plan: Plan,
    /// What happens at the step, from this y.
    pub narration: Option<(f32, Narration)>,
    /// The diagram, the list, or Replay's two columns.
    pub body: Bounds<Pixels>,
    pub rows: Vec<ListRow>,
    /// Where Replay's values so far start, and the ones shown.
    pub divider: Option<f32>,
    pub ledger: Vec<Entry>,
    /// The first shown row of the list or of the diagram's cards, how many there are and how many show, for the wheel.
    pub start: usize,
    pub count: usize,
    pub visible: usize,
    pub cards: Vec<Card>,
    pub wires: Vec<Wire>,
    pub focused: bool,
}

impl LineageLayout {
    /// The control at `at`, for a press and for the pointer's hover.
    pub fn control_at(&self, at: gpui::Point<Pixels>) -> Option<Bounds<Pixels>> {
        let cards = self.cards.iter().filter(|_| self.body.contains(&at)).map(|c| c.bounds);
        self.buttons.iter().filter(|b| b.3).map(|b| b.0).chain(cards).find(|b| b.contains(&at))
    }

    /// The step a press at `at` selects: a card's, a row's or that of a value so far.
    fn node_at(&self, at: gpui::Point<Pixels>) -> Option<usize> {
        if !self.body.contains(&at) { return None; }
        let row = ((f32::from(at.y) - f32::from(self.body.origin.y)) / line_h()) as usize;
        if !self.cards.is_empty() { return self.cards.iter().find(|c| c.bounds.contains(&at)).map(|c| c.node); }
        if self.divider.is_some_and(|x| f32::from(at.x) > x) { return self.ledger.get(row).map(|e| e.node); }
        self.rows.get(row).map(|r| r.node)
    }
}

impl ReaderView {
    /// The pane's height: none without a Lineage or in a window too short for it.
    pub(super) fn lineage_height(&self) -> f32 { if self.session.state().lineage().is_some() { self.agent_panel_height() } else { 0.0 } }

    pub(super) fn lineage_layout(&mut self) -> Option<LineageLayout> {
        let height = self.lineage_height();
        let view = self.session.state().lineage();
        // Not on screen: the keys go back to the text, never to a pane nobody sees.
        let Some(view) = view.filter(|_| height > 0.0) else {
            self.lineage_focus = false;
            if view.is_none() { self.lineage_seen = None; }
            return None;
        };
        let char_w = self.char_w;
        let top = self.height - self.status_h() - self.log_height() - height;
        let cols = ((self.width - 2.0 * PAD) / char_w).max(1.0) as usize;
        let (buttons, room) = self.panel_controls(top, view.controls(self.session.recording(), cols, "Diagram"));
        let title = code_core::chrome::ellipsize(&view.title(), room);
        let plan = view.plan(cols, ((height - 4.0 * GAP) / line_h()) as usize);
        let told_top = top + line_h() + GAP + if plan.status.is_some() { line_h() + GAP } else { 0.0 };
        let narration = view.narration(cols, plan.narration).map(|n| (told_top, n));
        let body_top = told_top + if plan.narration > 0 { plan.narration as f32 * line_h() + GAP } else { 0.0 } + if plan.heads.is_some() { line_h() } else { 0.0 };
        let bottom = top + height - if plan.footer.is_empty() { 0.0 } else { line_h() + GAP };
        let body = rect(0.0, body_top, self.width, bottom - body_top);
        let divider = plan.split.map(|wide| (PAD + wide as f32 * char_w).floor());
        let mut layout = LineageLayout { bounds: rect(0.0, top, self.width, height), buttons, title, plan, narration, body, rows: Vec::new(), divider, ledger: Vec::new(),
            start: 0, count: 0, visible: 0, cards: Vec::new(), wires: Vec::new(), focused: self.lineage_focus };
        let seen = (view.request, view.selected, view.view == View::Replay);
        let follow = self.lineage_seen != Some(seen);
        self.lineage_seen = Some(seen);
        if view.graph.is_none() { self.lineage_scroll = 0; return Some(layout); }
        if view.view == View::Diagram && diagram(char_w, &mut self.lineage_scroll, view, &mut layout, follow) { return Some(layout); }
        // The list: Replay's steps, or the tree where the diagram does not fit.
        let rows = view.rows();
        let visible = ((f32::from(body.size.height) / line_h()) as usize).max(1);
        let selected = view.selected_row(&rows);
        if follow && let Some(at) = selected { self.lineage_scroll = panel::reveal(self.lineage_scroll, at..at + 1, visible); }
        self.lineage_scroll = self.lineage_scroll.min(rows.len().saturating_sub(visible));
        let wide = layout.plan.split.unwrap_or(cols);
        layout.rows = rows.iter().enumerate().skip(self.lineage_scroll).take(visible)
            .map(|(i, row)| ListRow { node: row.node, parts: view.row_parts(row, i, wide), selected: selected == Some(i), recedes: view.recedes(row) }).collect();
        if divider.is_some() {
            let ledger = view.ledger();
            let first = ledger.iter().position(|e| e.current).map_or(0, |at| panel::reveal(0, at..at + 1, visible));
            layout.ledger = ledger.into_iter().skip(first).take(visible).collect();
        }
        (layout.start, layout.count, layout.visible) = (self.lineage_scroll, rows.len(), visible);
        Some(layout)
    }

    /// A key while the pane has focus; `false` passes it on and the pane lets go.
    pub(super) fn lineage_key(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if !self.lineage_focus { return false; }
        let Some(l) = self.lineage_layout() else { return false };
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        if self.key_command(ev) == Some(CommandId::FindAction) || matches!(name.as_str(), "tab" | "f10") { self.lineage_focus = false; return false; }
        let key = lenz_content::field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        if let Some(command) = self.session.lineage_key(&key, l.visible.max(1)) { self.dispatch(command, cx); }
        cx.notify();
        true
    }

    /// A press in the pane: a control runs, a card, a row or a value's step is selected. `false` outside the pane.
    pub(super) fn lineage_down(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.lineage_layout().filter(|l| l.bounds.contains(&at)) else { return false };
        self.focus_agent_panel(cx);
        if let Some((_, id, ..)) = l.buttons.iter().find(|(b, ..)| b.contains(&at)) {
            self.run(*id, window, cx);
        } else if let Some(node) = l.node_at(at) {
            self.dispatch(Command::Lineage(LineageCommand::Select(node)), cx);
        }
        cx.notify();
        true
    }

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

/// Places the diagram's cards and wires; `false` where the window is too narrow for it.
fn diagram(char_w: f32, scroll: &mut usize, view: &LineageView, layout: &mut LineageLayout, follow: bool) -> bool {
    let Some(graph) = &view.graph else { return false };
    let columns = view.columns();
    let count = columns.iter().max().map_or(0, |c| c + 1);
    if count == 0 { return false; }
    let (room, high) = (f32::from(layout.body.size.width) - 2.0 * PAD, f32::from(layout.body.size.height));
    let wide = |gap: f32| ((room - gap * char_w * (count - 1) as f32) / count as f32).min(CARD_CHARS * char_w);
    let gap = if wide(NAMED_GAP) >= NAMED_CARD_CHARS * char_w { NAMED_GAP } else { GAP_CHARS };
    let width = wide(gap);
    if width < MIN_CARD_CHARS * char_w { return false; }
    // Each column's cards in Replay's order, the shorter columns centred on the tallest.
    let mut slots = vec![0usize; graph.nodes.len()];
    let mut filled = vec![0usize; count];
    for &node in &graph.steps {
        let column = columns.get(node).copied().unwrap_or(0);
        if let (Some(slot), Some(n)) = (slots.get_mut(node), filled.get_mut(column)) { *slot = *n; *n += 1; }
    }
    let tallest = filled.iter().copied().max().unwrap_or(0);
    let between = BETWEEN * line_h();
    let tall = |lines: f32| lines * line_h() + 2.0 * CARD_PAD;
    let full = tallest as f32 * (tall(3.0) + between) - between <= high;
    let card = tall(if full { 3.0 } else { 2.0 });
    let band = card + between;
    let visible = (((high + between) / band) as usize).max(1);
    // Where a card stands, in bands from the top.
    let at = |node: usize| {
        let column = columns.get(node).copied().unwrap_or(0);
        (column, slots.get(node).copied().unwrap_or(0) as f32 + tallest.saturating_sub(filled.get(column).copied().unwrap_or(0)) as f32 / 2.0)
    };
    if follow && let Some((_, slot)) = view.selected.map(at) { *scroll = panel::reveal(*scroll, slot.floor() as usize..slot.ceil() as usize + 1, visible); }
    *scroll = (*scroll).min(tallest.saturating_sub(visible));
    let spare = (high - (tallest as f32 * band - between)).max(0.0);
    let top = f32::from(layout.body.origin.y) + spare / 2.0 - *scroll as f32 * band;
    let place = |node: usize| {
        let (column, slot) = at(node);
        rect(PAD + column as f32 * (width + gap * char_w), top + slot * band, width, card)
    };
    let chars = ((width - 2.0 * PAD) / char_w) as usize;
    let cut = |text: String| code_core::chrome::ellipsize(&text, chars);
    layout.cards = (0..graph.nodes.len()).map(|node| Card {
        node,
        bounds: place(node),
        what: full.then(|| view.what(node)),
        name: cut(view.name(node)),
        value: view.value(node).map(|(value, odd)| (cut(value), odd)),
        badge: view.badge(node),
        asked: graph.focus == node,
        selected: view.selected == Some(node),
    }).collect();
    layout.wires = graph.edges.iter().map(|e| {
        let (a, b) = (place(e.from), place(e.to));
        let next = columns.get(e.from).map(|c| c + 1) == columns.get(e.to).copied();
        Wire { from: (f32::from(a.right()), f32::from(a.center().y)), to: (f32::from(b.left()), f32::from(b.center().y)), verified: e.support == Support::Verified,
            label: (next && gap == NAMED_GAP).then(|| edge_label(e.kind)) }
    }).collect();
    (layout.start, layout.count, layout.visible) = (*scroll, tallest, visible);
    true
}

/// Paints the pane at the window's origin `(x0, y0)`; `hot` is the control under the pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, x0: f32, y0: f32, l: &LineageLayout, char_w: f32, hot: Option<Bounds<Pixels>>) {
    let at = |b: &Bounds<Pixels>| (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let wide = |text: &str| lenz_content::wrap::width(text) as f32 * char_w;
    let (x, top, w, h) = at(&l.bounds);
    let (dim, failed) = (quiet(p, p.sidebar_bg), legible(p, p.error, p.sidebar_bg));
    let cols = ((w - 2.0 * PAD) / char_w).max(0.0) as usize;
    paint_header(window, cx, m, p, char_w, (x0, y0), (l.bounds, &l.title, &l.buttons, l.focused), hot);
    let left = x + PAD;
    if let Some((status, bad)) = &l.plan.status {
        let y = top + line_h() + GAP;
        lenz_gpui::text(window, cx, m, left, y, &code_core::chrome::ellipsize(status, cols), if *bad { failed } else { dim });
        if let Some((from, crumb)) = &l.plan.crumb { lenz_gpui::text(window, cx, m, left + *from as f32 * char_w, y, crumb, p.fg); }
    }
    let bold = Font { weight: gpui::FontWeight::BOLD, ..m.font.clone() };
    if let Some((y, told)) = &l.narration {
        let y = y0 + y;
        chip(window, cx, m, p, (left, y + 1.0, wide(told.badge.label()) + 2.0 * char_w, line_h() - 2.0), told.badge, char_w);
        lenz_gpui::text(window, cx, Metrics { font: &bold, ..m }, left + told.from as f32 * char_w, y, &told.name, p.fg);
        for (n, row) in told.rows.iter().enumerate() {
            lenz_gpui::text(window, cx, m, left + if n == 0 { told.lead as f32 * char_w } else { 0.0 }, y + n as f32 * line_h(), row, p.fg);
        }
    }
    let (_, body_y, _, body_h) = at(&l.body);
    let right = x + w - PAD;
    let (steps, values) = match l.divider { Some(d) => ((left, x0 + d - PAD), Some((x0 + d + PAD, right))), None => ((left, right), None) };
    if let Some(d) = l.divider {
        let from = body_y - if l.plan.heads.is_some() { line_h() } else { 0.0 };
        lenz_gpui::fill(window, x0 + d, from, 1.0, body_y + body_h - from, p.border);
    }
    if let Some(heads) = l.plan.heads {
        for (head, (from, to)) in heads.iter().zip([Some(steps), values].into_iter().flatten()) {
            lenz_gpui::text(window, cx, m, from, body_y - line_h(), &code_core::chrome::ellipsize(head, ((to - from) / char_w) as usize), dim);
        }
    }
    let body = rect(x, body_y, w, body_h);
    window.with_content_mask(Some(gpui::ContentMask { bounds: body }), |window| {
        let shown = (body_h / line_h()) as usize;
        for (n, (text, bad)) in l.plan.notes.iter().skip(l.plan.notes.len().saturating_sub(shown)).enumerate() {
            lenz_gpui::text(window, cx, m, left, body_y + n as f32 * line_h(), text, if *bad { failed } else { dim });
        }
        let picked = if l.focused { p.selected_bg } else { p.fold_bg };
        for (n, row) in l.rows.iter().enumerate() {
            let y = body_y + n as f32 * line_h();
            let bg = if row.selected { picked } else { p.sidebar_bg };
            if row.selected { lenz_gpui::fill(window, steps.0 - PAD, y, steps.1 - steps.0 + 2.0 * PAD, line_h(), bg); }
            paint_parts(window, cx, m, p, char_w, steps, y, row.parts.clone(), row.recedes, bg);
        }
        if let Some((from, to)) = values {
            for (n, entry) in l.ledger.iter().enumerate() {
                let y = body_y + n as f32 * line_h();
                let bg = if entry.current { lift(p) } else { p.sidebar_bg };
                if entry.current { lenz_gpui::fill(window, from - PAD + 1.0, y, to - from + 2.0 * PAD, line_h(), bg); }
                paint_parts(window, cx, m, p, char_w, (from, to), y, entry.parts(), false, bg);
            }
        }
        for wire in &l.wires {
            let badge = if wire.verified { Badge::Verified } else { Badge::Claimed };
            let (from, to) = ((x0 + wire.from.0, y0 + wire.from.1), (x0 + wire.to.0, y0 + wire.to.1));
            curve(window, from, to, !wire.verified, if wire.verified { dim } else { badge.color(p, p.sidebar_bg) });
            // How the value moved, on the line's middle.
            if let Some(label) = wire.label {
                let (x, y) = ((from.0 + to.0 - wide(label)) / 2.0 - 2.0, (from.1 + to.1 - line_h()) / 2.0);
                lenz_gpui::fill(window, x - 3.0, y, wide(label) + 6.0, line_h(), p.sidebar_bg);
                lenz_gpui::text(window, cx, m, x, y, label, dim);
            }
        }
        for card in &l.cards {
            let (cx0, cy, cw, ch) = at(&card.bounds);
            let ground = if card.selected || hot == Some(card.bounds) { picked } else { p.bg };
            let edge = match card.badge { _ if card.selected => p.accent, Badge::Verified => p.border, badge => badge.color(p, p.sidebar_bg) };
            window.paint_quad(gpui::quad(rect(cx0, cy, cw, ch), px(4.0), rgb(ground), px(if card.selected { 2.0 } else { 1.0 }), rgb(edge),
                if card.badge == Badge::Verified { BorderStyle::Solid } else { BorderStyle::Dashed }));
            let (tx, mut y) = (cx0 + PAD, cy + CARD_PAD);
            let chars = ((cw - 2.0 * PAD) / char_w) as usize;
            if let Some(what) = &card.what {
                let what = code_core::chrome::ellipsize(what, chars);
                lenz_gpui::text(window, cx, m, tx, y, &what, if card.asked { legible(p, p.accent, ground) } else { quiet(p, ground) });
                let stands = format!(" · {}", card.badge.label().to_lowercase());
                if card.badge != Badge::Verified && wide(&what) + wide(&stands) <= chars as f32 * char_w {
                    lenz_gpui::text(window, cx, m, tx + wide(&what), y, &stands, card.badge.color(p, ground));
                }
                y += line_h();
            }
            lenz_gpui::text(window, cx, Metrics { font: &bold, ..m }, tx, y, &card.name, if card.badge == Badge::Changed { quiet(p, ground) } else { p.fg });
            if let Some((value, odd)) = &card.value {
                let part = if *odd { Part::Changed } else { Part::Value };
                paint_parts(window, cx, m, p, char_w, (tx + 3.0, tx + cw - 2.0 * PAD), y + line_h(), vec![(value.clone(), part)], card.badge == Badge::Changed, ground);
            }
        }
    });
    if l.count > l.visible {
        let (from, to) = (x, if l.divider.is_some() { steps.1 + PAD } else { x + w });
        lenz_gpui::popup::scrollbar(window, from, body_y, to - from, body_h, lenz_gpui::popup::Scrolled { total: l.count, first: l.start, visible: l.visible }, p);
    }
    let (mut x, y) = (left, top + h - line_h());
    for (text, badge) in &l.plan.footer {
        let text = code_core::chrome::ellipsize(text, ((right - x) / char_w).max(0.0) as usize);
        lenz_gpui::text(window, cx, m, x, y, &text, match badge { Some(Badge::Claimed) => Badge::Claimed.color(p, p.sidebar_bg), _ => dim });
        x += wide(&text) + 3.0 * char_w;
    }
}

/// A badge's outlined chip: dashed unless Lenz confirms the step.
fn chip(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, w, h): (f32, f32, f32, f32), badge: Badge, char_w: f32) {
    let (ground, style) = (lift(p), if badge == Badge::Verified { BorderStyle::Solid } else { BorderStyle::Dashed });
    let color = badge.color(p, ground);
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(4.0), rgb(ground), px(1.0), rgb(color), style));
    lenz_gpui::text(window, cx, m, x + char_w, y - 1.0, badge.label(), color);
}

/// A hand-off from a card's right side to the next card's left side, curved, dashed when only claimed, with an
/// arrowhead.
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
