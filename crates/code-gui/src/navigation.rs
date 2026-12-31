//! Pixel layout and input for the core's unified navigation search.
use super::*;
use code_core::navigation::{Chosen, Kind, Scope};

/// The popup's parts at a 13 px interface font: the scopes' row, the query's field, a result, and the line of keys below.
const SCOPES: f32 = 40.0;
const FIELD: f32 = 30.0;
const ROW: f32 = 28.0;
const FOOTER: f32 = 34.0;
const PAD: f32 = 8.0;
/// Results shown at most; a longer list scrolls.
const MOST: usize = 14;
/// The Stop at the end of a running configuration's row.
const STOP: f32 = 24.0;
fn rows_top() -> f32 { ui_scale(SCOPES + FIELD + PAD) }

/// Where Actions' unavailable rows begin, under a heading of their own.
fn unavailable(search: &code_core::navigation::Search) -> Option<usize> {
    if search.scope == Scope::Actions && search.query.trim().is_empty() { search.rows.iter().position(|r| r.disabled.is_some()) } else { None }
}

fn navigation_shortcut(row: &code_core::navigation::Row) -> Option<String> {
    row.shortcut.clone()
}

pub(super) struct Frame {
    bounds: Bounds<Pixels>,
    pub(super) first: usize,
    at: usize,
    char_w: f32,
    ui: lenz_gpui::ui::Ui,
    /// The row the "Not available here" heading stands above.
    heading: Option<usize>,
    scopes: Vec<(f32, f32)>,
    scope: Scope,
    query: String,
    cursor: lenz_content::field_edit::Cursor,
    status: String,
    rows: Vec<code_core::navigation::Row>,
    /// Every result, of which `rows` are the ones on screen.
    total: usize,
    /// The scope tab under the pointer.
    hover_tab: Option<usize>,
}

/// The caret edit a key makes in a one-line text box (Search Everywhere, Search in Project): arrows by character, Alt
/// (macOS's Option) or Ctrl by word, Cmd to the ends, as in a macOS text field; Backspace and Delete take a character,
/// with Alt, Ctrl or Cmd a word. Shift moves the caret alike.
pub(super) fn line_edit_key(ev: &KeyDownEvent) -> Option<code_core::line_edit::Edit> {
    use code_core::line_edit::Edit;
    let m = &ev.keystroke.modifiers;
    let key = ev.keystroke.key.as_str();
    Some(match key {
        "left" | "right" if m.platform && !m.control && !m.alt => if key == "left" { Edit::Start } else { Edit::End },
        "left" if m.alt || m.control => Edit::WordLeft,
        "right" if m.alt || m.control => Edit::WordRight,
        "left" => Edit::Left,
        "right" => Edit::Right,
        "backspace" if m.alt || m.control || m.platform => Edit::BackspaceWord,
        "backspace" => Edit::Backspace,
        "delete" if m.alt || m.control || m.platform => Edit::DeleteWord,
        "delete" => Edit::Delete,
        _ => return None,
    })
}

impl ReaderView {
    pub(super) fn open_navigation(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.double_shift.reset();
        self.dragging = false;
        self.drag = None;
        self.find_focus = None;
        self.crumb_focus = None;
        self.navigation_drawn = None;
        self.modal_seen.set(None);
        self.modal = Some(Modal::Navigation { at: 0, caret: None });
        self.dispatch(Command::SearchEverywhere { scope, query: String::new() }, cx);
    }

    /// A new query or scope: the list starts over at its first row; the caret stays where it is (`None`: the end).
    pub(super) fn update_navigation(&mut self, scope: Scope, query: String, caret: Option<usize>, cx: &mut Context<Self>) {
        self.modal = Some(Modal::Navigation { at: 0, caret });
        self.modal_seen.set(None);
        self.navigation_drawn = None;
        self.dispatch(Command::SearchEverywhere { scope, query }, cx);
    }

    pub(super) fn accept_navigation(&mut self, revision: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Navigation { at, .. }) = self.modal else { return };
        let Some(choice) = self.session.navigation_choice(revision, at) else { return };
        if let Chosen::Command(command @ Command::ActivateNavigation { .. }) = choice {
            return self.dispatch(command, cx);
        }
        self.close_modal(cx);
        match choice {
            Chosen::Command(command) => {
                self.tree_focus = false;
                self.results_focus = false;
                self.dispatch(command, cx);
            },
            Chosen::Action(id) => self.run(id, window, cx),
        }
    }

    pub(super) fn navigation_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        use code_core::line_edit::{self, Edit};
        let Some(search) = self.session.state().navigation() else { return self.close_modal(cx) };
        let (mut query, mut scope, len) = (search.query.clone(), search.scope, search.rows.len());
        let key = ev.keystroke.key.as_str();
        let m = &ev.keystroke.modifiers;
        let ctrl = m.control || m.platform;
        // Stop's key stops the highlighted configuration's program; the list stays.
        if self.key_command(ev) == Some(CommandId::StopLaunch) {
            let Some(Modal::Navigation { at, .. }) = self.modal else { return };
            if let Some(stop) = self.session.navigation_stop(search.revision, at) { self.dispatch(stop, cx); }
            return;
        }
        let scope_shortcut = match (key, ctrl, m.shift, m.alt) {
            ("p", true, false, false) | ("n", true, true, false) => Some(Scope::Files),
            ("n", true, true, true) => Some(Scope::Symbols),
            ("a" | "p", true, true, false) => Some(Scope::Actions),
            ("k", true, false, false) => Some(Scope::All),
            ("e", true, false, false) => Some(Scope::Recent),
            _ => None,
        };
        let Some(Modal::Navigation { at, caret }) = &mut self.modal else { return };
        let mut caret = caret.map_or(query.len(), |c| line_edit::clamp(&query, c));
        if let Some(scope) = scope_shortcut { return self.update_navigation(scope, query, Some(caret), cx); }
        // The query's caret; Delete stays Recent Files' forget-the-row key.
        let edit = line_edit_key(ev).filter(|edit| scope != Scope::Recent || !matches!(edit, Edit::Delete | Edit::DeleteWord));
        if let Some(edit) = edit {
            if line_edit::apply(&mut query, &mut caret, edit) { return self.update_navigation(scope, query, Some(caret), cx); }
            if let Some(Modal::Navigation { caret: shown, .. }) = &mut self.modal { *shown = Some(caret); }
            return cx.notify();
        }
        *at = (*at).min(len.saturating_sub(1));
        let page = self.navigation_drawn.map_or(5, |(_, _, n)| n.max(1));
        match key {
            "escape" => self.close_modal(cx),
            "enter" => self.modal_accept(window, cx),
            "up" => *at = at.saturating_sub(1),
            "down" => *at = (*at + 1).min(len.saturating_sub(1)),
            "pageup" => *at = at.saturating_sub(page),
            "pagedown" => *at = (*at + page).min(len.saturating_sub(1)),
            "home" => *at = 0,
            "end" => *at = len.saturating_sub(1),
            "delete" | "f6" if scope == Scope::Recent => {
                if let Some((revision, ..)) = self.navigation_drawn {
                    let index = *at;
                    self.dispatch(Command::ForgetNavigation { revision, index }, cx);
                }
            }
            "tab" if !scope.standalone() => {
                let i = Scope::ALL.iter().position(|s| *s == scope).unwrap_or(0);
                scope = Scope::ALL[(i + if m.shift { 3 } else { 1 }) % 4];
                self.update_navigation(scope, query, Some(caret), cx);
            }
            "a" if ctrl => { query.clear(); self.update_navigation(scope, query, None, cx); }
            "v" if ctrl => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    line_edit::insert(&mut query, &mut caret, &text);
                    self.update_navigation(scope, query, Some(caret), cx);
                }
            }
            _ => {
                if !ctrl && !m.alt && let Some(text) = ev.keystroke.key_char.as_ref().filter(|s| !s.chars().any(char::is_control)) {
                    line_edit::insert(&mut query, &mut caret, text);
                    self.update_navigation(scope, query, Some(caret), cx);
                }
            }
        }
    }

    /// Results and their heading that fit, as rows; the popup is as tall as what it lists.
    fn navigation_slots(&self) -> usize {
        let listed = self.session.state().navigation().map_or(0, |n| n.rows.len() + usize::from(unavailable(n).is_some()));
        let top = self.pop_top(0.0);
        let room = ((self.height - top - 8.0 - rows_top() - ui_scale(FOOTER)) / ui_scale(ROW)).floor().max(0.0) as usize;
        listed.clamp(1, MOST).min(room)
    }

    pub(super) fn navigation_bounds(&self) -> Bounds<Pixels> {
        let width = (self.width - 16.0).clamp(0.0, ui_scale(680.0));
        let top = self.pop_top(0.0);
        let height = (rows_top() + self.navigation_slots() as f32 * ui_scale(ROW) + ui_scale(FOOTER)).min((self.height - top - 8.0).max(0.0));
        Bounds { origin: gpui::point(px((self.width - width) / 2.0), px(top)), size: gpui::size(px(width), px(height)) }
    }

    /// The query's text inside its field.
    pub(super) fn navigation_field(&self) -> Bounds<Pixels> {
        let b = self.navigation_bounds();
        let lead = ui_scale(PAD + 9.0 + 21.0);
        Bounds { origin: gpui::point(b.origin.x + px(lead), b.origin.y + px(ui_scale(SCOPES) + (ui_scale(FIELD) - line_h()) / 2.0)), size: gpui::size(px((f32::from(b.size.width) - lead - ui_scale(PAD + 9.0)).max(0.0)), px(line_h())) }
    }

    /// Each scope's button, from the popup's left edge; none in Recent, which has no others.
    fn navigation_scopes(&self) -> Vec<(f32, f32)> {
        let Some(search) = self.session.state().navigation() else { return Vec::new() };
        let mut x = ui_scale(PAD);
        let scopes = if search.scope.standalone() { std::slice::from_ref(&search.scope) } else { &Scope::ALL[..] };
        scopes.iter().map(|scope| {
            let from = x;
            x += self.ui.width(scope.label(), ui_size(), false) + ui_scale(18.0);
            (from, x)
        }).collect()
    }

    /// The scope whose button is at `x`, `y` from the popup's corner.
    fn navigation_scope_at(&self, x: f32, y: f32) -> Option<usize> {
        if self.session.state().navigation()?.scope.standalone() || !(0.0..ui_scale(SCOPES)).contains(&y) { return None; }
        self.navigation_scopes().iter().position(|(a, b)| (*a..*b).contains(&x))
    }

    /// The result at `y` from the popup's top, counted from the first one shown.
    fn navigation_row_at(&self, y: f32) -> Option<usize> {
        let (_, first, visible) = self.navigation_drawn?;
        if y < rows_top() { return None; }
        let slot = ((y - rows_top()) / ui_scale(ROW)).floor() as usize;
        let search = self.session.state().navigation()?;
        let row = match unavailable(search).and_then(|at| at.checked_sub(first)) {
            Some(at) if slot == at => return None,
            Some(at) if slot > at => slot - 1,
            _ => slot,
        };
        (row < visible).then_some(row)
    }

    /// The Stop of result `row`, counted from the list's first, while its program runs.
    pub(super) fn navigation_stop_bounds(&self, row: usize) -> Option<Bounds<Pixels>> {
        let (_, first, visible) = self.navigation_drawn?;
        self.session.state().navigation()?.rows.get(row).filter(|r| r.stops())?;
        let slot = row.checked_sub(first).filter(|slot| *slot < visible)?;
        let b = self.navigation_bounds();
        Some(Bounds { origin: gpui::point(b.right() - px(ui_scale(13.0 + STOP)), b.top() + px(rows_top() + slot as f32 * ui_scale(ROW))), size: gpui::size(px(ui_scale(STOP)), px(ui_scale(ROW))) })
    }

    /// The middle of the result `row` places below the first one shown, for tests of real input.
    #[cfg(test)]
    pub(super) fn navigation_row_center(&self, row: usize) -> gpui::Point<Pixels> {
        let b = self.navigation_bounds();
        let y = (0..=MOST).map(|slot| rows_top() + (slot as f32 + 0.5) * ui_scale(ROW)).find(|y| self.navigation_row_at(*y) == Some(row)).unwrap_or(0.0);
        gpui::point(b.center().x, b.origin.y + px(y))
    }

    pub(super) fn navigation_click(&mut self, point: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let bounds = self.navigation_bounds();
        if !bounds.contains(&point) { return self.close_modal(cx); }
        let (x, y) = (f32::from(point.x - bounds.origin.x), f32::from(point.y - bounds.origin.y));
        if let Some(scope) = self.navigation_scope_at(x, y).and_then(|i| Scope::ALL.get(i)) && let Some(search) = self.session.state().navigation() {
            let caret = match self.modal { Some(Modal::Navigation { caret, .. }) => caret, _ => None };
            self.update_navigation(*scope, search.query.clone(), caret, cx);
        } else if let Some(row) = self.navigation_row_at(y) && let Some((revision, first, _)) = self.navigation_drawn {
            if let Some(Modal::Navigation { at, .. }) = &mut self.modal { *at = first + row; }
            if self.navigation_stop_bounds(first + row).is_some_and(|b| b.contains(&point)) {
                if let Some(stop) = self.session.navigation_stop(revision, first + row) { self.dispatch(stop, cx); }
            } else {
                self.accept_navigation(revision, window, cx);
            }
        }
        cx.notify();
    }

    /// The pointer over the open search: a result row under it becomes the selected one, as in a menu, and a scope
    /// under it lights (its bounds kept in `modal_hover`). Returns whether anything changed.
    pub(super) fn navigation_hover(&mut self, point: gpui::Point<Pixels>) -> bool {
        let bounds = self.navigation_bounds();
        let (x, y) = (f32::from(point.x - bounds.origin.x), f32::from(point.y - bounds.origin.y));
        let inside = bounds.contains(&point);
        let scopes = self.navigation_scopes();
        let scope = self.navigation_scope_at(x, y).filter(|_| inside).and_then(|i| scopes.get(i))
            .map(|(a, b)| Bounds { origin: gpui::point(bounds.origin.x + px(*a), bounds.origin.y), size: gpui::size(px(b - a), px(ui_scale(SCOPES))) });
        let mut changed = self.modal_hover != scope;
        self.modal_hover = scope;
        if inside && let Some(row) = self.navigation_row_at(y) && let Some((_, first, _)) = self.navigation_drawn
            && let Some(Modal::Navigation { at, .. }) = &mut self.modal && *at != first + row {
            *at = first + row;
            changed = true;
        }
        changed
    }

    pub(super) fn navigation_visible(&self, len: usize) -> usize {
        let heading = self.session.state().navigation().is_some_and(|n| unavailable(n).is_some());
        self.navigation_slots().saturating_sub(usize::from(heading)).min(len)
    }

    pub(super) fn navigation_frame(&mut self) -> Option<Frame> {
        let bounds = self.navigation_bounds();
        let (slots, visible) = (self.navigation_slots(), self.navigation_visible(self.session.state().navigation()?.rows.len()));
        let search = self.session.state().navigation()?;
        let Some(Modal::Navigation { at, .. }) = &mut self.modal else { return None };
        *at = (*at).min(search.rows.len().saturating_sub(1));
        let at = *at;
        let first = self.modal_first(at, at..at + 1, search.rows.len(), visible);
        // The heading's place goes to one more result while it is scrolled away.
        let heading = unavailable(search).filter(|h| (first..first + slots).contains(h));
        let visible = if heading.is_some() { visible } else { slots.min(search.rows.len() - first) };
        self.navigation_drawn = Some((search.revision, first, visible));
        let snapshot = self.popup_field_snapshot(self.columns(f32::from(self.navigation_field().size.width)))?;
        let scopes = self.navigation_scopes();
        let hover_tab = self.modal_hover.and_then(|b| { let x = f32::from(b.origin.x - bounds.origin.x); scopes.iter().position(|s| (s.0 - x).abs() < 0.5) });
        Some(Frame { bounds, first, at, char_w: self.char_w, ui: self.ui.clone(), heading, scopes, scope: search.scope, query: snapshot.text, cursor: snapshot.cursor, status: self.session.navigation_status(), rows: search.rows.iter().skip(first).take(visible).cloned().collect(), total: search.rows.len(), hover_tab })
    }

    pub(super) fn navigation_rows(&self) -> Vec<(String, Option<&'static str>)> {
        let Some(search) = self.session.state().navigation() else { return Vec::new() };
        let heading = if search.scope.standalone() { search.scope.label().to_string() } else { Scope::ALL.iter().map(|s| if *s == search.scope { format!("[{}]", s.label()) } else { s.label().to_string() }).collect::<Vec<_>>().join("  ") };
        let mut rows = vec![(heading, None), (format!("Search › {}", search.query), None), (self.session.navigation_status(), None)];
        rows.extend(search.rows.iter().map(|r| (format!("{} — {}{}", code_core::chrome::toggle_text(&r.label, r.on), r.detail, navigation_shortcut(r).map_or(String::new(), |k| format!(" · {k}"))), r.disabled)));
        rows
    }
}

impl Frame {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn paint(&self, window: &mut Window, cx: &mut App, m: Metrics, p: &lenz_content::theme::Palette, x0: f32, y0: f32, nerd: Option<&gpui::Font>, logos: &std::collections::HashMap<&'static str, Arc<gpui::RenderImage>>) {
        use lenz_gpui::icons as glyphs;
        let (x, y, w, h) = (x0 + f32::from(self.bounds.origin.x), y0 + f32::from(self.bounds.origin.y), f32::from(self.bounds.size.width), f32::from(self.bounds.size.height));
        let bounds = Bounds { origin: gpui::point(px(x), px(y)), size: self.bounds.size };
        let (bg, line) = p.raised();
        let (ink, selected, ui) = (p.ink(bg), p.menu_selected(bg), &self.ui);
        let (k, body, small) = (ui_scale(1.0), ui_size(), ui_scale(12.0));
        lenz_gpui::popup::surface(window, x, y, w, h, p);
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            let scopes = if self.scope.standalone() { std::slice::from_ref(&self.scope) } else { &Scope::ALL[..] };
            let high = SCOPES * k;
            for (i, (scope, (a, b))) in scopes.iter().zip(&self.scopes).enumerate() {
                let (chosen, hovered) = (*scope == self.scope && scopes.len() > 1, self.hover_tab == Some(i));
                if chosen || hovered { lenz_gpui::ui::round(window, x + a, y + (high - 26.0 * k) / 2.0, b - a, 26.0 * k, 5.0, if chosen { selected } else { lenz_content::theme::mix(bg, selected, 0.6) }); }
                ui.text(window, cx, x + a + 9.0 * k, y, high, scope.label(), body, scopes.len() == 1, if chosen || scopes.len() == 1 { ink.strong } else { ink.normal });
            }
            let hint = "Tab switches";
            let hint_w = ui.width(hint, small, false);
            if scopes.len() > 1 && self.scopes.last().is_some_and(|s| s.1 + hint_w + 28.0 * k < w) { ui.text(window, cx, x + w - 17.0 * k - hint_w, y, high, hint, small, false, ink.secondary); }
            // The query's field: outlined in the accent, as a field with the keys is.
            let (fx, fy, fw, fh) = (x + PAD * k, y + SCOPES * k, (w - 2.0 * PAD * k).max(0.0), FIELD * k);
            lenz_gpui::popup::field(window, fx, fy, fw, fh, p.accent, p.bg);
            ui.icon(window, cx, fx + 9.0 * k, fy, fh, glyphs::SEARCH, 14.0 * k, p.ink(p.bg).secondary);
            let text = Bounds { origin: gpui::point(px(fx + 30.0 * k), px(fy + (fh - m.line_h) / 2.0)), size: gpui::size(px((fw - 39.0 * k).max(0.0)), px(m.line_h)) };
            if self.query.is_empty() {
                let ask = self.scope.ask();
                ui.text(window, cx, fx + 34.0 * k, fy, fh, &ui.fit(ask, body, false, fw - 44.0 * k), body, false, p.ink(p.bg).secondary);
            }
            lenz_gpui::field::paint(lenz_gpui::field::View { text: &self.query, cursor: self.cursor, bounds: text, char_w: self.char_w, active: true }, window, cx, m, p);
            let row_h = ROW * k;
            let mut top = y + rows_top();
            for (i, row) in self.rows.iter().enumerate() {
                if self.heading == Some(self.first + i) {
                    ui.text(window, cx, x + 17.0 * k, top, row_h, "Not available here", small, false, ink.secondary);
                    top += row_h;
                }
                let at = self.first + i == self.at;
                if at { lenz_gpui::popup::row(window, x, top, w, row_h, selected); }
                let ink = if at { p.ink(selected) } else { ink };
                match row.kind {
                    Kind::File => paint_icon(window, cx, nerd, logos, bounds, p, icons::file(&row.label), x + 17.0 * k, top, row_h),
                    Kind::Symbol => ui.icon(window, cx, x + 17.0 * k, top, row_h, glyphs::FILE_CODE, 16.0 * k, ink.secondary),
                    // A Run Configuration has its framework's icon; a setting that is on shows a check mark.
                    Kind::Action if row.run.is_some() => if let Some(icon) = row.run { ui.icon(window, cx, x + 17.0 * k, top, row_h, crate::run_dialog::run_icon(icon), 16.0 * k, ink.secondary); },
                    Kind::Action if matches!(row.action(), Some(CommandId::EditRunConfigurations | CommandId::ChooseTools | CommandId::LanguageTools)) => ui.icon(window, cx, x + 17.0 * k, top, row_h, glyphs::SETTINGS_GEAR, 16.0 * k, ink.secondary),
                    Kind::Action => if row.on == Some(true) { ui.icon(window, cx, x + 17.0 * k, top, row_h, glyphs::CHECK, 16.0 * k, p.readable_on(p.accent, bg)); },
                }
                let (from, mut end) = (x + 42.0 * k, x + w - 17.0 * k);
                // What a configuration's program is doing, on its icon's corner (a debugged program has none: in its place),
                // and its Stop at the end.
                if let Some(running) = row.running {
                    let ground = if at { selected } else { bg };
                    let (dot_x, dot_y) = if row.run.is_some() { (x + 27.0 * k, top + row_h / 2.0 + 2.0 * k) } else { (x + 21.5 * k, top + (row_h - 7.0 * k) / 2.0) };
                    lenz_gpui::ui::round(window, dot_x - k, dot_y - k, 9.0 * k, 9.0 * k, 4.5, ground);
                    lenz_gpui::ui::round(window, dot_x, dot_y, 7.0 * k, 7.0 * k, 3.5, p.readable_on(running.color(p), ground));
                    if row.stops() {
                        ui.icon(window, cx, end - 12.0 * k, top, row_h, glyphs::STOP, 16.0 * k, p.readable_on(p.error, ground));
                        end -= 24.0 * k;
                    }
                }
                // At the right a command's keys, or why it cannot run; it leaves the name three fifths of the row.
                let side = row.disabled.map(str::to_owned).or_else(|| navigation_shortcut(row)).filter(|_| w > 320.0 * k).unwrap_or_default();
                let side = ui.fit(&side, small, false, (end - from) * if row.disabled.is_some() { 0.6 } else { 0.4 });
                let side_w = ui.width(&side, small, false);
                ui.text(window, cx, end - side_w, top, row_h, &side, small, false, ink.secondary);
                let room = end - from - if side_w > 0.0 { side_w + 14.0 * k } else { 0.0 };
                let label = ui.fit(&row.label, body, false, room);
                let color = if row.disabled.is_some() { ink.secondary } else { ink.strong };
                let matched = if label.len() == row.label.len() { highlights(&self.query, &row.label, p.readable_on(p.accent, if at { selected } else { bg })) } else { Vec::new() };
                lenz_gpui::colored_text(window, cx, Metrics { font: &ui.font, font_size: body, line_h: row_h, num_w: 0.0 }, color, from, top, &label, &matched, &[]);
                // Then the action's group, or the file's folder.
                let after = from + ui.width(&label, body, false) + 10.0 * k;
                if row.disabled.is_none() { ui.text(window, cx, after, top, row_h, &ui.fit(&row.detail, small, false, from + room - after), small, false, ink.secondary); }
                top += row_h;
            }
            lenz_gpui::popup::scrollbar(window, x, y + rows_top(), w, top - y - rows_top(), lenz_gpui::popup::Scrolled { total: self.total, first: self.first, visible: self.rows.len() }, p);
            let foot = y + h - FOOTER * k;
            lenz_gpui::fill(window, x, foot, w, FOOTER * k, bg);
            lenz_gpui::fill(window, x, foot, w, 1.0, line);
            let keys = match self.scope {
                Scope::Actions | Scope::Run | Scope::Dbt => "Enter to run    Esc to close",
                Scope::Recent => "Enter to open    Delete to forget    Esc to close",
                Scope::Debug => "Enter to debug    Esc to close",
                Scope::Evaluate => "Enter to evaluate    Esc to close",
                Scope::Watch => "Enter to watch    Esc to close",
                Scope::Condition | Scope::Logpoint | Scope::HitCount => "Enter to set    Esc to close",
                Scope::Attach => "Enter to attach    Esc to close",
                Scope::Threads | Scope::Sessions | Scope::Configurations => "Enter to choose    Esc to close",
                Scope::All | Scope::Files | Scope::Symbols => "Enter to open    Esc to close",
            };
            let keys_w = ui.width(keys, small, false);
            // What was found, and what the results leave out, before the keys where both do not fit.
            let status = ui.fit(&self.status, small, false, w - 34.0 * k);
            let status_w = ui.width(&status, small, false);
            ui.text(window, cx, x + w - 17.0 * k - status_w, foot, FOOTER * k, &status, small, false, ink.secondary);
            if keys_w + status_w + 58.0 * k < w { ui.text(window, cx, x + 17.0 * k, foot, FOOTER * k, keys, small, false, ink.secondary); }
        });
    }
}

/// Byte ranges in the original label, retaining UTF-8 boundaries for the shared text painter.
fn highlights(query: &str, label: &str, color: u32) -> Vec<(std::ops::Range<usize>, u32)> {
    let mut chars = label.char_indices();
    let mut spans = Vec::new();
    for q in query.split(':').next().unwrap_or_default().chars().filter(|c| !c.is_whitespace()) {
        let Some((at, ch)) = chars.find(|(_, c)| c.to_lowercase().eq(q.to_lowercase())) else { return Vec::new() };
        spans.push((at..at + ch.len_utf8(), color));
    }
    spans
}

/// Keep the end of a long query and its caret visible in the fixed input row.
#[cfg(test)]
pub(super) fn tail(query: &str, columns: usize) -> String {
    use lenz_content::wrap::width;
    if columns == 0 { return String::new(); }
    if width(query) <= columns { return query.to_owned(); }
    let (mut from, mut used) = (query.len(), 1);
    for (at, ch) in query.char_indices().rev() {
        let cells = width(ch.encode_utf8(&mut [0; 4]));
        if used + cells > columns { break; }
        used += cells;
        from = at;
    }
    let last = query.get(from..).unwrap_or_default().trim_start_matches(|c: char| width(c.encode_utf8(&mut [0; 4])) == 0);
    format!("…{last}")
}

#[cfg(test)]
mod tests {
    #[test]
    fn highlights_subsequences_without_splitting_unicode_and_ignores_position_suffix() {
        assert_eq!(super::highlights("ÉT:3", "Été.rs", 7), vec![(0..2, 7), (2..3, 7)]);
        assert!(super::highlights("zz", "main.rs", 7).is_empty());
        assert_eq!(super::highlights("mr", "main.rs", 7), vec![(0..1, 7), (5..6, 7)]);
    }

    #[test]
    fn query_tail_keeps_unicode_cell_width_and_combining_boundaries() {
        assert_eq!(super::tail("src/Été.rs", 5), "…é.rs");
        assert_eq!(super::tail("file", 4), "file");
        let long = format!("{}終端", "Été/".repeat(40));
        let shown = super::tail(&long, 12);
        assert!(shown.starts_with('…') && shown.ends_with("終端") && lenz_content::wrap::width(&shown) <= 12);
        assert_eq!(super::tail(&long, 1), "…");
        assert_eq!(super::tail(&long, 0), "");
        assert_eq!(super::tail("終端", 3), "…端");
        assert_eq!(super::tail("prefixe\u{301}x", 2), "…x");
        assert_eq!(super::tail("prefixe\u{301}x", 3), "…e\u{301}x");
        for query in [&long, "prefixe\u{301}x"] {
            for columns in 0..15 { assert!(lenz_content::wrap::width(&super::tail(query, columns)) <= columns); }
        }
    }
}
