//! The chat pane right of the files panel: a title row beside the tabs, the conversation as the core's rows
//! (`State::chat_rows`), the references' chips, the composer, what it asks about the caret and its hint. Keys, clicks
//! and the wheel go through the core's chat commands; the pane keeps only its width, its scroll and whether it has
//! the keys.
use super::*;
use code_core::agent::chat::CardKind;
use code_core::agent::chat::mention::MentionRow;
use code_core::agent::chat::select::{Selection, Spot};
use code_core::agent::chat::rows::{self, legible, lift, quiet, Mark, Row, RowKind};
use code_core::session::{ChatAct, ChatChip, ChatCommand, ChatKey};
pub(super) use code_core::session::{ChatHit, ChipKind};
use lenz_content::field_edit;

/// Space between the pane's edges and its content.
const PAD: f32 = 10.0;
/// Space between a chip row and the next, and around the composer's text inside its box.
const GAP: f32 = 4.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// A reference's chip where it is drawn: one the user added is filled, the one that follows the editor is outlined,
/// and the editor's file is offered with a dashed outline once the chat stopped following it.
pub(super) struct Chip {
    pub bounds: Bounds<Pixels>,
    /// Its text, cut to the chip.
    pub label: String,
    pub chip: ChatChip,
}

/// What the pane shows and where, computed before painting and for hit-testing. Bounds are the view's own.
pub(super) struct ChatLayout {
    /// The whole column, its title row included.
    pub bounds: Bounds<Pixels>,
    /// What the conversation is called, cut to the title row, and what its Chats button shows.
    pub title: String,
    pub chats: std::borrow::Cow<'static, str>,
    /// The list of conversations shows in the transcript's place.
    pub listed: bool,
    /// The title row's buttons, what the pane asks about the caret, and Cancel, each with whether it can be pressed.
    pub buttons: Vec<(Bounds<Pixels>, ChatHit, bool)>,
    /// The transcript's rows and the part of them that shows.
    pub body: Bounds<Pixels>,
    pub rows: std::rc::Rc<Vec<Row>>,
    /// The columns they were laid out in, and what is selected of them.
    pub cols: usize,
    pub picked: Option<(Spot, Spot)>,
    /// For the turns whose row says what an Agent does now: how far the light over it is, and how long it has taken.
    pub waits: Vec<(usize, std::time::Duration, String)>,
    pub first: usize,
    pub visible: usize,
    pub chips: Vec<Chip>,
    /// The line over what the pane asks: the name at the caret it would ask about.
    pub target: Option<(Bounds<Pixels>, String)>,
    /// What the ask under the pointer finds, over the hint and as wide as its text.
    pub tip: Option<(Bounds<Pixels>, &'static str)>,
    /// What the `@word` at the caret offers, over the transcript's last rows: the list's box and its rows.
    pub mention: Option<(Bounds<Pixels>, Vec<MentionRow>)>,
    /// The composer's box, and the text edited there: the list's filter while that shows.
    pub field: Bounds<Pixels>,
    pub draft: String,
    pub cursor: field_edit::Cursor,
    pub placeholder: &'static str,
    /// The draft's wrapped rows as byte ranges, and the first one shown.
    pub lines: Vec<std::ops::Range<usize>>,
    pub line_first: usize,
    pub hint: Bounds<Pixels>,
    pub hint_text: &'static str,
    pub focused: bool,
    /// Files are dragged over the pane: a release attaches them.
    pub dropping: bool,
}

impl ChatLayout {
    /// The composer's shown rows: each one's bounds and its byte range of the draft.
    pub(super) fn composer_rows(&self) -> impl Iterator<Item = (Bounds<Pixels>, std::ops::Range<usize>)> + '_ {
        let (x, y, w) = (f32::from(self.field.left()) + GAP + 2.0, f32::from(self.field.top()) + GAP, f32::from(self.field.size.width) - 2.0 * GAP - 4.0);
        let shown = ((f32::from(self.field.size.height) - 2.0 * GAP) / line_h()).round().max(0.0) as usize;
        self.lines.iter().skip(self.line_first).take(shown).enumerate().map(move |(n, range)| (rect(x, y + n as f32 * line_h(), w, line_h()), range.clone()))
    }

    /// Where an answer's Copy sits on its `Agent` row, the `shown`th of the rows in view.
    fn copy_bounds(&self, shown: usize, char_w: f32) -> Bounds<Pixels> {
        let w = 6.0 * char_w;
        rect(f32::from(self.body.right()) - PAD - w, f32::from(self.body.top()) + shown as f32 * line_h(), w, line_h())
    }

    /// A cited line's chip on a `Cites` row: its label's cells and half a cell either side.
    fn cite_bounds(&self, shown: usize, row: &Row, range: &std::ops::Range<usize>, char_w: f32) -> Bounds<Pixels> {
        let cells = |text: Option<&str>| lenz_content::wrap::width(text.unwrap_or_default()) as f32 * char_w;
        let x = f32::from(self.body.left()) + PAD + cells(row.text.get(..range.start)) - 0.5 * char_w;
        rect(x, f32::from(self.body.top()) + shown as f32 * line_h() + 1.0, cells(row.text.get(range.clone())) + char_w, line_h() - 2.0)
    }

    /// What a mark of the `shown`th row in view covers: a chip, or in the list the row's whole height, a chat's whole row.
    fn mark_bounds(&self, shown: usize, row: &Row, range: &std::ops::Range<usize>, mark: Mark, char_w: f32) -> Bounds<Pixels> {
        let chip = self.cite_bounds(shown, row, range, char_w);
        let y = f32::from(self.body.top()) + shown as f32 * line_h();
        match mark {
            Mark::Chat(_) => rect(f32::from(self.body.left()) + PAD - 6.0, y, f32::from(self.body.size.width) - 2.0 * PAD + 12.0, line_h()),
            Mark::Forget(_) => rect(f32::from(chip.left()), y, f32::from(chip.size.width), line_h()),
            _ => chip,
        }
    }

    /// A chip's `×`: its last cells.
    fn remove_bounds(chip: &Chip, char_w: f32) -> Bounds<Pixels> {
        let w = (2.5 * char_w).min(f32::from(chip.bounds.size.width));
        rect(f32::from(chip.bounds.right()) - w, f32::from(chip.bounds.top()), w, f32::from(chip.bounds.size.height))
    }

    /// The row `n` of the list an `@word` offers.
    fn mention_bounds(list: &Bounds<Pixels>, n: usize) -> Bounds<Pixels> {
        rect(f32::from(list.left()) + 2.0, f32::from(list.top()) + GAP + n as f32 * line_h(), f32::from(list.size.width) - 4.0, line_h())
    }

    /// Every control in view with what a press on it does, the first that holds a point winning: the list an `@word`
    /// offers covers the rows under it.
    fn controls(&self, char_w: f32) -> Vec<(Bounds<Pixels>, ChatHit)> {
        let mut out: Vec<_> = self.mention.iter().flat_map(|(list, rows)| rows.iter().enumerate().filter_map(|(n, row)| Some((Self::mention_bounds(list, n), ChatHit::Mention(row.hit?))))).collect();
        out.extend(self.buttons.iter().filter(|(.., enabled)| *enabled).map(|(b, hit, _)| (*b, *hit)));
        for chip in &self.chips {
            out.extend(chip.chip.remove().map(|hit| (Self::remove_bounds(chip, char_w), hit)));
            out.extend(chip.chip.press().map(|hit| (chip.bounds, hit)));
        }
        for (shown, row) in self.rows.iter().skip(self.first).take(self.visible).enumerate() {
            if row.kind == RowKind::Agent { out.push((self.copy_bounds(shown, char_w), ChatHit::Copy(row.turn))); }
            out.extend(row.marks.iter().filter_map(|(range, mark)| Some((self.mark_bounds(shown, row, range, *mark, char_w), ChatHit::of(*mark, row.turn)?))));
        }
        out
    }

    /// The place in the conversation nearest to a point: past its top or bottom, on the edge row in view.
    fn spot(&self, at: gpui::Point<Pixels>, char_w: f32) -> Option<Spot> {
        let down = (f32::from(at.y - self.body.top()) / line_h()).floor();
        let row = self.first + (down.max(0.0) as usize).min(self.visible.saturating_sub(1));
        // Below its last row is that row's end.
        if row >= self.rows.len() { return self.rows.last().map(|last| Spot { row: self.rows.len() - 1, at: last.text.len() }); }
        Spot::near(&self.rows, row, (f32::from(at.x - self.body.left()) - PAD) / char_w)
    }

    /// The control at a point, with its bounds.
    pub(super) fn control_at(&self, at: gpui::Point<Pixels>, char_w: f32) -> Option<(Bounds<Pixels>, ChatHit)> {
        self.controls(char_w).into_iter().find(|(b, _)| b.contains(&at))
    }

    /// A control's middle, for tests that press it.
    #[cfg(feature = "test-support")]
    pub fn point_of(&self, hit: ChatHit, char_w: f32) -> Option<gpui::Point<Pixels>> {
        self.controls(char_w).into_iter().find(|(_, h)| *h == hit).map(|(b, _)| b.center())
    }
}

impl ReaderView {
    /// The pane's width: none while the chat is hidden. A window with no room for it beside the files panel shows
    /// it in the panel's place while it has the keys.
    pub(super) fn chat_width(&self) -> f32 {
        if !self.session.state().chat().is_some_and(|v| v.shown) { return 0.0; }
        let room = (self.width - self.sidebar_w).max(0.0);
        if room < CHAT_MIN + CHAT_FILES_MIN { return if self.chat_focus { room } else { 0.0 }; }
        self.layout.chat_width.map_or((self.width * 0.3).clamp(280.0, 440.0), |w| w as f32).clamp(CHAT_MIN, room - CHAT_FILES_MIN)
    }

    /// Whether a window point is in the pane as it was last drawn.
    pub(super) fn over_chat(&self, at: gpui::Point<Pixels>) -> bool {
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        self.chat_w > 0.0 && x >= self.width - self.chat_w && x < self.width && y >= toolbar_h() && y < self.panel_top.min(self.body_bottom())
    }

    /// Gives the pane the keys, taking them from every other panel and from the terminal.
    pub(super) fn focus_chat(&mut self, cx: &mut Context<Self>) {
        self.leave_panels(cx);
        self.chat_focus = true;
    }

    /// AI Chat: shows the pane and gives it the keys, or from the pane hides it and gives them back to the text.
    pub(super) fn toggle_chat(&mut self, cx: &mut Context<Self>) {
        let command = self.session.chat_toggle(self.chat_focus);
        if command == ChatCommand::Close { self.chat_focus = false; }
        self.dispatch(Command::Chat(command), cx);
        if self.session.state().chat().is_some_and(|v| v.shown) { self.focus_chat(cx); }
    }

    /// Chats… and the commands that delete: shows the pane with its list and gives it the keys.
    pub(super) fn open_chats(&mut self, id: CommandId, cx: &mut Context<Self>) {
        if let Some(command) = self.session.chat_list_command(id, self.chat_focus) { self.dispatch(Command::Chat(command), cx); }
        if self.session.state().chat().is_some_and(|v| v.shown) { self.focus_chat(cx); }
    }

    pub(super) fn chat_layout(&mut self) -> Option<ChatLayout> {
        // Another panel that took the keys since has them: the pane never types beside it.
        if self.chat_focus && (self.tree_focus || self.results_focus || self.log_focus || self.find_focus.is_some()
            || self.crumb_focus.is_some() || self.session.state().terminal().focused())
        {
            self.chat_focus = false;
        }
        if !self.session.state().chat().is_some_and(|v| v.shown) {
            self.chat_focus = false;
            self.chat_scroll = 0;
            self.chat_seen = 0;
            self.chat_rows = None;
            self.chat_hover = None;
            return None;
        }
        let width = self.chat_width();
        let (top, bottom) = (toolbar_h(), self.panel_top.min(self.body_bottom()));
        let head = top + line_h();
        // Too narrow or too short for a row of text above the composer: nothing shows and the keys go back.
        if width < 8.0 * self.char_w + 2.0 * PAD || bottom - head < 4.0 * line_h() {
            self.chat_focus = false;
            self.chat_hover = None;
            return None;
        }
        let x = self.width - width;
        let cols = (((width - 2.0 * PAD) / self.char_w).floor() as usize).max(1);
        self.session.chat_laid_out(cols);
        let state = self.session.state();
        let (view, edited, listed) = (state.chat()?, state.chat_field()?, state.chat_listed());
        // Another conversation shows from its newest row.
        if view.id != self.chat_of { (self.chat_of, self.chat_scroll, self.chat_seen) = (view.id, 0, 0); }
        let stamp = self.session.state().chat_stamp();
        let rows = match &self.chat_rows {
            Some((seen, at, rows)) if *seen == stamp && *at == cols => rows.clone(),
            _ => {
                let rows = std::rc::Rc::new(self.session.state().chat_rows(cols));
                self.chat_rows = Some((stamp, cols, rows.clone()));
                rows
            }
        };
        // The references: what is attached, then the editor's file once the chat stopped following it. A chip keeps
        // its `×` (or its `+`) when its name is cut to the row.
        let named = self.session.state().chat_chips();
        let widths: Vec<usize> = named.iter().map(ChatChip::width).collect();
        let places = rows::chips(&widths, cols, 1);
        let chip_h = line_h() + GAP;
        // The composer (the list's filter in its place): the text wrapped to its box (a cell kept for the caret at a row's end), up to COMPOSER_ROWS
        // rows, scrolled to keep the caret's row.
        let field_cols = (((width - 2.0 * PAD - 2.0 * GAP - 4.0) / self.char_w).floor() as usize).saturating_sub(1).max(1);
        let (lines, caret_line) = rows::composer(edited.text, edited.cursor.caret(edited.text), field_cols);
        // What the transcript must keep (one row) decides how tall the composer and the chips may be.
        let room = bottom - head;
        let hint_h = line_h() + GAP;
        let shown = lines.len().clamp(1, rows::COMPOSER_ROWS).min(((room - hint_h - 2.0 * GAP - line_h()) / line_h()).floor().max(1.0) as usize);
        let line_first = caret_line.saturating_sub(shown - 1).min(lines.len().saturating_sub(shown));
        let field_h = shown as f32 * line_h() + 2.0 * GAP;
        let chip_rows = places.last().map_or(0, |(row, _)| row + 1).min(((room - hint_h - field_h - GAP - line_h()) / chip_h).floor().max(0.0) as usize);
        // What the pane asks about the caret, half a cell around each label, under the name it asks about: the first
        // rows to go in a short pane, that name with the last of them.
        let asked = state.chat_asks();
        let asks = rows::chips(&asked.iter().map(|hit| lenz_content::wrap::width(hit.label()) + 1).collect::<Vec<_>>(), cols, 1);
        let ask_h = line_h() + GAP;
        let ask_rows = asks.last().map_or(0, |(row, _)| row + 1).min((((room - hint_h - field_h - GAP - line_h() - chip_rows as f32 * chip_h) / ask_h).floor().max(0.0) as usize).saturating_sub(1));
        let asks_h = if ask_rows > 0 { (ask_rows + 1) as f32 * ask_h } else { 0.0 };
        let field_top = bottom - hint_h - asks_h - field_h;
        let target = (ask_rows > 0).then(|| (rect(x + PAD, field_top + field_h + GAP, width - 2.0 * PAD, line_h()), self.session.chat_target(cols)));
        let chips_top = field_top - chip_rows as f32 * chip_h;
        let chips = named.into_iter().zip(places).filter(|(_, (row, _))| *row < chip_rows).map(|(chip, (row, columns))| {
            let bounds = rect(x + PAD + columns.start as f32 * self.char_w, chips_top + row as f32 * chip_h, columns.len() as f32 * self.char_w, line_h());
            Chip { bounds, label: chip.label(columns.len()), chip }
        }).collect();
        // The transcript, a little below the title row so a question's ground does not touch it.
        let body = rect(x, head + GAP + 2.0, width, (chips_top - 2.0 * GAP - 2.0 - head).max(0.0));
        let visible = (f32::from(body.size.height) / line_h()).floor() as usize;
        // The scroll counts rows up from the newest; rows added below a scrolled view leave what it shows in place.
        let most = rows.len().saturating_sub(visible);
        // The list shows its highlighted row instead, and leaves that scroll as it was.
        let first = state.chat_list_first(&rows, visible).unwrap_or_else(|| {
            if self.chat_scroll > 0 && rows.len() > self.chat_seen { self.chat_scroll += rows.len() - self.chat_seen; }
            self.chat_seen = rows.len();
            self.chat_scroll = self.chat_scroll.min(most);
            most - self.chat_scroll
        });
        let (draft, cursor) = (edited.text.to_owned(), edited.cursor);
        // The title row's buttons, right to left, each only where the title keeps its place.
        let chats = state.chat_label(ChatHit::Chats);
        let mut buttons = Vec::new();
        let mut end = x + width - 4.0;
        for (hit, label, enabled) in [(ChatHit::Close, ChatHit::Close.label(), true), (ChatHit::New, ChatHit::New.label(), self.session.disabled(CommandId::ChatNew).is_none()), (ChatHit::Chats, &*chats, true)] {
            let wide = (lenz_content::wrap::width(label) + 2) as f32 * self.char_w;
            if end - wide < x + PAD + 6.0 * self.char_w { break; }
            end -= wide;
            buttons.push((rect(end, top, wide, line_h()), hit, enabled));
        }
        let title = code_core::chrome::ellipsize(&state.chat_title(), ((end - x - PAD) / self.char_w - 1.0).max(0.0) as usize);
        buttons.extend(asked.iter().copied().zip(asks).filter(|(_, (row, _))| *row < ask_rows).map(|(hit, (row, columns))| {
            (rect(x + PAD + columns.start as f32 * self.char_w, field_top + field_h + GAP + (row + 1) as f32 * ask_h, columns.len() as f32 * self.char_w, line_h()), hit, true)
        }));
        let mut hint_cols = cols;
        if let Some(hit) = state.chat_row_end() {
            let wide = lenz_content::wrap::width(hit.label()) + 2;
            if cols >= wide {
                buttons.push((rect(x + width - PAD - wide as f32 * self.char_w, bottom - hint_h, wide as f32 * self.char_w, line_h()), hit, true));
                hint_cols = cols - wide;
            }
        }
        let hint = rect(x + PAD, bottom - hint_h, hint_cols as f32 * self.char_w, line_h());
        let tip = self.chat_hover.filter(|_| self.modal.is_none()).and_then(|hot| buttons.iter().find_map(|(b, hit, _)| (*b == hot).then_some((*b, hit.tip()?)))).map(|(b, tip)| {
            let w = lenz_content::wrap::width(tip) as f32 * self.char_w + 16.0;
            (rect(f32::from(b.left()).min(self.width - w - 4.0).max(0.0), bottom - hint_h, w, hint_h), tip)
        });
        // Over the transcript's last rows, as wide as the composer: as many rows as it has room for, and one in the
        // shortest pane, so the keys never act on a list that is not drawn.
        let room = ((f32::from(body.size.height) - 2.0 * GAP) / line_h()).floor().max(1.0) as usize;
        let offered = view.mention_rows(self.chat_focus && !listed, (((width - 2.0 * PAD) / self.char_w).floor() as usize).saturating_sub(2), room);
        let mention = (!offered.is_empty()).then(|| {
            let h = offered.len() as f32 * line_h() + 2.0 * GAP;
            (rect(x + PAD, f32::from(body.bottom()) - h, width - 2.0 * PAD, h), offered)
        });
        let now = std::time::Instant::now();
        let waits = rows.iter().skip(first).take(visible + 1).filter(|r| r.marks.iter().any(|(_, mark)| *mark == Mark::Live))
            .filter_map(|r| self.session.state().chat_wait(r.turn).map(|w| (r.turn, now.saturating_duration_since(w.since()), w.meter(now)))).collect();
        let picked = view.selection.and_then(|s| s.span(&rows));
        let dropping = self.chat_drop;
        let hint_text = if dropping { "Drop to attach" } else { state.chat_hint(self.chat_focus, hint_cols) };
        Some(ChatLayout {
            bounds: rect(x, top, width, bottom - top), title, chats, listed, buttons, body, cols, picked, rows, waits, first, visible, chips, target, tip, mention,
            field: rect(x + PAD, field_top, width - 2.0 * PAD, field_h), draft, cursor, placeholder: edited.placeholder, lines, line_first,
            hint, hint_text, focused: self.chat_focus, dropping,
        })
    }

    /// Selects text of the conversation; on Linux a selection that is not empty becomes the primary selection.
    fn chat_select(&mut self, l: &ChatLayout, selection: Selection, cx: &mut Context<Self>) {
        if self.session.state().chat().is_some_and(|v| v.selection == Some(selection)) { return; }
        self.dispatch(Command::Chat(ChatCommand::Select(Some(selection))), cx);
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        if let Some(text) = selection.text(&l.rows) { cx.write_to_primary(ClipboardItem::new_string(text)); }
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let _ = l;
    }

    /// Takes the held selection to the pointer, or to the edge row nearest to it.
    fn chat_drag_to(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(l) = self.chat_layout() else { return };
        let Some(selection) = self.session.state().chat().and_then(|v| v.selection) else { return };
        if let Some(spot) = l.spot(at, self.char_w) { self.chat_select(&l, selection.drag(&l.rows, spot), cx); }
    }

    /// The pointer moves with the button down after a press in the conversation. `false` when no such press is held.
    pub(super) fn chat_drag_move(&mut self, ev: &gpui::MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        if self.chat_drag_at.is_none() { return false; }
        if ev.pressed_button != Some(MouseButton::Left) || self.modal.is_some() { self.chat_drag_at = None; return false; }
        self.chat_drag_at = Some(ev.position);
        self.chat_drag_to(ev.position, cx);
        if !self.chat_ticking {
            self.chat_ticking = true;
            cx.spawn(async move |this, cx| {
                let mut part = 0.0;
                loop {
                    cx.background_executor().timer(lenz_gpui::scroll::DRAG_TICK).await;
                    if !this.update(cx, |v: &mut Self, cx| v.chat_drag_tick(&mut part, cx)).unwrap_or(false) { break; }
                }
            }).detach();
        }
        true
    }

    /// Held past the conversation's top or bottom, the selection scrolls on with it. `false` once nothing is held there.
    fn chat_drag_tick(&mut self, part: &mut f32, cx: &mut Context<Self>) -> bool {
        let held = self.chat_drag_at.filter(|_| self.modal.is_none()).zip(self.chat_layout());
        let past = held.as_ref().map_or(0.0, |(at, l)| f32::from(at.y - l.body.top()).min(0.0) + f32::from(at.y - l.body.bottom()).max(0.0));
        let Some((at, l)) = held.filter(|_| past != 0.0) else { self.chat_ticking = false; return false };
        let steps = lenz_gpui::scroll::steps(part, lenz_gpui::scroll::drag_rows(past, line_h()));
        if steps != 0 { self.chat_scroll_by(-(steps as isize), &l); self.chat_drag_to(at, cx); cx.notify(); }
        true
    }

    /// Runs what a control of the pane does.
    fn chat_hit(&mut self, hit: ChatHit, window: &mut Window, cx: &mut Context<Self>) {
        if hit.leaves() { self.chat_focus = false; }
        match hit.act() {
            ChatAct::Do(command) => self.dispatch(Command::Chat(command), cx),
            // As the menu runs it: the view it opens takes the keys. The menu greys one that cannot run; the pane
            // says why in the status line, as the terminal does.
            ChatAct::Run(id) => match self.session.disabled(id) {
                Some(why) => self.dispatch(Command::Notice(why.into()), cx),
                None => self.run(id, window, cx),
            },
            ChatAct::Go { kind, view } => self.open_card(kind, view, cx),
        }
    }

    /// Shows a card's Lineage or Sketch with the keys, opening one that was closed or replaced again.
    pub(super) fn open_card(&mut self, kind: CardKind, view: u64, cx: &mut Context<Self>) {
        if !self.session.state().chat_card_open(kind, view) { self.dispatch(Command::Chat(ChatCommand::Reopen { kind, view }), cx); }
        if self.session.state().chat_card_open(kind, view) { self.show_result(cx); }
    }

    /// A press in the pane: a control runs, the composer takes the caret, the conversation starts a selection (two
    /// presses take the word, three the paragraph, Shift goes on from the last one). `false` outside the pane and on its edge,
    /// which is dragged.
    pub(super) fn chat_down(&mut self, ev: &gpui::MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let at = ev.position;
        if !self.over_chat(at) || matches!(self.divider_at(f32::from(at.x), f32::from(at.y)), Some(Drag::Chat)) { return false; }
        let Some(l) = self.chat_layout().filter(|l| l.bounds.contains(&at)) else { return false };
        self.focus_chat(cx);
        if let Some((_, hit)) = l.control_at(at, self.char_w) {
            self.chat_hit(hit, window, cx);
        } else if l.field.contains(&at) {
            // The nearest row of the draft, and the nearest place in it.
            let distance = |b: &Bounds<Pixels>| (f32::from(b.center().y) - f32::from(at.y)).abs();
            if let Some((bounds, range)) = l.composer_rows().min_by(|(a, _), (b, _)| distance(a).total_cmp(&distance(b))) {
                let text = l.draft.get(range.clone()).unwrap_or_default();
                let view = lenz_gpui::field::View { text, cursor: field_edit::Cursor { caret: Some(0), anchor: None }, bounds, char_w: self.char_w, active: false };
                let caret = range.start + lenz_gpui::field::hit_test(view, at, window, metrics(&self.font));
                self.dispatch(Command::Chat(ChatCommand::Edit(field_edit::Command::Select { anchor: caret, caret })), cx);
                self.dispatch(Command::Chat(ChatCommand::Select(None)), cx);
            }
        } else if !l.listed && l.body.contains(&at) && let Some(spot) = l.spot(at, self.char_w) {
            let before = self.session.state().chat().and_then(|v| v.selection).filter(|_| ev.modifiers.shift);
            self.chat_select(&l, Selection::press(&l.rows, l.cols, spot, ev.click_count, before), cx);
            self.chat_drag_at = (ev.click_count <= 1).then_some(at);
        }
        cx.notify();
        true
    }

    /// The pointer over the pane: the control under it is raised. Whether text that can be selected is under it.
    pub(super) fn chat_move(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let over = self.modal.is_none() && self.over_chat(at);
        let l = if over { self.chat_layout() } else { None };
        let hover = l.as_ref().and_then(|l| l.control_at(at, self.char_w)).map(|(b, _)| b);
        if hover != self.chat_hover { self.chat_hover = hover; cx.notify(); }
        hover.is_none() && l.is_some_and(|l| l.field.contains(&at) || !l.listed && l.body.contains(&at) && !l.rows.is_empty())
    }

    /// Files released at `at` are attached when that is in the pane, which then has the keys. `false` elsewhere.
    pub(super) fn chat_drop_paths(&mut self, paths: &[PathBuf], at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> bool {
        self.chat_drop = false;
        if self.modal.is_some() || paths.is_empty() || !self.over_chat(at) { return false; }
        self.focus_chat(cx);
        self.dispatch(Command::Chat(ChatCommand::AddPaths(paths.to_vec())), cx);
        true
    }

    /// Files are dragged with the pointer at `at` (`None`: no longer): over the pane, it shows that it takes them.
    pub(super) fn chat_drag_over(&mut self, at: Option<gpui::Point<Pixels>>, cx: &mut Context<Self>) {
        let over = self.modal.is_none() && at.is_some_and(|at| self.over_chat(at));
        if over != self.chat_drop { self.chat_drop = over; cx.notify(); }
    }

    /// The wheel over the pane scrolls its transcript, within its rows. `false` outside the pane.
    pub(super) fn chat_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        if !self.over_chat(ev.position) { return false; }
        let Some(l) = self.chat_layout() else { return false };
        let delta = match ev.delta { ScrollDelta::Pixels(p) => f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => p.y * 3.0 };
        let rows = delta.round() as isize;
        // The list keeps its highlighted row in view, so the wheel moves that; a move of one row would go round its ends.
        if l.listed { if rows != 0 { self.dispatch(Command::Chat(ChatCommand::ListMove(-rows.signum() * rows.abs().max(2))), cx); } } else { self.chat_scroll_by(rows, &l); }
        cx.notify();
        true
    }

    /// Scrolls the transcript `rows` towards its older rows (negative: towards the newest).
    fn chat_scroll_by(&mut self, rows: isize, l: &ChatLayout) {
        self.chat_scroll = self.chat_scroll.saturating_add_signed(rows).min(l.rows.len().saturating_sub(l.visible));
    }

    /// A key while the pane has the keys; `false` passes it on.
    pub(super) fn chat_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.chat_focus { return false; }
        let Some(l) = self.chat_layout().filter(|l| l.focused) else { return false };
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let key = field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
        match self.session.chat_pane_key(&key, self.key_command(ev)) {
            // The menu takes the keys, and gives them back when it is dismissed.
            ChatKey::Menu => { self.chat_focus = false; self.chat_return = true; return false; }
            ChatKey::Run(id) => self.run(id, window, cx),
            ChatKey::Leave => self.chat_focus = false,
            ChatKey::Scroll { older, page } => {
                let rows = if page { l.visible.saturating_sub(1).max(1) as isize } else { 1 };
                self.chat_scroll_by(if older { rows } else { -rows }, &l);
            }
            ChatKey::Do(command) => {
                let command = if command == Command::Chat(ChatCommand::Edit(field_edit::Command::Paste)) {
                    match cx.read_from_clipboard().and_then(|c| c.text()).filter(|t| !t.is_empty()) {
                        Some(text) => Command::Chat(ChatCommand::Edit(field_edit::Command::Insert(text))),
                        None => return true,
                    }
                } else { command };
                // A sent question shows at the newest rows.
                if command == Command::Chat(ChatCommand::Send) { self.chat_scroll = 0; }
                self.dispatch(command, cx);
            }
            ChatKey::Ignored => {}
        }
        cx.notify();
        true
    }
}

/// A row's text with its marks: strong and headings bold, emphasis slanted, code on its own ground, links and cited
/// lines in the accent, all legible on the ground `under`; `picked` bytes of it on the selection's ground.
#[allow(clippy::too_many_arguments)]
fn paint_row(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y): (f32, f32), row: &Row, color: u32, under: u32, picked: Option<&std::ops::Range<usize>>) {
    if row.text.is_empty() { return; }
    let heading = row.kind == RowKind::Heading;
    let mut cuts = vec![0, row.text.len()];
    for (range, _) in &row.marks { cuts.extend([range.start.min(row.text.len()), range.end.min(row.text.len())]); }
    cuts.extend(picked.iter().flat_map(|range| [range.start.min(row.text.len()), range.end.min(row.text.len())]));
    cuts.sort_unstable();
    cuts.dedup();
    let runs: Vec<gpui::TextRun> = cuts.windows(2).filter(|w| row.text.is_char_boundary(w[0]) && row.text.is_char_boundary(w[1])).map(|w| {
        let mark = row.marks.iter().find(|(range, _)| range.start <= w[0] && w[1] <= range.end).map(|(_, mark)| *mark);
        let mut font = m.font.clone();
        if heading || mark == Some(Mark::Strong) { font.weight = gpui::FontWeight::BOLD; }
        if mark == Some(Mark::Emphasis) { font.style = gpui::FontStyle::Italic; }
        // A cited line and the way to a card's view sit on a chip, a link on the pane.
        let fg = match mark {
            Some(Mark::Cite(_) | Mark::Open { .. } | Mark::Canvas(_) | Mark::Keep | Mark::Change { .. }) => legible(p, p.accent, lift(p)),
            Some(Mark::Place(_)) => legible(p, p.accent, under),
            Some(Mark::Stands(state)) => rows::stands(p, state, under),
            Some(Mark::DeleteNow) => legible(p, p.error, lift(p)),
            Some(Mark::Link) => legible(p, p.accent, under),
            Some(Mark::Dim | Mark::Forget(_)) => quiet(p, under),
            _ => color,
        };
        let on = picked.is_some_and(|range| range.start <= w[0] && w[1] <= range.end);
        let (fg, ground) = if on { (legible(p, fg, p.sel_bg), Some(p.sel_bg)) } else { (fg, (mark == Some(Mark::Code)).then(|| lift(p))) };
        gpui::TextRun { len: w[1] - w[0], font, color: lenz_gpui::color(fg), background_color: ground.map(lenz_gpui::color), underline: None, strikethrough: None }
    }).collect();
    if runs.iter().map(|r| r.len).sum::<usize>() != row.text.len() { return lenz_gpui::text(window, cx, m, x, y, &row.text, color); }
    // Bidi controls show as a mark of the same length, so the runs' offsets hold.
    let shown = lenz_content::display::show_bidi(&row.text).into_owned();
    let line = window.text_system().shape_line(gpui::SharedString::from(shown), px(m.font_size), &runs, None);
    let at = gpui::point(px(x), px(y));
    let _ = line.paint_background(at, px(m.line_h), gpui::TextAlign::Left, None, window, cx);
    let _ = line.paint(at, px(m.line_h), gpui::TextAlign::Left, None, window, cx);
}

/// A line that says an Agent works, at `(x, y)` on `ground`, with a light moving over it.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_light(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y): (f32, f32), text: &str, ground: u32, elapsed: std::time::Duration) {
    let cols = lenz_content::wrap::width(text);
    let mut at = 0;
    let runs: Vec<gpui::TextRun> = text.chars().map(|c| {
        let color = code_core::agent::wait::color(p, ground, at, cols, elapsed);
        at += lenz_content::wrap::width(c.encode_utf8(&mut [0; 4]));
        gpui::TextRun { len: c.len_utf8(), font: m.font.clone(), color: lenz_gpui::color(color), background_color: None, underline: None, strikethrough: None }
    }).collect();
    let line = window.text_system().shape_line(gpui::SharedString::from(text.to_owned()), px(m.font_size), &runs, None);
    let _ = line.paint(gpui::point(px(x), px(y)), px(m.line_h), gpui::TextAlign::Left, None, window, cx);
}

/// What an Agent does now, with a light moving over it, and at the row's end how long it has taken where that fits.
#[allow(clippy::too_many_arguments)]
fn paint_live(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, (x, y, w): (f32, f32, f32), text: &str, ground: u32, wait: Option<&(usize, std::time::Duration, String)>, char_w: f32) {
    let Some((_, elapsed, meter)) = wait else { return lenz_gpui::text(window, cx, m, x, y, text, quiet(p, ground)) };
    paint_light(window, cx, m, p, (x, y), text, ground, *elapsed);
    let (cols, end) = (lenz_content::wrap::width(text), lenz_content::wrap::width(meter) as f32 * char_w);
    if (cols + 2) as f32 * char_w + end <= w { lenz_gpui::text(window, cx, m, x + w - end, y, meter, quiet(p, ground)); }
}

/// Paints the pane at the window's origin `(x0, y0)`; `hot` is the control under the pointer.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, x0: f32, y0: f32, l: &ChatLayout, char_w: f32, hot: Option<Bounds<Pixels>>) {
    let at = |b: &Bounds<Pixels>| (x0 + f32::from(b.left()), y0 + f32::from(b.top()), f32::from(b.size.width), f32::from(b.size.height));
    let (x, top, w, h) = at(&l.bounds);
    let round = |window: &mut Window, b: (f32, f32, f32, f32), radius: f32, color: u32| window.paint_quad(gpui::fill(rect(b.0, b.1, b.2, b.3), rgb(color)).corner_radii(px(radius)));
    // `raised` is a control under the pointer.
    let (lift, raised, dim) = (lift(p), p.menu_selected(p.sidebar_bg), quiet(p, p.sidebar_bg));
    lenz_gpui::fill(window, x, top, w, line_h(), p.header_bg);
    lenz_gpui::fill(window, x, top + line_h(), w, h - line_h(), p.sidebar_bg);
    lenz_gpui::fill(window, x, top, 1.0, h, p.border);
    lenz_gpui::text(window, cx, m, x + PAD, top, &l.title, if l.focused { p.fg } else { quiet(p, p.header_bg) });
    for (b, hit, enabled) in &l.buttons {
        let label = if *hit == ChatHit::Chats { &*l.chats } else { hit.label() };
        let (bx, by, bw, bh) = at(b);
        let hover = *enabled && hot == Some(*b);
        match hit {
            // Cancel is the pane's one outlined button: it stops work the user is waiting on.
            ChatHit::Cancel => lenz_gpui::popup::field(window, bx, by, bw, bh, p.border, if hover { raised } else { p.sidebar_bg }),
            ChatHit::Ask(_) | ChatHit::Edits { .. } if hover => round(window, (bx, by + 1.0, bw, bh - 2.0), 4.0, raised),
            _ if hover => round(window, (bx, by + 2.0, bw, bh - 4.0), 4.0, p.menu_selected(p.header_bg)),
            _ => {}
        }
        let tx = bx + ((bw - lenz_content::wrap::width(label) as f32 * char_w) / 2.0).max(0.0);
        // An ask reads as something to press, like a cited line; the title row's buttons are plain text.
        // So does applying at once; that the user applies is the rule, and quieter.
        let color = match hit {
            ChatHit::Ask(_) | ChatHit::Edits { at_once: true } => legible(p, p.accent, if hover { raised } else { p.sidebar_bg }),
            ChatHit::Edits { at_once: false } => quiet(p, if hover { raised } else { p.sidebar_bg }),
            _ if *enabled => p.fg,
            _ => quiet(p, p.header_bg),
        };
        lenz_gpui::text(window, cx, m, tx, by, label, color);
    }
    // The transcript: a question on a raised ground with what it attached, the answer below it.
    let (bx, by, bw, bh) = at(&l.body);
    let tx = bx + PAD;
    // Two pixels above the first row are the top edge of a question's ground.
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(bx, by - 2.0, bw, bh + 2.0) }), |window| {
        let asked = |row: &Row| matches!(row.kind, RowKind::Question | RowKind::Sent);
        let shown = || l.rows.iter().skip(l.first).take(l.visible + 1).enumerate();
        // A question's rows share one ground, taken in runs of them.
        let mut run: Option<(usize, usize)> = None;
        for (n, is) in shown().map(|(n, row)| (n, asked(row))).chain([(usize::MAX, false)]) {
            match (is, run) {
                (true, None) => run = Some((n, n)),
                (true, Some((from, _))) => run = Some((from, n)),
                (false, Some((from, to))) => {
                    let ground = (tx - 6.0, by + from as f32 * line_h() - 2.0, bw - 2.0 * PAD + 12.0, (to - from + 1) as f32 * line_h() + 4.0);
                    round(window, ground, 6.0, lift);
                    lenz_gpui::markdown::outline(window, ground.0, ground.1, ground.2, ground.3, 6.0, p.border, false);
                    run = None;
                }
                (false, None) => {}
            }
        }
        // The list's highlighted chat and what it says below its name share one, and the row under the pointer has its own.
        let held = l.rows.iter().find(|r| r.kind == RowKind::Chat { at: true }).map(|r| r.turn);
        let entry = |row: &Row| l.listed && held == Some(row.turn);
        let chosen = if l.focused { raised } else { lift };
        if let Some((from, _)) = shown().find(|(_, row)| entry(row)) {
            let rows = shown().filter(|(_, row)| entry(row)).count();
            round(window, (tx - 6.0, by + from as f32 * line_h(), bw - 2.0 * PAD + 12.0, rows as f32 * line_h()), 4.0, chosen);
        }
        for (n, row) in shown() {
            let y = by + n as f32 * line_h();
            let mut ground = if entry(row) { chosen } else if asked(row) { lift } else { p.sidebar_bg };
            if l.listed && !entry(row) && row.marks.iter().any(|(range, mark)| ChatHit::of(*mark, row.turn).is_some() && hot == Some(l.mark_bounds(n, row, range, *mark, char_w))) {
                ground = lift;
                round(window, (tx - 6.0, y, bw - 2.0 * PAD + 12.0, line_h()), 4.0, lift);
            }
            let dim = quiet(p, ground);
            let picked = l.picked.and_then(|span| Selection::within(span, l.first + n, row)).filter(|range| !range.is_empty());
            let picked = picked.as_ref();
            match row.kind {
                _ if row.marks.iter().any(|(_, mark)| *mark == Mark::Live) => {
                    paint_live(window, cx, m, p, (tx, y, bw - 2.0 * PAD), &row.text, ground, l.waits.iter().find(|(turn, ..)| *turn == row.turn), char_w);
                }
                RowKind::Blank => {}
                RowKind::Rule => lenz_gpui::fill(window, tx, y + line_h() / 2.0, bw - 2.0 * PAD, 1.0, p.border),
                RowKind::Code => {
                    lenz_gpui::fill(window, tx - 6.0, y, bw - 2.0 * PAD + 12.0, line_h(), p.bg);
                    paint_row(window, cx, m, p, (tx, y), row, p.fg, ground, picked);
                }
                RowKind::Line(side) => {
                    let ground = rows::line_ground(p, side);
                    lenz_gpui::fill(window, tx - 6.0, y, bw - 2.0 * PAD + 12.0, line_h(), ground);
                    paint_row(window, cx, m, p, (tx, y), row, rows::line_text(p, side), ground, picked);
                }
                RowKind::Cites | RowKind::Change => {
                    // Of a change's or a canvas's row only its control is a chip: its name is a link and how it stands is said.
                    for (range, mark) in &row.marks {
                        let over = ChatHit::of(*mark, row.turn).is_some() && hot == Some(l.cite_bounds(n, row, range, char_w));
                        if row.kind == RowKind::Change && !over && !matches!(mark, Mark::Change { .. } | Mark::Canvas(_)) { continue; }
                        let chip = l.cite_bounds(n, row, range, char_w);
                        round(window, at(&chip), 4.0, if hot == Some(chip) { raised } else { lift });
                    }
                    paint_row(window, cx, m, p, (tx, y), row, p.fg, ground, picked);
                }
                RowKind::Chat { .. } => {
                    // Under the pointer, the `×` stands out from its row.
                    let cross = row.marks.iter().find(|(range, mark)| matches!(mark, Mark::Forget(_)) && hot == Some(l.mark_bounds(n, row, range, *mark, char_w)));
                    paint_row(window, cx, m, p, (tx, y), row, p.fg, ground, picked);
                    if let Some((range, _)) = cross {
                        let chip = l.cite_bounds(n, row, range, char_w);
                        let (cx0, cy, cw, ch) = at(&chip);
                        round(window, (cx0, cy, cw, ch), 4.0, p.menu_selected(ground));
                        lenz_gpui::text(window, cx, m, cx0 + 0.5 * char_w, y, row.text.get(range.clone()).unwrap_or_default(), p.fg);
                    }
                }
                RowKind::Agent => {
                    paint_row(window, cx, m, p, (tx, y), row, dim, ground, picked);
                    let copy = l.copy_bounds(n, char_w);
                    let (cx0, cy, cw, ch) = at(&copy);
                    lenz_gpui::fill(window, cx0, cy, cw + PAD, ch, p.sidebar_bg);
                    if hot == Some(copy) { round(window, (cx0, cy + 2.0, cw, ch - 4.0), 4.0, raised); }
                    lenz_gpui::text(window, cx, m, cx0 + char_w, cy, ChatHit::Copy(row.turn).label(), if hot == Some(copy) { p.fg } else { dim });
                }
                RowKind::Sent => paint_row(window, cx, m, p, (tx, y), row, dim, ground, picked),
                RowKind::Note => paint_row(window, cx, m, p, (tx, y), row, dim, ground, picked),
                RowKind::Failed => paint_row(window, cx, m, p, (tx, y), row, legible(p, p.error, ground), ground, picked),
                RowKind::Question | RowKind::Text | RowKind::Heading => paint_row(window, cx, m, p, (tx, y), row, p.fg, ground, picked),
            }
        }
    });
    lenz_gpui::popup::scrollbar(window, bx, by, bw, bh, lenz_gpui::popup::Scrolled { total: l.rows.len(), first: l.first, visible: l.visible }, p);
    if let Some((list, rows)) = &l.mention {
        let (lx, ly, lw, lh) = at(list);
        lenz_gpui::popup::surface(window, lx, ly, lw, lh, p);
        let ground = lenz_gpui::popup::colors(p).0;
        for (n, row) in rows.iter().enumerate() {
            let b = ChatLayout::mention_bounds(list, n);
            let (rx, ry, rw, rh) = at(&b);
            if row.selected || row.hit.is_some() && hot == Some(b) { lenz_gpui::popup::row(window, rx, ry, rw, rh, lenz_gpui::popup::selected(p)); }
            lenz_gpui::text(window, cx, m, rx + char_w - 2.0, ry, &row.text, if row.hit.is_some() { p.fg } else { quiet(p, ground) });
        }
    }
    // The references.
    for chip in &l.chips {
        let (cx0, cy, cw, ch) = at(&chip.bounds);
        let hover = hot.is_some_and(|h| chip.bounds.contains(&h.center()));
        let kind = chip.chip.kind;
        match kind {
            // One the user added is filled and stays; the one that follows the editor is an outline, in italics.
            ChipKind::Pinned => round(window, (cx0, cy, cw, ch), 4.0, if hover { raised } else { lift }),
            ChipKind::Follows | ChipKind::Offered => if hover { round(window, (cx0, cy, cw, ch), 4.0, lift); },
        }
        lenz_gpui::markdown::outline(window, cx0, cy, cw, ch, 4.0, p.border, kind == ChipKind::Offered);
        let slanted = Font { style: gpui::FontStyle::Italic, ..m.font.clone() };
        let font = if kind == ChipKind::Follows { Metrics { font: &slanted, ..m } } else { m };
        lenz_gpui::text(window, cx, font, cx0 + char_w, cy, &chip.label, if kind == ChipKind::Offered { quiet(p, if hover { lift } else { p.sidebar_bg }) } else { p.fg });
    }
    // The composer.
    let (fx, fy, fw, fh) = at(&l.field);
    lenz_gpui::popup::field(window, fx, fy, fw, fh, if l.focused || l.dropping { p.accent } else { p.border }, p.bg);
    let caret = l.cursor.caret(&l.draft);
    let selection = l.cursor.selection(&l.draft);
    let last = l.lines.len().saturating_sub(1);
    window.with_content_mask(Some(gpui::ContentMask { bounds: rect(fx, fy, fw, fh) }), |window| {
        for (n, (bounds, range)) in l.composer_rows().enumerate() {
            let text = l.draft.get(range.clone()).unwrap_or_default();
            // The caret belongs to one row: at a wrap it starts the next.
            let holds = range.start <= caret && (caret < range.end || l.line_first + n == last);
            let within = |at: usize| at.clamp(range.start, range.end) - range.start;
            let cursor = match &selection {
                Some(selected) if selected.start < range.end && range.start < selected.end => {
                    let (start, end) = (within(selected.start), within(selected.end));
                    if caret == selected.start { field_edit::Cursor { caret: Some(start), anchor: Some(end) } } else { field_edit::Cursor { caret: Some(end), anchor: Some(start) } }
                }
                _ => field_edit::Cursor { caret: Some(if holds { within(caret) } else { 0 }), anchor: None },
            };
            let (rx, ry, rw, rh) = at(&bounds);
            lenz_gpui::field::paint(lenz_gpui::field::View { text, cursor, bounds: rect(rx, ry, rw, rh), char_w, active: l.focused && holds }, window, cx, m, p);
        }
        if l.draft.is_empty() { lenz_gpui::text(window, cx, m, fx + GAP + 2.0 + if l.focused { 4.0 } else { 0.0 }, fy + GAP, l.placeholder, quiet(p, p.bg)); }
    });
    if let Some((bounds, text)) = &l.target {
        let (tx, ty, ..) = at(bounds);
        lenz_gpui::text(window, cx, m, tx, ty, text, dim);
    }
    let (hx, hy, hw, _) = at(&l.hint);
    lenz_gpui::text(window, cx, m, hx, hy, &code_core::chrome::ellipsize(l.hint_text, (hw / char_w).max(0.0) as usize), dim);
    if let Some((bounds, tip)) = &l.tip {
        let (tx, ty, tw, th) = at(bounds);
        lenz_gpui::popup::surface(window, tx, ty, tw, th, p);
        lenz_gpui::text(window, cx, m, tx + 8.0, ty + (th - m.line_h) / 2.0, tip, p.fg);
    }
}
