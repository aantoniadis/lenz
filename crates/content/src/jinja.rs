//! Jinja in another language's text: dbt models are SQL written with `{{ … }}`, `{% … %}` and `{# … #}`. Finds the tags,
//! splits their code into tokens, and masks them so that a SQL parser reads the same text without them, every byte
//! where it was. Nothing is ever evaluated.
use std::ops::Range;

/// The most tags read before the text is left as it is.
const MAX_TAGS: usize = 20_000;
/// The longest tag: an unclosed one is given up there, so a file of them is not read again for each.
const MAX_TAG: usize = 64 * 1024;
/// Openings that turned out to be none, after which the rest of the text is left alone.
const MAX_FAILED: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `{% … %}`.
    Statement,
    /// `{{ … }}`.
    Expression,
    /// `{# … #}`.
    Comment,
}

/// One tag: its whole range, and its code without the delimiters (and their whitespace control, `-` or `+`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub range: Range<usize>,
    pub code: Range<usize>,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind { Name, String, Number, Punctuation }

/// One token of a tag's code; a string's range holds its quotes (its closing one may be missing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token { pub range: Range<usize>, pub kind: TokenKind }

fn find(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let end = b.len().min(from.saturating_add(MAX_TAG));
    b.get(from..end)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

fn name_byte(c: u8) -> bool { c == b'_' || c.is_ascii_alphanumeric() || c >= 0x80 }

/// The end of the string opening at `at` (past its closing quote), or `None` when it is not closed.
fn string_end(b: &[u8], at: usize) -> Option<usize> {
    let quote = *b.get(at)?;
    let mut i = at + 1;
    while let Some(&c) = b.get(i) {
        match c {
            b'\\' => i += 2,
            c if c == quote => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

/// Where the delimiter closing the tag whose code starts at `from` is: strings and nested `{…}` are passed over. `None`:
/// not closed before another tag opens, so what is being typed does not swallow the tags after it.
fn close(b: &[u8], from: usize, kind: Kind) -> Option<usize> {
    if kind == Kind::Comment { return find(b, from, b"#}"); }
    let last = if kind == Kind::Statement { b'%' } else { b'}' };
    let end = b.len().min(from.saturating_add(MAX_TAG));
    let (mut i, mut depth) = (from, 0usize);
    while i < end {
        let next = b.get(i + 1).copied();
        match *b.get(i)? {
            b'\'' | b'"' => { i = string_end(b, i)?; continue; }
            c if c == last && next == Some(b'}') && depth == 0 => return Some(i),
            b'{' if matches!(next, Some(b'%' | b'#')) || (next == Some(b'{') && depth == 0) => return None,
            b'{' => depth += 1,
            b'}' => depth = depth.checked_sub(1)?,
            _ => {}
        }
        i += 1;
    }
    None
}

/// The tokens of `text` in `range`, positions in `text`.
pub fn tokens(text: &str, range: Range<usize>) -> Vec<Token> {
    let Some(b) = text.as_bytes().get(..range.end) else { return Vec::new() };
    let mut out = Vec::new();
    let mut i = range.start;
    while let Some(&c) = b.get(i) {
        let run = |from: usize, more: &dyn Fn(u8) -> bool| b.iter().skip(from).position(|&c| !more(c)).map_or(b.len(), |n| from + n);
        let (end, kind) = match c {
            c if c.is_ascii_whitespace() => { i += 1; continue; }
            b'\'' | b'"' => (string_end(b, i).unwrap_or(b.len()).min(b.len()), TokenKind::String),
            c if c.is_ascii_digit() => (run(i, &|c| name_byte(c) || c == b'.'), TokenKind::Number),
            c if name_byte(c) => (run(i, &name_byte), TokenKind::Name),
            _ => (i + 1, TokenKind::Punctuation),
        };
        out.push(Token { range: i..end, kind });
        i = end;
    }
    out
}

/// Whether a tag's code reads as Jinja. SQL has the same braces in its own text: a PostgreSQL array of arrays
/// (`'{{1,2}}'`), a pattern (`like '{%'`).
fn plausible(text: &str, code: Range<usize>, kind: Kind) -> bool {
    if kind == Kind::Comment { return true; }
    let tokens = tokens(text, code);
    let Some(first) = tokens.first() else { return kind == Kind::Expression }; // `{{ }}`, being typed
    if kind == Kind::Statement { return first.kind == TokenKind::Name; }
    if first.kind == TokenKind::Number { return false; }
    let mut depth = 0i32;
    for t in tokens.iter().filter(|t| t.kind == TokenKind::Punctuation) {
        match text.as_bytes().get(t.range.start) {
            Some(b'(' | b'[' | b'{') => depth += 1,
            Some(b')' | b']' | b'}') => depth -= 1,
            Some(b',') if depth == 0 => return false,
            _ => {}
        }
    }
    true
}

/// The Jinja tags in `text`, in order. What `{% raw %}` holds is text; an unclosed tag is none.
pub fn tags(text: &str) -> Vec<Tag> {
    let b = text.as_bytes();
    let mut out: Vec<Tag> = Vec::new();
    let (mut at, mut failed, mut raw) = (0, 0, false);
    while let Some(i) = b.iter().skip(at).position(|&c| c == b'{').map(|p| p + at) {
        let kind = match b.get(i + 1) {
            Some(b'{') => Kind::Expression,
            Some(b'%') => Kind::Statement,
            Some(b'#') => Kind::Comment,
            _ => { at = i + 1; continue; }
        };
        if raw && kind != Kind::Statement { at = i + 2; continue; }
        let open = i + 2 + usize::from(matches!(b.get(i + 2), Some(b'-' | b'+')));
        let tag = close(b, open, kind).map(|j| {
            let end = if j > open && matches!(b.get(j - 1), Some(b'-' | b'+')) { j - 1 } else { j };
            Tag { range: i..j + 2, code: open..end, kind }
        }).filter(|t| plausible(text, t.code.clone(), kind));
        let Some(tag) = tag else {
            failed += 1;
            if failed > MAX_FAILED { break; }
            at = i + 2;
            continue;
        };
        at = tag.range.end;
        let word = text.get(tag.code.clone()).unwrap_or_default().trim();
        if raw && word != "endraw" { continue; }
        raw = kind == Kind::Statement && word == "raw";
        out.push(tag);
        if out.len() > MAX_TAGS { return Vec::new(); }
    }
    out
}

/// Whether `text` holds a Jinja tag.
pub fn is_template(text: &str) -> bool { maybe(text) && !tags(text).is_empty() }

/// Cheaply, whether `text` could hold a tag.
pub fn maybe(text: &str) -> bool { ["{{", "{%", "{#"].iter().any(|open| text.contains(open)) }

/// The copy of SQL `text` a SQL parser reads: an expression is a name of underscores (its value stands for a table, a
/// column, part of a name), except dbt's `config(…)`, which writes nothing; statements and comments are blank. Every
/// byte keeps its offset, line breaks and characters outside ASCII stay.
pub fn mask_sql(text: &str, tags: &[Tag]) -> String {
    let mut out = text.as_bytes().to_vec();
    for tag in tags {
        let config = || tokens(text, tag.code.clone()).first().is_some_and(|t| text.get(t.range.clone()) == Some("config"));
        let with = if tag.kind == Kind::Expression && !config() { b'_' } else { b' ' };
        for c in out.get_mut(tag.range.clone()).into_iter().flatten() {
            if *c < 0x80 && !matches!(c, b'\n' | b'\r') { *c = with; }
        }
    }
    // Only ASCII bytes were replaced, by ASCII: the result is still UTF-8.
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// `text` as [`mask_sql`] has it, when it holds tags.
pub fn sql_masked(text: &str) -> Option<String> {
    if !maybe(text) { return None; }
    let tags = tags(text);
    (!tags.is_empty()).then(|| mask_sql(text, &tags))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn codes(text: &str) -> Vec<(Kind, &str)> { tags(text).iter().map(|t| (t.kind, text[t.code.clone()].trim())).collect() }

    #[test]
    fn tags_strings_nested_braces_and_whitespace_control() {
        assert_eq!(codes("{{ config(materialized='table') }}\nselect {{- cents('a') -}} {# note }} #} {%- if x %}1{% endif -%}"), [
            (Kind::Expression, "config(materialized='table')"), (Kind::Expression, "cents('a')"), (Kind::Comment, "note }}"),
            (Kind::Statement, "if x"), (Kind::Statement, "endif")]);
        assert_eq!(codes("{{ f({'a': {'b': 1}}) }}"), [(Kind::Expression, "f({'a': {'b': 1}})")]);
        assert_eq!(codes("{{ {'a': 1}['a'] }} {{ '}}' }}"), [(Kind::Expression, "{'a': 1}['a']"), (Kind::Expression, "'}}'")]);
        assert_eq!(codes("{% raw %}{{ no }}{% if %}{% endraw %}{{ yes }}"), [(Kind::Statement, "raw"), (Kind::Statement, "endraw"), (Kind::Expression, "yes")]);
    }

    #[test]
    fn sql_with_the_same_braces_is_not_jinja() {
        for sql in ["select '{{1,2},{3,4}}'::int[][]", "select '{{1,2}}'::int[]", "select '{{a,b}}'::text[]", "where x like '{%' or x like '%}'",
            "select '{\"a\":{\"b\":1}}'::jsonb", "select 1", "{{ open", "{% open", "{"] {
            assert!(!is_template(sql), "{sql}");
        }
    }

    #[test]
    fn an_unclosed_tag_leaves_the_next_ones() {
        assert_eq!(codes("select {{ re\nfrom {{ ref('a') }}"), [(Kind::Expression, "ref('a')")]);
        assert_eq!(codes("{{ }}"), [(Kind::Expression, "")]);
        // Many openings closed by nothing end quickly.
        assert!(tags(&"{{ ".repeat(200_000)).is_empty());
        assert!(tags(&"{{ a ' ".repeat(50_000)).len() < MAX_TAGS);
    }

    #[test]
    fn masking_keeps_offsets_lines_and_characters() {
        let text = "{{ config(a='é') }}\nselect {{ cents('x') }} as é\n{% if a %}\nfrom {{ ref('b') }}_x {# hm #}";
        let masked = sql_masked(text).unwrap();
        assert_eq!((masked.len(), masked.lines().count(), masked.encode_utf16().count()), (text.len(), text.lines().count(), text.encode_utf16().count()));
        let lines: Vec<&str> = masked.lines().collect();
        assert_eq!(lines[0].trim(), "é");
        assert_eq!(lines[1], format!("select {} as é", "_".repeat("{{ cents('x') }}".len())));
        assert_eq!(lines[2].trim(), "");
        assert!(lines[3].starts_with("from ____") && lines[3].trim_end().ends_with("_x"));
        assert_eq!(sql_masked("select 1"), None);
    }

    #[test]
    fn tokens_keep_their_places() {
        let text = "ref('a', v=2) ~ \"b";
        let found: Vec<_> = tokens(text, 0..text.len()).into_iter().map(|t| (&text[t.range], t.kind)).collect();
        use TokenKind::*;
        assert_eq!(found, [("ref", Name), ("(", Punctuation), ("'a'", String), (",", Punctuation), ("v", Name), ("=", Punctuation), ("2", Number), (")", Punctuation), ("~", Punctuation), ("\"b", String)]);
    }
}
