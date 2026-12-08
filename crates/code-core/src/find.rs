//! In-document find: a tab's query, its matches in one document version, and the current match.

use std::{ops::Range, sync::Arc};

use lenz_content::find::{Matcher, Query};

/// A search's matches by (line, byte range in the line), and whether more were left out; or why it cannot run.
pub type Found = Result<(Vec<(usize, Range<usize>)>, bool), String>;

/// More matches are not listed; the counter says "10,000+".
pub const MATCH_LIMIT: usize = lenz_content::find::MATCH_LIMIT;

#[derive(Clone, Debug)]
pub struct FindState {
    pub(crate) query: String,
    /// (line, byte range in the line), in document order.
    pub(crate) matches: Arc<[(usize, Range<usize>)]>,
    pub(crate) current: Option<usize>,
    pub(crate) capped: bool,
    pub(crate) error: Option<String>,
    /// The document version and request the matches are for; a result for another is dropped.
    pub(crate) version: u64,
    pub(crate) request: u64,
    /// A search is running for `query`.
    pub(crate) pending: bool,
    /// Its result goes to the match at or after the caret; else (a rerun for a change on disk) the view stays.
    pub(crate) reveal: bool,
    /// Find in Selection: matches are listed only inside this byte range of the document (moved by edits).
    pub(crate) scope: Option<Range<usize>>,
    /// The selection the find was opened from, which Find in Selection limits the matches to.
    pub(crate) origin: Option<Range<usize>>,
}

impl FindState {
    pub(crate) fn new(query: String, version: u64, request: u64) -> Self {
        Self { query, matches: Vec::new().into(), current: None, capped: false, error: None, version, request, pending: true, reveal: true, scope: None, origin: None }
    }
    /// The byte range Find in Selection limits the matches to, while it is on.
    pub fn scope(&self) -> Option<Range<usize>> {
        self.scope.clone()
    }
    pub fn query(&self) -> &str {
        &self.query
    }
    pub fn matches(&self) -> &[(usize, Range<usize>)] {
        &self.matches
    }
    pub fn current(&self) -> Option<usize> {
        self.current
    }
    pub fn capped(&self) -> bool {
        self.capped
    }
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub fn pending(&self) -> bool {
        self.pending
    }
    /// The matches on `line`.
    pub fn in_line(&self, line: usize) -> &[(usize, Range<usize>)] {
        let from = self.matches.partition_point(|(l, _)| *l < line);
        let to = self.matches.partition_point(|(l, _)| *l <= line);
        self.matches.get(from..to).unwrap_or_default()
    }
    /// "3 of 41", "3 of 10,000+", "No results", or why the query cannot be matched.
    pub fn counter(&self) -> String {
        lenz_content::find::counter(&self.query, self.matches.len(), self.current, self.capped, self.pending, self.error())
    }
    /// The match the caret at (line, byte) is inside (as when find seeds the word there), else the first at or after
    /// it, wrapping to the first.
    pub(crate) fn at_or_after(&self, line: usize, byte: usize) -> Option<usize> {
        let first = self.matches.partition_point(|(l, r)| (*l, r.start) < (line, byte));
        let inside = first.checked_sub(1).filter(|&i| self.matches[i].0 == line && byte < self.matches[i].1.end);
        inside.or_else(|| lenz_content::find::at_or_after(&self.matches, line, byte))
    }
}

/// Every match of `query` in `doc`, at most [`MATCH_LIMIT`] (`true`: more were left out). `None` once `current()`
/// turns false; `Some(Err)` when the query cannot be matched. With a `scope` only its lines are searched, whole (so
/// anchors and word edges read as without it), and only the matches inside it are kept.
pub fn find_all(doc: &crate::document::Document, query: &Query, scope: Option<&Range<usize>>, current: impl Fn() -> bool) -> Option<Found> {
    let m = match Matcher::new(query) {
        Ok(m) => m,
        Err(e) => return Some(Err(e.to_string())),
    };
    let Some(scope) = scope else {
        return lenz_content::find::collect_matches(&m, (0..doc.line_count()).map(|line| (line, doc.line(line))), current).map(Ok);
    };
    let lines = doc.line_of(scope.start)..doc.line_of(scope.end) + 1;
    let (mut found, capped) = lenz_content::find::collect_matches(&m, lines.map(|line| (line, doc.line(line))), current)?;
    found.retain(|(line, range)| {
        let start = doc.line_range(*line).start;
        scope.start <= start + range.start && start + range.end <= scope.end
    });
    Some(Ok((found, capped)))
}

/// The keys the find widget answers while it has the keys, before the keymap: one table per preset, each key
/// with the row it acts in (`None`: either). Labels are spelled as tooltips show them.
pub type FieldKey = (crate::session::CommandId, Option<FindRow>, &'static [&'static str]);

/// The find widget's two rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindRow {
    Query,
    Replace,
}

const FIELD_COMMON: &[FieldKey] = {
    use crate::session::CommandId as C;
    &[
        (C::NextMatch, Some(FindRow::Query), &["Enter"]),
        (C::PreviousMatch, Some(FindRow::Query), &["Shift+Enter"]),
        (C::ReplaceMatch, Some(FindRow::Replace), &["Enter"]),
        (C::MatchCase, None, &["Alt+C"]),
        (C::WholeWord, None, &["Alt+W"]),
        (C::RegularExpression, None, &["Alt+R"]),
        (C::FindInSelection, None, &["Alt+L"]),
        (C::FindHistoryBack, Some(FindRow::Query), &["Up"]),
        (C::FindHistoryForward, Some(FindRow::Query), &["Down"]),
        (C::CloseFind, None, &["Escape"]),
        // Terminals deliver F6 (VS Code's Focus Next Part); Ctrl+Enter and Shift+Escape they do not tell apart.
        (C::FindToEditor, None, &["F6"]),
    ]
};

/// IntelliJ keeps Alt+Enter for List All Matches, as before; Select All Matches is its Ctrl+Alt+Shift+J chord.
const FIELD_INTELLIJ: &[FieldKey] = {
    use crate::session::CommandId as C;
    &[(C::ReplaceAll, None, &["Alt+A"]), (C::ListMatches, None, &["Alt+Enter"])]
};

/// VS Code's own: Alt+Enter selects every match and Ctrl+Alt+Enter replaces them all; List All Matches, which VS
/// Code lacks, moves to Alt+M.
const FIELD_VS_CODE: &[FieldKey] = {
    use crate::session::CommandId as C;
    &[(C::ReplaceAll, None, &["Alt+A", "Ctrl+Alt+Enter"]), (C::SelectAllMatches, None, &["Alt+Enter"]), (C::ListMatches, None, &["Alt+M"])]
};

/// Every key the find widget answers in `preset`.
pub fn field_keys(preset: crate::keymap::KeymapPreset) -> impl Iterator<Item = &'static FieldKey> {
    let own = match preset {
        crate::keymap::KeymapPreset::IntelliJ => FIELD_INTELLIJ,
        crate::keymap::KeymapPreset::VsCode => FIELD_VS_CODE,
    };
    FIELD_COMMON.iter().chain(own)
}

/// The command `press` runs in the find widget's `row`, if the widget answers it.
pub fn field_command(preset: crate::keymap::KeymapPreset, row: FindRow, press: &crate::keymap::KeyPress) -> Option<crate::session::CommandId> {
    field_keys(preset)
        .filter(|(_, only, _)| only.is_none_or(|only| only == row))
        .find(|(_, _, keys)| keys.iter().any(|key| crate::keymap::Chord::parse_key(key).is_some_and(|chord| chord.matches(press))))
        .map(|(id, _, _)| *id)
}

/// A match's case shape carried onto its replacement: all capitals, all lower case, or a capital then lower case.
/// Any other mix (or no letters) leaves the replacement as typed.
pub fn preserve_case(matched: &str, replacement: &str) -> String {
    let letters = || matched.chars().filter(|c| c.is_alphabetic());
    if letters().next().is_none() {
        return replacement.to_owned();
    }
    if letters().all(char::is_uppercase) && letters().count() > 1 {
        return replacement.to_uppercase();
    }
    if letters().all(char::is_lowercase) {
        return replacement.to_lowercase();
    }
    let mut rest = letters();
    if rest.next().is_some_and(char::is_uppercase) && rest.all(char::is_lowercase) {
        let mut chars = replacement.chars();
        return chars.next().map(|first| first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect()).unwrap_or_default();
    }
    replacement.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lenz_content::find::{FindOptions, Query};

    fn doc(text: &str) -> crate::document::Document {
        crate::document::Document::decode("/t.txt".into(), 1, text.as_bytes())
    }

    #[test]
    fn find_all_lists_matches_by_line_and_caps_them() {
        let d = doc("a foo\nfoo foo\nbar\n");
        let q = Query { text: "foo".into(), options: FindOptions::default() };
        let (m, capped) = find_all(&d, &q, None, || true).unwrap().unwrap();
        assert_eq!(m, vec![(0, 2..5), (1, 0..3), (1, 4..7)]);
        assert!(!capped);
        let many = doc(&"x ".repeat(MATCH_LIMIT + 5));
        let (m, capped) = find_all(&many, &Query { text: "x".into(), ..Default::default() }, None, || true).unwrap().unwrap();
        assert_eq!((m.len(), capped), (MATCH_LIMIT, true));
    }

    #[test]
    fn find_of_empty_regex_has_no_matches() {
        let d = doc("abc\n");
        let q = Query { text: "x*".into(), options: FindOptions { regex: true, ..Default::default() } };
        assert_eq!(find_all(&d, &q, None, || true).unwrap().unwrap().0, vec![]);
    }

    #[test]
    fn a_bad_expression_is_an_error_and_an_obsolete_search_stops() {
        let d = doc("abc\n");
        let q = Query { text: "(".into(), options: FindOptions { regex: true, ..Default::default() } };
        assert_eq!(find_all(&d, &q, None, || true).unwrap(), Err("unclosed group".into()));
        assert_eq!(find_all(&d, &Query { text: "a".into(), ..Default::default() }, None, || false), None);
    }

    #[test]
    fn the_counter_reads_like_the_find_box() {
        let mut s = FindState::new("foo".into(), 1, 1);
        assert_eq!(s.counter(), "…", "still searching");
        s.pending = false;
        s.matches = vec![(0, 0..3), (2, 1..4)].into();
        s.current = Some(1);
        assert_eq!(s.counter(), "2 of 2");
        s.capped = true;
        assert_eq!(s.counter(), "2 of 10,000+");
        s.matches = Vec::new().into();
        s.current = None;
        s.capped = false;
        assert_eq!(s.counter(), "No results");
        s.error = Some("unclosed group".into());
        assert_eq!(s.counter(), "unclosed group");
        assert_eq!(s.in_line(2), &[]);
    }

    #[test]
    fn find_in_selection_searches_only_inside_its_range() {
        let d = doc("foo x\nfoo foo\nfoo\n");
        let q = Query { text: "foo".into(), options: FindOptions::default() };
        // From the second line's second word to the third line's end.
        let scope = 10..17;
        assert_eq!(find_all(&d, &q, Some(&scope), || true).unwrap().unwrap().0, vec![(1, 4..7), (2, 0..3)]);
        assert_eq!(find_all(&d, &q, Some(&(0..2)), || true).unwrap().unwrap().0, vec![], "a match must lie wholly inside");
        // Word edges read the whole line, so a scope starting mid-word does not make a word of its tail.
        let words = Query { text: "oo".into(), options: FindOptions { word: true, ..Default::default() } };
        assert_eq!(find_all(&d, &words, Some(&(1..5)), || true).unwrap().unwrap().0, vec![]);
    }

    #[test]
    fn preserve_case_carries_each_match_shape() {
        assert_eq!(preserve_case("FOO", "bar"), "BAR");
        assert_eq!(preserve_case("foo", "Bar"), "bar");
        assert_eq!(preserve_case("Foo", "bAR"), "Bar");
        assert_eq!(preserve_case("fOo", "bAr"), "bAr", "a mixed shape keeps the replacement as typed");
        assert_eq!(preserve_case("42", "Bar"), "Bar", "no letters, no shape");
        assert_eq!(preserve_case("F", "bar"), "Bar", "one capital reads as Capitalized");
        assert_eq!(preserve_case("Foo", ""), "");
        assert_eq!(preserve_case("ÉTÉ", "hiver"), "HIVER");
    }

    #[test]
    fn the_widget_keys_are_one_per_row_in_each_preset() {
        use crate::keymap::{Chord, KeymapPreset};
        for preset in KeymapPreset::ALL {
            for row in [FindRow::Query, FindRow::Replace] {
                let mut seen: Vec<(Chord, crate::session::CommandId)> = Vec::new();
                for (id, _, keys) in field_keys(preset).filter(|(_, only, _)| only.is_none_or(|only| only == row)) {
                    for key in *keys {
                        let chord = Chord::parse_key(key).unwrap_or_else(|| panic!("{preset:?} {key}"));
                        assert!(!seen.iter().any(|(c, _)| *c == chord), "{preset:?} {row:?}: {key} runs two commands");
                        seen.push((chord, *id));
                    }
                }
            }
        }
        let press = |key: &str, shift: bool, alt: bool, ctrl: bool| crate::keymap::KeyPress::new(key, ctrl, shift, alt).unwrap();
        use crate::session::CommandId as C;
        let ij = KeymapPreset::IntelliJ;
        let vs = KeymapPreset::VsCode;
        assert_eq!(field_command(ij, FindRow::Query, &press("enter", false, false, false)), Some(C::NextMatch));
        assert_eq!(field_command(ij, FindRow::Replace, &press("enter", false, false, false)), Some(C::ReplaceMatch));
        assert_eq!(field_command(ij, FindRow::Query, &press("enter", true, false, false)), Some(C::PreviousMatch));
        assert_eq!(field_command(ij, FindRow::Query, &press("enter", false, true, false)), Some(C::ListMatches));
        assert_eq!(field_command(vs, FindRow::Query, &press("enter", false, true, false)), Some(C::SelectAllMatches));
        assert_eq!(field_command(vs, FindRow::Replace, &press("enter", false, true, true)), Some(C::ReplaceAll));
        assert_eq!(field_command(ij, FindRow::Replace, &press("enter", false, true, true)), None, "IntelliJ leaves it to the keymap");
        assert_eq!(field_command(vs, FindRow::Query, &press("m", false, true, false)), Some(C::ListMatches));
        assert_eq!(field_command(ij, FindRow::Query, &press("l", false, true, false)), Some(C::FindInSelection));
        assert_eq!(field_command(ij, FindRow::Query, &press("up", false, false, false)), Some(C::FindHistoryBack));
        assert_eq!(field_command(ij, FindRow::Replace, &press("up", false, false, false)), None, "the replace row has no history");
        assert_eq!(field_command(ij, FindRow::Query, &press("escape", false, false, false)), Some(C::CloseFind));
        assert_eq!(field_command(ij, FindRow::Query, &press("c", false, false, false)), None, "typing stays typing");
    }
}
