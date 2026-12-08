//! How source text is drawn without changing it: control and bidi characters shown as U+FFFD, runs of
//! zero-width marks capped, tabs expanded and very long lines cut short, with a map from every source byte to
//! its display byte so styles, selections and hit tests keep source coordinates. GPUI-free; both Lenz
//! frontends and the code reader use it.

/// Lines longer than this are cut short on screen.
pub const LONG_LINE: usize = 10_000;

/// A character that would hide or reorder what a reviewer sees: a C0/C1 control, or one of the Unicode
/// bidirectional embedding, override and isolate controls of "Trojan Source" (CVE-2021-42574), which make
/// a terminal or text shaper display source in an order the compiler never sees. Both frontends show U+FFFD
/// instead. Joiners, variation selectors and marks are not included: they are part of emoji and scripts.
pub fn hides_text(c: char) -> bool {
    c.is_control() || is_bidi_control(c)
}

/// Pasted text for a one-line field: a trailing line break dropped, inner line breaks and tabs as spaces (lines
/// don't run together), other control characters removed.
pub fn one_line(text: &str) -> String {
    text.trim_end_matches(['\n', '\r']).replace("\r\n", "\n").chars()
        .filter_map(|c| match c { '\n' | '\r' | '\t' => Some(' '), c if c.is_control() => None, c => Some(c) })
        .collect()
}

/// Safe text for a single-line field, without allocating for ordinary input.
pub fn field_text(text:&str)->std::borrow::Cow<'_,str>{
    use std::borrow::Cow;
    if text.is_ascii()&&!text.bytes().any(|b|b.is_ascii_control()){return Cow::Borrowed(text);}
    let capped=cap_marks(text);
    let shown=match show_bidi(&capped){Cow::Owned(shown)=>Cow::Owned(shown),Cow::Borrowed(_)=>capped};
    if shown.chars().any(char::is_control){Cow::Owned(shown.chars().map(|c|if c.is_control(){'�'}else{c}).collect())}else{shown}
}
/// Cell width of the displayed field, including visible hidden characters.
pub fn field_width(text:&str)->usize{use unicode_width::UnicodeWidthStr;field_text(text).width()}
/// A field's text in at most `cells` cells as [`field_width`] counts them: whole when it fits, else its start and `…`.
pub fn field_clip(text:&str,cells:usize)->std::borrow::Cow<'_,str>{
    use std::borrow::Cow;
    if field_width(text)<=cells{return Cow::Borrowed(text);}
    let mut used=0;
    let mut end=0;
    for(i,c)in text.char_indices(){
        let next=i+c.len_utf8();
        used+=field_width(text.get(i..next).unwrap_or_default());
        if used+1>cells{break;}
        end=next;
    }
    if cells==0{return Cow::Borrowed("");}
    Cow::Owned(format!("{}…",text.get(..end).unwrap_or_default()))
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Zero-width characters (combining marks, joiners) drawn on one character: Unicode calls a run longer than 30
/// abnormal (UAX #15, stream-safe text). Thousands stacked on one letter cost the GUI's shaper ~7 ms a line,
/// 381 ms a screenful, and draw over neighbouring rows; past this many, the rest are not drawn. Copy is unchanged.
pub const MAX_MARKS: usize = 30;

/// Whether `c` is drawn, given `run`: the zero-width characters drawn since the last visible one (updated).
pub fn shows_mark(c: char, run: &mut usize) -> bool {
    if unicode_width::UnicodeWidthChar::width(c) != Some(0) {
        *run = 0;
        return true;
    }
    *run += 1;
    *run <= MAX_MARKS
}

/// `text` without the zero-width characters past [`MAX_MARKS`] on one character.
pub fn cap_marks(text: &str) -> std::borrow::Cow<'_, str> {
    let mut run = 0;
    if text.chars().all(|c| shows_mark(c, &mut run)) {
        return text.into();
    }
    let mut run = 0;
    text.chars().filter(|&c| shows_mark(c, &mut run)).collect::<String>().into()
}

/// `text` with its bidi controls shown as U+FFFD. Both are three UTF-8 bytes, so every byte offset into `text`
/// (styles, selections, glyph maps) stays valid: for text shaped as it is, where the offsets are already fixed.
pub fn show_bidi(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains(is_bidi_control) {
        return text.into();
    }
    text.chars().map(|c| if is_bidi_control(c) { '\u{FFFD}' } else { c }).collect::<String>().into()
}

/// Expand tabs to 4 spaces and show hidden characters as U+FFFD, mapping each source byte offset (and the end)
/// to its display offset.
pub fn expand_tabs(line: &str) -> (String, Vec<usize>) {
    let mut out = String::with_capacity(line.len());
    let mut map = Vec::with_capacity(line.len() + 1);
    let mut marks = 0;
    for (i, ch) in line.char_indices() {
        map.resize(i + 1, out.len());
        if !shows_mark(ch, &mut marks) {
            continue; // past the cap: maps to where the next drawn character goes
        }
        if ch == '\t' {
            out.push_str("    ");
        } else if hides_text(ch) {
            out.push('\u{FFFD}');
        } else {
            out.push(ch);
        }
    }
    map.resize(line.len() + 1, out.len());
    (out, map)
}

/// The source bytes of `line` that are drawn: all of it, or its first [`LONG_LINE`] characters.
pub fn displayed_bytes(line: &str) -> usize {
    line.char_indices().nth(LONG_LINE).map_or(line.len(), |(b, _)| b)
}

/// What follows the displayed prefix of a line cut at [`LONG_LINE`] (its first `cut` bytes, [`displayed_bytes`]):
/// "  … N more characters"; `None` for a line drawn whole. A change past the cut still shows the line changed, and
/// this note is where it is.
pub fn cut_note(line: &str, cut: usize) -> Option<String> {
    line.get(cut..).filter(|rest| !rest.is_empty()).map(|rest| format!("  … {} more characters", rest.chars().count()))
}

/// Columns [`cut_note`] adds after `line`'s displayed prefix: one per character.
pub fn cut_note_columns(line: &str) -> usize {
    // a line of at most LONG_LINE bytes has at most LONG_LINE characters, so is never cut
    if line.len() <= LONG_LINE { return 0; }
    cut_note(line, displayed_bytes(line)).map_or(0, |note| note.chars().count())
}

/// A source line as drawn: its displayed prefix with tabs expanded, plus its [`cut_note`] when cut, and the display
/// offset of each source byte of the prefix ([`expand_tabs`]): its length is the prefix's byte length plus one.
pub fn display_line(line: &str) -> (String, Vec<usize>) {
    let cut = displayed_bytes(line);
    let (mut text, map) = expand_tabs(&line[..cut]);
    if let Some(note) = cut_note(line, cut) {
        text += &note;
    }
    (text, map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_clips_to_its_cells_with_an_ellipsis() {
        assert_eq!(field_clip("short", 5), "short");
        assert_eq!(field_clip("/a/long/path.db", 8), "/a/long…");
        assert_eq!(field_width(&field_clip("日本語のパス", 7)), 7, "wide characters count two cells");
        assert_eq!(field_clip("日本語のパス", 7), "日本語…");
        assert_eq!(field_clip("abc", 1), "…");
        assert_eq!(field_clip("abc", 0), "");
    }

    #[test]
    fn a_paste_into_a_one_line_field_keeps_its_lines_apart() {
        assert_eq!(one_line("first\r\nsecond\nthird\n"), "first second third");
        assert_eq!(one_line("a\tb\u{7}c\r\n"), "a bc");
        assert_eq!(one_line("path/to/repo\n"), "path/to/repo");
    }

    #[test]
    fn tabs_hidden_characters_and_marks_keep_a_source_map() {
        let (shown, map) = expand_tabs("\tlet x = \"a\tb\";");
        assert_eq!(shown, "    let x = \"a    b\";");
        assert_eq!(&shown[map[1]..map[4]], "let");
        assert_eq!(&shown[map[9]..map[14]], "\"a    b\"");
        assert_eq!(map[15], shown.len());
        let (shown, map) = expand_tabs("a\u{202E}b\x1bc");
        assert_eq!(shown, "a\u{FFFD}b\u{FFFD}c");
        assert_eq!(&shown[map[1]..map[4]], "\u{FFFD}");
        assert_eq!(map[7], shown.len());
        let line = format!("a{}b", "\u{300}".repeat(40));
        let (shown, map) = expand_tabs(&line);
        assert_eq!(shown, format!("a{}b", "\u{300}".repeat(MAX_MARKS)));
        assert_eq!(map[line.len() - 1], shown.len() - 1);
        assert_eq!(map[line.len()], shown.len());
    }

    #[test]
    fn long_lines_are_cut_with_a_count_and_short_ones_are_whole() {
        assert_eq!(display_line("a\tb"), ("a    b".to_string(), vec![0, 1, 5, 6]));
        let long = "é".repeat(LONG_LINE + 3);
        let (text, map) = display_line(&long);
        assert!(text.ends_with("  … 3 more characters"), "{}", &text[text.len() - 30..]);
        assert_eq!(map.len(), LONG_LINE * 2 + 1);
        assert_eq!(displayed_bytes(&long), LONG_LINE * 2);
        assert_eq!(display_line(""), (String::new(), vec![0]));
        assert_eq!(cut_note(&long, displayed_bytes(&long)).as_deref(), Some("  … 3 more characters"));
        assert_eq!(cut_note_columns(&long), "  … 3 more characters".chars().count());
        assert_eq!((cut_note("short", 5), cut_note_columns("short"), cut_note_columns(&"x".repeat(LONG_LINE))), (None, 0, 0));
    }

    #[test]
    fn display_transforms_keep_byte_offsets_or_say_so() {
        assert_eq!(show_bidi("a\u{202E}b"), "a\u{FFFD}b");
        assert_eq!(show_bidi("a\u{202E}b").len(), "a\u{202E}b".len());
        assert_eq!(cap_marks(&format!("a{}", "\u{301}".repeat(31))).chars().count(), 1 + MAX_MARKS);
        assert!(hides_text('\u{7}') && hides_text('\u{2066}') && !hides_text('\u{200D}'));
    }
}
