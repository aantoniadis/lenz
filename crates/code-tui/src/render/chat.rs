//! The chat pane right of the files: a title row, the conversation as the core's rows (`State::chat_rows`), the
//! references' chips, the composer, what it asks about the caret and its hint. Keys, clicks and the wheel go through
//! the core's chat commands; the pane keeps only its width, its scroll and whether it has the keys.
use super::*;
use code_core::agent::chat::CardKind;
use code_core::agent::chat::select::{Selection, Spot};
use code_core::agent::chat::rows::{self, legible, lift, quiet, Mark, Row, RowKind};
use code_core::session::{ChatAct, ChatCommand, ChatHit, ChatKey, ChipKind};
use crate::app::{key_press, Focus};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use lenz_content::{display, field_edit, wrap};

/// The pane's columns before the user sets them, the fewest it keeps, and the fewest it leaves the files.
pub(crate) const WIDTH: u16 = 40;
pub(crate) const MIN: u16 = 24;
pub(crate) const FILES_MIN: u16 = 24;

/// The pane as last drawn, for the pointer and the keys.
#[derive(Default)]
pub(crate) struct ChatGeometry {
    /// The whole column, its left border and title row included.
    pub area: Rect,
    /// The transcript's rows, and how far they scroll.
    pub body: Rect,
    pub most: usize,
    /// The composer's rows, and the row of its wrapped text the first one shows.
    pub field: Rect,
    pub line_first: usize,
    /// Every control in view with what a press on it does, the first that holds a cell winning.
    pub controls: Vec<(Rect, ChatHit)>,
}

/// A row's text in `base`, then its marks: strong and headings bold, emphasis slanted, code, cited lines and the way
/// to a card's view on their own ground, links in the accent. `ground` is what the row is drawn on.
fn marked(buf: &mut Buffer, at: Rect, row: &Row, base: Style, ground: u32, p: &Palette) {
    line(buf, at, &row.text, base);
    for (range, mark) in &row.marks {
        let cell = |to: usize| wrap::width(row.text.get(..to).unwrap_or_default()).min(usize::from(at.width)) as u16;
        let (from, to) = (cell(range.start), cell(range.end));
        if from >= to { continue; }
        let over = match mark {
            Mark::Strong => base.add_modifier(Modifier::BOLD),
            Mark::Emphasis => base.add_modifier(Modifier::ITALIC),
            Mark::Code => style(p.fg, lift(p)),
            Mark::Live | Mark::Chat(_) => continue,
            Mark::Dim | Mark::Forget(_) => style(quiet(p, ground), ground),
            Mark::DeleteNow => style(legible(p, p.error, lift(p)), lift(p)),
            Mark::Link => style(legible(p, p.accent, ground), ground).add_modifier(Modifier::UNDERLINED),
            Mark::Cite(_) | Mark::Open { .. } | Mark::Canvas(_) | Mark::Keep | Mark::Change { .. } => style(legible(p, p.accent, lift(p)), lift(p)),
            Mark::Place(_) => style(legible(p, p.accent, ground), ground),
            Mark::Stands(state) => style(rows::stands(p, *state, ground), ground),
            Mark::Fold(_) => continue,
        };
        buf.set_style(Rect::new(at.x + from, at.y, to - from, 1), over);
    }
}

impl App {
    /// Whether the pane's composer takes the keys: no panel that took them since has them.
    pub(crate) fn chat_has_keys(&self) -> bool {
        self.focus == Focus::Chat && !self.log_focus && !self.session.state().terminal().focused()
    }

    /// Another panel that took the keys since has them, and the text has them after it: the pane never takes them
    /// back unasked (as in the GUI).
    fn chat_yield(&mut self) {
        if self.focus == Focus::Chat && !self.chat_has_keys() { self.focus = Focus::Text; }
    }

    /// Gives the pane the keys, taking them from every other panel and from the terminal.
    pub(crate) fn focus_chat(&mut self) {
        if self.session.state().terminal().focused() { self.terminal_command(code_core::terminal::Command::Focus(false)); }
        self.focus = Focus::Chat;
        self.log_focus = false;
    }

    /// AI Chat: shows the pane and gives it the keys, or from the pane hides it and gives them back to the text.
    pub(crate) fn toggle_chat(&mut self) {
        let command = self.session.chat_toggle(self.chat_has_keys());
        if command == ChatCommand::Close && self.focus == Focus::Chat { self.focus = Focus::Text; }
        self.dispatch(Command::Chat(command));
        if self.session.state().chat().is_some_and(|v| v.shown) { self.focus_chat(); }
    }

    /// Chats… and the commands that delete: shows the pane with its list and gives it the keys.
    pub(crate) fn open_chats(&mut self, id: CommandId) {
        if let Some(command) = self.session.chat_list_command(id, self.chat_has_keys()) { self.dispatch(Command::Chat(command)); }
        if self.session.state().chat().is_some_and(|v| v.shown) { self.focus_chat(); }
    }

    /// The pane's columns of `room` beside the files: none while the chat is hidden. A terminal with no room for
    /// both shows the pane in the files' place while it has the keys.
    fn chat_width(&self, room: u16) -> u16 {
        if !self.session.state().chat().is_some_and(|v| v.shown) { return 0; }
        if room < MIN + FILES_MIN { return if self.chat_has_keys() { room } else { 0 }; }
        let wanted = self.chat_drag.or_else(|| self.session.state().layout().chat_columns.map(|w| w.min(u32::from(u16::MAX)) as u16));
        wanted.unwrap_or(WIDTH).clamp(MIN, room - FILES_MIN)
    }

    /// A key while the pane has the keys; `false` passes it on.
    pub(crate) fn chat_key(&mut self, key: KeyEvent) -> bool {
        self.chat_yield();
        if !self.chat_has_keys() || self.modal.is_some() { return false; }
        let text = if let KeyCode::Char(c) = key.code { c.to_string() } else { String::new() };
        let name = match key.code {
            KeyCode::Char(_) => text.to_lowercase(),
            KeyCode::Enter => "enter".into(),
            KeyCode::Esc => "escape".into(),
            KeyCode::Tab | KeyCode::BackTab => "tab".into(),
            KeyCode::F(n) => format!("f{n}"),
            KeyCode::Up => "up".into(),
            KeyCode::Down => "down".into(),
            KeyCode::PageUp => "pageup".into(),
            KeyCode::PageDown => "pagedown".into(),
            KeyCode::Left => "left".into(),
            KeyCode::Right => "right".into(),
            KeyCode::Home => "home".into(),
            KeyCode::End => "end".into(),
            KeyCode::Backspace => "backspace".into(),
            KeyCode::Delete => "delete".into(),
            // Any other key reaches neither the composer nor the document.
            _ => return true,
        };
        let field = field_edit::Key {
            name: &name, text: (!text.is_empty()).then_some(text.as_str()),
            control: key.modifiers.contains(KeyModifiers::CONTROL), command: key.modifiers.contains(KeyModifiers::SUPER),
            alt: key.modifiers.contains(KeyModifiers::ALT), shift: key.modifiers.contains(KeyModifiers::SHIFT),
        };
        let bound = key_press(key).and_then(|press| self.session.key_command(&press));
        match self.session.chat_pane_key(&field, bound) {
            // The menu opens over the pane, which has the keys again once it is dismissed.
            ChatKey::Menu => return false,
            ChatKey::Run(id) => self.run(id),
            ChatKey::Leave => self.focus = Focus::Text,
            ChatKey::Scroll { older, page } => {
                let rows = if page { usize::from(self.layout.chat.body.height).saturating_sub(1).max(1) } else { 1 };
                self.chat_scroll = if older { self.chat_scroll.saturating_add(rows).min(self.layout.chat.most) } else { self.chat_scroll.saturating_sub(rows) };
            }
            ChatKey::Do(Command::Chat(ChatCommand::Edit(field_edit::Command::Paste))) => {
                self.dispatch(Command::Notice("Use terminal Paste (usually Ctrl+Shift+V); bracketed paste edits the composer".into()));
            }
            ChatKey::Do(command) => {
                // A sent question shows at the newest rows.
                if command == Command::Chat(ChatCommand::Send) { self.chat_scroll = 0; }
                self.dispatch(command);
            }
            ChatKey::Ignored => {}
        }
        true
    }

    /// Pasted text while the pane has the keys goes to the composer. `false` when it does not have them.
    pub(crate) fn chat_paste(&mut self, text: &str) -> bool {
        self.chat_yield();
        if !self.chat_has_keys() || self.modal.is_some() { return false; }
        self.dispatch(Command::Chat(ChatCommand::Edit(field_edit::Command::Insert(text.to_owned()))));
        true
    }

    /// The pane's left edge drags its width. `true` when the event was the drag's.
    pub(crate) fn chat_edge(&mut self, event: MouseEvent) -> bool {
        let area = self.layout.chat.area;
        if let Some(width) = self.chat_drag {
            match event.kind {
                MouseEventKind::Drag(MouseButton::Left) if self.modal.is_none() => {
                    self.chat_drag = Some(area.right().saturating_sub(event.column));
                    return true;
                }
                MouseEventKind::Up(MouseButton::Left) if self.modal.is_none() => {
                    self.chat_drag = None;
                    // What was drawn: the drag kept within what the pane and the files need.
                    let room = area.width + self.layout.reading.width;
                    let width = u32::from(width.clamp(MIN, room.saturating_sub(FILES_MIN).max(MIN)));
                    if width != self.divider_from {
                        self.dispatch(Command::SetLayout(code_core::session::Layout { chat_columns: Some(width), ..self.session.state().layout() }));
                    }
                    return true;
                }
                // A dialog opened mid-drag ends it, keeping the width from before.
                _ => self.chat_drag = None,
            }
        }
        let on_edge = !area.is_empty() && event.column == area.x && event.row >= area.y && event.row < area.bottom();
        if self.modal.is_none() && event.kind == MouseEventKind::Down(MouseButton::Left) && on_edge && area.width >= MIN {
            self.chat_drag = Some(area.width);
            self.divider_from = u32::from(area.width);
            self.drag = None;
            return true;
        }
        false
    }

    /// Brings a card's Lineage or Sketch to the front with the keys, opening one that was closed or replaced again.
    pub(crate) fn open_card(&mut self, kind: CardKind, view: u64) {
        if !self.session.state().chat_card_open(kind, view) { self.dispatch(Command::Chat(ChatCommand::Reopen { kind, view })); }
        if self.session.state().chat_card_open(kind, view) { self.show_result(); }
    }

    /// The chat's ask at a cell, for the row that says what it finds.
    pub(crate) fn chat_under(&self, x: u16, y: u16) -> Option<ChatHit> {
        if self.modal.is_some() { return None; }
        self.layout.chat.controls.iter().find(|(rect, hit)| hit.tip().is_some() && rect.contains(ratatui::layout::Position::new(x, y))).map(|(_, hit)| *hit)
    }

    /// The place in the conversation nearest to a cell, with its rows: past its top or bottom, on the edge row in view.
    fn chat_spot(&self, x: u16, y: u16) -> Option<(std::rc::Rc<Vec<Row>>, usize, Spot)> {
        let (body, most) = (self.layout.chat.body, self.layout.chat.most);
        let (_, cols, rows) = self.chat_rows.as_ref()?;
        let row = most - self.chat_scroll.min(most) + usize::from(y.saturating_sub(body.y).min(body.height.saturating_sub(1)));
        // Below its last row is that row's end.
        let spot = match rows.last() {
            Some(last) if row >= rows.len() => Spot { row: rows.len() - 1, at: last.text.len() },
            _ => Spot::near(rows, row, f32::from(x.saturating_sub(body.x + 1)))?,
        };
        Some((rows.clone(), *cols, spot))
    }

    /// The pointer after a press in the conversation, until it is released: the selection goes with it, and past an
    /// edge the rows scroll. `true` when the event was the drag's.
    pub(crate) fn chat_selecting(&mut self, event: MouseEvent) -> bool {
        if !self.chat_pick { return false; }
        match event.kind {
            MouseEventKind::Drag(MouseButton::Left) if self.modal.is_none() => {
                let chat = &self.layout.chat;
                if event.row < chat.body.y { self.chat_scroll = self.chat_scroll.saturating_add(1).min(chat.most); }
                if event.row >= chat.body.bottom() { self.chat_scroll = self.chat_scroll.saturating_sub(1); }
                let held = self.session.state().chat().and_then(|v| v.selection);
                if let Some(((rows, _, spot), held)) = self.chat_spot(event.column, event.row).zip(held) {
                    self.dispatch(Command::Chat(ChatCommand::Select(Some(held.drag(&rows, spot)))));
                }
                true
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => false,
            _ => { self.chat_pick = false; event.kind == MouseEventKind::Up(MouseButton::Left) }
        }
    }

    /// A pointer event over the pane: a control runs, the composer takes the caret, the conversation starts a selection
    /// (two presses take the word, three the paragraph), the wheel scrolls.
    pub(crate) fn chat_mouse(&mut self, event: MouseEvent) {
        let point = ratatui::layout::Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.focus_chat();
                self.chat_hover = None;
                if let Some(hit) = self.layout.chat.controls.iter().find(|(rect, _)| rect.contains(point)).map(|(_, hit)| *hit) {
                    if hit.leaves() { self.focus = Focus::Text; }
                    return match hit.act() {
                        ChatAct::Do(command) => self.dispatch(Command::Chat(command)),
                        // As the menu runs it: the view it opens takes the keys, and one that cannot run says why.
                        ChatAct::Run(id) => self.run(id),
                        ChatAct::Go { kind, view } => self.open_card(kind, view),
                    };
                }
                let listed = self.session.state().chat_listed();
                if !listed && self.layout.chat.body.contains(point) && let Some((rows, cols, spot)) = self.chat_spot(event.column, event.row) {
                    let clicks = crate::app::count_click(&mut self.terminal_clicks, (event.column, event.row));
                    let before = self.session.state().chat().and_then(|v| v.selection).filter(|_| event.modifiers.contains(KeyModifiers::SHIFT));
                    self.chat_pick = clicks == 1;
                    return self.dispatch(Command::Chat(ChatCommand::Select(Some(Selection::press(&rows, cols, spot, usize::from(clicks), before)))));
                }
                let field = self.layout.chat.field;
                if !field.contains(point) { return; }
                let Some(text) = self.session.state().chat_field().map(|f| f.text) else { return };
                // The row of the text under the pointer, and the place before the character there.
                let (lines, _) = rows::composer(text, 0, usize::from(field.width.saturating_sub(3)).max(1));
                let row = self.layout.chat.line_first + usize::from(event.row - field.y);
                let Some(range) = lines.get(row.min(lines.len().saturating_sub(1))).cloned() else { return };
                let text = text.get(range.clone()).unwrap_or_default();
                let want = usize::from(event.column.saturating_sub(field.x + 1));
                let (mut caret, mut used) = (range.start, 0);
                for (at, grapheme) in text.grapheme_indices(true) {
                    used += display::field_width(grapheme);
                    if used > want { break; }
                    caret = range.start + at + grapheme.len();
                }
                self.dispatch(Command::Chat(ChatCommand::Edit(field_edit::Command::Select { anchor: caret, caret })));
                self.dispatch(Command::Chat(ChatCommand::Select(None)));
            }
            // The list keeps its highlighted row in view, so the wheel moves that.
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown if self.session.state().chat_listed() => {
                self.dispatch(Command::Chat(ChatCommand::ListMove(if event.kind == MouseEventKind::ScrollUp { -3 } else { 3 })));
            }
            MouseEventKind::ScrollUp => self.chat_scroll = self.chat_scroll.saturating_add(3).min(self.layout.chat.most),
            MouseEventKind::ScrollDown => self.chat_scroll = self.chat_scroll.saturating_sub(3),
            _ => {}
        }
    }

    /// Draws the pane in the right columns of `reading`, which keeps the rest for the files.
    pub(super) fn draw_chat(&mut self, frame: &mut ratatui::Frame, geometry: &mut Geometry, reading: &mut Rect, p: &Palette) {
        self.chat_yield();
        let width = self.chat_width(reading.width);
        // Hidden, or too small for a row of text above the composer: nothing shows and the keys go back to the text.
        if width < 12 || reading.height < 4 {
            if self.focus == Focus::Chat { self.focus = Focus::Text; }
            self.chat_hover = None;
            if !self.session.state().chat().is_some_and(|v| v.shown) {
                self.chat_scroll = 0;
                self.chat_seen = 0;
                self.chat_rows = None;
                self.chat_drag = None;
            }
            return;
        }
        self.session.chat_laid_out(usize::from(width.saturating_sub(3)).max(1));
        let Some(view) = self.session.state().chat() else { return };
        // Another conversation shows from its newest row.
        if view.id != self.chat_of { (self.chat_of, self.chat_scroll, self.chat_seen) = (view.id, 0, 0); }
        let Some(edited) = self.session.state().chat_field() else { return };
        let listed = self.session.state().chat_listed();
        let has_keys = self.chat_has_keys();
        let area = Rect::new(reading.right() - width, reading.y, width, reading.height);
        reading.width -= width;
        // The left column is the border (and the edge to drag); a column of space is kept either side of the text.
        let inner = Rect::new(area.x + 1, area.y, area.width - 1, area.height);
        let (text_x, cols) = (inner.x + 1, usize::from(inner.width.saturating_sub(2)).max(1));
        let stamp = self.session.state().chat_stamp();
        let rows = match &self.chat_rows {
            Some((seen, at, rows)) if *seen == stamp && *at == cols => rows.clone(),
            _ => {
                let rows = std::rc::Rc::new(self.session.state().chat_rows(cols));
                self.chat_rows = Some((stamp, cols, rows.clone()));
                rows
            }
        };
        let chips = self.session.state().chat_chips();
        let places = rows::chips(&chips.iter().map(code_core::session::ChatChip::width).collect::<Vec<_>>(), cols, 1);
        // The composer (the list's filter in its place): the text wrapped to its rows (a cell kept for the caret at a row's end), up to
        // COMPOSER_ROWS of them, scrolled to keep the caret's row. The transcript keeps a row whatever they take.
        let caret = edited.cursor.caret(edited.text);
        let (lines, caret_line) = rows::composer(edited.text, caret, cols.saturating_sub(3).max(1));
        let room = usize::from(inner.height) - 1;
        let shown = lines.len().clamp(1, rows::COMPOSER_ROWS).min(room.saturating_sub(2).max(1));
        let line_first = caret_line.saturating_sub(shown - 1).min(lines.len().saturating_sub(shown));
        let chip_rows = places.last().map_or(0, |(row, _)| row + 1).min(room.saturating_sub(shown + 2));
        // What the pane asks about the caret, two columns apart, under the name it asks about: the first rows to go in a
        // short pane, that name with the last of them.
        let asked = self.session.state().chat_asks();
        let asks = rows::chips(&asked.iter().map(|hit| wrap::width(hit.label())).collect::<Vec<_>>(), cols, 2);
        let ask_rows = asks.last().map_or(0, |(row, _)| row + 1).min(room.saturating_sub(shown + 3 + chip_rows));
        let target_rows = usize::from(ask_rows > 0);
        let visible = room.saturating_sub(1 + shown + chip_rows + target_rows + ask_rows);
        let body_top = inner.y + 1;
        let chips_top = body_top + visible as u16;
        let field = Rect::new(text_x, chips_top + chip_rows as u16, cols as u16, shown as u16);
        let hint_y = inner.bottom() - 1;
        // The scroll counts rows up from the newest; rows added below a scrolled view leave what it shows in place.
        let most = rows.len().saturating_sub(visible);
        // The list shows its highlighted row instead, and leaves that scroll as it was.
        let first = self.session.state().chat_list_first(&rows, visible).unwrap_or_else(|| {
            if self.chat_scroll > 0 && rows.len() > self.chat_seen { self.chat_scroll += rows.len() - self.chat_seen; }
            self.chat_seen = rows.len();
            self.chat_scroll = self.chat_scroll.min(most);
            most - self.chat_scroll
        });
        // The list's highlighted entry, whose rows share a ground.
        let held = rows.iter().find(|r| r.kind == RowKind::Chat { at: true }).map(|r| r.turn);
        let picked = view.selection.and_then(|s| s.span(&rows));
        let mut controls: Vec<(Rect, ChatHit)> = Vec::new();
        let now = std::time::Instant::now();
        let (lifted, dim, accent) = (lift(p), quiet(p, p.sidebar_bg), legible(p, p.accent, p.sidebar_bg));
        let buf = frame.buffer_mut();
        fill(buf, area, style(p.fg, p.sidebar_bg));
        for y in area.y..area.bottom() { line(buf, Rect::new(area.x, y, 1, 1), "│", style(p.border, p.sidebar_bg)); }
        // The title row: the buttons from the right, each only where the title keeps its place.
        fill(buf, Rect::new(inner.x, inner.y, inner.width, 1), style(p.fg, p.header_bg));
        let mut x = inner.right();
        for (hit, enabled) in [(ChatHit::Close, true), (ChatHit::New, self.session.disabled(CommandId::ChatNew).is_none()), (ChatHit::Chats, true)] {
            let label = self.session.state().chat_label(hit);
            let wide = wrap::width(&label) as u16 + 2;
            if x.saturating_sub(inner.x) < wide + 6 { break; }
            x -= wide;
            let rect = Rect::new(x, inner.y, wide, 1);
            line(buf, rect, &format!(" {label} "), style(if enabled { legible(p, p.accent, p.header_bg) } else { quiet(p, p.header_bg) }, p.header_bg));
            if enabled { controls.push((rect, hit)); }
        }
        let title = if has_keys { legible(p, p.accent, p.header_bg) } else { p.fg };
        let named = code_core::chrome::ellipsize(&self.session.state().chat_title(), usize::from(x - inner.x).saturating_sub(2));
        line(buf, Rect::new(inner.x, inner.y, x - inner.x, 1), &format!(" {named}"), style(title, p.header_bg));
        // The transcript: a question and what it attached on a raised ground, the answer below it.
        for (n, row) in rows.iter().skip(first).take(visible).enumerate() {
            let y = body_top + n as u16;
            let at = Rect::new(text_x, y, cols as u16, 1);
            let ground = match row.kind {
                RowKind::Question | RowKind::Sent => lifted,
                _ if listed && held == Some(row.turn) => if has_keys { p.menu_selected(p.sidebar_bg) } else { lifted },
                _ => p.sidebar_bg,
            };
            if ground != p.sidebar_bg { fill(buf, Rect::new(inner.x, y, inner.width, 1), style(p.fg, ground)); }
            let dim = quiet(p, ground);
            // What its marks do when they are pressed: a cited line, a card's view, a chat of the list.
            for (range, mark) in &row.marks {
                let Some(hit) = ChatHit::of(*mark, row.turn) else { continue };
                let cell = |to: usize| wrap::width(row.text.get(..to).unwrap_or_default()).min(cols) as u16;
                let (from, to) = (cell(range.start), cell(range.end));
                if from < to { controls.push((Rect::new(at.x + from, y, to - from, 1), hit)); }
            }
            match row.kind {
                // What an Agent does now, with a light moving over it, and how long it has taken where that fits.
                _ if row.marks.iter().any(|(_, mark)| *mark == Mark::Live) => {
                    let wait = self.session.state().chat_wait(row.turn);
                    super::result::light(buf, at, &row.text, ground, wait.map_or(Default::default(), |w| now.saturating_duration_since(w.since())), p);
                    let Some(wait) = wait else { continue };
                    let wide = wrap::width(&row.text).min(cols);
                    let meter = wait.meter(now);
                    let end = wrap::width(&meter);
                    if wide + 2 + end <= cols { line(buf, Rect::new(at.right() - end as u16, y, end as u16, 1), &meter, style(dim, ground)); }
                }
                RowKind::Blank => {}
                RowKind::Rule => line(buf, at, &row.text, style(p.border, p.sidebar_bg)),
                RowKind::Code => {
                    fill(buf, at, style(p.fg, p.bg));
                    line(buf, at, &row.text, style(p.fg, p.bg));
                }
                RowKind::Question | RowKind::Sent => {
                    let fg = if row.kind == RowKind::Sent { dim } else { p.fg };
                    marked(buf, at, row, style(fg, ground), ground, p);
                }
                RowKind::Agent => {
                    line(buf, at, &row.text, style(dim, p.sidebar_bg));
                    let copy = format!(" {} ", ChatHit::Copy(row.turn).label());
                    let wide = wrap::width(&copy) as u16;
                    if at.width > wide {
                        let rect = Rect::new(at.right() - wide, y, wide, 1);
                        line(buf, rect, &copy, style(accent, p.sidebar_bg));
                        controls.push((rect, ChatHit::Copy(row.turn)));
                    }
                }
                RowKind::Line(side) => {
                    let ground = rows::line_ground(p, side);
                    fill(buf, at, style(p.fg, ground));
                    line(buf, at, &row.text, style(rows::line_text(p, side), ground));
                }
                RowKind::Cites | RowKind::Change | RowKind::Chat { .. } => marked(buf, at, row, style(p.fg, ground), ground, p),
                RowKind::Note => marked(buf, at, row, style(dim, ground), ground, p),
                RowKind::Failed => marked(buf, at, row, style(legible(p, p.error, ground), ground), ground, p),
                RowKind::Text => marked(buf, at, row, style(p.fg, p.sidebar_bg), p.sidebar_bg, p),
                RowKind::Heading => marked(buf, at, row, style(p.fg, p.sidebar_bg).add_modifier(Modifier::BOLD), p.sidebar_bg, p),
            }
            if let Some(range) = picked.and_then(|span| Selection::within(span, first + n, row)) {
                let cell = |to: usize| wrap::width(row.text.get(..to).unwrap_or_default()).min(cols) as u16;
                let (from, to) = (cell(range.start), cell(range.end));
                buf.set_style(Rect::new(at.x + from, y, to.saturating_sub(from), 1), style(p.fg, p.sel_bg));
            }
        }
        lenz_terminal_ui::scroll_thumb(buf, inner.right() - 1, body_top, visible as u16, (rows.len(), first, visible), style(dim, p.sidebar_bg));
        // What the `@word` at the caret offers, over the transcript's last rows: its rows come before what they cover.
        let offered = view.mention_rows(has_keys && !listed && self.modal.is_none(), cols.saturating_sub(2), visible);
        let ground = p.raised().0;
        for (n, row) in offered.iter().enumerate() {
            let rect = Rect::new(text_x, chips_top - (offered.len() - n) as u16, cols as u16, 1);
            let on = if row.selected { p.menu_selected(ground) } else { ground };
            let st = style(if row.hit.is_some() { p.fg } else { quiet(p, ground) }, on);
            fill(buf, rect, st);
            line(buf, Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(2), 1), &row.text, st);
            if let Some(hit) = row.hit { controls.insert(0, (rect, ChatHit::Mention(hit))); }
        }
        // The references: one the user added on a ground, the one that follows the editor slanted, the offered one dim.
        for (chip, (row, columns)) in chips.iter().zip(places).filter(|(_, (row, _))| *row < chip_rows) {
            let rect = Rect::new(text_x + columns.start as u16, chips_top + row as u16, columns.len() as u16, 1);
            let st = match chip.kind {
                ChipKind::Pinned => style(p.fg, lifted),
                ChipKind::Follows => style(p.fg, p.sidebar_bg).add_modifier(Modifier::ITALIC),
                ChipKind::Offered => style(dim, p.sidebar_bg),
            };
            fill(buf, rect, st);
            line(buf, Rect::new(rect.x + 1, rect.y, rect.width.saturating_sub(2), 1), &chip.label(columns.len()), st);
            // Its `×` (with the cells around it) takes it off; the rest keeps what the editor shows.
            if let Some(hit) = chip.remove() {
                let wide = rect.width.min(3);
                controls.push((Rect::new(rect.right() - wide, rect.y, wide, 1), hit));
            }
            if let Some(hit) = chip.press() { controls.push((rect, hit)); }
        }
        // The composer, on the text's ground.
        fill(buf, field, style(p.fg, p.bg));
        let selection = edited.cursor.selection(edited.text);
        let mut cursor = None;
        for (n, range) in lines.iter().skip(line_first).take(shown).enumerate() {
            let at = Rect::new(field.x + 1, field.y + n as u16, field.width.saturating_sub(2), 1);
            let text = edited.text.get(range.clone()).unwrap_or_default();
            line(buf, at, &display::field_text(text), style(p.fg, p.bg));
            let cell = |byte: usize| display::field_width(text.get(..byte.clamp(range.start, range.end) - range.start).unwrap_or_default()).min(usize::from(at.width.saturating_sub(1))) as u16;
            if let Some(selected) = selection.as_ref().filter(|s| s.start < range.end && range.start < s.end) {
                let (from, to) = (cell(selected.start), cell(selected.end));
                buf.set_style(Rect::new(at.x + from, at.y, to.saturating_sub(from), 1), style(p.fg, p.selected_bg));
            }
            // The caret belongs to one row: at a wrap it starts the next.
            if range.start <= caret && (caret < range.end || line_first + n + 1 == lines.len()) { cursor = Some((at.x + cell(caret), at.y)); }
        }
        if edited.text.is_empty() {
            line(buf, Rect::new(field.x + 1, field.y, field.width.saturating_sub(2), 1), edited.placeholder, style(quiet(p, p.bg), p.bg));
        }
        // Under it: the name at the caret in the file, and what it asks about it.
        if target_rows > 0 { line(buf, Rect::new(text_x, field.bottom(), cols as u16, 1), &self.session.chat_target(cols), style(dim, p.sidebar_bg)); }
        for (hit, (row, columns)) in asked.iter().copied().zip(asks).filter(|(_, (row, _))| *row < ask_rows) {
            let rect = Rect::new(text_x + columns.start as u16, field.bottom() + 1 + row as u16, columns.len() as u16, 1);
            line(buf, rect, hit.label(), style(accent, p.sidebar_bg));
            controls.push((rect, hit));
        }
        // Last: what the keys do, and Cancel while an answer runs, else who applies the changes.
        let mut hint = Rect::new(text_x, hint_y, cols as u16, 1);
        // What a control under the pointer does takes the row from who applies the changes, not from Cancel.
        let tip = self.chat_hover.and_then(|hit| Some((hit, hit.tip()?)));
        let end = self.session.state().chat_row_end().filter(|end| !matches!(end, ChatHit::Edits { .. }) || tip.is_none_or(|(hit, _)| hit == *end));
        if let Some((hit, label)) = end.map(|hit| (hit, format!(" {} ", hit.label()))).filter(|(_, label)| usize::from(hint.width) >= wrap::width(label)) {
            let wide = wrap::width(&label) as u16;
            let rect = Rect::new(hint.right() - wide, hint_y, wide, 1);
            // That the user applies the changes is the rule, and quieter than what can be pressed for now.
            line(buf, rect, &label, if hit == (ChatHit::Edits { at_once: false }) { style(dim, p.sidebar_bg) } else { style(legible(p, p.accent, p.header_bg), p.header_bg) });
            controls.push((rect, hit));
            hint.width -= wide;
        }
        line(buf, hint, &code_core::chrome::ellipsize(tip.map(|(_, tip)| tip).unwrap_or_else(|| self.session.state().chat_hint(has_keys, usize::from(hint.width))), usize::from(hint.width)), style(dim, p.sidebar_bg));
        if has_keys && self.modal.is_none() && let Some(at) = cursor { frame.set_cursor_position(at); }
        geometry.chat = ChatGeometry { area, body: Rect::new(inner.x, body_top, inner.width, visible as u16), most, field, line_first, controls };
    }
}
