//! SQL written with Jinja (a dbt model): the SQL grammar reads a masked copy ([`crate::jinja::mask_sql`]), and the tags
//! are painted from their own tokens.
use super::{Capture, Parsed, Span, Syntax, Want, yaml_erb};
use crate::jinja::{self, Kind, Tag, TokenKind};

const KEYWORDS: &[&str] = &["and", "block", "break", "call", "continue", "do", "docs", "elif", "else", "endblock", "endcall", "enddocs", "endfilter", "endfor",
    "endif", "endmacro", "endmaterialization", "endraw", "endset", "endsnapshot", "endtest", "extends", "filter", "for", "from", "if", "import", "in",
    "include", "is", "macro", "materialization", "not", "or", "raw", "recursive", "return", "set", "snapshot", "test"];

/// Parse SQL holding Jinja tags; `None` when it holds none, or was superseded (`Some(None)`).
pub(super) fn parse(text: &str, current: &dyn Fn() -> bool, want: Want, grammar: impl Fn(super::Language, &str, Want) -> Option<Syntax>) -> Option<Option<Syntax>> {
    if !jinja::maybe(text) { return None; }
    let tags = jinja::tags(text);
    if tags.is_empty() { return None; }
    let Some(mut syntax) = grammar(super::Language::Sql, &jinja::mask_sql(text, &tags), want) else { return Some(None) };
    if !current() { return Some(None); }
    let painted = paint(text, &tags);
    let tags: Vec<yaml_erb::Tag> = tags.into_iter().map(|t| yaml_erb::Tag { range: t.range, code: t.code, kind: match t.kind {
        Kind::Statement => yaml_erb::Kind::Code,
        Kind::Expression => yaml_erb::Kind::Output,
        Kind::Comment => yaml_erb::Kind::Comment,
    } }).collect();
    syntax.parsed = yaml_erb::merge(text, &syntax.parsed, Some(&painted), &tags);
    // The masked copy is not the SQL dbt writes: what the grammar rejects there is no mistake in this file.
    syntax.errors = None;
    Some(Some(syntax))
}

/// The tags' code, painted line by line.
fn paint(text: &str, tags: &[Tag]) -> Parsed {
    let starts = crate::lines::line_starts(text);
    let mut out = Parsed { offsets: vec![0], spans: Vec::new(), limited: false };
    let mut line = 0;
    let line_end = |line: usize| starts.get(line + 1).copied().unwrap_or(text.len());
    for tag in tags.iter().filter(|t| t.kind != Kind::Comment) {
        let tokens = jinja::tokens(text, tag.code.clone());
        let word = |i: usize| tokens.get(i).and_then(|t| text.get(t.range.clone())).unwrap_or_default();
        for (i, token) in tokens.iter().enumerate() {
            let capture = match token.kind {
                TokenKind::String => Capture::String,
                TokenKind::Number => Capture::Number,
                TokenKind::Punctuation => match word(i) { "(" | ")" | "[" | "]" | "{" | "}" | "," | "." | ":" => Capture::Punctuation, _ => Capture::Operator },
                TokenKind::Name if i > 0 && word(i - 1) == "." => if word(i + 1) == "(" { Capture::FunctionCall } else { Capture::Property },
                TokenKind::Name if i == 1 && matches!(word(0), "macro" | "snapshot" | "test" | "materialization" | "docs") => Capture::Function,
                TokenKind::Name if word(i + 1) == "(" && !KEYWORDS.contains(&word(i)) => Capture::FunctionCall,
                // A keyword argument (`materialized='table'`), not a comparison.
                TokenKind::Name if word(i + 1) == "=" && word(i + 2) != "=" && word(0) != "set" => Capture::Parameter,
                TokenKind::Name => match word(i) {
                    "true" | "false" | "none" | "True" | "False" | "None" => Capture::ConstantBuiltin,
                    "this" | "loop" => Capture::VariableBuiltin,
                    w if KEYWORDS.contains(&w) => Capture::Keyword,
                    _ => Capture::Variable,
                },
            };
            // A string over several lines is painted on each.
            let mut from = token.range.start;
            while from < token.range.end {
                while line_end(line) <= from && line + 1 < starts.len() { line += 1; out.offsets.push(out.spans.len()); }
                let base = starts.get(line).copied().unwrap_or(0);
                let to = token.range.end.min(line_end(line)).max(from + 1);
                out.spans.push(Span { start: (from - base) as u32, end: (to - base) as u32, capture });
                from = to;
            }
        }
    }
    out.offsets.resize(starts.len() + 1, out.spans.len());
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Language, parse_with};
    use super::*;

    #[test]
    fn a_dbt_model_paints_its_sql_and_its_jinja() {
        const MODEL: &str = "{{ config(materialized='table') }}\nselect id, {{ cents('amount') }} as amount -- é\nfrom {{ ref('orders') }} o\n{% if is_incremental() %}\nwhere at > (select max(at) from {{ this }})\n{% endif %}\n{# select 1 #}\n{% set q = \"a\nb\" %}\n";
        let syntax = parse_with(Language::Sql, MODEL.into(), Want { folds: true, ..Want::default() }, || true).unwrap();
        assert!(syntax.errors.is_none(), "a template's SQL is not checked");
        let lines = syntax.parsed.spans(0..9);
        let text: Vec<&str> = MODEL.lines().collect();
        let painted = |n: usize, cap: Capture| lines[n].iter().filter(|(_, c)| *c == cap).map(|(r, _)| &text[n][r.clone()]).collect::<Vec<_>>();
        assert_eq!(painted(0, Capture::Tag), ["{{", "}}"]);
        assert_eq!(painted(0, Capture::FunctionCall), ["config"]);
        assert_eq!(painted(0, Capture::Parameter), ["materialized"]);
        assert_eq!(painted(0, Capture::String), ["'table'"]);
        assert!(painted(1, Capture::Keyword).contains(&"select"), "{:?}", lines[1]);
        assert_eq!(painted(1, Capture::FunctionCall), ["cents"]);
        assert_eq!(painted(1, Capture::Comment), ["-- é"]);
        assert!(painted(2, Capture::Keyword).contains(&"from"), "{:?}", lines[2]);
        assert_eq!(painted(3, Capture::Keyword), ["if"]);
        assert!(painted(4, Capture::Keyword).contains(&"where") && painted(4, Capture::VariableBuiltin) == ["this"], "SQL after a block tag still reads: {:?}", lines[4]);
        assert_eq!(painted(6, Capture::Comment), [" select 1 "]);
        assert_eq!((painted(7, Capture::String), painted(8, Capture::String)), (vec!["\"a"], vec!["b\""]), "a string over two lines");
        for line in &lines { assert!(line.windows(2).all(|w| w[0].0.end <= w[1].0.start), "spans do not overlap: {line:?}"); }
    }

    #[test]
    fn plain_sql_reads_as_before() {
        for sql in ["select '{{1,2},{3,4}}'::int[][];\n", "select 1 frm;\n"] {
            let syntax = parse_with(Language::Sql, sql.into(), Want::default(), || true).unwrap();
            assert!(syntax.errors.is_some(), "{sql}");
        }
    }
}
