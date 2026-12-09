//! Format SQL: each clause on a line of its own, a SELECT's columns one a line, AND and OR in a condition on their own
//! lines, a subquery indented inside its parentheses, and SQL's words in capitals. It works on the dialect's tokens,
//! so strings, quoted names and comments keep their text exactly; names are never changed.
use sqlparser::tokenizer::{Token, Tokenizer, Whitespace};

use crate::connections::Kind;

/// Words written in capitals: SQL's own, not names that happen to be keywords (`name`, `value`, `date`).
const WORDS: &[&str] = &["SELECT", "FROM", "WHERE", "AND", "OR", "NOT", "IN", "IS", "NULL", "AS", "ON", "JOIN", "LEFT", "RIGHT", "INNER", "OUTER", "FULL",
    "CROSS", "NATURAL", "GROUP", "BY", "ORDER", "HAVING", "LIMIT", "OFFSET", "UNION", "ALL", "DISTINCT", "INSERT", "INTO", "VALUES", "UPDATE", "SET",
    "DELETE", "CREATE", "TABLE", "VIEW", "INDEX", "DROP", "ALTER", "ADD", "WITH", "CASE", "WHEN", "THEN", "ELSE", "END", "ASC", "DESC", "BETWEEN",
    "LIKE", "ILIKE", "EXISTS", "PRIMARY", "KEY", "FOREIGN", "REFERENCES", "DEFAULT", "RETURNING", "USING", "INTERSECT", "EXCEPT", "OVER", "PARTITION",
    "WINDOW", "CAST", "TRUE", "FALSE", "NULLS", "FIRST", "LAST", "FILTER", "RECURSIVE", "LATERAL", "CONSTRAINT", "UNIQUE", "CHECK", "EXPLAIN",
    "ANALYZE", "IF", "REPLACE", "CONFLICT", "DO", "NOTHING", "FETCH", "NEXT", "ROWS", "ONLY", "ANY", "SOME", "ESCAPE", "COLLATE", "TEMPORARY", "TEMP"];

/// Whether `word` is one of SQL's own words that Format writes in capitals (and the highlighter colours).
pub fn is_sql_word(word: &str) -> bool { WORDS.contains(&word.to_ascii_uppercase().as_str()) }

/// Words that start a clause of their own line.
const CLAUSES: &[&str] = &["SELECT", "FROM", "WHERE", "GROUP", "ORDER", "HAVING", "LIMIT", "OFFSET", "UNION", "INTERSECT", "EXCEPT", "VALUES", "SET",
    "RETURNING", "WINDOW", "LEFT", "RIGHT", "INNER", "FULL", "CROSS", "NATURAL", "JOIN", "FETCH"];

/// Words a join's own `JOIN` follows on its line.
const JOIN_WORDS: &[&str] = &["LEFT", "RIGHT", "INNER", "FULL", "CROSS", "NATURAL", "OUTER"];

/// The parentheses being written: a subquery's are indented.
struct Level { subquery: bool, indent: usize, clause: String }

/// `sql` formatted, or `None` when it does not tokenize.
pub fn format(sql: &str, kind: Kind) -> Option<String> {
    let tokens = Tokenizer::new(crate::split::dialect(kind), sql).tokenize_with_location().ok()?;
    let starts: Vec<usize> = std::iter::once(0).chain(sql.match_indices('\n').map(|(at, _)| at + 1)).collect();
    let text = |t: &sqlparser::tokenizer::TokenWithSpan| {
        let a = crate::split::offset(sql, &starts, t.span.start.line, t.span.start.column)?;
        let b = crate::split::offset(sql, &starts, t.span.end.line, t.span.end.column)?;
        sql.get(a..b).map(str::to_owned)
    };
    // Spaces go; comments stay, a line comment ending its line.
    let mut items: Vec<(Token, String)> = Vec::new();
    for t in &tokens {
        match &t.token {
            Token::Whitespace(Whitespace::SingleLineComment { .. }) | Token::Whitespace(Whitespace::MultiLineComment(_)) => items.push((t.token.clone(), text(t)?.trim_end().to_owned())),
            Token::Whitespace(_) | Token::EOF => {}
            _ => items.push((t.token.clone(), text(t)?)),
        }
    }
    let mut out = String::new();
    let mut levels = vec![Level { subquery: true, indent: 0, clause: String::new() }];
    let mut between = false;
    let mut previous: Option<(Token, String)> = None;
    let newline = |out: &mut String, indent: usize| {
        let trimmed = out.trim_end_matches(' ').len();
        out.truncate(trimmed);
        if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
        if !out.is_empty() { out.push_str(&" ".repeat(indent)); }
    };
    for i in 0..items.len() {
        let (token, raw) = &items[i];
        let word = match token { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None };
        let shown = match &word { Some(w) if WORDS.contains(&w.as_str()) => w.clone(), _ => raw.clone() };
        let level = levels.last().map_or((true, 0), |l| (l.subquery, l.indent));
        let (query, indent) = level;
        let prev_word = previous.as_ref().and_then(|(t, _)| match t { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None });
        // Where this token starts.
        let mut broke = false;
        if query && let Some(w) = &word && CLAUSES.contains(&w.as_str()) {
            let joined = w == "JOIN" && prev_word.as_deref().is_some_and(|p| JOIN_WORDS.contains(&p));
            let after_set_op = w == "SELECT" && prev_word.as_deref().is_some_and(|p| matches!(p, "UNION" | "ALL" | "INTERSECT" | "EXCEPT" | "DISTINCT"));
            // `INSERT … VALUES`, `ON CONFLICT DO UPDATE SET`: SET and VALUES break; `IS DISTINCT FROM` does not.
            let distinct_from = w == "FROM" && prev_word.as_deref() == Some("DISTINCT");
            if !joined && !distinct_from && !(w == "SELECT" && out.is_empty()) {
                newline(&mut out, indent);
                broke = true;
                if after_set_op { /* already on its own line */ }
            }
            if !joined && !distinct_from && let Some(l) = levels.last_mut() { l.clause = w.clone(); }
            between = false;
        }
        let clause = levels.last().map_or(String::new(), |l| l.clause.clone());
        if query && matches!(word.as_deref(), Some("AND" | "OR")) && matches!(clause.as_str(), "WHERE" | "HAVING" | "ON" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "FULL")
            && !(between && word.as_deref() == Some("AND")) {
            newline(&mut out, indent + 2);
            broke = true;
        }
        if word.as_deref() == Some("BETWEEN") { between = true; }
        if word.as_deref() == Some("AND") { between = false; }
        if query && matches!(word.as_deref(), Some("ON")) && matches!(clause.as_str(), "JOIN" | "LEFT" | "RIGHT" | "INNER" | "FULL")
            && let Some(l) = levels.last_mut() { l.clause = "ON".into(); }
        match token {
            Token::LParen => {
                let next = items.get(i + 1).and_then(|(t, _)| match t { Token::Word(w) => Some(w.value.to_ascii_uppercase()), _ => None });
                let subquery = matches!(next.as_deref(), Some("SELECT" | "WITH"));
                // A table's column list after INSERT INTO or CREATE TABLE keeps a space, as a keyword's does.
                let named = i >= 2 && matches!(&items[i - 2].0, Token::Word(w) if w.quote_style.is_none()
                    && matches!(w.value.to_ascii_uppercase().as_str(), "INTO" | "TABLE" | "EXISTS" | "VIEW" | "INDEX" | "ON"));
                if named || needs_space(previous.as_ref(), token) { out.push(' '); }
                out.push('(');
                levels.push(Level { subquery, indent: if subquery { indent + 4 } else { indent }, clause: String::new() });
                if subquery { newline(&mut out, indent + 4); }
            }
            Token::RParen => {
                let closed = if levels.len() > 1 { levels.pop() } else { None };
                if closed.is_some_and(|l| l.subquery) { newline(&mut out, levels.last().map_or(0, |l| l.indent)); }
                out.push(')');
            }
            Token::Comma => {
                out.push(',');
                if query && clause == "SELECT" { newline(&mut out, indent + 4); broke = true; }
            }
            Token::SemiColon => {
                out.push(';');
                levels.truncate(1);
                if let Some(l) = levels.last_mut() { l.clause.clear(); }
                if i + 1 < items.len() { out.push_str("\n\n"); }
            }
            Token::Whitespace(Whitespace::SingleLineComment { .. }) => {
                if !out.is_empty() && !out.ends_with(['\n', ' ']) { out.push(' '); }
                out.push_str(&shown);
                newline(&mut out, indent);
                broke = true;
            }
            _ => {
                let fresh = broke || out.is_empty() || out.ends_with([' ', '\n', '(']);
                if !fresh && needs_space(previous.as_ref(), token) { out.push(' '); }
                out.push_str(&shown);
            }
        }
        let _ = broke;
        previous = Some((token.clone(), shown));
    }
    Some(out.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim().to_owned() + if sql.ends_with('\n') { "\n" } else { "" })
}

/// Whether a space goes between `previous` and `token`.
fn needs_space(previous: Option<&(Token, String)>, token: &Token) -> bool {
    let Some((prev, prev_text)) = previous else { return false };
    // `:name` and `@name` are placeholders: nothing between.
    if matches!(prev, Token::LParen | Token::Period | Token::DoubleColon | Token::Colon | Token::AtSign) { return false; }
    if matches!(token, Token::Comma | Token::RParen | Token::Period | Token::DoubleColon | Token::SemiColon | Token::LBracket | Token::RBracket) { return false; }
    if matches!(prev, Token::LBracket) { return false; }
    if *token == Token::LParen {
        // A function call's parentheses follow its name; a keyword's (IN, VALUES, AS) have a space.
        return match prev {
            Token::Word(w) if w.quote_style.is_none() => WORDS.contains(&prev_text.to_ascii_uppercase().as_str()),
            Token::Word(_) => false,
            _ => true,
        };
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clauses_columns_and_conditions_get_their_lines() {
        let sql = "select a, count(*) as n, 'it''s -- not' from t left join u on u.id = t.u and u.x between 1 and 2 where a in (1, 2) or b::int > 3 group by a order by n desc limit 5";
        assert_eq!(format(sql, Kind::Postgresql).unwrap(), "SELECT a,\n    count(*) AS n,\n    'it''s -- not'\nFROM t\nLEFT JOIN u ON u.id = t.u\n  AND u.x BETWEEN 1 AND 2\nWHERE a IN (1, 2)\n  OR b::int > 3\nGROUP BY a\nORDER BY n DESC\nLIMIT 5");
    }

    #[test]
    fn subqueries_indent_and_comments_and_names_stay() {
        let sql = "select name, \"Value\" from (select * from t -- inner\n where x = 1) s; select 2;\n";
        assert_eq!(format(sql, Kind::Sqlite).unwrap(), "SELECT name,\n    \"Value\"\nFROM (\n    SELECT *\n    FROM t -- inner\n    WHERE x = 1\n) s;\n\nSELECT 2;\n");
    }

    #[test]
    fn writes_keep_their_values_together() {
        assert_eq!(format("insert into t (a, b) values (1, 'x') returning a", Kind::Sqlite).unwrap(), "INSERT INTO t (a, b)\nVALUES (1, 'x')\nRETURNING a");
        assert_eq!(format("update t set a = 1, b = 2 where id = :id", Kind::Duckdb).unwrap(), "UPDATE t\nSET a = 1, b = 2\nWHERE id = :id");
    }
}
