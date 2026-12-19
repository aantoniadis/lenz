//! The chat's transcript as rows of text that fit a width in columns, the same in both adapters: each turn's question
//! and what it attached, then the Agent's answer laid out from its Markdown (paragraphs, headings, lists, quotes,
//! code and tables as text), the lines it cites and how the run went. Adapters draw the rows and map a click to a
//! row's marks; each keeps its own scroll. The references' chips are placed by [`chips`].
use std::ops::Range;

use lenz_content::markdown::{self, BlockKind, Limits};
use lenz_content::theme::{self, Palette};
use lenz_content::wrap;

use super::list::Target;
use super::{Card, CardKind, ChatView, Status, Turn, changes};
use crate::agent::wait::STEPS;

/// What a chat says before its first question.
pub const EMPTY: &str = "Ask about this project. The Agent is told what is attached below, and reads the code it needs. Ask for a change and it shows you one to apply.";
/// And what the controls under the composer ask.
pub const EMPTY_ASKS: &str = "Trace back finds where the value at the caret came from, Trace forward where it ends up. Sketch shows what the method there does in a case you pick.";
/// The line over those controls while the caret is on no name they could follow.
pub const NO_TARGET: &str = "Put the caret on a name";
/// The composer's text while it is empty.
pub const PLACEHOLDER: &str = "Ask about this code, @ for files";
/// The pane's title before a conversation has one.
pub const TITLE: &str = "Chat";
/// What the pane's keys do, under the composer while it has them.
pub const HINT: &str = "Enter send · ↑↓ scroll · Esc done";
/// And in fewer columns.
pub const HINT_SHORT: &str = "Enter send · Esc done";
pub const HINT_SEND: &str = "Enter send";
/// The columns an answer's Copy takes, with one before it.
const COPY: usize = 7;
/// The widest a row of text gets, in columns: a pane dragged wider keeps its lines readable.
pub const MEASURE: usize = 96;

/// Text as the transcript draws it. An answer, a file's name and an endpoint's error are not Lenz's own words: a
/// control character or a bidi control in them (which would hide or reorder what is read, or drive a terminal) shows
/// as U+FFFD. Line breaks and tabs stay for the layout; a carriage return is dropped.
pub(crate) fn visible(text: &str) -> std::borrow::Cow<'_, str> {
    let hidden = |c: char| !matches!(c, '\n' | '\t') && lenz_content::display::hides_text(c);
    if !text.contains(hidden) { return text.into(); }
    text.chars().filter(|&c| c != '\r').map(|c| if hidden(c) { '\u{FFFD}' } else { c }).collect::<String>().into()
}

/// A ground that reads on the pane in every theme: the fold's where it differs enough from the pane, else the pane's
/// own nudged toward the text.
pub fn lift(p: &Palette) -> u32 {
    if theme::contrast(p.fold_bg, p.sidebar_bg) >= 1.12 { p.fold_bg } else { theme::mix(p.sidebar_bg, p.fg, 0.09) }
}

/// `color` for small text on `fill`: the theme's where it reads there at 4.5:1, else moved toward the text colour
/// until it does.
pub fn legible(p: &Palette, color: u32, fill: u32) -> u32 {
    [0.0, 0.25, 0.5, 0.75].into_iter().map(|t| theme::mix(color, p.fg, t)).find(|c| theme::contrast(*c, fill) >= 4.5).unwrap_or(p.fg)
}

/// The ground of a code line that what a panel has selected is about, on `on`: the selected row's own, or a blue tint
/// where that would not show (several dark themes' is as dark as the editor).
pub fn lit(p: &Palette, on: u32) -> u32 {
    if theme::contrast(p.selected_bg, on) >= 1.1 { p.selected_bg } else { theme::mix(on, p.terminal[4], 0.25) }
}

/// How a value reads wherever it shows, beside the code and in the panels: the theme's blue, its yellow for one that
/// changed or differs, its red for one the arithmetic does not give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Plain,
    Changed,
    Wrong,
}

impl Value {
    /// The value's chip on the ground `on`: its fill, and its text in the same hue, moved away from the fill (not
    /// toward the theme's grey, which would lose the hue) until it reads there.
    pub fn chip(self, p: &Palette, on: u32) -> (u32, u32) {
        let hue = match self { Value::Plain => p.terminal[4], Value::Changed => p.terminal[3], Value::Wrong => p.error };
        let fill = theme::mix(on, hue, 0.2);
        (fill, away(p, hue, fill, 4.5))
    }
}

/// `hue` moved away from the ground `on`, in the direction of the theme's text, until it stands out by `ratio`.
fn away(p: &Palette, hue: u32, on: u32, ratio: f32) -> u32 {
    let far = if theme::contrast(p.fg, 0x000000) > theme::contrast(p.fg, 0xFFFFFF) { 0xFFFFFF } else { 0x000000 };
    (0..10).map(|t| theme::mix(hue, far, t as f32 * 0.1)).find(|c| theme::contrast(*c, on) >= ratio).unwrap_or(far)
}

/// The arrow beside the line of the step a Lineage is on, on the ground `on`: the theme's yellow.
pub fn pointer(p: &Palette, on: u32) -> u32 { away(p, p.terminal[3], on, 3.0) }

/// The ground of a change's line: the theme's for text that went or came, else the code's.
pub fn line_ground(p: &Palette, side: changes::Side) -> u32 {
    match side { changes::Side::Both => p.bg, changes::Side::New => p.block[0], changes::Side::Old => p.block[1] }
}

/// The text of a change's line, on its ground.
pub fn line_text(p: &Palette, side: changes::Side) -> u32 { away(p, p.fg, line_ground(p, side), 4.5) }

/// How a change stands, on the ground `on`: green once it is in the code, yellow where the code is another now.
pub fn stands(p: &Palette, state: changes::State, on: u32) -> u32 {
    match state {
        changes::State::Applied => away(p, p.terminal[2], on, 4.5),
        changes::State::Changed => away(p, p.terminal[3], on, 4.5),
        changes::State::Proposed | changes::State::Undone => quiet(p, on),
    }
}

/// The dim colour on `fill`.
pub fn quiet(p: &Palette, fill: u32) -> u32 { legible(p, p.dim, fill) }

/// How a span of a row is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Strong,
    Emphasis,
    Code,
    Link,
    /// One of the turn's cited lines, by its index: a click opens it.
    Cite(usize),
    /// A card's way to its open view: a click gives that view the keys.
    Open { kind: CardKind, view: u64 },
    /// Applies a change or undoes it; None: all of the turn's.
    Change { change: Option<usize>, undo: bool },
    /// Opens one of the turn's canvases, by its index.
    Canvas(usize),
    /// Where a change is: a click opens it.
    Place(usize),
    /// Shows or hides a change's lines.
    Fold(usize),
    /// How a change stands.
    Stands(changes::State),
    /// What an Agent does now: a light moves over it, and how long it has taken shows at the row's end
    /// ([`crate::session::State::chat_wait`]).
    Live,
    /// Quieter than the row: how long ago a listed conversation was used.
    Dim,
    /// A listed conversation's row: a click opens it.
    Chat(u64),
    /// What asks to delete a conversation, or all of them.
    Forget(Target),
    /// The answers to that question.
    DeleteNow,
    Keep,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Blank,
    /// The user's question.
    Question,
    /// The quiet line on a question's ground: what it attached (`with cart.rb, models/`), or how a card's view went.
    Sent,
    /// Who answered: `local · qwen`.
    Agent,
    Text,
    Heading,
    Code,
    /// A change's name, how it stands and its control, or that of all of them; a canvas's name and its control.
    Change,
    /// A line of a change.
    Line(changes::Side),
    Rule,
    /// The answer's cited lines, each a [`Mark::Cite`].
    Cites,
    /// How the run is going or went, and what was left out.
    Note,
    /// Why there is no answer.
    Failed,
    /// A conversation in the list, `at` the highlighted one. Its text fills the row.
    Chat { at: bool },
}

/// One row of the transcript: `text` is at most the asked columns wide, `marks` are byte ranges of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The turn it belongs to, by its index in [`ChatView::turns`].
    pub turn: usize,
    pub kind: RowKind,
    pub text: String,
    pub marks: Vec<(Range<usize>, Mark)>,
    /// Set, it goes on with the line of the row before it, which was wrapped.
    pub joins: Option<Join>,
}

/// How a wrapped row goes on with the one before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Join {
    /// A space was between them.
    pub space: bool,
    /// The bytes of indentation it starts with.
    pub lead: usize,
}

impl Row {
    fn plain(turn: usize, kind: RowKind, text: String) -> Row { Row { turn, kind, text, marks: Vec::new(), joins: None } }
}

/// A piece of an answer before it is wrapped: a paragraph, a heading, a list item, a table row or one line of code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    /// [`RowKind::Text`], [`RowKind::Heading`], [`RowKind::Code`] or [`RowKind::Rule`].
    pub kind: RowKind,
    /// A blank row goes before it.
    pub gap: bool,
    /// What its first row starts with (a quote's bar, a list item's marker); later rows are indented by its width.
    pub lead: String,
    pub text: String,
    pub marks: Vec<(Range<usize>, Mark)>,
}

fn mark_of(style: &markdown::InlineStyle) -> Option<Mark> {
    if style.code { Some(Mark::Code) }
    else if style.link || style.external || style.wikilink { Some(Mark::Link) }
    else if style.strong { Some(Mark::Strong) }
    else if style.emphasis { Some(Mark::Emphasis) }
    else { None }
}

/// An answer's Markdown as blocks. Text the parser refuses (past its limits) is shown as its lines.
pub fn blocks(answer: &str) -> Vec<Block> {
    let answer = &*visible(answer);
    let literal = |text: &str| Block { kind: RowKind::Text, gap: false, lead: String::new(), text: text.to_owned(), marks: Vec::new() };
    let mut remaining = Limits::DEFAULT.segments_per_pair;
    let Ok(doc) = markdown::parse(answer.into(), Limits::DEFAULT, &mut remaining, &|| true) else { return answer.lines().map(literal).collect() };
    let mut out: Vec<Block> = Vec::new();
    // Items of one list, and rows of one table, follow each other without a blank row.
    let mut together = false;
    for (index, block) in doc.blocks.iter().enumerate() {
        let gap = index > 0 && !together;
        let next = doc.blocks.get(index + 1).map(|b| &b.kind);
        together = matches!((&block.kind, next), (BlockKind::ListItem { .. }, Some(BlockKind::ListItem { .. })) | (BlockKind::TableRow { .. }, Some(BlockKind::TableRow { header: false, .. })));
        let bars = "│ ".repeat(block.quote_depth.min(6) as usize);
        let mut body = block.text.clone();
        let (kind, lead) = match &block.kind {
            BlockKind::Heading(_) => (RowKind::Heading, bars),
            BlockKind::Rule => (RowKind::Rule, bars),
            BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties => (RowKind::Code, bars),
            BlockKind::ListItem { marker, checked } => {
                // The item's text starts with its marker (and a task's `[ ] `), which the lead shows instead.
                body.start = (body.start + marker.len() + 1 + if checked.is_some() { 4 } else { 0 }).min(body.end);
                let mark = match checked { Some(true) => "▣", Some(false) => "□", None => marker.as_str() };
                (RowKind::Text, format!("{bars}{}{mark} ", "  ".repeat(block.list_depth.min(12) as usize)))
            }
            _ => (RowKind::Text, bars),
        };
        let text = doc.text.get(body.clone()).unwrap_or_default();
        match &block.kind {
            BlockKind::Code { .. } | BlockKind::Literal | BlockKind::Properties => {
                for (n, line) in text.trim_end_matches('\n').split('\n').enumerate() {
                    out.push(Block { kind, gap: gap && n == 0, lead: lead.clone(), text: line.replace('\t', "    "), marks: Vec::new() });
                }
            }
            BlockKind::TableRow { header, cells, .. } => {
                let row = cells.iter().map(|cell| doc.text.get(cell.clone()).unwrap_or_default().trim()).collect::<Vec<_>>().join(" │ ").replace('\t', " ");
                let marks = if *header { vec![(0..row.len(), Mark::Strong)] } else { Vec::new() };
                out.push(Block { kind, gap, lead, text: row, marks });
            }
            BlockKind::Image { alt, .. } => out.push(Block { kind, gap, lead, text: format!("[image: {alt}]"), marks: Vec::new() }),
            _ => {
                let marks = block.runs.iter().filter_map(|run| {
                    let (start, end) = (run.text.start.max(body.start), run.text.end.min(body.end));
                    (start < end).then_some(())?;
                    Some((start - body.start..end - body.start, mark_of(&run.style)?))
                }).collect();
                out.push(Block { kind, gap, lead, text: text.replace(['\n', '\t'], " "), marks });
            }
        }
    }
    out
}

/// `block` as rows of at most `cols` columns.
fn wrap_block(turn: usize, block: &Block, cols: usize, out: &mut Vec<Row>) {
    if block.gap { out.push(Row::plain(turn, RowKind::Blank, String::new())); }
    if block.kind == RowKind::Rule { return out.push(Row::plain(turn, RowKind::Rule, "─".repeat(cols))); }
    // A lead that would leave the text under eight columns is dropped: a deep list still reads in a narrow pane.
    let lead = if wrap::width(&block.lead) + 8 <= cols { block.lead.as_str() } else { "" };
    let lead_w = wrap::width(lead);
    let room = cols.saturating_sub(lead_w).max(1);
    let hang = wrap::continuation_indent(&block.text, room);
    let (mut from, mut space) = (0, false);
    for (n, to) in wrap::wrap_starts(&block.text, room).into_iter().chain([block.text.len()]).enumerate() {
        // Spaces at a row's edge hang past it: they are not drawn.
        let whole = block.text.get(from..to).unwrap_or_default();
        let shown = whole.trim_end();
        let prefix = if n == 0 { lead.to_owned() } else { " ".repeat(lead_w + hang) };
        let marks = block.marks.iter().filter_map(|(range, mark)| {
            let (start, end) = (range.start.max(from), range.end.min(from + shown.len()));
            (start < end).then(|| (prefix.len() + start - from..prefix.len() + end - from, *mark))
        }).collect();
        let joins = (n > 0).then_some(Join { space, lead: prefix.len() });
        space = shown.len() < whole.len();
        out.push(Row { turn, kind: block.kind, text: format!("{prefix}{shown}"), marks, joins });
        from = to;
    }
}

pub(super) fn wrap_plain(turn: usize, kind: RowKind, text: &str, cols: usize, out: &mut Vec<Row>) {
    for line in visible(text).lines() {
        wrap_block(turn, &Block { kind, gap: false, lead: String::new(), text: line.replace('\t', " "), marks: Vec::new() }, cols, out);
    }
}

/// The turn's cited lines as chips, two columns apart, a chip never split between rows.
fn cite_rows(n: usize, turn: &Turn, cols: usize, out: &mut Vec<Row>) {
    let mut row = Row::plain(n, RowKind::Cites, String::new());
    for (index, cite) in turn.cites.iter().enumerate() {
        let label = crate::chrome::ellipsize(&visible(&cite.label()), cols);
        if !row.text.is_empty() && wrap::width(&row.text) + 2 + wrap::width(&label) > cols {
            out.push(std::mem::replace(&mut row, Row::plain(n, RowKind::Cites, String::new())));
        }
        if !row.text.is_empty() { row.text.push_str("  "); }
        let start = row.text.len();
        row.text.push_str(&label);
        row.marks.push((start..row.text.len(), Mark::Cite(index)));
    }
    if !row.text.is_empty() { out.push(row); }
}

/// `left` and, at the row's end, `controls`, which go before it where the columns do not hold both.
fn control_row(n: usize, mut left: Row, controls: &[(&str, Mark)], cols: usize, out: &mut Vec<Row>) {
    let wide = controls.iter().map(|(label, _)| wrap::width(label) + 2).sum::<usize>();
    let pad = cols.saturating_sub(wrap::width(&left.text) + wide) + 2;
    for (at, (label, mark)) in controls.iter().enumerate() {
        left.text.push_str(&" ".repeat(if at == 0 { pad } else { 2 }));
        let start = left.text.len();
        left.text.push_str(label);
        left.marks.push((start..left.text.len(), *mark));
    }
    if wrap::width(&left.text) > cols {
        // Narrower than the controls: the row is cut, and what is left of a control still works.
        let cut = crate::chrome::ellipsize(&left.text, cols);
        let end = cut.trim_end_matches('…').len();
        left.marks.retain_mut(|(range, _)| { range.end = range.end.min(end); range.start < range.end });
        left.text = cut;
    }
    out.push(Row { turn: n, ..left });
}

/// What the Agent drew: a row for each canvas, whose control stays whole.
fn canvas_rows(n: usize, view: &ChatView, turn: &Turn, cols: usize, out: &mut Vec<Row>) {
    const LABEL: &str = "Canvas";
    let first = out.len();
    for (at, canvas) in turn.drawn.iter().enumerate().filter_map(|(at, name)| Some((at, view.canvas(name)?))) {
        let control = ("Open", Mark::Canvas(at));
        let room = cols.saturating_sub(LABEL.len() + 2 + control.0.len() + 2);
        let (title, stops) = (visible(&canvas.view.canvas().title), canvas.stops());
        let long = format!("{title} · {stops}");
        let name = if wrap::width(&long) <= room { long } else { crate::chrome::ellipsize(&title, room) };
        control_row(n, Row { marks: vec![(0..LABEL.len(), Mark::Strong)], ..Row::plain(n, RowKind::Change, format!("{LABEL}  {name}")) }, &[control], cols, out);
    }
    if out.len() > first { out.push(Row::plain(n, RowKind::Blank, String::new())); }
}

/// What the Agent changed: for more than one change a row about all of them, then each with its lines.
fn change_rows(n: usize, all: &[changes::Change], cols: usize, out: &mut Vec<Row>) {
    if all.is_empty() { return; }
    out.push(Row::plain(n, RowKind::Blank, String::new()));
    let offers = |undo: bool| all.iter().any(|c| c.offers() == Some(undo));
    if all.len() > 1 {
        let controls: Vec<_> = [("Undo All", true), ("Apply All", false)].into_iter().filter(|(_, undo)| offers(*undo)).map(|(label, undo)| (label, Mark::Change { change: None, undo })).collect();
        // The controls stay whole: they say what is said here less of.
        let room = cols.saturating_sub(controls.iter().map(|(label, _)| label.len() + 2).sum::<usize>());
        let count = format!("{} changes", all.len());
        let long = format!("{count} in {}", super::files(changes::files(all).len()));
        let text = if long.len() <= room { long } else { crate::chrome::ellipsize(&count, room) };
        control_row(n, Row { marks: vec![(0..text.len(), Mark::Strong)], ..Row::plain(n, RowKind::Change, text) }, &controls, cols, out);
    }
    for (at, change) in all.iter().enumerate() {
        let control = change.offers().map(|undo| (if undo { "Undo" } else { "Apply" }, Mark::Change { change: Some(at), undo }));
        let (state, fold) = (change.state.label(), if !change.folds() { "" } else if change.shows_lines() { "▾ " } else { "▸ " });
        // The control stays whole, then how the change stands; the name gets the rest.
        let room = cols.saturating_sub(wrap::width(fold) + control.map_or(0, |(label, _)| label.len() + 2));
        let stands = room >= state.len() + 2 + 8;
        let place = crate::branches::start_ellipsis(&visible(&change.place(all)), if stands { room - state.len() - 2 } else { room });
        let mut row = Row::plain(n, RowKind::Change, format!("{fold}{place}"));
        if !fold.is_empty() { row.marks.push((0..fold.trim_end().len(), Mark::Fold(at))); }
        row.marks.push((fold.len()..row.text.len(), Mark::Place(at)));
        if stands {
            row.text.push_str("  ");
            let start = row.text.len();
            row.text.push_str(state);
            row.marks.push((start..row.text.len(), Mark::Stands(change.state)));
        }
        control_row(n, row, control.as_slice(), cols, out);
        if change.shows_lines() { line_rows(n, change, cols, out); }
    }
}

/// A change's lines, without the indentation they share.
fn line_rows(n: usize, change: &changes::Change, cols: usize, out: &mut Vec<Row>) {
    let lines: Vec<(changes::Side, String)> = change.lines.iter().map(|(side, text)| (*side, visible(text.trim_end_matches(['\r', '\n'])).replace('\t', "    "))).collect();
    let shared = lines.iter().filter(|(_, text)| !text.trim().is_empty()).map(|(_, text)| text.len() - text.trim_start_matches(' ').len()).min().unwrap_or(0);
    for (side, text) in lines {
        let lead = match side { changes::Side::Both => "  ", changes::Side::Old => "- ", changes::Side::New => "+ " };
        wrap_block(n, &Block { kind: RowKind::Line(side), gap: false, lead: lead.into(), text: text.get(shared..).unwrap_or_default().to_owned(), marks: Vec::new() }, cols, out);
    }
}

/// What an Agent does now, on one row.
pub(super) fn live_row(n: usize, kind: RowKind, text: &str, cols: usize) -> Row {
    let text = crate::chrome::ellipsize(&visible(text), cols);
    Row { turn: n, kind, marks: vec![(0..text.len(), Mark::Live)], text, joins: None }
}

/// A card: what was asked and how it went on one ground, as a question and what it attached are, then the way to
/// its view while that is open. A failure is said below the card, as a question's is.
fn card_rows(n: usize, card: &Card, opens: bool, cols: usize, out: &mut Vec<Row>) {
    let (label, first) = (card.kind.label(), out.len());
    wrap_plain(n, RowKind::Question, &format!("{label}  {}", card.title), cols, out);
    if let Some(row) = out.get_mut(first).filter(|r| r.text.starts_with(label)) { row.marks.push((0..label.len(), Mark::Strong)); }
    let failed = card.notes.iter().any(|(_, failed)| *failed);
    if failed { out.push(Row::plain(n, RowKind::Blank, String::new())); }
    for (at, (note, bad)) in card.notes.iter().enumerate() {
        if card.live.contains(&at) { out.push(live_row(n, RowKind::Sent, note, cols)); continue; }
        wrap_plain(n, if *bad { RowKind::Failed } else if failed { RowKind::Note } else { RowKind::Sent }, note, cols, out);
    }
    if opens {
        out.push(Row::plain(n, RowKind::Blank, String::new()));
        let text = crate::chrome::ellipsize(card.kind.open_label(), cols);
        out.push(Row { turn: n, kind: RowKind::Cites, marks: vec![(0..text.len(), Mark::Open { kind: card.kind, view: card.view })], text, joins: None });
    }
}

/// The conversation as rows at most `cols` columns wide (and at most [`MEASURE`]), oldest turn first. `live` is the
/// open Lineage or Sketch as its card: the card kept for that view shows it, with the way to the view. So does a card
/// that opens its closed view again.
pub fn transcript(view: &ChatView, live: Option<&Card>, cols: usize) -> Vec<Row> {
    let cols = cols.clamp(1, MEASURE);
    let mut rows = Vec::new();
    if view.turns.is_empty() {
        wrap_plain(0, RowKind::Note, EMPTY, cols, &mut rows);
        rows.push(Row::plain(0, RowKind::Blank, String::new()));
        wrap_plain(0, RowKind::Note, EMPTY_ASKS, cols, &mut rows);
    }
    for (n, turn) in view.turns.iter().enumerate() {
        if n > 0 { rows.push(Row::plain(n, RowKind::Blank, String::new())); }
        if let Some(kept) = &turn.card {
            let open = live.filter(|l| l.kind == kept.kind && l.view == kept.view);
            card_rows(n, open.unwrap_or(kept), open.is_some() || kept.reopens, cols, &mut rows);
            continue;
        }
        wrap_plain(n, RowKind::Question, &turn.question, cols, &mut rows);
        if !turn.references.is_empty() {
            let with = format!("with {}", turn.references.iter().map(super::Reference::label).collect::<Vec<_>>().join(", "));
            wrap_plain(n, RowKind::Sent, &with, cols, &mut rows);
        }
        rows.push(Row::plain(n, RowKind::Blank, String::new()));
        canvas_rows(n, view, turn, cols, &mut rows);
        if turn.answer.is_some() {
            if let Some(agent) = &turn.agent {
                // The adapters draw Copy at the end of its first row, which keeps clear of it.
                let first = rows.len();
                wrap_plain(n, RowKind::Agent, agent, cols.saturating_sub(COPY).max(cols.min(12)), &mut rows);
                for row in rows.iter_mut().skip(first + 1) { row.kind = RowKind::Note; }
            }
            for block in &turn.blocks { wrap_block(n, block, cols, &mut rows); }
            if !turn.cites.is_empty() {
                rows.push(Row::plain(n, RowKind::Blank, String::new()));
                cite_rows(n, turn, cols, &mut rows);
            }
            change_rows(n, &turn.changes, cols, &mut rows);
            if !turn.changes.is_empty() { rows.push(Row::plain(n, RowKind::Blank, String::new())); }
            if let Some(report) = &turn.report { wrap_plain(n, RowKind::Note, report, cols, &mut rows); }
        } else if let Some(doing) = turn.wait.line(&turn.status) {
            // What it did, the newest steps last, then what it does now. Lenz's own gathering is one step.
            let steps = if matches!(turn.status, Status::Asking { .. }) { turn.log.as_slice() } else { &[] };
            for step in steps.iter().skip(steps.len().saturating_sub(STEPS)) { rows.push(Row::plain(n, RowKind::Note, crate::chrome::ellipsize(&visible(step), cols))); }
            rows.push(live_row(n, RowKind::Note, &doing, cols));
        } else {
            let kind = if matches!(turn.status, Status::Failed(_)) { RowKind::Failed } else { RowKind::Note };
            wrap_plain(n, kind, &turn.status_text(), cols, &mut rows);
        }
        if let Some(part) = turn.sent_in_part() { wrap_plain(n, RowKind::Note, &part, cols, &mut rows); }
    }
    rows
}

/// Where chips of `widths` columns go in rows of `cols` columns, `gap` columns apart: each chip's row and its
/// columns, in order. A chip wider than a row has the row to itself and is cut to it.
pub fn chips(widths: &[usize], cols: usize, gap: usize) -> Vec<(usize, Range<usize>)> {
    let cols = cols.max(1);
    let (mut row, mut x) = (0, 0);
    widths.iter().map(|&width| {
        let width = width.min(cols);
        if x > 0 && x + width > cols { row += 1; x = 0; }
        let at = (row, x..x + width);
        x += width + gap;
        at
    }).collect()
}

/// The rows the composer grows to before it scrolls.
pub const COMPOSER_ROWS: usize = 6;

/// `text` wrapped to `cols` columns, as byte ranges of it: one empty row for no text.
pub(crate) fn wrapped(text: &str, cols: usize) -> Vec<Range<usize>> {
    let mut from = 0;
    wrap::wrap_starts(text, cols.max(1)).into_iter().chain([text.len()]).map(|to| std::mem::replace(&mut from, to)..to).collect()
}

/// The composer's text wrapped to `cols` columns, and the row that holds the byte `caret`: at a wrap the caret starts
/// the next row.
pub fn composer(draft: &str, caret: usize, cols: usize) -> (Vec<Range<usize>>, usize) {
    let lines = wrapped(draft, cols);
    let caret_line = lines.iter().rposition(|range| range.start <= caret).unwrap_or(0);
    (lines, caret_line)
}

impl ChatView {
    /// What shows under the composer: the pane's keys while it has them and no answer runs (Cancel shows then).
    pub fn hint(&self, has_keys: bool) -> &'static str {
        if !has_keys || self.running().is_some() { return ""; }
        if self.mention().is_some_and(|m| !m.hits.is_empty()) { super::mention::HINT } else { HINT }
    }

    /// A value that changes whenever [`transcript`]'s rows might for the same `live` card.
    pub fn stamp(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        (self.id, self.turns.len()).hash(&mut hash);
        for turn in &self.turns {
            (turn.request, std::mem::discriminant(&turn.status), turn.log.len(), turn.log.last(), turn.answer.as_ref().map(String::len), &turn.report, turn.trimmed.len()).hash(&mut hash);
            if let Status::Failed(why) = &turn.status { why.hash(&mut hash); }
            turn.wait.line(&turn.status).hash(&mut hash);
            turn.card.hash(&mut hash);
            for canvas in turn.drawn.iter().filter_map(|name| self.canvas(name)) { (&canvas.name, &canvas.view.canvas().title, canvas.view.rows()).hash(&mut hash); }
            for change in &turn.changes { (change.state, change.now(), change.shows_lines()).hash(&mut hash); }
        }
        hash.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::chat::{Cite, Reference};
    use lenz_agent::result::answer::Answer;

    fn texts(rows: &[Row]) -> Vec<(RowKind, &str)> { rows.iter().map(|r| (r.kind, r.text.as_str())).collect() }

    fn marked(row: &Row) -> Vec<(&str, Mark)> { row.marks.iter().map(|(range, mark)| (&row.text[range.clone()], *mark)).collect() }

    #[test]
    fn changes_show_where_they_are_how_they_stand_and_what_can_be_done() {
        use changes::{between, Side, State};
        let old = "def add(qty)\n\tcount = qty.to_i\n\tcount\nend\n\n\n\n\n\n\ndef clear\nend\n";
        let new = old.replace("qty.to_i", "Integer(qty)").replace("def clear\n", "def clear\n\t@count = 0\u{202e}\n");
        let mut all = between("lib/shop/cart.rb", old, &new);
        let laid = |all: &[changes::Change], cols: usize| { let mut rows = Vec::new(); change_rows(0, all, cols, &mut rows); rows };
        let rows = laid(&all, 44);
        let shown = texts(&rows);
        assert_eq!(shown[0], (RowKind::Blank, ""));
        assert!(shown[1].1.starts_with("2 changes in 1 file") && shown[1].1.ends_with("Apply All") && wrap::width(shown[1].1) == 44, "{shown:#?}");
        assert!(shown[2].1.starts_with("cart.rb:2  Proposed") && shown[2].1.ends_with("Apply"), "{shown:#?}");
        assert_eq!(shown[3..5], [(RowKind::Line(Side::Old), "- count = qty.to_i"), (RowKind::Line(Side::New), "+ count = Integer(qty)")], "without the indentation they share");
        assert!(shown.iter().all(|(_, text)| !text.contains('\u{202e}')), "a hidden character shows: {shown:#?}");
        assert_eq!(marked(&rows[2]), [("cart.rb:2", Mark::Place(0)), ("Proposed", Mark::Stands(State::Proposed)), ("Apply", Mark::Change { change: Some(0), undo: false })]);
        // One of them applied: both directions are offered for all, and each row has its own.
        all[0].state = State::Applied;
        let rows = laid(&all, 44);
        assert_eq!(marked(&rows[1])[1..], [("Undo All", Mark::Change { change: None, undo: true }), ("Apply All", Mark::Change { change: None, undo: false })]);
        assert_eq!(marked(&rows[2])[1..], [("Applied", Mark::Stands(State::Applied)), ("Undo", Mark::Change { change: Some(0), undo: true })]);
        for cols in 21..60 {
            let rows = laid(&all, cols);
            assert_eq!(marked(&rows[1]).iter().filter(|(text, _)| ["Undo All", "Apply All"].contains(text)).count(), 2, "{cols}: {:?}", rows[1].text);
        }
        assert!(laid(&all, 36)[1].text.starts_with("2 changes  ") && laid(&all, 44)[1].text.starts_with("2 changes in 1 file"));
        // Where the code is another now, there is nothing to press.
        all[0].state = State::Changed;
        assert_eq!(marked(&laid(&all, 44)[2]).last().unwrap().0, "Changed since");
        // Two files of one name are told apart by their folders, of which a narrow pane keeps the end.
        all.extend(between("lib/orders/cart.rb", "a\n", "b\n"));
        let names = |cols: usize| laid(&all, cols).iter().flat_map(|r| marked(r).into_iter().filter(|(_, mark)| matches!(mark, Mark::Place(_))).map(|(text, _)| text.to_owned()).collect::<Vec<_>>()).collect::<Vec<_>>();
        assert_eq!(names(60), ["lib/shop/cart.rb:2", "lib/shop/cart.rb:12", "lib/orders/cart.rb:1"]);
        assert_eq!(names(34)[2], "…orders/cart.rb:1");
        all.pop();
        // In narrow panes the control stays whole and no row is wider than the pane.
        for cols in 1..60 {
            let rows = laid(&all[1..], cols);
            assert!(rows.iter().all(|r| wrap::width(&r.text) <= cols), "{cols}: {:#?}", texts(&rows));
            if cols >= 20 { assert!(rows.iter().any(|r| marked(r).contains(&("Apply", Mark::Change { change: Some(0), undo: false }))), "{cols}: {:#?}", texts(&rows)); }
        }
    }

    #[test]
    fn a_long_change_is_folded_and_a_short_one_has_no_fold() {
        use changes::between;
        let lines = |n: usize| (0..n).map(|n| format!("row {n}\n")).collect::<String>();
        let laid = |all: &[changes::Change]| { let mut rows = Vec::new(); change_rows(0, all, 60, &mut rows); rows };
        let folds = |rows: &[Row]| rows.iter().flat_map(|r| marked(r).into_iter().map(|(text, mark)| (text.to_owned(), mark)).collect::<Vec<_>>()).filter(|(_, mark)| matches!(mark, Mark::Fold(_))).collect::<Vec<_>>();
        assert!(folds(&laid(&between("a", "x\n", "y\n"))).is_empty());
        let mut long = between("a", "x\n", &format!("x\n{}", lines(40)));
        let rows = laid(&long);
        assert_eq!((rows.len(), folds(&rows)), (2, vec![("▸".to_owned(), Mark::Fold(0))]));
        long[0].open = Some(true);
        let rows = laid(&long);
        assert_eq!((rows.len() > 40, folds(&rows)), (true, vec![("▾".to_owned(), Mark::Fold(0))]));
    }

    #[test]
    fn an_answer_is_laid_out_from_its_markdown_within_the_columns() {
        let answer = "## Why\n\n`qty` is **cast** with *to_i* in [cart.rb](cart.rb).\n\n- first point that is long enough to wrap around\n- second\n  1. nested\n\n> quoted words\n\n```ruby\ndef add\n\tqty.to_i\nend\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n---\n";
        let blocks = blocks(answer);
        let mut rows = Vec::new();
        for block in &blocks { wrap_block(0, block, 24, &mut rows); }
        assert!(rows.iter().all(|r| wrap::width(&r.text) <= 24), "{:#?}", texts(&rows));
        let shown = texts(&rows);
        assert_eq!(shown[0], (RowKind::Heading, "Why"));
        assert_eq!(shown[1], (RowKind::Blank, ""));
        assert_eq!(shown[2].0, RowKind::Text);
        let para: Vec<_> = rows.iter().filter(|r| r.kind == RowKind::Text).flat_map(marked).collect();
        assert!(para.contains(&("qty", Mark::Code)) && para.contains(&("cast", Mark::Strong)) && para.contains(&("to_i", Mark::Emphasis)) && para.contains(&("cart.rb", Mark::Link)), "{para:?}");
        // A list's items follow each other; a wrapped item hangs under its text, not under its marker.
        let first = shown.iter().position(|(_, t)| *t == "  • first point that is").expect("the first item");
        assert_eq!([shown[first + 1].1, shown[first + 2].1, shown[first + 3].1, shown[first + 4].1], ["    long enough to wrap", "    around", "  • second", "    1. nested"], "{shown:#?}");
        assert!(shown.contains(&(RowKind::Text, "│ quoted words")), "{shown:#?}");
        // Code keeps its lines and its indentation, tabs as spaces.
        let code: Vec<&str> = shown.iter().filter(|(k, _)| *k == RowKind::Code).map(|(_, t)| *t).collect();
        assert_eq!(code, ["def add", "    qty.to_i", "end"]);
        assert!(shown.contains(&(RowKind::Text, "a │ b")) && shown.contains(&(RowKind::Text, "1 │ 2")), "{shown:#?}");
        assert_eq!(shown.last(), Some(&(RowKind::Rule, "────────────────────────")));
    }

    #[test]
    fn a_turn_shows_its_question_what_it_attached_the_answer_its_cites_and_how_it_went() {
        let mut view = ChatView::new();
        assert_eq!(transcript(&view, None, 200).iter().map(|r| r.kind).collect::<Vec<_>>(), [RowKind::Note, RowKind::Note, RowKind::Blank, RowKind::Note, RowKind::Note], "the empty chat explains itself, within the measure");
        let before = view.stamp();
        let mut turn = Turn::new(1, "Why to_i?".into(), vec![Reference::File("app/cart.rb".into()), Reference::Folder("lib".into())]);
        turn.agent = Some("local · qwen".into());
        view.push(turn);
        let asking = view.stamp();
        assert_ne!(before, asking);
        assert_eq!(texts(&transcript(&view, None, 40)), [(RowKind::Question, "Why to_i?"), (RowKind::Sent, "with cart.rb, lib/"), (RowKind::Blank, ""), (RowKind::Note, "Gathering the code…")]);
        view.turns[0].status = Status::Failed("No Agent is set up: open AI Agents…".into());
        assert_ne!(view.stamp(), asking);
        assert_eq!(transcript(&view, None, 40).last().map(|r| (r.kind, r.text.as_str())), Some((RowKind::Failed, "No Agent is set up: open AI Agents…")));

        let turn = &mut view.turns[0];
        turn.report = Some("1 turn · 120 tokens".into());
        turn.trimmed = vec!["big.rb lines 4–9 (shortened)".into()];
        turn.show(Answer { text: "It is cast.".into(), cites: Vec::new() });
        turn.cites = vec![Cite { file: "app/cart.rb".into(), start: 3, end: 3 }, Cite { file: "app/models/orders.rb".into(), start: 12, end: 14 }, Cite { file: "lib/tax.rb".into(), start: 2, end: 2 }];
        let rows = transcript(&view, None, 26);
        assert_eq!(texts(&rows), [
            (RowKind::Question, "Why to_i?"), (RowKind::Sent, "with cart.rb, lib/"), (RowKind::Blank, ""),
            (RowKind::Agent, "local · qwen"), (RowKind::Text, "It is cast."), (RowKind::Blank, ""),
            (RowKind::Cites, "cart.rb:3  orders.rb:12–14"), (RowKind::Cites, "tax.rb:2"),
            (RowKind::Note, "1 turn · 120 tokens"), (RowKind::Note, "Sent in part: big.rb lines"), (RowKind::Note, "4–9 (shortened)"),
        ]);
        // A long name makes room for Copy and has one, on its first row.
        let mut long = view.clone();
        long.turns[0].agent = Some("pi · omarchy-local/a-model-of-many-parts:low".into());
        let rows_of = |kind| transcript(&long, None, 26).into_iter().filter(|r| r.kind == kind).map(|r| r.text).collect::<Vec<_>>();
        let first = rows_of(RowKind::Agent);
        assert!(first.len() == 1 && wrap::width(&first[0]) <= 19 && rows_of(RowKind::Note).iter().any(|text| text.ends_with(":low")), "{first:?}");
        assert_eq!(marked(&rows[6]), [("cart.rb:3", Mark::Cite(0)), ("orders.rb:12–14", Mark::Cite(1))]);
        assert_eq!(marked(&rows[7]), [("tax.rb:2", Mark::Cite(2))]);
        assert!(rows.iter().all(|r| r.turn == 0));
        // A second turn starts after a blank row and carries its own index.
        view.push(Turn::new(2, "And then?".into(), Vec::new()));
        let rows = transcript(&view, None, 26);
        assert_eq!(texts(&rows[11..]), [(RowKind::Blank, ""), (RowKind::Question, "And then?"), (RowKind::Blank, ""), (RowKind::Note, "Gathering the code…")]);
        assert!(rows[11..].iter().all(|r| r.turn == 1));
        // While it works: its newest steps, then what it does now, each on one row.
        let turn = &mut view.turns[1];
        turn.status = Status::Asking { agent: "local".into() };
        let still = view.stamp();
        for n in 1..=6 { view.turns[1].progress(&lenz_agent::run::Progress::Tool { name: "read".into(), summary: format!("app/a-long-name-{n}.rb:1–20"), is_error: false }); }
        assert_ne!(view.stamp(), still);
        let shown = transcript(&view, None, 26);
        assert_eq!(texts(&shown[14..]), [
            (RowKind::Note, "Read app/a-long-name-3.rb…"), (RowKind::Note, "Read app/a-long-name-4.rb…"), (RowKind::Note, "Read app/a-long-name-5.rb…"), (RowKind::Note, "Read app/a-long-name-6.rb…"),
            (RowKind::Note, "local is thinking…"),
        ]);
        assert_eq!(marked(shown.last().unwrap()), [("local is thinking…", Mark::Live)]);
        // One column still gives rows, none wider than it.
        assert!(transcript(&view, None, 1).iter().all(|r| wrap::width(&r.text) <= 1));
    }

    #[test]
    fn text_that_is_not_lenzs_own_shows_marks_for_what_would_hide_reorder_or_drive_a_terminal() {
        // An answer that would set the clipboard, clear the screen and reorder a line; CRLF line ends and a tab.
        let answer = "Run \u{1b}]52;c;ZXZpbA==\u{7} now\u{1b}[2J.\r\n\r\n`safe\u{202e}txt.exe` is\t**fine** \u{9b}31m\r\n\r\n```\r\nrm\t-rf\u{1b}[1A /\r\n```";
        let mut view = ChatView::new();
        let mut turn = Turn::new(1, "Is \u{1b}[31mthis\u{202e} safe?".into(), vec![Reference::File("a\u{202e}b.rb".into())]);
        turn.agent = Some("local\u{1b} · m".into());
        turn.report = Some("Done\u{7}".into());
        turn.show(Answer { text: answer.into(), cites: Vec::new() });
        turn.cites = vec![Cite { file: "a\u{202e}b.rb".into(), start: 1, end: 1 }];
        view.push(turn);
        let mut failed = Turn::new(2, "And?".into(), Vec::new());
        failed.status = Status::Failed("The endpoint said \u{1b}]0;title\u{7}no".into());
        view.push(failed);
        for cols in [80, 24, 9, 1] {
            let rows = transcript(&view, None, cols);
            let hidden: String = rows.iter().flat_map(|r| r.text.chars()).filter(|c| lenz_content::display::hides_text(*c) || *c == '\t').collect();
            assert!(hidden.is_empty(), "{cols}: {hidden:?} reached a row");
            // Every mark still covers whole characters of its row.
            for row in &rows { for (range, _) in &row.marks { assert!(row.text.get(range.clone()).is_some(), "{cols}: {range:?} of {:?}", row.text); } }
        }
        let rows = transcript(&view, None, 80);
        let shown = texts(&rows);
        assert!(shown.contains(&(RowKind::Question, "Is \u{fffd}[31mthis\u{fffd} safe?")), "{shown:#?}");
        assert!(shown.contains(&(RowKind::Sent, "with a\u{fffd}b.rb")) && shown.contains(&(RowKind::Agent, "local\u{fffd} · m")), "{shown:#?}");
        assert!(shown.contains(&(RowKind::Text, "Run \u{fffd}]52;c;ZXZpbA==\u{fffd} now\u{fffd}[2J.")), "{shown:#?}");
        assert!(shown.contains(&(RowKind::Code, "rm    -rf\u{fffd}[1A /")) && shown.contains(&(RowKind::Cites, "a\u{fffd}b.rb:1")) && shown.contains(&(RowKind::Note, "Done\u{fffd}")), "{shown:#?}");
        let line = rows.iter().find(|r| r.text.starts_with("safe")).expect("the paragraph with the reordered name");
        assert_eq!(line.text, "safe\u{fffd}txt.exe is fine \u{fffd}31m");
        assert_eq!(marked(line), [("safe\u{fffd}txt.exe", Mark::Code), ("fine", Mark::Strong)], "the marks cover the same words as before");
        assert!(rows.iter().any(|r| r.kind == RowKind::Failed && r.text.contains("said \u{fffd}]0;title\u{fffd}no")), "{shown:#?}");
        // Plain text is laid out as it is, without a copy.
        assert!(matches!(visible("plain text, naïve — and 日本語"), std::borrow::Cow::Borrowed(_)));
    }

    #[test]
    fn the_composers_text_wraps_to_rows_and_the_caret_starts_the_next_row_at_a_wrap() {
        let (lines, at) = composer("", 0, 10);
        assert!(lines.len() == 1 && lines[0] == (0..0) && at == 0, "an empty composer is one empty row");
        let draft = "one two three four";
        let (lines, at) = composer(draft, 0, 8);
        assert_eq!(lines.iter().map(|r| &draft[r.clone()]).collect::<Vec<_>>(), ["one two ", "three ", "four"]);
        assert_eq!(at, 0);
        assert_eq!((composer(draft, 7, 8).1, composer(draft, 8, 8).1, composer(draft, draft.len(), 8).1), (0, 1, 2));
        assert!(composer(draft, 3, 0).0.iter().all(|row| !row.is_empty()), "no columns still gives each row a character");
    }

    #[test]
    fn chips_fill_rows_in_order_and_a_wide_one_is_cut_to_the_row() {
        assert_eq!(chips(&[4, 5, 3, 30, 2], 10, 1), [(0, 0..4), (0, 5..10), (1, 0..3), (2, 0..10), (3, 0..2)]);
        assert!(chips(&[], 10, 1).is_empty());
        assert_eq!(chips(&[3, 3], 0, 1), [(0, 0..1), (1, 0..1)]);
    }
}
