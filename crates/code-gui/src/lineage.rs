//! The Lineage in its tab: how the run goes or the step it is on, with the value's path; what happens at that step; the
//! code around it; then the steps as cards from top to bottom, the way the value travels (Verified hand-offs solid,
//! Claimed ones dashed), or Replay's steps beside the values so far. What is said, which rows and columns it takes
//! ([`code_core::agent::lineage::panel`]) and where the cards stand ([`code_core::agent::lineage::chart`]) come from
//! the core; the tab keeps only its scroll and the control under the pointer.
use super::*;
use super::result::Buttons;
use super::sketch::{paint_header, paint_parts, rect, GAP, PAD};
use code_core::agent::chat::rows::{self, legible, lift, quiet};
use code_core::agent::lineage::chart::{self, Chart};
use code_core::agent::lineage::panel::{self, Badge, Narration, Plan};
use code_core::agent::lineage::View;
use code_core::agent::sketch::Part;
use gpui::{point, BorderStyle, PathBuilder};

/// The scrollbar's room at the cards' right, in characters.
const BAR: usize = 2;

/// A row of the list or of the values so far: its step, its parts, whether it is the selected step's and whether it
/// recedes.
pub(super) struct ListRow {
    pub node: usize,
    pub parts: Vec<(String, Part)>,
    pub selected: bool,
    pub recedes: bool,
}

/// The code around the step: the box it is in, where it is, and each row's number, text and whether it is the step's.
pub(super) struct Strip {
    pub bounds: Bounds<Pixels>,
    pub place: String,
    pub rows: Vec<(u32, String, bool)>,
}

/// What the tab shows and where, computed before painting and for hit-testing.
pub(super) struct LineageLayout {
    pub bounds: Bounds<Pixels>,
    pub buttons: Buttons,
    pub title: String,
    pub plan: Plan,
    /// How long the Agent has worked: the light's clock.
    pub elapsed: std::time::Duration,
    /// What happens at the step, from this y.
    pub narration: Option<(f32, Narration)>,
    pub strip: Option<Strip>,
    /// The cards, the list, or Replay's two columns.
    pub body: Bounds<Pixels>,
    pub rows: Vec<ListRow>,
    /// Where Replay's values so far start, and the ones shown.
    pub divider: Option<f32>,
    pub ledger: Vec<ListRow>,
    /// The first shown row of the list (of the cards: half row), how many there are and how many show, for the wheel.
    pub start: usize,
    pub count: usize,
    pub visible: usize,
    /// The cards and each one's place; none: the list is drawn.
    pub chart: Chart,
    pub cards: Vec<Bounds<Pixels>>,
    pub selected: Option<usize>,
    pub asked: Option<usize>,
    pub focused: bool,
}

impl LineageLayout {
    /// The control at `at`, for the pointer's hover.
    pub fn control_at(&self, at: gpui::Point<Pixels>) -> Option<Bounds<Pixels>> {
        let cards = self.cards.iter().copied().filter(|_| self.body.contains(&at));
        self.buttons.iter().filter(|b| b.3).map(|b| b.0).chain(self.strip.iter().map(|s| s.bounds)).chain(cards).find(|b| b.contains(&at))
    }

    /// The step a press at `at` selects: a card's, a row's or that of a value so far.
    pub fn node_at(&self, at: gpui::Point<Pixels>) -> Option<usize> {
        if !self.body.contains(&at) { return None; }
        if !self.cards.is_empty() { return self.cards.iter().position(|b| b.contains(&at)).and_then(|i| self.chart.cards.get(i)).map(|c| c.node); }
        let row = ((f32::from(at.y) - f32::from(self.body.top())) / line_h()) as usize;
        let rows = if self.divider.is_some_and(|x| f32::from(at.x) > x) { &self.ledger } else { &self.rows };
        rows.get(row).map(|r| r.node)
    }
}

impl ReaderView {
    pub(super) fn lineage_layout(&mut self) -> Option<LineageLayout> {
        let view = self.session.state().lineage();
        if view.is_none() { self.lineage_seen = None; }
        let (view, bounds) = (view?, self.result_bounds()?);
        let char_w = self.char_w;
        let (left, top, width) = (f32::from(bounds.left()) + PAD, f32::from(bounds.top()), f32::from(bounds.size.width));
        let cols = ((width - 2.0 * PAD) / char_w).max(1.0) as usize;
        let (buttons, room) = self.result_controls(bounds, view.controls(self.session.recording(), cols, "Cards"));
        let title = code_core::chrome::ellipsize(&view.title(), room);
        let plan = view.plan(cols, ((f32::from(bounds.size.height) - 6.0 * GAP) / line_h()) as usize);
        let mut y = top + line_h() + GAP;
        // Each part's own top, the next one under it.
        let mut take = |rows: usize| { let from = y; if rows > 0 { y += rows as f32 * line_h() + GAP; } from };
        take(usize::from(plan.status.is_some()));
        let narration = take(plan.narration);
        let narration = view.narration(cols, plan.narration).map(|n| (narration, n));
        let strip_top = take(if plan.strip > 0 { plan.strip + 1 } else { 0 });
        let strip = view.code.as_ref().filter(|_| plan.strip > 0).map(|code| Strip {
            bounds: rect(left, strip_top, width - 2.0 * PAD, (plan.strip + 1) as f32 * line_h()),
            place: code.place(),
            rows: code.rows(plan.strip).into_iter().map(|(n, text, own)| (n, text.to_owned(), own)).collect(),
        });
        let body_top = y + if plan.heads.is_some() { line_h() } else if plan.strip > 0 { GAP } else { 0.0 };
        let bottom = f32::from(bounds.bottom()) - if plan.footer.is_empty() { 0.0 } else { line_h() + GAP };
        let body = rect(f32::from(bounds.left()), body_top, width, bottom - body_top);
        let high = f32::from(body.size.height);
        let divider = plan.split.map(|wide| (left + wide as f32 * char_w).floor());
        let mut layout = LineageLayout { bounds, buttons, title, elapsed: view.wait.since().elapsed(), narration, strip, body, rows: Vec::new(), divider, ledger: Vec::new(),
            start: 0, count: 0, visible: 0, chart: Chart::default(), cards: Vec::new(), selected: view.selected, asked: view.graph.as_ref().map(|g| g.focus), focused: self.result_keys(), plan };
        let seen = (view.request, view.selected, view.view == View::Replay);
        let follow = self.lineage_seen != Some(seen);
        if self.lineage_seen.is_none_or(|(request, _, replay)| (request, replay) != (seen.0, seen.2)) { self.lineage_scroll = 0; }
        self.lineage_seen = Some(seen);
        if view.graph.is_none() { self.lineage_scroll = 0; return Some(layout); }
        if view.view == View::Diagram {
            let half = line_h() / 2.0;
            let chart = view.chart(cols.saturating_sub(BAR));
            let visible = (high / half) as usize;
            if let Some(card) = chart.cards.iter().find(|c| Some(c.node) == view.selected).filter(|_| follow) {
                self.lineage_scroll = panel::reveal(self.lineage_scroll, card.top.saturating_sub(1)..card.top + card.high + 1, visible);
            }
            self.lineage_scroll = self.lineage_scroll.min(chart.high.saturating_sub(visible));
            let from = body_top - self.lineage_scroll as f32 * half;
            layout.cards = chart.cards.iter().map(|c| rect(left + c.left as f32 * char_w, from + c.top as f32 * half, c.cols as f32 * char_w, c.high as f32 * half)).collect();
            (layout.start, layout.count, layout.visible) = (self.lineage_scroll, chart.high, visible);
            layout.chart = chart;
            if !layout.cards.is_empty() { return Some(layout); }
        }
        // The list: Replay's steps, or the tree in a pane too narrow for a card.
        let rows = view.rows();
        let selected = view.selected_row(&rows);
        let list = view.list(&rows, layout.plan.split.unwrap_or(cols));
        let visible = ((high / line_h()) as usize).max(1);
        if follow && let Some(at) = list.iter().position(|(i, _)| Some(*i) == selected) {
            let end = at + list.iter().skip(at).take_while(|(i, _)| Some(*i) == selected).count();
            self.lineage_scroll = panel::reveal(self.lineage_scroll, at..end, visible);
        }
        self.lineage_scroll = self.lineage_scroll.min(list.len().saturating_sub(visible));
        (layout.start, layout.count, layout.visible) = (self.lineage_scroll, list.len(), visible);
        layout.rows = list.into_iter().skip(self.lineage_scroll).take(visible)
            .filter_map(|(i, parts)| rows.get(i).map(|row| ListRow { node: row.node, parts, selected: selected == Some(i), recedes: view.recedes(row) })).collect();
        if let Some(wide) = layout.plan.split {
            let ledger: Vec<ListRow> = view.ledger().into_iter()
                .flat_map(|e| panel::spread(e.parts(), cols.saturating_sub(wide + 2)).into_iter().map(move |parts| ListRow { node: e.node, parts, selected: e.current, recedes: false })).collect();
            let first = ledger.iter().position(|r| r.selected).map_or(0, |at| panel::reveal(0, at..at + ledger.iter().filter(|r| r.selected).count(), visible));
            layout.ledger = ledger.into_iter().skip(first).take(visible).collect();
        }
        Some(layout)
    }
}

/// Paints the tab at the window's origin `(x0, y0)`; `hot` is the control under the pointer.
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
        let status = code_core::chrome::ellipsize(status, cols);
        if l.plan.live { chat::paint_light(window, cx, m, p, (left, y), &status, p.sidebar_bg, l.elapsed); }
        else { lenz_gpui::text(window, cx, m, left, y, &status, if *bad { failed } else { dim }); }
        if let Some((from, crumb)) = &l.plan.crumb { lenz_gpui::text(window, cx, m, left + *from as f32 * char_w, y, crumb, if l.plan.live { dim } else { p.fg }); }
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
    if let Some(strip) = &l.strip { paint_strip(window, cx, m, p, at(&strip.bounds), strip, char_w, hot == Some(strip.bounds)); }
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
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(x, body_y, w, body_h) }), |window| {
        let shown = (body_h / line_h()) as usize;
        for (n, (text, bad)) in l.plan.notes.iter().skip(l.plan.notes.len().saturating_sub(shown)).enumerate() {
            lenz_gpui::text(window, cx, m, left, body_y + n as f32 * line_h(), text, if *bad { failed } else { dim });
        }
        let picked = if l.focused { p.selected_bg } else { p.fold_bg };
        for (rows, (from, to), on) in [(&l.rows, steps, picked), (&l.ledger, values.unwrap_or(steps), lift(p))] {
            for (n, row) in rows.iter().enumerate() {
                let y = body_y + n as f32 * line_h();
                let bg = if row.selected { on } else { p.sidebar_bg };
                if row.selected { lenz_gpui::fill(window, from - PAD + 1.0, y, to - from + 2.0 * PAD - 1.0, line_h(), bg); }
                paint_parts(window, cx, m, p, char_w, (from, to), y, row.parts.clone(), row.recedes, bg);
            }
        }
        if !l.cards.is_empty() {
            paint_wires(window, cx, m, p, (x0, y0), l, char_w, right);
            for (card, bounds) in l.chart.cards.iter().zip(&l.cards) {
                let place = at(bounds);
                if place.1 > body_y + body_h || place.1 + place.3 < body_y { continue; }
                paint_card(window, cx, m, p, place, card, char_w, (l.selected == Some(card.node), l.asked == Some(card.node), hot == Some(*bounds)), &bold);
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

/// The code around the step on the editor's own ground: where it is, then its rows, the step's lit as the editor
/// lights them.
#[allow(clippy::too_many_arguments)]
fn paint_strip(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, w, h): (f32, f32, f32, f32), strip: &Strip, char_w: f32, hot: bool) {
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(6.0), rgb(p.bg), px(1.0), rgb(if hot { p.accent } else { p.border }), BorderStyle::Solid));
    let chars = ((w - 2.0 * PAD) / char_w).max(0.0) as usize;
    lenz_gpui::text(window, cx, m, x + PAD, y, &code_core::chrome::ellipsize(&strip.place, chars), quiet(p, p.bg));
    let digits = strip.rows.last().map_or(1, |r| r.0.to_string().len());
    let lit = rows::lit(p, p.bg);
    for (n, (number, text, own)) in strip.rows.iter().enumerate() {
        let y = y + (n + 1) as f32 * line_h();
        let on = if *own { lit } else { p.bg };
        // The last row keeps inside the box's round corners.
        if *own { lenz_gpui::fill(window, x + 1.0, y, w - 2.0, line_h() - if n + 1 == strip.rows.len() { 2.0 } else { 0.0 }, lit); }
        lenz_gpui::text(window, cx, m, x + PAD, y, &format!("{number:>digits$}"), if *own { legible(p, p.accent, on) } else { quiet(p, on) });
        let text = code_core::chrome::ellipsize(text, chars.saturating_sub(digits + 2));
        lenz_gpui::text(window, cx, m, x + PAD + (digits + 2) as f32 * char_w, y, &text, if *own { p.fg } else { quiet(p, on) });
    }
}

/// A step's card: what it is and where, its name, its value on rows of its own where it does not fit beside the name.
#[allow(clippy::too_many_arguments)]
fn paint_card(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, w, h): (f32, f32, f32, f32), card: &chart::Card, char_w: f32,
    (selected, asked, hot): (bool, bool, bool), bold: &Font) {
    let wide = |text: &str| lenz_content::wrap::width(text) as f32 * char_w;
    let ground = if hot && !selected { p.menu_selected(p.bg) } else { p.bg };
    let edge = match card.badge { _ if selected => p.accent, Badge::Verified => p.border, badge => badge.color(p, p.sidebar_bg) };
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(8.0), rgb(ground), px(if selected { 2.0 } else { 1.0 }), rgb(edge), if card.badge == Badge::Verified || selected { BorderStyle::Solid } else { BorderStyle::Dashed }));
    let (left, right) = (x + (chart::PAD / 2) as f32 * char_w, x + w - (chart::PAD / 2) as f32 * char_w);
    let mut y = y + line_h() * chart::AIR as f32 / 4.0;
    let what = if asked { legible(p, p.accent, ground) } else if card.badge == Badge::Verified { quiet(p, ground) } else { card.badge.color(p, ground) };
    lenz_gpui::text(window, cx, m, left, y, &card.what, what);
    lenz_gpui::text(window, cx, m, right - wide(&card.place), y, &card.place, quiet(p, ground));
    let stale = card.badge == Badge::Changed;
    for row in &card.name {
        y += line_h();
        lenz_gpui::text(window, cx, Metrics { font: bold, ..m }, left, y, row, if stale { quiet(p, ground) } else { p.fg });
    }
    let part = if card.odd { Part::Changed } else { Part::Value };
    let from = if card.beside { left + card.name.last().map_or(0.0, |name| wide(name)) + 3.0 * char_w } else { left + char_w };
    for row in &card.value {
        if !card.beside { y += line_h(); }
        paint_parts(window, cx, m, p, char_w, (from, right + char_w), y, vec![(row.clone(), part)], stale, ground);
    }
}

/// The hand-offs, under the cards: from a card down to the next, or past others in a lane at their right; dashed when
/// only claimed. How the value moved stands beside the line.
#[allow(clippy::too_many_arguments)]
fn paint_wires(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x0, y0): (f32, f32), l: &LineageLayout, char_w: f32, right: f32) {
    let wide = |text: &str| lenz_content::wrap::width(text) as f32 * char_w;
    let dim = quiet(p, p.sidebar_bg);
    let lane = |n: usize| x0 + f32::from(l.bounds.left()) + PAD + (l.chart.right + (n + 1) * chart::LANE) as f32 * char_w;
    let outer = l.chart.wires.iter().filter_map(|wire| wire.lane).max().map(|n| lane(n) + char_w);
    for wire in &l.chart.wires {
        let (Some(a), Some(b)) = (l.cards.get(wire.from), l.cards.get(wire.to)) else { continue };
        let color = if wire.verified { dim } else { Badge::Claimed.color(p, p.sidebar_bg) };
        let mut path = PathBuilder::stroke(px(1.5));
        if !wire.verified { path = path.dash_array(&[px(5.0), px(4.0)]); }
        let spot = |x: f32, y: f32| point(px(x), px(y));
        let (tip, heads, label_at) = match wire.lane {
            None => {
                let (from, to) = ((x0 + f32::from(a.center().x), y0 + f32::from(a.bottom())), (x0 + f32::from(b.center().x), y0 + f32::from(b.top())));
                let bend = (to.1 - from.1) / 2.0;
                path.move_to(spot(from.0, from.1));
                path.cubic_bezier_to(spot(to.0, to.1), spot(from.0, from.1 + bend), spot(to.0, to.1 - bend));
                // Beside the end no other line shares, on the side the line does not lean to.
                let shared = l.chart.wires.iter().filter(|other| other.lane.is_none() && other.from == wire.from).count() > 1;
                let end = if shared { to.0 } else { from.0 };
                let leans_right = if shared { from.0 > to.0 + 1.0 } else { to.0 > from.0 + 1.0 };
                let x = if leans_right { end - 8.0 - wide(wire.label) } else { end + 8.0 };
                (to, [(-4.0, -6.0), (4.0, -6.0)], Some((x, (from.1 + to.1 - line_h()) / 2.0)))
            }
            Some(n) => {
                let (from, to, x, r) = ((x0 + f32::from(a.right()), y0 + f32::from(a.center().y)), (x0 + f32::from(b.right()), y0 + f32::from(b.center().y)), lane(n), 6.0);
                path.move_to(spot(from.0, from.1));
                path.line_to(spot(x - r, from.1));
                path.curve_to(spot(x, from.1 + r), spot(x, from.1));
                path.line_to(spot(x, to.1 - r));
                path.curve_to(spot(x - r, to.1), spot(x, to.1));
                path.line_to(spot(to.0, to.1));
                (to, [(6.0, -4.0), (6.0, 4.0)], outer.filter(|x| x + wide(wire.label) <= right).map(|x| (x, to.1 - line_h() / 2.0)))
            }
        };
        let color = gpui::Hsla::from(rgb(color));
        if let Ok(path) = path.build() { window.paint_path(path, color); }
        let mut head = PathBuilder::stroke(px(1.5));
        let [one, two] = heads;
        head.move_to(spot(tip.0 + one.0, tip.1 + one.1));
        head.line_to(spot(tip.0, tip.1));
        head.line_to(spot(tip.0 + two.0, tip.1 + two.1));
        if let Ok(head) = head.build() { window.paint_path(head, color); }
        if let Some((x, y)) = label_at { lenz_gpui::text(window, cx, m, x, y, wire.label, dim); }
    }
}

/// A badge's outlined chip: dashed unless Lenz confirms the step.
fn chip(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, w, h): (f32, f32, f32, f32), badge: Badge, char_w: f32) {
    let (ground, style) = (lift(p), if badge == Badge::Verified { BorderStyle::Solid } else { BorderStyle::Dashed });
    let color = badge.color(p, ground);
    window.paint_quad(gpui::quad(rect(x, y, w, h), px(4.0), rgb(ground), px(1.0), rgb(color), style));
    lenz_gpui::text(window, cx, m, x + char_w, y - 1.0, badge.label(), color);
}
