//! DuckDB's `EXPLAIN (FORMAT JSON)`, with or without `ANALYZE`. A step's time is its own, over all threads, and no
//! step says the alias of its table; what a scan hands on names the columns the statement needs and no others.
use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use sqlparser::dialect::DuckDbDialect;
use sqlparser::tokenizer::{Token, Tokenizer};

use super::postgres::bare;
use super::sources::{Words, of_null, parts_of, value};
use super::{Evidence, STEPS, Shows, Step, StepKind, Steps, Table, Way};

pub fn steps(answer: &str) -> Option<Steps> {
    let document: Value = serde_json::from_str(answer).ok()?;
    let mut top = match document.get("operator") { Some(o) => o.get(0)?, None => document.get(0)? };
    // What carries out the EXPLAIN itself.
    while matches!(operator(top), "RESULT_COLLECTOR" | "EXPLAIN_ANALYZE" | "EXPLAIN") { top = top.get("children")?.get(0)?; }
    if operator(top).is_empty() { return None; }
    let mut r = Reader { steps: Vec::new(), evidence: Vec::new(), ctes: BTreeMap::new(), cut: false };
    r.names(top);
    r.node(top, None, false);
    r.whole_times();
    Some((r.steps, r.evidence, document.pointer("/query/total_time").and_then(Value::as_f64).map(|t| t * 1000.0), r.cut))
}

struct Reader { steps: Vec<Step>, evidence: Vec<Evidence>, ctes: BTreeMap<String, String>, cut: bool }

fn text<'a>(n: &'a Value, key: &str) -> &'a str { n.get(key).and_then(Value::as_str).unwrap_or_default().trim() }
/// What a step is. DuckDB 2.0.0 gives a measured step no name but a type, one for every kind of scan; 2.0.1 gives both.
fn operator(n: &Value) -> &str {
    match (text(n, "name"), text(n, "type")) {
        ("", "TABLE_SCAN") => said(n, "Function").first().copied().unwrap_or("SEQ_SCAN"),
        ("", of) => of,
        (name, _) => name,
    }
}
fn number(n: &Value, key: &str) -> Option<f64> { n.get(key).and_then(Value::as_f64) }
fn children(n: &Value) -> &[Value] { n.get("children").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() }
/// What a step says under `key`: one text or a list of them.
fn said<'a>(n: &'a Value, key: &str) -> Vec<&'a str> {
    match n.get("extra_info").and_then(|e| e.get(key)) {
        Some(Value::String(s)) if s.is_empty() => Vec::new(),
        Some(Value::String(s)) => vec![s.as_str()],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    }
}
fn all(n: &Value, key: &str) -> String { said(n, key).iter().map(|s| bare(s)).collect::<Vec<_>>().join(" AND ") }

/// Its own, that no statement names.
fn internal(cte: &str) -> bool { cte.starts_with("__") }

impl Reader {
    fn names(&mut self, n: &Value) {
        if operator(n).ends_with("CTE") && let (Some(at), Some(name)) = (said(n, "Table Index").first(), said(n, "CTE Name").first()) { self.ctes.insert((*at).to_owned(), (*name).to_owned()); }
        for c in children(n) { self.names(c); }
    }

    fn node(&mut self, n: &Value, parent: Option<usize>, body: bool) {
        if self.steps.len() >= STEPS { self.cut = true; return; }
        let name = operator(n).to_owned();
        let kind = match name.as_str() {
            "PROJECTION" | "FILTER" | "CTE" | "UNION" | "RECURSIVE_CTE" | "EMPTY_RESULT" | "DUMMY_SCAN" | "COLUMN_DATA_SCAN" | "DELIM_SCAN" => StepKind::Other,
            "CTE_SCAN" | "REC_CTE_SCAN" | "RECURSIVE_CTE_SCAN" => StepKind::Read,
            "ORDER_BY" | "TOP_N" => StepKind::Sort,
            "UNNEST" => StepKind::Other,
            "INSERT" | "BATCH_INSERT" | "UPDATE" | "DELETE" | "MERGE_INTO" | "CREATE_TABLE_AS" | "BATCH_CREATE_TABLE_AS" => StepKind::Write,
            n if n.contains("JOIN") || n == "CROSS_PRODUCT" => StepKind::Join,
            n if n.contains("GROUP_BY") || n.contains("AGGREGATE") => StepKind::Group,
            n if n.contains("WINDOW") => StepKind::Window,
            n if n.contains("LIMIT") => StepKind::Limit,
            n if n.contains("SCAN") || n.starts_with("READ_") => StepKind::Read,
            _ => StepKind::Other,
        };
        let mut s = Step::new(kind, name.clone(), parent);
        let mut evidence = Evidence::default();
        s.aside = body;
        s.quiet = matches!(name.as_str(), "PROJECTION" | "CTE") || kind == StepKind::Read && name.contains("CTE") && self.cte(n).is_none_or(|c| internal(&c));
        if let Some(table) = said(n, "Table").first() {
            let mut parts = names(table);
            let name = parts.pop().unwrap_or_default();
            s.table = Some(Table { schema: parts.pop(), name, alias: None });
        } else if kind == StepKind::Read && let Some(cte) = self.cte(n) {
            evidence.cte = Some(cte.to_lowercase());
            s.table = Some(Table { schema: None, name: cte, alias: None });
        } else if kind == StepKind::Read { s.detail = said(n, "Function").join(" "); }
        if s.table.is_some() && evidence.cte.is_none() {
            s.way = match said(n, "Type").first() { Some(t) if t.contains("Index") => Way::Index(String::new()), _ => Way::Whole };
            let columns = said(n, "Projections");
            if !columns.iter().any(|c| c.contains(['(', '#'])) { evidence.shows = Shows::Needed; }
            evidence.shown = Some(columns.iter().filter(|c| **c != "rowid").flat_map(|c| names(c).into_iter().take(1)).map(|c| c.to_lowercase()).collect());
            (evidence.words, evidence.bounds) = words(&said(n, "Filters").join(" AND "));
        }
        match kind {
            StepKind::Read if s.table.is_some() => s.detail = all(n, "Filters"),
            StepKind::Join => s.detail = all(n, "Conditions"),
            StepKind::Group => s.detail = said(n, "Groups").iter().filter(|g| !g.starts_with('#')).copied().collect::<Vec<_>>().join(", "),
            StepKind::Sort => s.detail = said(n, "Order By").join(", "),
            StepKind::Other if name == "FILTER" => s.detail = all(n, "Expression"),
            _ => {}
        }
        s.expected = said(n, "Estimated Cardinality").first().and_then(|t| t.trim_start_matches('~').parse().ok());
        s.rows = number(n, "intermediate_rows");
        s.own = number(n, "timing").map(|t| t * 1000.0);
        s.read = if kind == StepKind::Read { number(n, "rows_scanned").filter(|r| *r > 0.0).or(s.rows) } else { None };
        self.steps.push(s);
        self.evidence.push(evidence);
        let me = self.steps.len() - 1;
        for (i, c) in children(n).iter().enumerate() {
            // The first under a CTE is its body, carried out apart from what reads it.
            let body = name == "CTE" && i == 0;
            let of = said(n, "CTE Name").first().copied().filter(|c| !internal(c));
            if let (true, Some(cte)) = (body, of) {
                let mut s = Step::new(StepKind::Cte, "CTE", Some(me));
                (s.detail, s.aside, s.rows, s.expected) = (cte.to_owned(), true, number(c, "intermediate_rows"), said(c, "Estimated Cardinality").first().and_then(|t| t.trim_start_matches('~').parse().ok()));
                s.own = number(c, "timing").map(|_| 0.0);
                self.steps.push(s);
                self.evidence.push(Evidence::default());
                let cte = self.steps.len() - 1;
                self.node(c, Some(cte), false);
            } else { self.node(c, Some(me), body); }
        }
        // A FILTER right above a scan holds what the scan did not take.
        if name == "FILTER" {
            let mut at = me + 1;
            while self.steps.get(at).is_some_and(|s| s.name == "PROJECTION") { at += 1; }
            if self.steps.get(at).is_some_and(|s| s.kind == StepKind::Read) && let Some(e) = self.evidence.get_mut(at) {
                let (more, bounds) = words(&said(n, "Expression").join(" AND "));
                e.words.columns.extend(more.columns);
                e.words.values.extend(more.values);
                e.bounds.columns.extend(bounds.columns);
                e.bounds.values.extend(bounds.values);
            }
        }
    }

    fn cte(&self, n: &Value) -> Option<String> { said(n, "CTE Index").first().and_then(|i| self.ctes.get(*i)).cloned() }

    /// Each step's time with the steps under it.
    fn whole_times(&mut self) {
        let mut all: Vec<f64> = self.steps.iter().map(|s| s.own.unwrap_or(0.0)).collect();
        for i in (0..self.steps.len()).rev() {
            let (time, up) = (all.get(i).copied().unwrap_or(0.0), self.steps.get(i).and_then(|s| s.parent));
            if let Some(up) = up.and_then(|u| all.get_mut(u)) { *up += time; }
        }
        for (s, t) in self.steps.iter_mut().zip(all) { s.all = s.own.map(|_| t); }
    }
}

/// The parts of a name with periods, without their quotes.
fn names(text: &str) -> Vec<String> {
    let (mut out, mut part, mut quoted) = (Vec::new(), String::new(), false);
    for c in text.chars() {
        match c { '"' => quoted = !quoted, '.' if !quoted => out.push(std::mem::take(&mut part)), c => part.push(c) }
    }
    if !part.is_empty() { out.push(part); }
    out
}

/// The columns and values of a condition as DuckDB writes it, where columns stand alone; and apart from them those of
/// `a <= 200`, `a >= 1` and `a BETWEEN 1 AND 200`, which DuckDB adds by itself from what it knows of the data.
pub fn words(condition: &str) -> (Words, Words) {
    let (mut out, mut bounds) = (Words::default(), Words::default());
    let Ok(tokens) = Tokenizer::new(&DuckDbDialect {}, condition).tokenize() else { return (out, bounds) };
    let tokens: Vec<Token> = tokens.into_iter().filter(|t| !matches!(t, Token::Whitespace(_))).collect();
    // One it finds while it runs, `optional: Dynamic Filter (id)`, is of no condition.
    let dynamic = |p: &[Token]| p.iter().any(|t| matches!(t, Token::Word(w) if w.quote_style.is_none() && w.value == "Dynamic"));
    for tokens in parts_of(&tokens).into_iter().filter(|p| !of_null(p) && !dynamic(p)) {
        let between = |t: &Token| matches!(t, Token::Word(w) if w.quote_style.is_none() && w.value.eq_ignore_ascii_case("between"));
        let bound = matches!(tokens, [Token::Word(_), Token::LtEq | Token::GtEq, Token::Number(..)]) || matches!(tokens, [Token::Word(_), b, Token::Number(..), _, Token::Number(..)] if between(b));
        let to = if bound { &mut bounds } else { &mut out };
        let (columns, values) = said_by(tokens);
        to.add(&columns, &values);
    }
    (out, bounds)
}

fn said_by(tokens: &[Token]) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut columns, mut values) = (BTreeSet::new(), BTreeSet::new());
    for (i, t) in tokens.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|i| tokens.get(i));
        match t {
            Token::Word(w) => {
                let word = w.value.to_ascii_uppercase();
                let kind = matches!(before, Some(Token::DoubleColon)) || matches!(before, Some(Token::Word(b)) if b.value.eq_ignore_ascii_case("as"));
                let own = w.quote_style.is_none() && matches!(word.as_str(), "AND" | "OR" | "NOT" | "IS" | "NULL" | "IN" | "BETWEEN" | "LIKE" | "CAST" | "TRY_CAST" | "AS" | "CASE" | "WHEN" | "THEN"
                    | "ELSE" | "END" | "TRUE" | "FALSE" | "DISTINCT" | "FROM" | "SUBQUERY" | "OPTIONAL");
                if !kind && !own && tokens.get(i + 1) != Some(&Token::LParen) { columns.insert(w.value.to_lowercase()); }
            }
            Token::Number(n, _) => { values.insert(value(n)); }
            Token::SingleQuotedString(s) => { values.insert(value(s)); }
            _ => {}
        }
    }
    (columns, values)
}
