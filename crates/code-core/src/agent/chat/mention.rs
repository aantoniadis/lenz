//! The files and folders an `@word` in the chat's composer offers: `@cart` lists what matches as it is typed, and
//! `@cart.rb:10-20` the files that have those lines. Shown while the caret is in the word; a worker ranks them.
use super::{ChatView, Reference};
use lenz_content::field_edit::Cursor;
use std::ops::Range;

/// What the list holds, at most: typing more of the name narrows it.
pub const MAX_HITS: usize = 8;
/// What the pane's keys do while the list offers something.
pub const HINT: &str = "Enter add · ↑↓ choose · Esc close";

/// The list for one `@word` of the draft.
#[derive(Clone, Debug, Default)]
pub struct Mention {
    /// The word with its `@` and the byte it starts at: the list is for that text at that place only.
    pub(crate) word: String,
    pub(crate) start: usize,
    pub hits: Vec<Reference>,
    /// The highlighted hit, and whether the user moved to it.
    pub at: usize,
    pub(crate) moved: bool,
    /// The hits are this word's; until then they are the ones of what was typed before it.
    pub ready: bool,
    /// Escape closed it: it stays closed until the word is gone.
    pub(crate) closed: bool,
}

/// A row of the list as both adapters draw it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MentionRow {
    /// The path, safe to draw, cut at its start to the columns asked for.
    pub text: String,
    pub selected: bool,
    /// Which hit it is; a row that says why there is none has none.
    pub hit: Option<usize>,
}

/// The word at the caret and where it starts, when it begins with `@` and the caret is past it.
pub(crate) fn word_at<'a>(draft: &'a str, cursor: &Cursor) -> Option<(usize, &'a str)> {
    if cursor.selection(draft).is_some() { return None; }
    let (before, after) = draft.split_at_checked(cursor.caret(draft))?;
    let start = before.trim_end_matches(|c: char| !c.is_whitespace()).len();
    let end = before.len() + after.find(char::is_whitespace).unwrap_or(after.len());
    let word = draft.get(start..end)?;
    (before.len() > start && word.starts_with('@')).then_some((start, word))
}

/// `cart.rb:10-20` as a name and its lines, counted from 1 and in order; `cart.rb:10` is one line.
pub(crate) fn split_lines(text: &str) -> (&str, Option<(u32, u32)>) {
    let Some((name, lines)) = text.rsplit_once(':') else { return (text, None) };
    if lines.is_empty() { return (name, None); }
    let (from, to) = lines.split_once('-').unwrap_or((lines, lines));
    match (from.parse::<u32>(), if to.is_empty() { from } else { to }.parse::<u32>()) {
        (Ok(from), Ok(to)) => (name, Some((from.min(to).max(1), from.max(to).max(1)))),
        _ => (text, None),
    }
}

impl Mention {
    /// Where its word is in the draft.
    pub(crate) fn range(&self) -> Range<usize> { self.start..self.start + self.word.len() }

    /// Why it offers nothing.
    fn note(&self) -> &'static str {
        if self.word == "@" { "Type a file or folder name" } else if split_lines(&self.word).1.is_some() { "No matching file has that line" } else { "No file or folder matches" }
    }
}

impl ChatView {
    /// The list for the word at the caret: gone once that word changes in any way, or after Escape.
    pub fn mention(&self) -> Option<&Mention> {
        self.mention.as_ref().filter(|m| !m.closed && word_at(&self.draft, &self.cursor) == Some((m.start, &m.word)))
    }

    /// The list's rows while the pane has the keys: at most `room` of them, with the highlighted one among them, each
    /// `cols` columns at most.
    pub fn mention_rows(&self, has_keys: bool, cols: usize, room: usize) -> Vec<MentionRow> {
        let Some(mention) = self.mention().filter(|_| has_keys && room > 0) else { return Vec::new() };
        if mention.hits.is_empty() {
            return if mention.ready { vec![MentionRow { text: crate::chrome::ellipsize(mention.note(), cols), selected: false, hit: None }] } else { Vec::new() };
        }
        let first = (mention.at + 1).saturating_sub(room);
        mention.hits.iter().enumerate().skip(first).take(room).map(|(n, hit)| {
            let text = crate::branches::start_ellipsis(&lenz_content::display::field_text(&hit.full()), cols);
            MentionRow { text, selected: n == mention.at, hit: Some(n) }
        }).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_starting_with_an_at_sign_is_found_around_the_caret_and_its_lines_are_split_off() {
        let at = |draft: &'static str, caret: usize| word_at(draft, &Cursor { caret: Some(caret), anchor: None });
        assert_eq!((at("see @cart now", 9), at("see @cart now", 6), at("@", 1)), (Some((4, "@cart")), Some((4, "@cart")), Some((0, "@"))));
        for (draft, caret) in [("see @cart now", 4), ("see @cart now", 10), ("me@cart", 7), ("", 0)] { assert_eq!(at(draft, caret), None, "{draft:?} at {caret}"); }
        assert_eq!(at("δες @κ", "δες @κ".len()), Some(("δες ".len(), "@κ")));
        assert_eq!(word_at("@cart", &Cursor { caret: Some(5), anchor: Some(0) }), None, "selected text is not being typed");
        for (text, split) in [
            ("cart.rb", ("cart.rb", None)), ("cart.rb:", ("cart.rb", None)), ("cart.rb:10", ("cart.rb", Some((10, 10)))), ("cart.rb:10-", ("cart.rb", Some((10, 10)))),
            ("cart.rb:20-10", ("cart.rb", Some((10, 20)))), ("cart.rb:0", ("cart.rb", Some((1, 1)))), ("a::b", ("a::b", None)), (":3-4", ("", Some((3, 4)))), ("a:99999999999", ("a:99999999999", None)),
        ] { assert_eq!(split_lines(text), split, "{text}"); }
    }
}
