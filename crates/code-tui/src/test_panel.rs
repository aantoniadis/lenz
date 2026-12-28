//! The results of a test run in the Run and Debug windows in a terminal, as the desktop draws them: a row with the run's tabs and
//! counts, the list of files, groups and tests, and beside it (in a narrow window on a tab of its own) what is known of the
//! selected one. Tab moves the keys between the two, Alt+1… choose a tab. The core has the rows, the selection and the details.
use crate::app::{App, Focus, Prompt};
use crate::render::{Geometry, debug_pane::window_tabs, fill, style};
use code_core::session::{Command, CommandId, DebugCommand, DebugTab, Detail, DetailLine, TestCommand, TestTab, detail_lines};
use code_core::terminal::{Command as Terminal, Panel};
use code_core::test_results::Mark;
use code_core::test_view::{Row, RowKey, shown_time};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::theme::Palette;
use lenz_terminal_ui::frame::{self, text};
use ratatui::{buffer::Buffer, layout::{Position, Rect}, style::Modifier};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

/// From this width on the details stand beside the list, as the Debug window's variables beside the frames.
const TWO_COLUMNS: u16 = 64;
/// How often the time of a run is drawn anew.
pub(crate) const CLOCK: Duration = Duration::from_millis(500);

#[derive(Default)]
pub(crate) struct TestPanel {
    /// The details have the keys, not the list.
    in_details: bool,
    /// The first row and the first line of the details that show.
    first: usize,
    pub(crate) side_first: usize,
    /// The selected row and where it was in the list, and whether it is kept in view.
    seen: Option<(RowKey, usize)>,
    follow: bool,
    wrapped: Option<Wrapped>,
    /// When to draw again, while a run's time shows and moves.
    pub(crate) clock: Option<Instant>,
}

/// The selected row's details in lines, and what they were made for: the row, the results' revision and the columns.
struct Wrapped {
    of: (Option<RowKey>, u64, usize),
    details: Vec<Detail>,
    lines: Vec<DetailLine>,
}

/// Where the results were drawn, for keys and clicks.
#[derive(Default, Debug)]
pub(crate) struct TestPanelGeometry {
    /// All that is theirs: beside a program's own text the row of tabs alone.
    pub area: Rect,
    pub tab_row: Rect,
    /// None in the Debug window, whose own tabs name them.
    pub tabs: Vec<(Rect, TestTab)>,
    pub buttons: Vec<(Rect, CommandId)>,
    pub list: Rect,
    /// The rows that show, each with its place in the core's.
    pub rows: Vec<(Rect, usize)>,
    pub side: Rect,
    /// The lines of the details that show, each with the detail it is of.
    pub details: Vec<(Rect, usize)>,
}

fn button_label(id: CommandId) -> &'static str {
    if id == CommandId::ShowFailedTestsOnly { " Failed only " } else { " Rerun Failed " }
}

impl App {
    /// Draws the last run's results in `area`, below the window's heading; `hosted`: in the Debug window. Beside a program's own
    /// text only the row of tabs is theirs.
    pub(crate) fn draw_tests(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, area: Rect, hosted: bool, p: &Palette) {
        let state = self.session.state();
        let two = area.width >= TWO_COLUMNS;
        let front = match state.debug().map(|d| d.tab) { Some(DebugTab::TestDetails) if hosted => TestTab::Details, _ if hosted => TestTab::Tests, _ => state.test_tab() };
        let tabs = if hosted { Vec::new() } else { state.test_tabs(two) };
        let bar = Rect { height: area.height.min(1), ..area };
        let body = Rect { y: bar.bottom(), height: area.height - bar.height, ..area };
        let mut g = TestPanelGeometry { area: if front == TestTab::Output { bar } else { area }, tab_row: bar, ..Default::default() };
        self.draw_test_heading(frame.buffer_mut(), &mut g, bar, &tabs, if two && front == TestTab::Details { TestTab::Tests } else { front }, p);
        if front != TestTab::Output {
            let share = self.list_share(body.width);
            (g.list, g.side) = match front {
                _ if two => (Rect { width: share, ..body }, Rect { x: body.x + share + 1, width: body.width - share - 1, ..body }),
                TestTab::Details => (Rect::default(), body),
                _ => (body, Rect::default()),
            };
            self.sync_tests(&g);
            let buf = frame.buffer_mut();
            fill(buf, body, style(p.fg, p.sidebar_bg));
            if two { for y in body.y..body.bottom() { buf[(g.list.right(), y)].set_symbol("│").set_style(style(p.border, p.sidebar_bg)); } }
            self.draw_test_list(buf, &mut g, p);
            self.draw_test_details(buf, &mut g, p);
        }
        geometry.test_panel = g;
    }

    /// The run's tabs, its counts and its buttons. The counts come before the buttons: those are commands too, and go where both
    /// do not fit; so do the tabs' keys.
    fn draw_test_heading(&self, buf: &mut Buffer, g: &mut TestPanelGeometry, row: Rect, tabs: &[TestTab], front: TestTab, p: &Palette) {
        fill(buf, row, style(p.fg, p.sidebar_bg));
        if row.is_empty() { return }
        let (mark, counts) = self.session.state().test_heading();
        let width = |id| button_label(id).width() as u16 + 1;
        let labels: u16 = tabs.iter().map(|t| t.label().width() as u16 + 4).sum();
        let mut free = row.width.saturating_sub(labels + counts.width() as u16 + 4);
        let (again, only) = (CommandId::RerunFailedTests, CommandId::ShowFailedTestsOnly);
        let mut right = row.right();
        for id in [only, again] {
            let needs = width(again) + if id == only { width(only) } else { 0 };
            if free < needs { continue }
            right -= width(id);
            g.buttons.insert(0, (Rect::new(right, row.y, width(id) - 1, 1), id));
        }
        free -= row.right() - right;
        g.tabs = window_tabs(buf, row, tabs.iter().map(|t| (*t, t.label(), *t == front)), free >= tabs.len() as u16 * 6, p);
        let mut x = g.tabs.last().map_or(row.x + 1, |(r, _)| r.right() + 2);
        if let Some(mark) = mark { x = text(buf, x, row.y, right, &format!("{} ", mark.glyph()), style(p.readable_on(mark.color(p), p.sidebar_bg), p.sidebar_bg)) }
        text(buf, x, row.y, right, &frame::fit(&counts, right.saturating_sub(x + 1)), style(p.fg, p.sidebar_bg));
        for (r, id) in &g.buttons {
            let look = if self.session.disabled(*id).is_some() { style(p.dim, p.sidebar_bg) }
                else if *id == only && self.session.state().failed_tests_only() { frame::on(p) }
                else { style(p.fg, p.sidebar_bg) };
            text(buf, r.x, r.y, r.right(), button_label(*id), look);
        }
    }

    /// Before a frame: the details in lines of the width they have, and the scrolled places within what there is.
    fn sync_tests(&mut self, g: &TestPanelGeometry) {
        let (state, panel) = (self.session.state(), &mut self.test_panel);
        let selected = state.test_row().and_then(|i| Some((state.test_rows().get(i)?.key.clone(), i)));
        let same = selected.as_ref().map(|s| &s.0) == panel.seen.as_ref().map(|s| &s.0);
        if !same { (panel.follow, panel.side_first) = (true, 0) }
        else if panel.follow && let (Some((_, at)), Some((_, was))) = (&selected, &panel.seen) { panel.first = (panel.first + at).saturating_sub(*was) }
        let shown = usize::from(g.list.height);
        if shown > 0 {
            if panel.follow && let Some((_, at)) = &selected { panel.first = panel.first.clamp((at + 1).saturating_sub(shown), *at) }
            panel.first = panel.first.min(state.test_rows().len().saturating_sub(shown));
        }
        panel.seen = selected;
        if g.side.is_empty() { return }
        // A cell of air at the left, one at the right before the scrollbar's.
        let columns = usize::from(g.side.width.saturating_sub(3));
        let of = (panel.seen.as_ref().map(|s| s.0.clone()), state.test_results().revision(), columns);
        if panel.wrapped.as_ref().is_none_or(|w| w.of != of) {
            let details = state.test_details();
            let lines = detail_lines(&details, columns);
            panel.wrapped = Some(Wrapped { of, details, lines });
        }
        panel.side_first = panel.side_first.min(panel.lines().saturating_sub(usize::from(g.side.height)));
    }

    fn draw_test_list(&self, buf: &mut Buffer, g: &mut TestPanelGeometry, p: &Palette) {
        let (state, list) = (self.session.state(), g.list);
        if list.is_empty() { return }
        if let Some(note) = state.test_list_note() { text(buf, list.x + 1, list.y, list.right(), note, style(p.dim, p.sidebar_bg)); }
        let keys = self.session.test_view_has_keys() && self.modal.is_none() && !(self.test_panel.in_details && !g.side.is_empty());
        for (n, (i, row)) in state.test_rows().iter().enumerate().skip(self.test_panel.first).take(usize::from(list.height)).enumerate() {
            let r = Rect::new(list.x, list.y + n as u16, list.width, 1);
            draw_row(buf, r, row, (state.test_row() == Some(i)).then_some(keys), p);
            g.rows.push((r, i));
        }
        lenz_terminal_ui::scroll_thumb(buf, list.right() - 1, list.y, list.height, (state.test_rows().len(), self.test_panel.first, usize::from(list.height)), style(p.dim, p.sidebar_bg));
    }

    fn draw_test_details(&self, buf: &mut Buffer, g: &mut TestPanelGeometry, p: &Palette) {
        let (side, Some(w)) = (g.side, &self.test_panel.wrapped) else { return };
        if side.is_empty() { return }
        let keys = self.session.test_view_has_keys() && self.modal.is_none() && (self.test_panel.in_details || g.list.is_empty());
        for (n, line) in w.lines.iter().skip(self.test_panel.side_first).take(usize::from(side.height)).enumerate() {
            let r = Rect::new(side.x, side.y + n as u16, side.width, 1);
            let chosen = line.detail.is_some() && line.detail == self.session.state().test_detail();
            let bg = if chosen { p.selected_bg } else { p.sidebar_bg };
            if chosen { fill(buf, r, frame::on(p)) }
            let look = match line.detail.and_then(|i| w.details.get(i)) {
                Some(Detail::Name(_)) => style(p.fg, bg).add_modifier(Modifier::BOLD),
                Some(Detail::Result { mark, .. }) => style(mark.map_or(p.dim, |mark| p.readable_on(mark.color(p), bg)), bg),
                Some(Detail::Place { .. } | Detail::Difference | Detail::Frame { .. }) => style(p.readable_on(p.accent, bg), bg),
                Some(Detail::Note(_)) => style(p.dim, bg),
                Some(Detail::Message(_)) | None => style(p.fg, bg),
            };
            text(buf, r.x + 1, r.y, r.right(), &line.text, look);
            if chosen && keys { frame::mark(buf, r.x, r.y, p) }
            if let Some(i) = line.detail { g.details.push((r, i)) }
        }
        lenz_terminal_ui::scroll_thumb(buf, side.right() - 1, side.y, side.height, (w.lines.len(), self.test_panel.side_first, usize::from(side.height)), style(p.dim, p.sidebar_bg));
    }

    /// Whether the results have the keys, as the core says it once it knows of the Debug window's.
    pub(crate) fn tests_have_keys(&mut self) -> bool {
        self.say_debug_keys();
        self.modal.is_none() && !self.log_focus && self.session.test_view_has_keys()
    }

    /// Whether they are drawn in the Debug window.
    fn tests_hosted(&self) -> bool { self.layout.test_panel.tabs.is_empty() }

    fn tests(&mut self, command: TestCommand) { self.dispatch(Command::Tests(command)); }

    /// Brings `tab` to the front of the window the results are in.
    fn show_test_tab(&mut self, tab: TestTab) {
        let debug = match tab { TestTab::Tests => DebugTab::Tests, TestTab::Details => DebugTab::TestDetails, TestTab::Output => DebugTab::Output };
        if self.tests_hosted() { self.dispatch(Command::Debug(DebugCommand::Tab(debug))) } else { self.tests(TestCommand::Tab(tab)) }
    }

    /// The keys go to the results, in whichever window they are.
    fn take_test_keys(&mut self) {
        self.log_focus = false;
        if self.tests_hosted() {
            (self.focus, self.debug_focus) = (Focus::Results, crate::debug_panel::DebugFocus::List);
            self.terminal_command(Terminal::Focus(false));
        } else { self.terminal_command(Terminal::Show(Panel::Run)) }
        self.say_debug_keys();
    }

    /// The keys go back to the editor.
    fn leave_test_keys(&mut self) {
        self.focus = Focus::Text;
        self.terminal_command(Terminal::Focus(false));
        self.say_debug_keys();
    }

    fn open_test(&mut self, command: TestCommand) {
        self.tests(command);
        self.leave_test_keys();
    }

    fn open_test_detail(&mut self, at: usize) {
        self.tests(TestCommand::SelectDetail(at));
        match self.session.state().test_details().get(at) {
            Some(Detail::Place { .. } | Detail::Frame { .. }) => self.open_test(TestCommand::OpenDetail(at)),
            Some(Detail::Difference) => self.tests(TestCommand::OpenDetail(at)),
            _ => {}
        }
    }

    /// The mouse over the results: true when it was for them. A drag that began elsewhere, and its release, are not.
    pub(crate) fn test_panel_mouse(&mut self, event: MouseEvent) -> bool {
        let at = Position::new(event.column, event.row);
        let g = &self.layout.test_panel;
        let (list, side) = (g.list, g.side);
        let row = g.rows.iter().find(|(r, _)| r.contains(at)).copied();
        let right = match event.kind {
            MouseEventKind::Down(button) => button == MouseButton::Right,
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let by = |first: usize, most: usize| if event.kind == MouseEventKind::ScrollUp { first.saturating_sub(3) } else { (first + 3).min(most) };
                if list.contains(at) {
                    let (shown, total) = (usize::from(list.height), self.session.state().test_rows().len());
                    let first = by(self.test_panel.first, total.saturating_sub(shown));
                    (self.test_panel.first, self.test_panel.follow) = (first, self.session.state().test_row().is_some_and(|at| (first..first + shown).contains(&at)));
                } else if side.contains(at) {
                    self.test_panel.side_first = by(self.test_panel.side_first, self.test_panel.lines().saturating_sub(usize::from(side.height)));
                }
                return true;
            }
            _ => return false,
        };
        let (tab, button) = (g.tabs.iter().find(|(r, _)| r.contains(at)).map(|t| t.1), g.buttons.iter().find(|(r, _)| r.contains(at)).map(|b| b.1));
        let detail = g.details.iter().find(|(r, _)| r.contains(at)).map(|d| d.1);
        if !right && !list.is_empty() && !side.is_empty() && at.x == list.right() && list.y <= at.y {
            self.results_list_room = (list.x, side.right() - list.x);
            self.divider_from = self.session.state().layout().results_list_permille.unwrap_or(500);
            self.results_list_drag = Some(self.divider_from);
            return true;
        }
        self.take_test_keys();
        if let Some((r, i)) = row {
            self.test_panel.in_details = false;
            let fold = self.session.state().test_rows().get(i).and_then(|row| Some((row.open?, r.x + 1 + 2 * row.depth as u16)));
            if right {
                self.tests(TestCommand::Select(i));
                let entries = self.session.state().test_row_menu();
                self.prompt(Prompt::Context { x: at.x, y: at.y, entries });
            } else if let Some((open, _)) = fold.filter(|(_, chevron)| *chevron == at.x) { self.tests(TestCommand::Fold(i, !open)) }
            else if crate::app::count_click(&mut self.terminal_clicks, (at.y, at.x)) >= 2 { self.open_test(TestCommand::Open(i)) }
            else { self.tests(TestCommand::Select(i)) }
        } else if right {}
        else if let Some(tab) = tab { self.show_test_tab(tab) }
        else if let Some(id) = button { self.run(id) }
        else if side.contains(at) {
            self.test_panel.in_details = true;
            if let Some(i) = detail { self.open_test_detail(i) }
        }
        true
    }

    /// Keys while the results have them. All of them end here: none is for the program behind, nor for the text.
    pub(crate) fn test_panel_key(&mut self, key: KeyEvent) -> bool {
        if !self.tests_have_keys() { return false }
        let (control, alt) = (key.modifiers.contains(KeyModifiers::CONTROL), key.modifiers.contains(KeyModifiers::ALT));
        let hosted = self.tests_hosted();
        if alt && !control && let KeyCode::Char(c @ '1'..='9') = key.code {
            let n = c as usize - '1' as usize;
            if hosted {
                let tab = self.session.state().debug_tabs(!self.layout.debug_pane.narrow).get(n).copied();
                if let Some(tab) = tab { self.dispatch(Command::Debug(DebugCommand::Tab(tab))) }
            } else if let Some((_, tab)) = self.layout.test_panel.tabs.get(n) { self.show_test_tab(*tab) }
            return true;
        }
        let g = &self.layout.test_panel;
        let two = !g.list.is_empty() && !g.side.is_empty();
        let in_details = if two { self.test_panel.in_details } else { !g.side.is_empty() };
        if !control && !alt {
            match key.code {
                KeyCode::F(10) if key.modifiers.is_empty() => { self.open_navigation(code_core::navigation::Scope::Actions); return true }
                KeyCode::Esc => { self.leave_test_keys(); return true }
                KeyCode::Tab | KeyCode::BackTab => {
                    if !two { self.show_test_tab(if in_details { TestTab::Tests } else { TestTab::Details }) }
                    self.test_panel.in_details = !in_details;
                    if !in_details && self.session.state().test_detail().is_none() { self.choose_test_detail(|all, _| all.first().copied()) }
                    return true;
                }
                _ if key.modifiers.is_empty() && if in_details { self.test_detail_key(key.code) } else { self.test_list_key(key.code) } => return true,
                _ => {}
            }
        }
        // Looking for something is for the program's text, which then shows.
        if control && !alt && !hosted && matches!(key.code, KeyCode::Char('f')) { self.run(CommandId::FindTerminal) }
        else if let Some(id) = crate::app::key_press(key).and_then(|p| self.session.key_command(&p)) { self.run(id) }
        true
    }

    fn test_list_key(&mut self, key: KeyCode) -> bool {
        let (state, page) = (self.session.state(), self.layout.test_panel.rows.len().max(1));
        let rows = state.test_rows();
        let (at, last) = (state.test_row(), rows.len().saturating_sub(1));
        let to = match key {
            KeyCode::Up => at.map_or(0, |a| a.saturating_sub(1)),
            KeyCode::Down => at.map_or(0, |a| (a + 1).min(last)),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::PageUp => at.unwrap_or(0).saturating_sub(page),
            KeyCode::PageDown => (at.unwrap_or(0) + page).min(last),
            KeyCode::Right | KeyCode::Left | KeyCode::Enter => {
                let Some((at, row)) = at.and_then(|i| Some((i, rows.get(i)?))) else { return true };
                match (key, row.open) {
                    (KeyCode::Enter, _) => { self.open_test(TestCommand::Open(at)); return true }
                    (KeyCode::Right, Some(false)) | (KeyCode::Left, Some(true)) => { self.tests(TestCommand::Fold(at, key == KeyCode::Right)); return true }
                    (KeyCode::Right, Some(true)) => (at + 1).min(last),
                    (KeyCode::Right, None) => return true,
                    _ => rows[..at].iter().rposition(|r| r.depth < row.depth).unwrap_or(at),
                }
            }
            _ => return false,
        };
        self.tests(TestCommand::Select(to));
        true
    }

    /// Chooses the line of the details that `pick` finds among those that open something, and brings it into view.
    fn choose_test_detail(&mut self, pick: impl Fn(&[usize], Option<usize>) -> Option<usize>) {
        let state = self.session.state();
        let opens: Vec<usize> = state.test_details().iter().enumerate().filter(|(_, d)| d.opens()).map(|(i, _)| i).collect();
        let Some(to) = pick(&opens, state.test_detail().and_then(|at| opens.iter().position(|i| *i == at))) else { return };
        self.tests(TestCommand::SelectDetail(to));
        let shown = usize::from(self.layout.test_panel.side.height);
        if let Some(line) = self.test_panel.wrapped.as_ref().and_then(|w| w.lines.iter().position(|l| l.detail == Some(to))) && shown > 0 {
            self.test_panel.side_first = self.test_panel.side_first.clamp((line + 1).saturating_sub(shown), line);
        }
    }

    fn test_detail_key(&mut self, key: KeyCode) -> bool {
        let shown = usize::from(self.layout.test_panel.side.height);
        let (page, most) = (shown.max(1), self.test_panel.lines().saturating_sub(shown));
        match key {
            KeyCode::Up => self.choose_test_detail(|all, at| all.get(at.unwrap_or(0).saturating_sub(1)).copied()),
            KeyCode::Down => self.choose_test_detail(|all, at| all.get(at.map_or(0, |a| (a + 1).min(all.len() - 1))).copied()),
            KeyCode::Home => { self.choose_test_detail(|all, _| all.first().copied()); self.test_panel.side_first = 0 }
            KeyCode::End => { self.choose_test_detail(|all, _| all.last().copied()); self.test_panel.side_first = most }
            KeyCode::PageUp => self.test_panel.side_first = self.test_panel.side_first.saturating_sub(page),
            KeyCode::PageDown => self.test_panel.side_first = (self.test_panel.side_first + page).min(most),
            KeyCode::Enter => if let Some(at) = self.session.state().test_detail() { self.open_test_detail(at) },
            _ => return false,
        }
        true
    }
}

impl TestPanel {
    fn lines(&self) -> usize { self.wrapped.as_ref().map_or(0, |w| w.lines.len()) }
}

/// A row: its chevron, its mark and name, and its time at the right (without a result, that it has none), which goes where the
/// name needs the room.
fn draw_row(buf: &mut Buffer, r: Rect, row: &Row, selected: Option<bool>, p: &Palette) {
    let bg = if selected.is_some() { p.selected_bg } else { p.sidebar_bg };
    if selected.is_some() { fill(buf, r, frame::on(p)) }
    let chevron = match row.open { Some(true) => "▾", Some(false) => "▸", None => " " };
    let mut x = text(buf, r.x, r.y, r.right(), &format!(" {}{chevron} ", "  ".repeat(usize::from(row.depth))), style(p.dim, bg));
    if let Some(mark) = row.mark { text(buf, x, r.y, r.right(), &mark.glyph().to_string(), style(p.readable_on(Mark::color(mark, p), bg), bg)); }
    x += 2;
    let end = row.time.map(shown_time).unwrap_or_else(|| if row.mark.is_none() { row.note.to_owned() } else { String::new() });
    // The last cell is the scrollbar's.
    let (mut right, name) = (r.right().saturating_sub(2), row.name.width() as u16);
    if !end.is_empty() && x + name + 2 + end.width() as u16 <= right {
        right -= end.width() as u16;
        text(buf, right, r.y, r.right(), &end, style(p.dim, bg));
    }
    text(buf, x, r.y, right, &frame::fit(&row.name, right.saturating_sub(x)), style(if row.mark.is_none() { p.dim } else { p.fg }, bg));
    if selected == Some(true) { frame::mark(buf, r.x, r.y, p) }
}
