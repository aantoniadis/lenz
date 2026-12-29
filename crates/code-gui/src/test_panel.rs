//! The results of a test run in the Run and Debug windows, as IntelliJ shows them: a row of tabs with the run's counts, the list of
//! files, groups and tests, and beside it (in a narrow window on a tab of its own) what is known of the selected one. The core has
//! the rows, the selection and the details; how far each column is scrolled and which of them has the keys are kept here.
use super::*;
use code_core::session::{DebugCommand, DebugTab, Detail, DetailLine, TestCommand, TestTab, detail_lines};
use code_core::terminal::{Command as Terminal, Panel};
use code_core::test_results::Mark;
use code_core::test_view::{Row, RowKey, shown_time};
use debug_panel::{chevron_span, pane_row_h, window_tabs_h};

/// From this width on the details stand beside the list, as the Debug window's variables beside the frames.
const TWO_COLUMNS: f32 = 520.0;

#[derive(Default)]
pub(super) struct TestPanel {
    /// The Debug window's body, while the results show there.
    pub(super) area: Option<Bounds<Pixels>>,
    /// The details have the keys, not the list.
    in_details: bool,
    /// The first row and the first line of the details that show.
    first: usize,
    pub(super) side_first: usize,
    /// The selected row and where it was in the list, and whether it is kept in view.
    seen: Option<(RowKey, usize)>,
    follow: bool,
    /// The wheel's part of a row not yet scrolled.
    wheel: f32,
    wrapped: Option<Wrapped>,
    /// The line of the details under the pointer that opens something.
    hot: Option<usize>,
    /// Repaints while the run's time shows and moves.
    clock: Option<gpui::Task<()>>,
}

/// The selected row's details in lines, and what they were made for: the row, the results' revision and the columns.
struct Wrapped {
    of: (Option<RowKey>, u64, usize),
    details: Vec<Detail>,
    lines: Vec<DetailLine>,
}

#[derive(Clone, Debug)]
pub struct TestPanelLayout {
    pub tab_row: Bounds<Pixels>,
    pub tabs: Vec<(Bounds<Pixels>, TestTab)>,
    pub buttons: Vec<(Bounds<Pixels>, CommandId)>,
    /// What of the row is left for the counts.
    heading: Bounds<Pixels>,
    pub list: Bounds<Pixels>,
    /// The rows that show, each with its place in the core's.
    pub rows: Vec<(Bounds<Pixels>, usize)>,
    pub side: Option<Bounds<Pixels>>,
    /// The lines of the details that show, each with the detail it is of.
    pub details: Vec<(Bounds<Pixels>, usize)>,
    body: Bounds<Pixels>,
    front: TestTab,
    two: bool,
    first: usize,
    side_first: usize,
}

/// Where the results are, before anything in them is placed.
struct Shape {
    bar: Bounds<Pixels>,
    body: Bounds<Pixels>,
    tabs: Vec<TestTab>,
    front: TestTab,
    two: bool,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}
fn parts(b: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    (f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height))
}

fn side_pad() -> f32 { ui_scale(12.0) }
/// The room above the details' first line, so it is level with the list's first row.
fn side_head() -> f32 { ui_scale(2.0) }
fn small() -> f32 { ui_scale(12.0) }

fn button_label(id: CommandId) -> &'static str {
    if id == CommandId::ShowFailedTestsOnly { "Failed only" } else { "Rerun Failed" }
}

impl Shape {
    fn list(&self, share: f32) -> Bounds<Pixels> {
        let (x, y, w, h) = parts(self.body);
        match self.front {
            TestTab::Output => rect(x, y, 0.0, 0.0),
            _ if self.two => rect(x, y, (w * share).round(), h),
            TestTab::Tests => self.body,
            TestTab::Details => rect(x, y, 0.0, 0.0),
        }
    }
    fn side(&self, share: f32) -> Option<Bounds<Pixels>> {
        let (x, y, w, h) = parts(self.body);
        match self.front {
            TestTab::Output => None,
            _ if self.two => { let from = (w * share).round() + 1.0; Some(rect(x + from, y, w - from, h)) }
            TestTab::Tests => None,
            TestTab::Details => Some(self.body),
        }
    }
}

fn fits(b: Bounds<Pixels>, row_h: f32, head: f32) -> usize {
    if b.size.width <= px(0.0) { return 0 }
    ((f32::from(b.size.height) - head) / row_h).floor().max(0.0) as usize
}

impl TestPanelLayout {
    fn contains(&self, at: gpui::Point<Pixels>) -> bool {
        self.tab_row.contains(&at) || self.front != TestTab::Output && self.body.contains(&at)
    }
}

impl ReaderView {
    fn test_list_share(&self) -> f32 {
        self.layout.results_list_permille.map_or(0.45, |k| (k as f32 / 1000.0).clamp(0.15, 0.85))
    }

    fn test_panel_shape(&self) -> Option<Shape> {
        let state = self.session.state();
        let debug = state.debug().map(|d| d.tab).filter(|t| matches!(t, DebugTab::Tests | DebugTab::TestDetails));
        let (bounds, header, front) = match (self.test_panel.area, debug) {
            (Some(area), Some(tab)) => (area, 0.0, if tab == DebugTab::Tests { TestTab::Tests } else { TestTab::Details }),
            _ => (self.panel_bounds(Panel::Run)?, tabs_h(), state.test_tab()),
        };
        let (x, y, w, h) = parts(bounds);
        let two = w >= TWO_COLUMNS;
        let tabs = if header > 0.0 { state.test_tabs(two) } else { Vec::new() };
        if header > 0.0 && tabs.is_empty() { return None }
        let header = header.min(h);
        let bar = window_tabs_h().min(h - header);
        Some(Shape { bar: rect(x, y + header, w, bar), body: rect(x, y + header + bar, w, h - header - bar), tabs, front, two })
    }

    /// The results as they lie in the Run window or the Debug window; `None` where neither shows them.
    pub fn test_panel_layout(&self) -> Option<TestPanelLayout> {
        let shape = self.test_panel_shape()?;
        let (state, k) = (self.session.state(), ui_scale(1.0));
        let (bx, by, bw, bh) = parts(shape.bar);
        let mut x = bx + 6.0 * k;
        let tabs: Vec<_> = shape.tabs.iter().map(|t| {
            let w = self.ui.width(t.label(), ui_size(), false) + 24.0 * k;
            let b = rect(x, by, w.min(bx + bw - x), bh);
            x += w;
            (b, *t)
        }).collect();
        // The counts come before the buttons: those are commands too, and go where both do not fit.
        let (mut right, room) = (bx + bw - 6.0 * k, x + 150.0 * k);
        let mut buttons = Vec::new();
        let width = |id| self.ui.width(button_label(id), small(), false) + 16.0 * k;
        let (again, only) = (CommandId::RerunFailedTests, CommandId::ShowFailedTestsOnly);
        for id in [only, again] {
            if right - width(again) - if id == only { width(only) } else { 0.0 } < room { continue }
            right -= width(id);
            buttons.insert(0, (rect(right, by, width(id), bh), id));
        }
        let share = self.test_list_share();
        let (list, side) = (shape.list(share), shape.side(share));
        let (lx, ly, lw, _) = parts(list);
        let shown = fits(list, pane_row_h(), 0.0);
        let total = state.test_rows().len();
        let first = self.test_panel.first.min(total.saturating_sub(shown));
        let rows = (first..total).take(shown).map(|i| (rect(lx, ly + (i - first) as f32 * pane_row_h(), lw, pane_row_h()), i)).collect();
        let lines = self.test_panel.wrapped.as_ref().map_or(&[][..], |w| &w.lines);
        let side_shown = side.map_or(0, |b| fits(b, line_h(), side_head()));
        let side_first = self.test_panel.side_first.min(lines.len().saturating_sub(side_shown));
        let details = side.map(parts).map_or_else(Vec::new, |(x, y, w, _)| {
            lines.iter().enumerate().skip(side_first).take(side_shown).filter_map(|(i, l)| Some((rect(x, y + side_head() + (i - side_first) as f32 * line_h(), w, line_h()), l.detail?))).collect()
        });
        Some(TestPanelLayout { tab_row: shape.bar, tabs, buttons, heading: rect(x + 6.0 * k, by, right - x - 12.0 * k, bh), list, rows, side, details, body: shape.body, front: shape.front, two: shape.two, first, side_first })
    }

    /// Before a frame: the details in lines of the width they have, the scrolled places within what there is, and the clock on
    /// while it shows.
    pub(super) fn sync_test_panel(&mut self, cx: &mut Context<Self>) {
        if !self.session.state().test_clock_runs() { self.test_panel.clock = None }
        else if self.test_panel.clock.is_none() {
            self.test_panel.clock = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() { break }
            }));
        }
        let Some(shape) = self.test_panel_shape().filter(|s| s.front != TestTab::Output) else {
            (self.test_panel.wrapped, self.test_panel.hot) = (None, None);
            return;
        };
        let share = self.test_list_share();
        let (list, side) = (shape.list(share), shape.side(share));
        let (state, panel) = (self.session.state(), &mut self.test_panel);
        let selected = state.test_row().and_then(|i| Some((state.test_rows().get(i)?.key.clone(), i)));
        let same = selected.as_ref().map(|s| &s.0) == panel.seen.as_ref().map(|s| &s.0);
        if !same { (panel.follow, panel.side_first) = (true, 0) }
        else if panel.follow && let (Some((_, at)), Some((_, was))) = (&selected, &panel.seen) { panel.first = (panel.first + at).saturating_sub(*was) }
        let shown = fits(list, pane_row_h(), 0.0);
        if shown > 0 {
            if panel.follow && let Some((_, at)) = &selected { panel.first = panel.first.clamp((at + 1).saturating_sub(shown), *at) }
            panel.first = panel.first.min(state.test_rows().len().saturating_sub(shown));
        }
        panel.seen = selected;
        let Some(side) = side else { return };
        let columns = ((f32::from(side.size.width) - 2.0 * side_pad()) / self.char_w).floor().max(0.0) as usize;
        let of = (panel.seen.as_ref().map(|s| s.0.clone()), state.test_results().revision(), columns);
        if panel.wrapped.as_ref().is_none_or(|w| w.of != of) {
            let details = state.test_details();
            let lines = detail_lines(&details, columns);
            panel.wrapped = Some(Wrapped { of, details, lines });
        }
        let total = panel.wrapped.as_ref().map_or(0, |w| w.lines.len());
        panel.side_first = panel.side_first.min(total.saturating_sub(fits(side, line_h(), side_head())));
    }

    /// Whether `at` is on the line between the list and the details, which drags it.
    pub(super) fn on_test_split(&self, at: gpui::Point<Pixels>) -> bool {
        self.test_panel_shape().filter(|s| s.two && s.front != TestTab::Output && s.body.contains(&at))
            .is_some_and(|s| (f32::from(at.x) - f32::from(s.list(self.test_list_share()).right())).abs() <= 3.0)
    }

    /// The share of the window that the list has with its right edge at `x`.
    pub(super) fn test_split_share(&self, x: f32) -> Option<f32> {
        let (left, _, width, _) = parts(self.test_panel_shape().filter(|s| s.two && s.front != TestTab::Output)?.body);
        Some((x - left) / width.max(1.0))
    }

    pub(super) fn test_button_at(&self, at: gpui::Point<Pixels>) -> Option<CommandId> {
        self.test_panel_layout()?.buttons.into_iter().find(|(b, _)| b.contains(&at)).map(|(_, id)| id)
    }

    /// The pointer moved: a line that opens something is pressed like a link.
    pub(super) fn test_panel_hover(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let over = if self.modal.is_some() { None } else { self.test_panel_layout().and_then(|l| l.details.into_iter().find(|(b, _)| b.contains(&at)).map(|(_, i)| i)) };
        let hot = over.filter(|i| self.test_panel.wrapped.as_ref().is_some_and(|w| w.details.get(*i).is_some_and(Detail::opens)));
        if hot != self.test_panel.hot { self.test_panel.hot = hot; cx.notify(); }
    }
    pub(super) fn test_link_hovered(&self) -> bool { self.modal.is_none() && self.test_panel.hot.is_some() }

    fn tests(&mut self, command: TestCommand, cx: &mut Context<Self>) {
        self.dispatch(Command::Tests(command), cx);
    }

    /// Brings `tab` to the front of the window the results are in.
    fn show_test_tab(&mut self, tab: TestTab, cx: &mut Context<Self>) {
        let hosted = self.test_panel_shape().is_some_and(|s| s.tabs.is_empty());
        let debug = match tab { TestTab::Tests => DebugTab::Tests, TestTab::Details => DebugTab::TestDetails, TestTab::Output => DebugTab::Output };
        if hosted { self.dispatch(Command::Debug(DebugCommand::Tab(debug)), cx) } else { self.tests(TestCommand::Tab(tab), cx) }
    }

    /// The keys go to the results, in whichever window they are.
    fn take_test_keys(&mut self, hosted: bool, cx: &mut Context<Self>) {
        self.cancel_input(true, cx);
        self.tree_focus = false;
        self.results_focus = hosted;
        if hosted {
            self.debug_focus = debug_panel::DebugFocus::List;
            self.blur_terminal(cx);
        } else { self.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx) }
        self.say_debug_keys();
    }

    /// The keys go back to the editor.
    fn leave_test_keys(&mut self, cx: &mut Context<Self>) {
        self.results_focus = false;
        self.blur_terminal(cx);
        self.say_debug_keys();
        cx.notify();
    }

    fn open_test(&mut self, command: TestCommand, cx: &mut Context<Self>) {
        self.tests(command, cx);
        self.leave_test_keys(cx);
    }

    fn open_test_detail(&mut self, at: usize, cx: &mut Context<Self>) {
        self.tests(TestCommand::SelectDetail(at), cx);
        match self.session.state().test_details().get(at) {
            Some(Detail::Place { .. } | Detail::Frame { .. }) => self.open_test(TestCommand::OpenDetail(at), cx),
            Some(Detail::Difference) => self.tests(TestCommand::OpenDetail(at), cx),
            _ => {}
        }
    }

    /// A press on the results: true when it was theirs.
    pub(super) fn test_panel_click(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let right = ev.button == MouseButton::Right;
        if self.modal.as_ref().is_some_and(|m| !right || !matches!(m, Modal::Context { .. })) || self.on_terminal_edge(ev.position) { return false }
        let Some(l) = self.test_panel_layout().filter(|l| l.contains(ev.position)) else { return false };
        let at = ev.position;
        cx.stop_propagation();
        if right { self.modal = None }
        else if self.on_test_split(at) { self.drag = Some(Drag::ResultsList); return true }
        self.take_test_keys(l.tabs.is_empty(), cx);
        if let Some(&(b, i)) = l.rows.iter().find(|(b, _)| b.contains(&at)) {
            self.test_panel.in_details = false;
            if right {
                self.tests(TestCommand::Select(i), cx);
                self.modal = Some(Modal::Context { entries: self.session.state().test_row_menu(), at: 0, x: f32::from(at.x), y: f32::from(at.y), scroll: 0.0 });
            } else if let Some((depth, open)) = self.session.state().test_rows().get(i).and_then(|r| Some((r.depth, r.open?))) && {
                let ((from, width), dx) = (chevron_span(depth as usize), f32::from(at.x - b.left()));
                (from - 2.0..from + width + 2.0).contains(&dx)
            } { self.tests(TestCommand::Fold(i, !open), cx) }
            else if ev.click_count >= 2 { self.open_test(TestCommand::Open(i), cx) }
            else { self.tests(TestCommand::Select(i), cx) }
        } else if right { cx.notify() }
        else if let Some((_, tab)) = l.tabs.iter().find(|(b, _)| b.contains(&at)) { self.show_test_tab(*tab, cx) }
        else if let Some((_, id)) = l.buttons.iter().find(|(b, _)| b.contains(&at)) {
            match self.session.disabled(*id) { Some(why) => self.dispatch(Command::Notice(why.into()), cx), None => self.run(*id, window, cx) }
        } else if l.side.is_some_and(|b| b.contains(&at)) {
            self.test_panel.in_details = true;
            if let Some((_, i)) = l.details.iter().find(|(b, _)| b.contains(&at)) { self.open_test_detail(*i, cx) }
        }
        cx.notify();
        true
    }

    /// The wheel over the results scrolls the column under it: true when it was there.
    pub(super) fn test_panel_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let Some(l) = self.test_panel_layout().filter(|l| l.contains(ev.position)) else { return false };
        self.test_panel.wheel += match ev.delta { ScrollDelta::Pixels(p) => -f32::from(p.y) / line_h(), ScrollDelta::Lines(l) => -l.y * 3.0 };
        let by = self.test_panel.wheel.trunc();
        self.test_panel.wheel -= by;
        let to = |first: usize, total: usize, fits: usize| (first as f32 + by).clamp(0.0, total.saturating_sub(fits) as f32) as usize;
        if l.list.contains(&ev.position) {
            let shown = fits(l.list, pane_row_h(), 0.0);
            let first = to(l.first, self.session.state().test_rows().len(), shown);
            (self.test_panel.first, self.test_panel.follow) = (first, self.session.state().test_row().is_some_and(|at| (first..first + shown).contains(&at)));
        } else if let Some(side) = l.side.filter(|b| b.contains(&ev.position)) {
            self.test_panel.side_first = to(l.side_first, self.test_panel.wrapped.as_ref().map_or(0, |w| w.lines.len()), fits(side, line_h(), side_head()));
        }
        cx.notify();
        true
    }

    /// Whether the details have the keys: their column, or their tab.
    fn in_test_details(&self) -> bool {
        self.test_panel_shape().is_some_and(|s| if s.two { self.test_panel.in_details } else { s.front == TestTab::Details })
    }

    /// Keys while the results have them. All of them end here: none is for the program behind, nor for the text.
    pub(super) fn test_panel_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.say_debug_keys();
        if self.modal.is_some() || !self.session.test_view_has_keys() { return false }
        cx.stop_propagation();
        cx.notify();
        let k = &ev.keystroke;
        let (key, command, alt, shift) = (k.key.as_str(), k.modifiers.control || k.modifiers.platform, k.modifiers.alt, k.modifiers.shift);
        let shape = self.test_panel_shape();
        let hosted = shape.as_ref().is_some_and(|s| s.tabs.is_empty());
        if alt && !command && let Ok(n) = key.parse::<usize>() {
            if hosted { self.debug_tab_keys(key, alt, cx); }
            else if let Some(tab) = n.checked_sub(1).and_then(|n| shape?.tabs.get(n).copied()) { self.show_test_tab(tab, cx) }
            return true;
        }
        if !command && !alt {
            match key {
                "f10" if !shift => { self.modal = Some(Modal::Commands { at: 0 }); return true }
                "escape" => { self.leave_test_keys(cx); return true }
                "tab" => {
                    let to = !self.in_test_details();
                    if shape.is_some_and(|s| !s.two) { self.show_test_tab(if to { TestTab::Details } else { TestTab::Tests }, cx) }
                    self.test_panel.in_details = to;
                    if to && self.session.state().test_detail().is_none() { self.choose_test_detail(|all, _| all.first().copied(), cx) }
                    return true;
                }
                _ if !shift && if self.in_test_details() { self.test_detail_key(key, cx) } else { self.test_list_key(key, cx) } => return true,
                _ => {}
            }
        }
        // Looking for something is for the program's text, which then shows.
        if command && !alt && !shift && !hosted && key == "f" { self.run(CommandId::FindTerminal, window, cx) }
        else if let Some(id) = self.key_command(ev) {
            match self.session.disabled(id) { Some(why) => self.dispatch(Command::Notice(why.into()), cx), None => self.run(id, window, cx) }
        }
        true
    }

    fn test_list_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let (state, page) = (self.session.state(), self.test_panel_layout().map_or(1, |l| l.rows.len()).max(1));
        let rows = state.test_rows();
        let (at, last) = (state.test_row(), rows.len().saturating_sub(1));
        let row = at.and_then(|i| rows.get(i));
        let to = match key {
            "up" => at.map_or(0, |a| a.saturating_sub(1)),
            "down" => at.map_or(0, |a| (a + 1).min(last)),
            "home" => 0,
            "end" => last,
            "pageup" => at.unwrap_or(0).saturating_sub(page),
            "pagedown" => (at.unwrap_or(0) + page).min(last),
            "right" | "left" | "enter" => {
                let (Some(at), Some(row)) = (at, row) else { return true };
                match (key, row.open) {
                    ("enter", _) => { self.open_test(TestCommand::Open(at), cx); return true }
                    ("right", Some(false)) | ("left", Some(true)) => { let open = key == "right"; self.tests(TestCommand::Fold(at, open), cx); return true }
                    ("right", Some(true)) => (at + 1).min(last),
                    ("right", None) => return true,
                    _ => rows[..at].iter().rposition(|r| r.depth < row.depth).unwrap_or(at),
                }
            }
            _ => return false,
        };
        self.tests(TestCommand::Select(to), cx);
        true
    }

    /// Chooses the line of the details that `pick` finds among those that open something, and brings it into view.
    fn choose_test_detail(&mut self, pick: impl Fn(&[usize], Option<usize>) -> Option<usize>, cx: &mut Context<Self>) {
        let state = self.session.state();
        let opens: Vec<usize> = state.test_details().iter().enumerate().filter(|(_, d)| d.opens()).map(|(i, _)| i).collect();
        let Some(to) = pick(&opens, state.test_detail().and_then(|at| opens.iter().position(|i| *i == at))) else { return };
        self.tests(TestCommand::SelectDetail(to), cx);
        let shown = self.test_panel_layout().and_then(|l| l.side).map_or(0, |b| fits(b, line_h(), side_head()));
        if let Some(line) = self.test_panel.wrapped.as_ref().and_then(|w| w.lines.iter().position(|l| l.detail == Some(to))) && shown > 0 {
            self.test_panel.side_first = self.test_panel.side_first.clamp((line + 1).saturating_sub(shown), line);
        }
    }

    fn test_detail_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let page = self.test_panel_layout().and_then(|l| l.side).map_or(1, |b| fits(b, line_h(), side_head())).max(1);
        match key {
            "up" => self.choose_test_detail(|all, at| all.get(at.unwrap_or(0).saturating_sub(1)).copied(), cx),
            "down" => self.choose_test_detail(|all, at| all.get(at.map_or(0, |a| (a + 1).min(all.len() - 1))).copied(), cx),
            "home" => { self.choose_test_detail(|all, _| all.first().copied(), cx); self.test_panel.side_first = 0 }
            "end" => { self.choose_test_detail(|all, _| all.last().copied(), cx); self.test_panel.side_first = usize::MAX }
            "pageup" => self.test_panel.side_first = self.test_panel.side_first.saturating_sub(page),
            "pagedown" => self.test_panel.side_first = self.test_panel.side_first.saturating_add(page),
            "enter" => if let Some(at) = self.session.state().test_detail() { self.open_test_detail(at, cx) },
            _ => return false,
        }
        true
    }

    pub(super) fn test_panel_paint(&self) -> Option<TestPaint> {
        let layout = self.test_panel_layout()?;
        let state = self.session.state();
        let keys = self.session.test_view_has_keys() && self.modal.is_none();
        let wrapped = self.test_panel.wrapped.as_ref();
        let lines = wrapped.map_or(&[][..], |w| &w.lines);
        let details = |l: &DetailLine| Some(wrapped?.details.get(l.detail?)?.clone()).filter(|d| !matches!(d, Detail::Message(_)));
        Some(TestPaint {
            heading: state.test_heading(),
            rows: layout.rows.iter().filter_map(|(_, i)| state.test_rows().get(*i).cloned()).collect(),
            total: state.test_rows().len(),
            selected: state.test_row(),
            lines: lines.iter().skip(layout.side_first).take(layout.side.map_or(0, |b| fits(b, line_h(), side_head()))).map(|l| (l.clone(), details(l))).collect(),
            lines_total: lines.len(),
            detail: state.test_detail(),
            hot: self.test_panel.hot,
            keys: (keys && !self.in_test_details(), keys && self.in_test_details()),
            note: state.test_list_note(),
            only: state.failed_tests_only(),
            disabled: layout.buttons.iter().filter(|(_, id)| self.session.disabled(*id).is_some()).map(|(_, id)| *id).collect(),
            char_w: self.char_w,
            layout,
        })
    }
}

/// What a frame shows of the results.
pub(super) struct TestPaint {
    layout: TestPanelLayout,
    heading: (Option<Mark>, String),
    rows: Vec<Row>,
    total: usize,
    selected: Option<usize>,
    lines: Vec<(DetailLine, Option<Detail>)>,
    lines_total: usize,
    detail: Option<usize>,
    hot: Option<usize>,
    /// Whether the list has the keys, and whether the details do.
    keys: (bool, bool),
    note: Option<&'static str>,
    only: bool,
    disabled: Vec<CommandId>,
    char_w: f32,
}

impl TestPaint {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32, bars: &frame::Bars) {
        let at = |b: Bounds<Pixels>| Bounds { origin: b.origin + gpui::point(px(x0), px(y0)), size: b.size };
        let (l, k, ui) = (&self.layout, ui_scale(1.0), &bars.ui);
        let tab_row = at(l.tab_row);
        let (bx, by, bw, bh) = parts(tab_row);
        window.with_content_mask(Some(gpui::ContentMask { bounds: tab_row }), |window| {
            lenz_gpui::fill(window, bx, by, bw, bh, p.bg);
            let ink = p.ink(p.bg);
            let mouse = window.mouse_position();
            for (b, tab) in &l.tabs {
                let b = at(*b);
                let (x, y, w, h) = parts(b);
                let current = *tab == l.front || l.two && *tab == TestTab::Tests && l.front == TestTab::Details;
                if !current && b.contains(&mouse) { lenz_gpui::ui::round(window, x + 2.0 * k, y + 3.0 * k, w - 4.0 * k, h - 6.0 * k, 5.0, lenz_content::theme::mix(p.bg, p.fg, 0.08)) }
                if current { lenz_gpui::fill(window, x + 8.0 * k, y + h - 2.0, w - 16.0 * k, 2.0, p.accent) }
                ui.text(window, cx, x + 12.0 * k, y, h, tab.label(), ui_size(), current, if current { ink.strong } else { ink.secondary });
            }
            let (mut x, y, w, h) = parts(at(l.heading));
            let end = x + w;
            if w > 24.0 * k {
                if let Some(mark) = self.heading.0 {
                    paint_run_mark(window, x + 7.0 * k, y + h / 2.0, line_h() * 0.85, mark, p.readable_on(mark.color(p), p.bg));
                    x += 20.0 * k;
                }
                ui.text(window, cx, x, y, h, &ui.fit(&self.heading.1, ui_size(), false, end - x), ui_size(), false, ink.normal);
            }
            for (b, id) in &l.buttons {
                if *id == CommandId::ShowFailedTestsOnly && self.only {
                    let (x, y, w, h) = parts(at(*b));
                    let side = ui_scale(lenz_gpui::ui::SMALL_BUTTON_H).min(h);
                    lenz_gpui::ui::round(window, x, y + (h - side) / 2.0, w, side, 5.0, bars.chrome.on);
                }
                bars.paint_heading_button(window, cx, x0, y0, *b, *id, button_label(*id), !self.disabled.contains(id));
            }
            lenz_gpui::fill(window, bx, by + bh - 1.0, bw, 1.0, p.border);
        });
        if l.front == TestTab::Output { return }
        let body = at(l.body);
        let ground = p.sidebar_bg;
        window.with_content_mask(Some(gpui::ContentMask { bounds: body }), |window| {
            let (x, y, w, h) = parts(body);
            lenz_gpui::fill(window, x, y, w, h, ground);
        });
        let list = at(l.list);
        window.with_content_mask(Some(gpui::ContentMask { bounds: list }), |window| {
            let (x, y, w, h) = parts(list);
            if let Some(note) = self.note { ui.text(window, cx, x + side_pad(), y, pane_row_h(), &ui.fit(note, ui_size(), false, w - 2.0 * side_pad()), ui_size(), false, p.ink(ground).secondary) }
            for ((b, i), row) in l.rows.iter().zip(&self.rows) { self.paint_row(window, cx, m, p, ui, at(*b), row, self.selected == Some(*i)) }
            lenz_gpui::popup::scrollbar(window, x, y, w, h, lenz_gpui::popup::Scrolled { total: self.total, first: l.first, visible: l.rows.len() }, p);
        });
        let Some(side) = l.side.map(at) else { return };
        window.with_content_mask(Some(gpui::ContentMask { bounds: side }), |window| {
            let (x, y, w, h) = parts(side);
            for (n, (line, detail)) in self.lines.iter().enumerate() {
                let (row_y, chosen) = (y + side_head() + n as f32 * line_h(), line.detail.is_some() && line.detail == self.detail);
                let fill = if self.keys.1 { p.menu_selected(ground) } else { lenz_content::theme::mix(ground, p.fg, 0.08) };
                if chosen { lenz_gpui::popup::row(window, x, row_y, w, line_h(), fill) }
                let on = if chosen { fill } else { ground };
                let ink = p.ink(on);
                let color = match detail {
                    Some(Detail::Name(_)) => ink.strong,
                    Some(Detail::Result { mark, .. }) => mark.map_or(ink.secondary, |mark| p.readable_on(mark.color(p), on)),
                    Some(Detail::Place { .. } | Detail::Difference | Detail::Frame { .. }) => p.readable_on(p.accent, on),
                    Some(Detail::Note(_)) => ink.secondary,
                    Some(Detail::Message(_)) | None => ink.normal,
                };
                if line.text.is_empty() { continue }
                let from = x + side_pad();
                lenz_gpui::text(window, cx, m, from, row_y, &line.text, color);
                if self.hot.is_some() && self.hot == line.detail { lenz_gpui::fill(window, from, row_y + line_h() - 2.0, lenz_content::wrap::width(&line.text) as f32 * self.char_w, 1.0, color) }
            }
            lenz_gpui::popup::scrollbar(window, x, y, w, h, lenz_gpui::popup::Scrolled { total: self.lines_total, first: l.side_first, visible: self.lines.len() }, p);
        });
        if l.two { let (x, y, _, h) = parts(side); lenz_gpui::fill(window, x - 1.0, y, 1.0, h, p.border) }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_row(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, ui: &lenz_gpui::ui::Ui, b: Bounds<Pixels>, row: &Row, selected: bool) {
        use lenz_gpui::icons as glyphs;
        let ((x, y, w, h), k) = (parts(b), ui_scale(1.0));
        let ground = match (selected, self.keys.0) { (true, true) => p.menu_selected(p.sidebar_bg), (true, false) => lenz_content::theme::mix(p.sidebar_bg, p.fg, 0.08), _ => p.sidebar_bg };
        if selected { lenz_gpui::popup::row(window, x, y, w, h, ground) }
        let ink = p.ink(ground);
        let ((from, wide), icon) = (chevron_span(row.depth as usize), 14.0 * k);
        if let Some(open) = row.open { ui.icon(window, cx, x + from + (wide - icon) / 2.0, y, h, if open { glyphs::CHEVRON_DOWN } else { glyphs::CHEVRON_RIGHT }, icon, ink.secondary) }
        let mut at = x + from + wide + 4.0 * k;
        if let Some(mark) = row.mark { paint_run_mark(window, at + 6.0 * k, y + h / 2.0, line_h() * 0.8, mark, p.readable_on(mark.color(p), ground)) }
        at += 20.0 * k;
        // Its time at the right; without a result, that it has none.
        let end = row.time.map(shown_time).unwrap_or_else(|| if row.mark.is_none() { row.note.to_owned() } else { String::new() });
        let mut right = x + w - 12.0 * k;
        let end_w = ui.width(&end, small(), false);
        if !end.is_empty() && right - end_w > at + 6.0 * self.char_w {
            ui.text(window, cx, right - end_w, y, h, &end, small(), false, ink.secondary);
            right -= end_w + 10.0 * k;
        }
        let name = code_core::chrome::ellipsize(&row.name, ((right - at) / self.char_w).max(0.0) as usize);
        lenz_gpui::text(window, cx, m, at, y + (h - line_h()) / 2.0, &name, if row.mark.is_none() { ink.secondary } else { ink.normal });
    }
}
