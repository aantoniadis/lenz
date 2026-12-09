//! Bind parameters: the placeholders a statement holds (`?`, `?1`, `$1`, `$name`, `:name`, `@name`) found by the
//! dialect's tokenizer, so none in a string, comment or dollar-quoted body counts, and the statement with the values
//! typed for them put in its text. A value is typed as SQL (`42`, `'text'`, `NULL`), as DBeaver takes it, so it works
//! the same on every database; the statement sent is the one shown in its result tab and history.
use std::ops::Range;

use sqlparser::tokenizer::{Token, Tokenizer};

use crate::connections::Kind;

/// A placeholder in a statement: its bytes and its name (`?` placeholders are numbered `?1`, `?2`, … by position).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    pub range: Range<usize>,
    pub name: String,
}

/// The placeholders of `sql`, in order. PostgreSQL's `?` is its JSON operator, not a placeholder; an array slice's
/// `[a:b]` is not a name.
pub fn placeholders(sql: &str, kind: Kind) -> Vec<Placeholder> {
    let Ok(tokens) = Tokenizer::new(crate::split::dialect(kind), sql).tokenize_with_location() else { return Vec::new() };
    let starts: Vec<usize> = std::iter::once(0).chain(sql.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let at = |t: &sqlparser::tokenizer::TokenWithSpan| crate::split::offset(sql, &starts, t.span.start.line, t.span.start.column);
    let end = |t: &sqlparser::tokenizer::TokenWithSpan| crate::split::offset(sql, &starts, t.span.end.line, t.span.end.column);
    let (mut out, mut unnamed, mut brackets) = (Vec::new(), 0, 0usize);
    let mut i = 0;
    while i < tokens.len() {
        let t = &tokens[i];
        match &t.token {
            Token::LBracket => brackets += 1,
            Token::RBracket => brackets = brackets.saturating_sub(1),
            Token::Placeholder(p) if p == "$$" => {}
            Token::Placeholder(p) if p == "?" => {
                unnamed += 1;
                if let (Some(a), Some(b)) = (at(t), end(t)) { out.push(Placeholder { range: a..b, name: format!("?{unnamed}") }); }
            }
            Token::Placeholder(p) => if let (Some(a), Some(b)) = (at(t), end(t)) { out.push(Placeholder { range: a..b, name: p.clone() }); },
            // `:name` and `@name` with nothing between: a name. `::` is its own token.
            Token::Colon | Token::AtSign if brackets == 0 => {
                if let Some(next) = tokens.get(i + 1) && let Token::Word(w) = &next.token && w.quote_style.is_none()
                    && let (Some(a), Some(b), Some(joined)) = (at(t), end(next), end(t)) && at(next) == Some(joined) {
                    let sigil = if t.token == Token::Colon { ':' } else { '@' };
                    out.push(Placeholder { range: a..b, name: format!("{sigil}{}", w.value) });
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Each placeholder name once, in the order they first appear.
pub fn names(found: &[Placeholder]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for p in found { if !names.contains(&p.name) { names.push(p.name.clone()); } }
    names
}

/// `sql` with each placeholder replaced by its value's text; a placeholder without one stays.
pub fn substitute(sql: &str, found: &[Placeholder], value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut at = 0;
    for p in found {
        let Some(v) = value(&p.name) else { continue };
        out.push_str(sql.get(at..p.range.start).unwrap_or_default());
        out.push_str(&v);
        at = p.range.end;
    }
    out.push_str(sql.get(at..).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_found_outside_strings_and_casts() {
        let sql = "select ?, $1, :name, @at, a::int, '$2 :no', x[1:n] from t where c = :name -- :not";
        let found = placeholders(sql, Kind::Sqlite);
        assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["?1", "$1", ":name", "@at", ":name"]);
        assert_eq!(&sql[found[2].range.clone()], ":name");
        assert_eq!(names(&found), ["?1", "$1", ":name", "@at"]);
        let pg = placeholders("select data ? 'k', $1, $$ $2 $$ from t where id = :id", Kind::Postgresql);
        assert_eq!(pg.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["$1", ":id"], "PostgreSQL's ? is an operator; a dollar-quoted body is text");
        assert_eq!(placeholders("select 1", Kind::Duckdb), []);
    }

    #[test]
    fn values_are_put_in_as_typed() {
        let sql = "select * from t where a = :a and b = ? and c = :a";
        let found = placeholders(sql, Kind::Sqlite);
        let out = substitute(sql, &found, |name| match name { ":a" => Some("'x'".into()), "?1" => Some("42".into()), _ => None });
        assert_eq!(out, "select * from t where a = 'x' and b = 42 and c = 'x'");
    }
}
