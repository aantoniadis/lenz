//! What a dashboard's parameters put into the SQL: a literal of their kind, never SQL.
use super::file::{Parameter, Takes};
use crate::{connections::Kind, dates::{self, Period}, meta};

/// The periods offered; two dates (`2026-01-01 to 2026-03-31`) are one too.
pub const PERIODS: [&str; 12] = ["Today", "Yesterday", "Last 7 Days", "Last 30 Days", "Last 90 Days", "This Month", "Last Month", "Last 12 Months", "This Quarter", "Last Quarter", "This Year", "Last Year"];

/// The choice after them, for a period of two dates typed.
pub const DATES: &str = "Two Dates";

/// `parameters` with the values of the form's fields: one each, and a period's two dates after it.
pub(crate) fn typed(parameters: &[Parameter], fields: &[crate::PromptField]) -> Vec<Parameter> {
    let mut fields = fields.iter().map(|f| f.value.as_str());
    parameters.iter().map(|p| {
        let value = fields.next().unwrap_or_default();
        let value = match p.takes {
            Takes::Period => {
                let (from, to) = (fields.next().unwrap_or_default().trim(), fields.next().unwrap_or_default().trim());
                if value == DATES { format!("{from} to {to}") } else { value.to_owned() }
            }
            Takes::Text => value.to_owned(),
            _ => value.trim().to_owned(),
        };
        Parameter { value, ..p.clone() }
    }).collect()
}

/// The first day of a period and the one after its last, in days since 1970-01-01.
pub(crate) fn range(text: &str, today: i64) -> Option<(i64, i64)> {
    let words = text.trim().to_lowercase();
    if let Some((a, b)) = words.split_once(" to ").or_else(|| words.split_once("..")) {
        let day = |t: &str| dates::date(t.trim()).filter(|_| t.trim().len() == 10).map(|d| d.floor() as i64);
        return Some((day(a)?, day(b)? + 1)).filter(|(a, b)| a < b);
    }
    let whole = |p: Period, back: i64, many: i64| { let n = p.of(today as f64); Some((p.start(n - back) as i64, p.start(n - back + many) as i64)) };
    match words.as_str() {
        "today" => Some((today, today + 1)),
        "yesterday" => Some((today - 1, today)),
        "last 7 days" => Some((today - 6, today + 1)),
        "last 30 days" => Some((today - 29, today + 1)),
        "last 90 days" => Some((today - 89, today + 1)),
        "this month" => whole(Period::Month, 0, 1),
        "last month" => whole(Period::Month, 1, 1),
        "last 12 months" => whole(Period::Month, 11, 12),
        "this quarter" => whole(Period::Quarter, 0, 1),
        "last quarter" => whole(Period::Quarter, 1, 1),
        "this year" => whole(Period::Year, 0, 1),
        "last year" => whole(Period::Year, 1, 1),
        _ => None,
    }
}

/// Why `p`'s value is none of its kind.
pub fn check(p: &Parameter) -> Result<(), String> {
    let value = p.value.trim();
    if value.is_empty() { return Ok(()); }
    let fits = match p.takes {
        Takes::Text => true,
        Takes::List => p.values.is_empty() || p.values.contains(&p.value),
        Takes::Number => number(value),
        Takes::Date => dates::date(value).is_some(),
        Takes::Period => range(value, 0).is_some(),
    };
    if fits { return Ok(()); }
    Err(match p.takes {
        Takes::Number => format!("{} takes a number", p.name),
        Takes::Date => format!("{} takes a date, such as 2026-03-31", p.name),
        Takes::List => format!("{} takes one of its list", p.name),
        _ => format!("{} takes a period, such as This Year or 2026-01-01 to 2026-03-31", p.name),
    })
}

/// Digits, with one point and a sign: what every database reads as a number.
fn number(text: &str) -> bool {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    digits.bytes().any(|b| b.is_ascii_digit()) && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.') && digits.matches('.').count() < 2
}

/// `text` quoted. A server may read a backslash as an escape, whatever its settings say here: it is written as a call.
fn quoted(text: &str, kind: Kind) -> String {
    let text = text.replace('\0', "");
    if matches!(kind, Kind::Postgresql | Kind::Redshift) && text.contains('\\') {
        return format!("({})", text.split('\\').map(meta::literal).collect::<Vec<_>>().join(" || chr(92) || "));
    }
    meta::literal(&text)
}

/// The literal for placeholder `name`, or why there is none.
pub(crate) fn literal(name: &str, parameters: &[Parameter], kind: Kind, today: i64) -> Result<String, String> {
    let ends = matches!(name, "from" | "to");
    let p = parameters.iter().find(|p| p.name == name).or_else(|| parameters.iter().find(|p| ends && p.takes == Takes::Period))
        .ok_or_else(|| format!("Needs a value for :{name}"))?;
    check(p)?;
    let value = p.value.trim();
    if p.takes == Takes::Period {
        if !ends { return Err(format!("A period gives :from and :to, not :{name}")); }
        let (from, to) = range(value, today).ok_or_else(|| format!("Needs a value for :{name}"))?;
        return Ok(meta::literal(&Period::Day.name(if name == "from" { from } else { to })));
    }
    Ok(match p.takes {
        _ if p.value.is_empty() => "NULL".into(),
        // In parentheses, so `x-:n` with a negative number starts no comment.
        Takes::Number => if value.starts_with(['-', '+']) { format!("({value})") } else { value.to_owned() },
        Takes::Date => quoted(value, kind),
        _ => quoted(&p.value, kind),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(takes: Takes, value: &str) -> Vec<Parameter> { vec![Parameter { name: "p".into(), takes, values: Vec::new(), value: value.into() }] }

    #[test]
    fn a_period_is_its_first_day_and_the_one_after_its_last() {
        let today = dates::date("2026-03-01").unwrap() as i64;
        let days = |text: &str| range(text, today).map(|(a, b)| format!("{} {}", Period::Day.name(a), Period::Day.name(b)));
        for (text, is) in [("Today", "2026-03-01 2026-03-02"), ("yesterday", "2026-02-28 2026-03-01"), ("Last 7 Days", "2026-02-23 2026-03-02"), ("This Month", "2026-03-01 2026-04-01"),
            ("Last Month", "2026-02-01 2026-03-01"), ("Last 12 Months", "2025-04-01 2026-04-01"), ("Last Quarter", "2025-10-01 2026-01-01"), ("This Year", "2026-01-01 2027-01-01"),
            ("Last Year", "2025-01-01 2026-01-01"), ("2026-01-05 to 2026-01-05", "2026-01-05 2026-01-06"), ("2026-01-01..2026-03-31", "2026-01-01 2026-04-01")] {
            assert_eq!(days(text).as_deref(), Some(is), "{text}");
        }
        for text in ["", "next year", "2026-02-01 to 2026-01-01", "2026-13-01 to 2026-14-01", "' or 1=1 to x"] { assert_eq!(days(text), None, "{text}"); }
        for text in PERIODS { assert!(range(text, today).is_some_and(|(a, b)| a < b), "{text}"); }
    }

    #[test]
    fn a_value_is_a_literal_whatever_is_typed() {
        let sql = |takes, value: &str, kind| literal("p", &of(takes, value), kind, 0);
        assert_eq!(sql(Takes::Text, "x' or 1=1 --", Kind::Sqlite).unwrap(), "'x'' or 1=1 --'");
        assert_eq!(sql(Takes::Text, "", Kind::Sqlite).unwrap(), "NULL");
        assert_eq!(sql(Takes::Text, "\\' or 1=1 --\n/*", Kind::Redshift).unwrap(), "('' || chr(92) || ''' or 1=1 --\n/*')");
        assert_eq!(sql(Takes::Text, "a\\b\0", Kind::Duckdb).unwrap(), "'a\\b'");
        assert_eq!((sql(Takes::Number, "-1.5", Kind::Sqlite).unwrap(), sql(Takes::Number, " 7 ", Kind::Sqlite).unwrap()), ("(-1.5)".into(), "7".into()));
        for (takes, value) in [(Takes::Number, "1; drop table t"), (Takes::Number, "1e5"), (Takes::Number, "-"), (Takes::Number, "1.2.3"), (Takes::Date, "2026-01-01' or 1"), (Takes::Period, "now")] {
            assert!(sql(takes, value, Kind::Sqlite).is_err(), "{value}");
        }
        assert_eq!(literal("from", &of(Takes::Period, "2026-01-01 to 2026-01-31"), Kind::Sqlite, 0).unwrap(), "'2026-01-01'");
        assert_eq!(literal("to", &of(Takes::Period, "2026-01-01 to 2026-01-31"), Kind::Sqlite, 0).unwrap(), "'2026-02-01'");
        assert_eq!(literal("q", &of(Takes::Text, "x"), Kind::Sqlite, 0).unwrap_err(), "Needs a value for :q");
        let mut list = of(Takes::List, "c");
        list[0].values = vec!["a".into(), "b".into()];
        assert!(literal("p", &list, Kind::Sqlite, 0).is_err());
    }
}
