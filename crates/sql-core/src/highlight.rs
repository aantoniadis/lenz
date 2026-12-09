//! Highlighting for the text Lenz SQL shows in its dialogs (DDL, pending changes, a JSON value): byte ranges of the
//! text, each with its class, which both adapters colour from their theme's syntax colours. SQL is read by the
//! dialect's tokenizer; JSON by a small scanner that never fails (text that is not JSON is plain).
use std::ops::Range;

use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

use crate::connections::Kind;

/// Highlighted byte ranges of a text, each with its class.
pub type Spans = Vec<(Range<usize>, Class)>;

/// What a page's text is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lang {
    #[default]
    Plain,
    Sql,
    Json,
}

/// A span's class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Keyword,
    String,
    Number,
    Comment,
    /// A JSON object's key, or a quoted SQL name.
    Name,
    /// `true`, `false`, `null`.
    Constant,
}

/// The highlighted spans of `text` in `lang`, in order and not overlapping.
pub fn spans(text: &str, lang: Lang, kind: Kind) -> Vec<(Range<usize>, Class)> {
    match lang {
        Lang::Plain => Vec::new(),
        Lang::Sql => sql(text, kind),
        Lang::Json => json(text),
    }
}

fn sql(text: &str, kind: Kind) -> Vec<(Range<usize>, Class)> {
    let Ok(tokens) = Tokenizer::new(crate::split::dialect(kind), text).tokenize_with_location() else { return Vec::new() };
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let mut out = Vec::new();
    for t in &tokens {
        let class = match &t.token {
            Token::Word(w) if w.quote_style.is_some() => Class::Name,
            Token::Word(w) if matches!(w.value.to_ascii_uppercase().as_str(), "TRUE" | "FALSE" | "NULL") => Class::Constant,
            Token::Word(w) if w.keyword != sqlparser::keywords::Keyword::NoKeyword && w.value.chars().all(|c| c.is_ascii_alphabetic() || c == '_')
                && crate::format::is_sql_word(&w.value) => Class::Keyword,
            Token::Number(..) => Class::Number,
            Token::SingleQuotedString(_) | Token::DoubleQuotedString(_) | Token::NationalStringLiteral(_) | Token::EscapedStringLiteral(_)
                | Token::DollarQuotedString(_) | Token::HexStringLiteral(_) => Class::String,
            Token::Whitespace(Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_)) => Class::Comment,
            _ => continue,
        };
        let at = |line: u64, column: u64| crate::split::offset(text, &starts, line, column);
        if let (Some(a), Some(b)) = (at(t.span.start.line, t.span.start.column), at(t.span.end.line, t.span.end.column)) && a < b {
            out.push((a..b, class));
        }
    }
    out
}

fn json(text: &str) -> Vec<(Range<usize>, Class)> {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => {
                let start = at;
                at += 1;
                while at < bytes.len() && bytes[at] != b'"' { at += if bytes[at] == b'\\' { 2 } else { 1 }; }
                at = (at + 1).min(bytes.len());
                // A string followed by a colon is a key.
                let next = bytes[at..].iter().find(|b| !b.is_ascii_whitespace());
                out.push((start..at, if next == Some(&b':') { Class::Name } else { Class::String }));
            }
            b'-' | b'0'..=b'9' => {
                let start = at;
                while at < bytes.len() && matches!(bytes[at], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') { at += 1; }
                out.push((start..at, Class::Number));
            }
            b't' | b'f' | b'n' => {
                let word = ["true", "false", "null"].into_iter().find(|w| bytes[at..].starts_with(w.as_bytes()));
                match word {
                    Some(w) => { out.push((at..at + w.len(), Class::Constant)); at += w.len(); }
                    None => at += 1,
                }
            }
            _ => at += 1,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sql_and_json_spans_name_their_parts() {
        let text = "CREATE TABLE \"o\" (id integer DEFAULT 3, note text DEFAULT 'x') -- done";
        let found = spans(text, Lang::Sql, Kind::Postgresql);
        let of = |class| found.iter().filter(|(_, c)| *c == class).map(|(r, _)| &text[r.clone()]).collect::<Vec<_>>();
        assert_eq!(of(Class::Keyword), ["CREATE", "TABLE", "DEFAULT", "DEFAULT"], "names such as `id` and `note` stay plain");
        assert_eq!((of(Class::Name), of(Class::Number), of(Class::String), of(Class::Comment)), (vec!["\"o\""], vec!["3"], vec!["'x'"], vec!["-- done"]));
        let text = "{\n  \"a\": [1, -2.5e3, true, null],\n  \"b\": \"say \\\"hi\\\"\"\n}";
        let found = spans(text, Lang::Json, Kind::Sqlite);
        let shown: Vec<(&str, Class)> = found.iter().map(|(r, c)| (&text[r.clone()], *c)).collect();
        assert_eq!(shown, [("\"a\"", Class::Name), ("1", Class::Number), ("-2.5e3", Class::Number), ("true", Class::Constant), ("null", Class::Constant),
            ("\"b\"", Class::Name), ("\"say \\\"hi\\\"\"", Class::String)]);
        assert!(spans("not json {", Lang::Json, Kind::Sqlite).is_empty());
    }
}
