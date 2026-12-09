//! What Run Statement can run at the caret when nothing is selected: the statement there, and each query nested in it
//! that holds the caret, a common table expression's body or a subquery in parentheses, as IntelliJ's database
//! console offers. The adapters list them when there is more than one; the statement itself comes first.
use std::ops::Range;

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::connections::Kind;
use crate::split::{dialect, offset};

/// One thing to run: its byte range in the file and how the chooser names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub range: Range<usize>,
    pub kind: TargetKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TargetKind {
    /// The whole statement at the caret (a `WITH` statement's common table expressions with its query).
    Statement,
    /// The body of the common table expression of this name.
    Cte(String),
    /// A query in parentheses.
    Subquery,
}

impl Target {
    /// The chooser's row: what it is, then its text on one line, cut to `width` characters.
    pub fn label(&self, text: &str, width: usize) -> String {
        let sql: Vec<&str> = text.get(self.range.clone()).unwrap_or_default().split_whitespace().collect();
        let sql = sql.join(" ");
        let head = match &self.kind {
            TargetKind::Statement => "Statement".to_owned(),
            TargetKind::Cte(name) => format!("CTE {name}"),
            TargetKind::Subquery => "Subquery".to_owned(),
        };
        let short: String = sql.chars().take(width).collect();
        let more = if sql.chars().count() > width { "…" } else { "" };
        format!("{head}: {short}{more}")
    }
}

/// The statement at `statement` in `text` and the queries nested in it that hold `caret`, outermost first. Nested
/// queries are those in parentheses that start with `SELECT`, `WITH`, `VALUES` or `TABLE`; a common table
/// expression's is named after it. Text the tokenizer refuses offers the statement alone.
pub fn targets(text: &str, statement: Range<usize>, caret: usize, kind: Kind) -> Vec<Target> {
    let whole = Target { range: statement.clone(), kind: TargetKind::Statement };
    let Some(part) = text.get(statement.clone()) else { return vec![whole] };
    let Ok(found) = Tokenizer::new(dialect(kind), part).tokenize_with_location() else { return vec![whole] };
    let starts: Vec<usize> = std::iter::once(0).chain(part.match_indices('\n').map(|(at, _)| at + 1)).collect();
    // The tokens that matter, with their ranges in `part`.
    let mut tokens: Vec<(Token, Range<usize>)> = Vec::new();
    for t in found {
        if matches!(t.token, Token::Whitespace(_) | Token::EOF) { continue; }
        let (Some(a), Some(b)) = (offset(part, &starts, t.span.start.line, t.span.start.column), offset(part, &starts, t.span.end.line, t.span.end.column)) else {
            return vec![whole];
        };
        tokens.push((t.token, a..b));
    }
    let caret = caret.saturating_sub(statement.start);
    let mut out = vec![whole];
    // Open parentheses: their token index.
    let mut open: Vec<usize> = Vec::new();
    for (i, (token, range)) in tokens.iter().enumerate() {
        match token {
            Token::LParen => open.push(i),
            Token::RParen => {
                let Some(start) = open.pop() else { continue };
                let (inner_start, inner_end) = (tokens[start].1.end, range.start);
                // The caret anywhere from the opening to the closing parenthesis.
                if !(tokens[start].1.start..=range.end).contains(&caret) || start + 1 >= i { continue; }
                let first = &tokens[start + 1].0;
                let query = matches!(first, Token::Word(w) if matches!(w.keyword, Keyword::SELECT | Keyword::WITH | Keyword::VALUES | Keyword::TABLE));
                if !query { continue; }
                let body = tokens[start + 1].1.start..tokens[i - 1].1.end;
                debug_assert!(inner_start <= body.start && body.end <= inner_end);
                let kind = cte_name(&tokens, start).map_or(TargetKind::Subquery, TargetKind::Cte);
                out.push(Target { range: body.start + statement.start..body.end + statement.start, kind });
            }
            _ => {}
        }
    }
    // Parentheses close inner first: the nested queries were found innermost first.
    out[1..].reverse();
    out.dedup_by(|a, b| a.range == b.range);
    out
}

/// The common table expression whose body opens at token `paren`: `name AS (`, `name AS [NOT] MATERIALIZED (` or
/// `name (columns) AS (`, after `WITH` or a comma.
fn cte_name(tokens: &[(Token, Range<usize>)], paren: usize) -> Option<String> {
    let mut i = paren.checked_sub(1)?;
    while let Token::Word(w) = &tokens[i].0 && matches!(w.keyword, Keyword::MATERIALIZED | Keyword::NOT) { i = i.checked_sub(1)?; }
    let Token::Word(w) = &tokens[i].0 else { return None };
    if w.keyword != Keyword::AS { return None; }
    i = i.checked_sub(1)?;
    // A column list: skip back over it.
    if tokens[i].0 == Token::RParen {
        let mut depth = 0usize;
        loop {
            match tokens[i].0 {
                Token::RParen => depth += 1,
                Token::LParen => { depth -= 1; if depth == 0 { break; } }
                _ => {}
            }
            i = i.checked_sub(1)?;
        }
        i = i.checked_sub(1)?;
    }
    let Token::Word(name) = &tokens[i].0 else { return None };
    let before = &tokens[i.checked_sub(1)?].0;
    let after_with = matches!(before, Token::Word(w) if matches!(w.keyword, Keyword::WITH | Keyword::RECURSIVE)) || *before == Token::Comma;
    after_with.then(|| name.value.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, caret_at: &str) -> Vec<(String, TargetKind)> {
        let caret = text.find(caret_at).expect("caret marker");
        targets(text, 0..text.len(), caret, Kind::Postgresql).into_iter().map(|t| (text[t.range].to_owned(), t.kind)).collect()
    }

    #[test]
    fn a_plain_statement_offers_itself_alone() {
        assert_eq!(run("select a from t where b = (1 + 2)", "b ="), [("select a from t where b = (1 + 2)".to_owned(), TargetKind::Statement)]);
    }

    #[test]
    fn a_cte_body_and_subqueries_at_the_caret_are_offered_outermost_first() {
        let sql = "with recent as (select * from orders where day > (select min(day) from cal)), big (n) as materialized (select 1)\nselect * from recent where id in (select id from vip)";
        let s = |t: &str| t.to_owned();
        assert_eq!(run(sql, "min(day)"), [
            (s(sql), TargetKind::Statement),
            (s("select * from orders where day > (select min(day) from cal)"), TargetKind::Cte("recent".into())),
            (s("select min(day) from cal"), TargetKind::Subquery),
        ]);
        assert_eq!(run(sql, "select 1"), [(s(sql), TargetKind::Statement), (s("select 1"), TargetKind::Cte("big".into()))]);
        assert_eq!(run(sql, "id from vip"), [(s(sql), TargetKind::Statement), (s("select id from vip"), TargetKind::Subquery)]);
        // In the main query, outside any parentheses: the statement alone.
        assert_eq!(run(sql, "* from recent"), [(s(sql), TargetKind::Statement)]);
    }

    #[test]
    fn labels_name_the_kind_and_shorten_the_text() {
        let sql = "with a as (select   1\n as x) select * from a";
        let t = targets(sql, 0..sql.len(), 12, Kind::Sqlite);
        assert_eq!(t[1].label(sql, 40), "CTE a: select 1 as x");
        assert_eq!(t[0].label(sql, 10), "Statement: with a as …");
    }

    #[test]
    fn text_the_tokenizer_refuses_offers_the_statement() {
        let sql = "select (select 'open";
        assert_eq!(targets(sql, 0..sql.len(), 9, Kind::Sqlite), [Target { range: 0..sql.len(), kind: TargetKind::Statement }]);
    }
}
