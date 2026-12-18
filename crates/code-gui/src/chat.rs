//! The chat pane right of the files panel: a title row beside the tabs, the conversation as the core's rows
//! ([`rows::transcript`]), the references' chips, the composer and its hint. Keys, clicks and the wheel go through the
//! core's chat commands; the pane keeps only its width, its scroll and whether it has the keys.
use super::*;
use code_core::agent::chat::rows::{self, Mark, Row, RowKind};
use code_core::session::ChatCommand;
use lenz_content::field_edit;

/// Space between the pane's edges and its content.
const PAD: f32 = 10.0;
/// Rows the composer grows to before it scrolls.
const COMPOSER_ROWS: usize = 6;
/// Space between a chip row and the next, and around the composer's text inside its box.
const GAP: f32 = 4.0;

fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
    Bounds { origin: gpui::point(px(x), px(y)), size: gpui::size(px(w.max(0.0)), px(h.max(0.0))) }
}

/// What a press in the pane does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatHit {
    New,
    Close,
    Cancel,
    /// Copy a turn's answer.
    Copy(usize),
    Cite { turn: usize, cite: usize },
    /// Stop attaching the reference at this index.
    Remove(usize),
    /// Keep what the editor shows attached: the chip that follows it, or the one that offers it.
    Pin,
}

/// A reference's chip: one the user added is filled, the one that follows the editor is outlined, and the editor's
/// file is offered with a dashed outline once the chat stopped following it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChipKind { Pinned, Follows, Offered }

pub(super) struct Chip {
    pub bounds: Bounds<Pixels>,
    pub label: String,
    pub kind: ChipKind,
    /// Its place among the attached references; an offered chip has none.
    pub index: Option<usize>,
}

/// What the pane shows and where, computed before painting and for hit-testing. Bounds are the view's own.
pub(super) struct ChatLayout {
    /// The whole column, its title row included.
    pub bounds: Bounds<Pixels>,
    pub buttons: Vec<(Bounds<Pixels>, ChatHit, &'static str, bool)>,
    /// The transcript's rows and the part of them that shows.
    pub body: Bounds<Pixels>,
    pub rows: std::rc::Rc<Vec<Row>>,
    pub first: usize,
    pub visible: usize,
    pub chips: Vec<Chip>,
    /// The composer's box.
    pub field: Bounds<Pixels>,
    pub draft: String,
    pub cursor: field_edit::Cursor,
    /// The draft's wrapped rows as byte ranges, and the first one shown.
    pub lines: Vec<std::ops::Range<usize>>,
    pub line_first: usize,
    pub hint: Bounds<Pixels>,
    pub hint_text: &'static str,
    pub focused: bool,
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

    /// A chip's `×`: its last cells.
    fn remove_bounds(chip: &Chip, char_w: f32) -> Bounds<Pixels> {
        let w = (2.5 * char_w).min(f32::from(chip.bounds.size.width));
        rect(f32::from(chip.bounds.right()) - w, f32::from(chip.bounds.top()), w, f32::from(chip.bounds.size.height))
    }

    /// Every control in view with what a press on it does, the first that holds a point winning.
    fn controls(&self, char_w: f32) -> Vec<(Bounds<Pixels>, ChatHit)> {
        let mut out: Vec<_> = self.buttons.iter().filter(|(.., enabled)| *enabled).map(|(b, hit, ..)| (*b, *hit)).collect();
        for chip in &self.chips {
            match (chip.kind, chip.index) {
                (ChipKind::Pinned, Some(index)) => out.push((Self::remove_bounds(chip, char_w), ChatHit::Remove(index))),
                (ChipKind::Follows, Some(index)) => out.extend([(Self::remove_bounds(chip, char_w), ChatHit::Remove(index)), (chip.bounds, ChatHit::Pin)]),
                (ChipKind::Offered, _) => out.push((chip.bounds, ChatHit::Pin)),
                (ChipKind::Pinned | ChipKind::Follows, None) => {}
            }
        }
        for (shown, row) in self.rows.iter().skip(self.first).take(self.visible).enumerate() {
            match row.kind {
                RowKind::Agent => out.push((self.copy_bounds(shown, char_w), ChatHit::Copy(row.turn))),
                RowKind::Cites => out.extend(row.marks.iter().filter_map(|(range, mark)| match mark {
                    Mark::Cite(cite) => Some((self.cite_bounds(shown, row, range, char_w), ChatHit::Cite { turn: row.turn, cite: *cite })),
                    _ => None,
                })),
                _ => {}
            }
        }
        out
    }

    /// The control at a point, with its bounds.
    pub(super) fn control_at(&self, at: gpui::Point<Pixels>, char_w: f32) -> Option<(Bounds<Pixels>, ChatHit)> {
        self.controls(char_w).into_iter().find(|(b, _)| b.contains(&at))
    }

    /// A control's middle, for tests that press it.
    #[cfg(test)]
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
        self.blur_terminal(cx);
        self.chat_focus = true;
        self.tree_focus = false; self.results_focus = false; self.log_focus = false; self.lineage_focus = false; self.sketch_focus = false;
        self.find_focus = None; self.crumb_focus = None;
        cx.notify();
    }

    /// AI Chat: shows the pane and gives it the keys, or from the pane hides it and gives them back to the text.
    pub(super) fn toggle_chat(&mut self, cx: &mut Context<Self>) {
        if self.chat_focus && self.session.state().chat().is_some_and(|v| v.shown) {
            self.chat_focus = false;
            return self.dispatch(Command::Chat(ChatCommand::Close), cx);
        }
        self.dispatch(Command::Chat(ChatCommand::Open), cx);
        if self.session.state().chat().is_some_and(|v| v.shown) { self.focus_chat(cx); }
    }

    pub(super) fn chat_layout(&mut self) -> Option<ChatLayout> {
        // Another panel that took the keys since has them: the pane never types beside it.
        if self.chat_focus && (self.tree_focus || self.results_focus || self.log_focus || self.lineage_focus || self.sketch_focus || self.find_focus.is_some()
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
        let view = self.session.state().chat()?;
        let stamp = view.stamp();
        let rows = match &self.chat_rows {
            Some((seen, at, rows)) if *seen == stamp && *at == cols => rows.clone(),
            _ => {
                let rows = std::rc::Rc::new(rows::transcript(view, cols));
                self.chat_rows = Some((stamp, cols, rows.clone()));
                rows
            }
        };
        // The references: what is attached, then the editor's file once the chat stopped following it. A chip keeps
        // its `×` (or its `+`) when its name is cut to the row.
        let mut named: Vec<(String, ChipKind, Option<usize>)> = self.session.state().chat_attached().iter().enumerate()
            .map(|(index, a)| (a.reference.label(), if a.follows { ChipKind::Follows } else { ChipKind::Pinned }, Some(index))).collect();
        if let Some(offered) = self.session.state().chat_offered() { named.push((offered.label(), ChipKind::Offered, None)); }
        let widths: Vec<usize> = named.iter().map(|(name, ..)| lenz_content::wrap::width(name) + 4).collect();
        let places = rows::chips(&widths, cols, 1);
        let chip_h = line_h() + GAP;
        // The composer: the draft wrapped to its box (a cell kept for the caret at a row's end), up to COMPOSER_ROWS
        // rows, scrolled to keep the caret's row.
        let field_cols = (((width - 2.0 * PAD - 2.0 * GAP - 4.0) / self.char_w).floor() as usize).saturating_sub(1).max(1);
        let mut lines = Vec::new();
        let mut from = 0;
        for to in lenz_content::wrap::wrap_starts(&view.draft, field_cols).into_iter().chain([view.draft.len()]) {
            lines.push(from..to);
            from = to;
        }
        let caret = view.cursor.caret(&view.draft);
        let caret_line = lines.iter().rposition(|range| range.start <= caret).unwrap_or(0);
        // What the transcript must keep (one row) decides how tall the composer and the chips may be.
        let room = bottom - head;
        let hint_h = line_h() + GAP;
        let shown = lines.len().clamp(1, COMPOSER_ROWS).min(((room - hint_h - 2.0 * GAP - line_h()) / line_h()).floor().max(1.0) as usize);
        let line_first = caret_line.saturating_sub(shown - 1).min(lines.len().saturating_sub(shown));
        let field_h = shown as f32 * line_h() + 2.0 * GAP;
        let chip_rows = places.last().map_or(0, |(row, _)| row + 1).min(((room - hint_h - field_h - GAP - line_h()) / chip_h).floor().max(0.0) as usize);
        let field_top = bottom - hint_h - field_h;
        let chips_top = field_top - chip_rows as f32 * chip_h;
        let chips = named.into_iter().zip(places).filter(|(_, (row, _))| *row < chip_rows).map(|((name, kind, index), (row, columns))| {
            let bounds = rect(x + PAD + columns.start as f32 * self.char_w, chips_top + row as f32 * chip_h, columns.len() as f32 * self.char_w, line_h());
            let name = code_core::chrome::ellipsize(&name, columns.len().saturating_sub(4));
            Chip { bounds, label: if kind == ChipKind::Offered { format!("+ {name}") } else { format!("{name} ×") }, kind, index }
        }).collect();
        // The transcript, a little below the title row so a question's ground does not touch it.
        let body = rect(x, head + GAP + 2.0, width, (chips_top - 2.0 * GAP - 2.0 - head).max(0.0));
        let visible = (f32::from(body.size.height) / line_h()).floor() as usize;
        // The scroll counts rows up from the newest; rows added below a scrolled view leave what it shows in place.
        let most = rows.len().saturating_sub(visible);
        if self.chat_scroll > 0 && rows.len() > self.chat_seen { self.chat_scroll += rows.len() - self.chat_seen; }
        self.chat_seen = rows.len();
        self.chat_scroll = self.chat_scroll.min(most);
        let first = most - self.chat_scroll;
        let running = view.running().is_some();
        let (draft, cursor) = (view.draft.clone(), view.cursor);
        // The title row's buttons, right to left; New Chat only where the title keeps its place.
        let close_w = 3.0 * self.char_w;
        let mut buttons = vec![(rect(x + width - close_w - 4.0, top, close_w, line_h()), ChatHit::Close, "×", true)];
        let new_w = 10.0 * self.char_w;
        if width >= new_w + close_w + 6.0 * self.char_w + PAD {
            buttons.push((rect(x + width - close_w - 4.0 - new_w, top, new_w, line_h()), ChatHit::New, "New Chat", self.session.disabled(CommandId::ChatNew).is_none()));
        }
        let hint = rect(x + PAD, bottom - hint_h, width - 2.0 * PAD, line_h());
        let cancel_w = 8.0 * self.char_w;
        if running && width >= cancel_w + 2.0 * PAD {
            buttons.push((rect(x + width - PAD - cancel_w, bottom - hint_h, cancel_w, line_h()), ChatHit::Cancel, "Cancel", true));
        }
        let hint_text = if running { "" } else if self.chat_focus { "Enter send · ↑↓ scroll · Esc done" } else { "" };
        Some(ChatLayout {
            bounds: rect(x, top, width, bottom - top), buttons, body, rows, first, visible, chips,
            field: rect(x + PAD, field_top, width - 2.0 * PAD, field_h), draft, cursor, lines, line_first,
            hint, hint_text, focused: self.chat_focus,
        })
    }

    /// Runs what a control of the pane does.
    fn chat_hit(&mut self, hit: ChatHit, window: &mut Window, cx: &mut Context<Self>) {
        match hit {
            ChatHit::New => self.run(CommandId::ChatNew, window, cx),
            ChatHit::Cancel => self.run(CommandId::CancelChat, window, cx),
            ChatHit::Close => { self.chat_focus = false; self.dispatch(Command::Chat(ChatCommand::Close), cx) }
            ChatHit::Copy(turn) => self.dispatch(Command::Chat(ChatCommand::Copy(Some(turn))), cx),
            // The cited lines open in the text, which takes the keys to read them.
            ChatHit::Cite { turn, cite } => { self.chat_focus = false; self.dispatch(Command::Chat(ChatCommand::OpenCite { turn, cite }), cx) }
            ChatHit::Remove(index) => self.dispatch(Command::Chat(ChatCommand::Remove(index)), cx),
            ChatHit::Pin => self.dispatch(Command::Chat(ChatCommand::AddSelection), cx),
        }
    }

    /// A press in the pane: a control runs, the composer takes the caret. `false` outside the pane and on its edge,
    /// which is dragged.
    pub(super) fn chat_down(&mut self, at: gpui::Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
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
            }
        }
        cx.notify();
        true
    }

    /// The pointer over the pane: the control under it is raised. `false` outside the pane.
    pub(super) fn chat_move(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let over = self.modal.is_none() && self.over_chat(at);
        let hover = if over { self.chat_layout().and_then(|l| l.control_at(at, self.char_w)).map(|(b, _)| b) } else { None };
        if hover != self.chat_hover { self.chat_hover = hover; cx.notify(); }
        over
    }

    /// The wheel over the pane scrolls its transcript, within its rows. `false` outside the pane.
    pub(super) fn chat_wheel(&mut self, ev: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        if !self.over_chat(ev.position) { return false; }
        let Some(l) = self.chat_layout() else { return false };
        let delta = match ev.delta { ScrollDelta::Pixels(p) => f32::from(p.y) / line_h(), ScrollDelta::Lines(p) => p.y * 3.0 };
        self.chat_scroll_by(delta.round() as isize, &l);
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
        match self.key_command(ev) {
            Some(CommandId::FindAction) => { self.chat_focus = false; self.chat_return = true; return false; }
            Some(id @ (CommandId::AiChat | CommandId::ChatNew | CommandId::CancelChat | CommandId::ChatCopyAnswer | CommandId::WidenChat | CommandId::NarrowChat)) => {
                self.run(id, window, cx);
                return true;
            }
            _ => {}
        }
        let k = &ev.keystroke;
        let name = k.key.to_ascii_lowercase();
        let page = l.visible.saturating_sub(1).max(1) as isize;
        match name.as_str() {
            "escape" => self.chat_focus = false,
            "f10" => { self.chat_focus = false; self.chat_return = true; return false; }
            // Tab neither leaves the composer nor reaches the document, where it would indent.
            "tab" => {}
            "up" => self.chat_scroll_by(1, &l),
            "down" => self.chat_scroll_by(-1, &l),
            "pageup" => self.chat_scroll_by(page, &l),
            "pagedown" => self.chat_scroll_by(-page, &l),
            _ => {
                let key = field_edit::Key { name: &name, text: k.key_char.as_deref(), control: k.modifiers.control, command: k.modifiers.platform, alt: k.modifiers.alt, shift: k.modifiers.shift };
                if let Some(command) = self.session.chat_key(&key) {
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
            }
        }
        cx.notify();
        true
    }
}

/// A row's text with its marks: strong and headings bold, emphasis slanted, code on its own ground, links and cited
/// lines in the accent.
/// A ground that reads on the pane in every theme: the fold's where it differs enough from the pane, else the pane's
/// own nudged toward the text.
fn lift(p: &lenz_content::theme::Palette) -> u32 {
    if lenz_content::theme::contrast(p.fold_bg, p.sidebar_bg) >= 1.12 { p.fold_bg } else { lenz_content::theme::mix(p.sidebar_bg, p.fg, 0.09) }
}

/// `color` for small text on `fill`: the theme's where it reads there at 4.5:1, else moved toward the text colour
/// until it does.
fn legible(p: &lenz_content::theme::Palette, color: u32, fill: u32) -> u32 {
    [0.0, 0.25, 0.5, 0.75].into_iter().map(|t| lenz_content::theme::mix(color, p.fg, t)).find(|c| lenz_content::theme::contrast(*c, fill) >= 4.5).unwrap_or(p.fg)
}

/// The dim colour on `fill`.
fn quiet(p: &lenz_content::theme::Palette, fill: u32) -> u32 { legible(p, p.dim, fill) }

#[allow(clippy::too_many_arguments)]
fn paint_row(window: &mut Window, cx: &mut App, m: Metrics<'_>, p: &lenz_content::theme::Palette, x: f32, y: f32, row: &Row, color: u32) {
    if row.text.is_empty() { return; }
    let heading = row.kind == RowKind::Heading;
    let mut cuts = vec![0, row.text.len()];
    for (range, _) in &row.marks { cuts.extend([range.start.min(row.text.len()), range.end.min(row.text.len())]); }
    cuts.sort_unstable();
    cuts.dedup();
    let runs: Vec<gpui::TextRun> = cuts.windows(2).filter(|w| row.text.is_char_boundary(w[0]) && row.text.is_char_boundary(w[1])).map(|w| {
        let mark = row.marks.iter().find(|(range, _)| range.start <= w[0] && w[1] <= range.end).map(|(_, mark)| *mark);
        let mut font = m.font.clone();
        if heading || mark == Some(Mark::Strong) { font.weight = gpui::FontWeight::BOLD; }
        if mark == Some(Mark::Emphasis) { font.style = gpui::FontStyle::Italic; }
        // A cited line sits on its chip, a link on the pane.
        let fg = match mark { Some(Mark::Cite(_)) => legible(p, p.accent, lift(p)), Some(Mark::Link) => legible(p, p.accent, p.sidebar_bg), _ => color };
        gpui::TextRun { len: w[1] - w[0], font, color: lenz_gpui::color(fg), background_color: (mark == Some(Mark::Code)).then(|| lenz_gpui::color(lift(p))), underline: None, strikethrough: None }
    }).collect();
    if runs.iter().map(|r| r.len).sum::<usize>() != row.text.len() { return lenz_gpui::text(window, cx, m, x, y, &row.text, color); }
    // Bidi controls show as a mark of the same length, so the runs' offsets hold.
    let shown = lenz_content::display::show_bidi(&row.text).into_owned();
    let line = window.text_system().shape_line(gpui::SharedString::from(shown), px(m.font_size), &runs, None);
    let at = gpui::point(px(x), px(y));
    let _ = line.paint_background(at, px(m.line_h), gpui::TextAlign::Left, None, window, cx);
    let _ = line.paint(at, px(m.line_h), gpui::TextAlign::Left, None, window, cx);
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
    lenz_gpui::text(window, cx, m, x + PAD, top, "Chat", if l.focused { p.fg } else { quiet(p, p.header_bg) });
    for (b, hit, label, enabled) in &l.buttons {
        let (bx, by, bw, bh) = at(b);
        let hover = *enabled && hot == Some(*b);
        match hit {
            // Cancel is the pane's one outlined button: it stops work the user is waiting on.
            ChatHit::Cancel => lenz_gpui::popup::field(window, bx, by, bw, bh, p.border, if hover { raised } else { p.sidebar_bg }),
            _ if hover => round(window, (bx, by + 2.0, bw, bh - 4.0), 4.0, p.menu_selected(p.header_bg)),
            _ => {}
        }
        let tx = bx + ((bw - lenz_content::wrap::width(label) as f32 * char_w) / 2.0).max(0.0);
        lenz_gpui::text(window, cx, m, tx, by, label, if *enabled { p.fg } else { quiet(p, p.header_bg) });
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
        for (n, row) in shown() {
            let y = by + n as f32 * line_h();
            match row.kind {
                RowKind::Blank => {}
                RowKind::Rule => lenz_gpui::fill(window, tx, y + line_h() / 2.0, bw - 2.0 * PAD, 1.0, p.border),
                RowKind::Code => {
                    lenz_gpui::fill(window, tx - 6.0, y, bw - 2.0 * PAD + 12.0, line_h(), p.bg);
                    lenz_gpui::text(window, cx, m, tx, y, &row.text, p.fg);
                }
                RowKind::Cites => {
                    for (range, _) in &row.marks {
                        let chip = l.cite_bounds(n, row, range, char_w);
                        round(window, at(&chip), 4.0, if hot == Some(chip) { raised } else { lift });
                    }
                    paint_row(window, cx, m, p, tx, y, row, p.fg);
                }
                RowKind::Agent => {
                    lenz_gpui::text(window, cx, m, tx, y, &row.text, dim);
                    let copy = l.copy_bounds(n, char_w);
                    let (cx0, cy, cw, ch) = at(&copy);
                    lenz_gpui::fill(window, cx0, cy, cw + PAD, ch, p.sidebar_bg);
                    if hot == Some(copy) { round(window, (cx0, cy + 2.0, cw, ch - 4.0), 4.0, raised); }
                    lenz_gpui::text(window, cx, m, cx0 + char_w, cy, "Copy", if hot == Some(copy) { p.fg } else { dim });
                }
                RowKind::Sent => paint_row(window, cx, m, p, tx, y, row, quiet(p, lift)),
                RowKind::Note => paint_row(window, cx, m, p, tx, y, row, dim),
                RowKind::Failed => paint_row(window, cx, m, p, tx, y, row, legible(p, p.error, p.sidebar_bg)),
                RowKind::Question | RowKind::Text | RowKind::Heading => paint_row(window, cx, m, p, tx, y, row, p.fg),
            }
        }
    });
    lenz_gpui::popup::scrollbar(window, bx, by, bw, bh, lenz_gpui::popup::Scrolled { total: l.rows.len(), first: l.first, visible: l.visible }, p);
    // The references.
    for chip in &l.chips {
        let (cx0, cy, cw, ch) = at(&chip.bounds);
        let hover = hot.is_some_and(|h| chip.bounds.contains(&h.center()));
        match chip.kind {
            // One the user added is filled and stays; the one that follows the editor is an outline, in italics.
            ChipKind::Pinned => round(window, (cx0, cy, cw, ch), 4.0, if hover { raised } else { lift }),
            ChipKind::Follows | ChipKind::Offered => if hover { round(window, (cx0, cy, cw, ch), 4.0, lift); },
        }
        lenz_gpui::markdown::outline(window, cx0, cy, cw, ch, 4.0, p.border, chip.kind == ChipKind::Offered);
        let slanted = Font { style: gpui::FontStyle::Italic, ..m.font.clone() };
        let font = if chip.kind == ChipKind::Follows { Metrics { font: &slanted, ..m } } else { m };
        lenz_gpui::text(window, cx, font, cx0 + char_w, cy, &chip.label, if chip.kind == ChipKind::Offered { quiet(p, if hover { lift } else { p.sidebar_bg }) } else { p.fg });
    }
    // The composer.
    let (fx, fy, fw, fh) = at(&l.field);
    lenz_gpui::popup::field(window, fx, fy, fw, fh, if l.focused { p.accent } else { p.border }, p.bg);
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
        if l.draft.is_empty() { lenz_gpui::text(window, cx, m, fx + GAP + 2.0 + if l.focused { 4.0 } else { 0.0 }, fy + GAP, rows::PLACEHOLDER, quiet(p, p.bg)); }
    });
    let (hx, hy, hw, _) = at(&l.hint);
    lenz_gpui::text(window, cx, m, hx, hy, &code_core::chrome::ellipsize(l.hint_text, (hw / char_w).max(0.0) as usize), dim);
}
