//! Selecting the transcript's text: places in its rows, what a press, a double press, a triple press and a drag
//! select, and the text a copy takes, with a wrapped paragraph as one line again. An adapter turns the pointer into a
//! row and a column; the selection goes when the rows it covers are laid out anew or change.
use std::hash::{Hash, Hasher};
use std::ops::Range;

use lenz_content::{display, select::word_at};
use unicode_segmentation::UnicodeSegmentation;

use super::rows::{Row, RowKind};

/// A place in the transcript: a row, and a byte of its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Spot { pub row: usize, pub at: usize }

impl Spot {
    /// The place nearest to `col` columns into row `row`; None without such a row.
    pub fn near(rows: &[Row], row: usize, col: f32) -> Option<Spot> {
        let text = rows.get(row)?.text.as_str();
        let mut from = 0.0;
        for (at, piece) in text.grapheme_indices(true) {
            let wide = display::field_width(piece) as f32;
            if col < from + wide / 2.0 { return Some(Spot { row, at }); }
            from += wide;
        }
        Some(Spot { row, at: text.len() })
    }
}

/// What is selected: from where the pointer went down to where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    anchor: Spot,
    head: Spot,
    /// The columns the rows were laid out in, and what the covered rows said.
    cols: usize,
    seen: u64,
}

fn said(rows: &[Row], from: usize, to: usize) -> u64 {
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    (from, to).hash(&mut hash);
    for row in rows.iter().skip(from).take((to + 1).saturating_sub(from)) { (&row.text, row.turn).hash(&mut hash); }
    hash.finish()
}

impl Selection {
    fn new(rows: &[Row], cols: usize, anchor: Spot, head: Spot) -> Selection {
        Selection { anchor, head, cols, seen: said(rows, anchor.row.min(head.row), anchor.row.max(head.row)) }
    }

    /// A press: one starts a selection at `spot`, two select the word there, three its paragraph or its line of code.
    /// With `before`, a press that extends it keeps where it started.
    pub fn press(rows: &[Row], cols: usize, spot: Spot, clicks: usize, before: Option<Selection>) -> Selection {
        let all = |row: usize| rows.get(row).map_or(0, |r| r.text.len());
        let (anchor, head) = match (before, clicks) {
            (Some(before), _) => (before.anchor, spot),
            (None, 0 | 1) => (spot, spot),
            (None, 2) => {
                let word = rows.get(spot.row).map_or(0..0, |r| word_at(&r.text, spot.at));
                (Spot { at: word.start, ..spot }, Spot { at: word.end, ..spot })
            }
            (None, _) => {
                let (mut first, mut last) = (spot.row, spot.row);
                while first > 0 && rows.get(first).is_some_and(|r| r.joins.is_some()) { first -= 1; }
                while rows.get(last + 1).is_some_and(|r| r.joins.is_some()) { last += 1; }
                (Spot { row: first, at: 0 }, Spot { row: last, at: all(last) })
            }
        };
        Selection::new(rows, cols, anchor, head)
    }

    /// The pointer moved to `spot` with the button down.
    pub fn drag(self, rows: &[Row], spot: Spot) -> Selection { Selection::new(rows, self.cols, self.anchor, spot) }

    /// The columns its rows were laid out in.
    pub fn cols(&self) -> usize { self.cols }

    /// Its first and last place; None while nothing is between them, or once `rows` no longer say what it covers.
    pub fn span(&self, rows: &[Row]) -> Option<(Spot, Spot)> {
        let (from, to) = (self.anchor.min(self.head), self.anchor.max(self.head));
        (from < to && said(rows, from.row, to.row) == self.seen).then_some((from, to))
    }

    /// The bytes of row `n` it covers, for an adapter that has its [`Self::span`].
    pub fn within((from, to): (Spot, Spot), n: usize, row: &Row) -> Option<Range<usize>> {
        if n < from.row || n > to.row { return None; }
        let start = if n == from.row { from.at } else { row.joins.map_or(0, |j| j.lead) };
        let end = if n == to.row { to.at } else { row.text.len() };
        Some(start.min(end)..end)
    }

    /// The selected text: rows of one paragraph joined as they were before they were wrapped, the others on lines.
    pub fn text(&self, rows: &[Row]) -> Option<String> {
        let span = self.span(rows)?;
        let mut out = String::new();
        for (n, row) in rows.iter().enumerate().take(span.1.row + 1).skip(span.0.row) {
            let covered = Selection::within(span, n, row).unwrap_or_default();
            if n > span.0.row {
                match row.joins { Some(join) => if join.space { out.push(' ') }, None => out.push('\n') }
            }
            out.push_str(if row.kind == RowKind::Rule && !covered.is_empty() { "---" } else { row.text.get(covered).unwrap_or_default() });
        }
        (!out.is_empty()).then_some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::chat::{rows::transcript, ChatView, Status, Turn};
    use lenz_agent::result::answer::Answer;

    fn chat(answer: &str) -> ChatView {
        let mut view = ChatView::new();
        let mut turn = Turn::new(1, "Why is the cast there at all?".into(), Vec::new());
        turn.show(Answer { text: answer.into(), cites: Vec::new() });
        view.push(turn);
        view
    }
    fn row(rows: &[Row], text: &str) -> usize { rows.iter().position(|r| r.text.contains(text)).unwrap_or_else(|| panic!("no row with {text}: {rows:#?}")) }
    fn select(rows: &[Row], cols: usize, from: (usize, usize), to: (usize, usize)) -> Selection {
        Selection::press(rows, cols, Spot { row: from.0, at: from.1 }, 1, None).drag(rows, Spot { row: to.0, at: to.1 })
    }

    #[test]
    fn a_wrapped_paragraph_copies_as_one_line_and_code_keeps_its_lines() {
        let view = chat("The quantity arrives as text, so it is cast before it multiplies.\n\n- a first point that is long enough to wrap\n- second\n\n```ruby\ncount = qty.to_i\nreturn if count <= 0\n```");
        let rows = transcript(&view, None, 24);
        let last = rows.len() - 1;
        let all = select(&rows, 24, (0, 0), (last, rows[last].text.len()));
        assert_eq!(all.text(&rows).as_deref(), Some("Why is the cast there at all?\n\nThe quantity arrives as text, so it is cast before it multiplies.\n\n  • a first point that is long enough to wrap\n  • second\n\ncount = qty.to_i\nreturn if count <= 0"));
        // Backwards gives the same, and a part of a wrapped row leaves its indentation out.
        assert_eq!(select(&rows, 24, (last, rows[last].text.len()), (0, 0)).text(&rows), all.text(&rows));
        let wraps = row(&rows, "enough");
        assert!(rows[wraps].joins.is_some_and(|j| j.lead == 4 && j.space), "{:?}", rows[wraps]);
        let span = select(&rows, 24, (wraps - 1, 4), (wraps, 8)).span(&rows).unwrap();
        assert_eq!((Selection::within(span, wraps - 1, &rows[wraps - 1]), Selection::within(span, wraps, &rows[wraps]), Selection::within(span, wraps + 1, &rows[wraps + 1])), (Some(4..rows[wraps - 1].text.len()), Some(4..8), None));
        // A word too long for a row is broken without a space.
        let view = chat("see https://example.test/a/very/long/path/to/a/page here");
        let rows = transcript(&view, None, 16);
        let first = row(&rows, "see");
        assert_eq!(Selection::press(&rows, 16, Spot { row: first, at: 0 }, 3, None).text(&rows).as_deref(), Some("see https://example.test/a/very/long/path/to/a/page here"));
    }

    #[test]
    fn presses_select_a_word_and_a_paragraph_and_a_press_alone_selects_nothing() {
        let view = chat("It is cast with to_i before it multiplies the price.\n\nAnd 日本 too.");
        let rows = transcript(&view, None, 20);
        let at = row(&rows, "to_i");
        let spot = Spot { row: at, at: rows[at].text.find("to_i").unwrap() + 1 };
        let one = Selection::press(&rows, 20, spot, 1, None);
        assert_eq!((one.span(&rows), one.text(&rows)), (None, None));
        assert_eq!(Selection::press(&rows, 20, spot, 2, None).text(&rows).as_deref(), Some("to_i"));
        assert_eq!(Selection::press(&rows, 20, spot, 3, None).text(&rows).as_deref(), Some("It is cast with to_i before it multiplies the price."));
        // With Shift it goes on from where it started.
        let end = Spot { row: at, at: rows[at].text.len() };
        assert_eq!(Selection::press(&rows, 20, end, 1, Some(one)).span(&rows), Some((spot, end)));
        // A place is the nearest edge of a character, wide ones too.
        let wide = row(&rows, "日本");
        let places: Vec<usize> = [0.0, 3.9, 4.9, 5.1, 6.9, 7.1, 99.0].iter().map(|col| Spot::near(&rows, wide, *col).unwrap().at).collect();
        assert_eq!(places, [0, 4, 4, 7, 7, 10, rows[wide].text.len()]);
        assert_eq!(Spot::near(&rows, 999, 0.0), None);
    }

    #[test]
    fn a_selection_goes_when_what_it_covers_changes_and_stays_when_rows_are_added() {
        let mut view = chat("It is cast.");
        let rows = transcript(&view, None, 20);
        let at = row(&rows, "It is");
        let picked = select(&rows, 20, (at, 0), (at, 5));
        let mut next = Turn::new(2, "And then?".into(), Vec::new());
        next.status = Status::Asking { agent: "local".into() };
        view.push(next);
        let more = transcript(&view, None, 20);
        assert_eq!(picked.text(&more).as_deref(), Some("It is"));
        let newest = row(&more, "Asking");
        let working = select(&more, 20, (newest, 0), (newest, 6));
        view.turns[1].status = Status::Cancelled;
        assert_eq!(working.text(&transcript(&view, None, 20)), None);
        assert_eq!(picked.text(&transcript(&view, None, 9)), None, "laid out in other columns");
        assert_eq!(picked.text(&[]), None);
    }
}
