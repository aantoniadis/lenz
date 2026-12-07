//! Splitting a cell or selection into statements: `sqlparser`'s tokenizer when it reads the text, a lexical scan when
//! it does not, so a dialect gap never blocks a statement. A statement's range covers its first to its last token,
//! without the `;` that ends it; comments and blank text between statements are not statements.
use std::ops::Range;

use sqlparser::dialect::SQLiteDialect;
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

/// The statements of `text`, in order.
pub fn statements(text: &str) -> Vec<Range<usize>> {
    tokens(text).unwrap_or_else(|| lexical(text))
}

/// Byte offset of a 1-based line and character column.
fn offset(text: &str, starts: &[usize], line: u64, column: u64) -> Option<usize> {
    let start = *starts.get(usize::try_from(line).ok()?.checked_sub(1)?)?;
    let skip = usize::try_from(column).ok()?.checked_sub(1)?;
    let rest = text.get(start..)?;
    Some(start + rest.char_indices().nth(skip).map_or(rest.len(), |(at, _)| at))
}

fn tokens(text: &str) -> Option<Vec<Range<usize>>> {
    let found = Tokenizer::new(&SQLiteDialect {}, text).tokenize_with_location().ok()?;
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let mut out = Vec::new();
    let mut current: Option<Range<usize>> = None;
    // A trigger body's `BEGIN … END` (and `CASE … END` inside it) holds semicolons that do not end the statement.
    let (mut first, mut trigger, mut depth) = (None::<Keyword>, false, 0usize);
    for token in found {
        let range = offset(text, &starts, token.span.start.line, token.span.start.column)?..offset(text, &starts, token.span.end.line, token.span.end.column)?;
        match &token.token {
            Token::Whitespace(Whitespace::Space | Whitespace::Newline | Whitespace::Tab | Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_)) => continue,
            Token::SemiColon if depth == 0 => {
                out.extend(current.take());
                (first, trigger) = (None, false);
                continue;
            }
            Token::Word(word) => {
                let keyword = word.keyword;
                if first.is_none() { first = Some(keyword); }
                if first == Some(Keyword::CREATE) && keyword == Keyword::TRIGGER { trigger = true; }
                if trigger && matches!(keyword, Keyword::BEGIN | Keyword::CASE) { depth += 1; }
                if trigger && keyword == Keyword::END { depth = depth.saturating_sub(1); }
            }
            Token::EOF => continue,
            _ => if first.is_none() { first = Some(Keyword::NoKeyword); },
        }
        current = Some(current.map_or(range.clone(), |c| c.start..range.end));
    }
    out.extend(current);
    Some(out)
}

/// Quotes and comments are skipped; every other `;` ends a statement.
fn lexical(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut code: Option<Range<usize>> = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let mut end = at + c.len_utf8();
        let close = match c {
            '\'' => Some('\''),
            '"' => Some('"'),
            '`' => Some('`'),
            '[' => Some(']'),
            '-' if chars.peek().is_some_and(|&(_, n)| n == '-') => {
                while chars.next_if(|&(_, n)| n != '\n').is_some() {}
                continue;
            }
            '/' if chars.peek().is_some_and(|&(_, n)| n == '*') => {
                chars.next();
                let mut star = false;
                for (_, n) in chars.by_ref() {
                    if star && n == '/' { break; }
                    star = n == '*';
                }
                continue;
            }
            ';' => {
                out.extend(code.take());
                continue;
            }
            c if c.is_whitespace() => continue,
            _ => None,
        };
        if let Some(close) = close {
            for (inner, n) in chars.by_ref() {
                end = inner + n.len_utf8();
                if n == close { break; }
            }
        }
        code = Some(code.map_or(at..end, |r| r.start..end));
    }
    out.extend(code);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(text: &str, ranges: Vec<Range<usize>>) -> Vec<&str> {
        ranges.into_iter().map(|r| &text[r]).collect()
    }

    #[test]
    fn statements_split_at_semicolons_outside_quotes_comments_and_trigger_bodies() {
        let text = "-- first\nselect 'a;b' as \"x;y\";\n\n/* c; */ select 2 -- tail;\n;  ;\nselect 3";
        assert_eq!(texts(text, statements(text)), ["select 'a;b' as \"x;y\"", "select 2", "select 3"]);
        let trigger = "create trigger t after insert on a begin insert into b values (1); select case when 1 then 2 end; end; select 4;";
        assert_eq!(texts(trigger, statements(trigger)), ["create trigger t after insert on a begin insert into b values (1); select case when 1 then 2 end; end", "select 4"]);
        assert!(statements("  -- only a comment\n").is_empty());
        let unicode = "select 'λ';select '𝄞'";
        assert_eq!(texts(unicode, statements(unicode)), ["select 'λ'", "select '𝄞'"]);
    }

    #[test]
    fn text_the_tokenizer_refuses_still_splits_lexically() {
        let text = "select 'unterminated; select 2";
        assert!(tokens(text).is_none(), "the tokenizer refuses an open quote");
        assert_eq!(texts(text, statements(text)), ["select 'unterminated; select 2"]);
        let text = "select [a;b] from t; select `c;d`; select 3 /* x; */";
        assert_eq!(texts(text, lexical(text)), ["select [a;b] from t", "select `c;d`", "select 3"]);
    }
}
