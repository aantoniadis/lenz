//! Typed results: the values a statement returned, fetched in pages and bounded, with the grid's view-only sort and
//! filter and the display rules both adapters paint.
use std::{borrow::Cow, cmp::Ordering};

/// Rows a page holds.
pub const PAGE: usize = 500;
/// The most rows a result keeps.
pub const MAX_ROWS: usize = 200_000;
/// The most cell text and bytes a result keeps.
pub const MAX_BYTES: usize = 64 << 20;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Integer(i64),
    Real(f64),
    Boolean(bool),
    Text(String),
    Blob(Vec<u8>),
    /// An exact number as the server printed it (PostgreSQL `numeric`, DuckDB `DECIMAL` and integers past 64 bits):
    /// shown, copied and exported as this text, sorted and charted by its value.
    Decimal(String),
}

impl Value {
    fn size(&self) -> usize {
        match self {
            Value::Text(t) | Value::Decimal(t) => t.len(),
            Value::Blob(b) => b.len(),
            _ => 8,
        }
    }

    /// The grid's one-line form. NULL is the word `NULL`, which the grid dims; empty text stays empty.
    pub fn display(&self) -> Cow<'_, str> {
        match self {
            Value::Null => Cow::Borrowed("NULL"),
            Value::Integer(i) => Cow::Owned(i.to_string()),
            Value::Real(r) => Cow::Owned(real(*r)),
            Value::Boolean(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
            Value::Text(t) if t.contains(['\n', '\r', '\t']) => Cow::Owned(t.replace("\r\n", "↵").replace(['\n', '\r'], "↵").replace('\t', " ")),
            Value::Text(t) | Value::Decimal(t) => Cow::Borrowed(t),
            Value::Blob(b) => {
                let hex: String = b.iter().take(16).map(|byte| format!("{byte:02x}")).collect();
                Cow::Owned(if b.len() > 16 { format!("x'{hex}…' ({} bytes)", b.len()) } else { format!("x'{hex}'") })
            }
        }
    }

    /// The cell viewer's full form: JSON indented, a blob in hexadecimal lines.
    pub fn full(&self) -> String {
        match self {
            Value::Text(t) if t.trim_start().starts_with(['{', '[']) => serde_json::from_str::<serde_json::Value>(t)
                .ok().and_then(|json| serde_json::to_string_pretty(&json).ok()).unwrap_or_else(|| t.clone()),
            Value::Text(t) => t.clone(),
            Value::Blob(b) => b.chunks(16).map(|line| line.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n"),
            other => other.display().into_owned(),
        }
    }

    /// The value viewer's text in `mode`: as stored, JSON indented (when it reads as JSON), or bytes in hexadecimal
    /// with their text beside them.
    pub fn viewed(&self, mode: ViewMode) -> String {
        let bytes: &[u8] = match self { Value::Text(t) => t.as_bytes(), Value::Blob(b) => b, _ => &[] };
        match mode {
            ViewMode::Text => match self { Value::Text(t) => t.clone(), other => other.full() },
            ViewMode::Json => match self {
                Value::Text(t) => serde_json::from_str::<serde_json::Value>(t).ok().and_then(|j| serde_json::to_string_pretty(&j).ok())
                    .unwrap_or_else(|| format!("Not JSON:\n\n{t}")),
                other => other.full(),
            },
            ViewMode::Hex if bytes.is_empty() => self.full(),
            ViewMode::Hex => bytes.chunks(16).enumerate().map(|(i, line)| {
                let hex = line.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ");
                let text: String = line.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
                format!("{:08x}  {hex:<47}  {text}", i * 16)
            }).collect::<Vec<_>>().join("\n"),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            Value::Null => 0,
            Value::Boolean(_) => 1,
            Value::Integer(_) | Value::Real(_) | Value::Decimal(_) => 2,
            Value::Text(_) => 3,
            Value::Blob(_) => 4,
        }
    }

    /// NULL first, then booleans, numbers by value, text, blobs: SQLite's own order across storage classes.
    pub fn compare(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::Integer(a), Value::Integer(b)) => a.cmp(b),
            (Value::Integer(a), Value::Real(b)) => (*a as f64).total_cmp(b),
            (Value::Real(a), Value::Integer(b)) => a.total_cmp(&(*b as f64)),
            (Value::Real(a), Value::Real(b)) => a.total_cmp(b),
            (Value::Decimal(a), Value::Decimal(b)) => exact(a, b),
            (Value::Decimal(a), Value::Integer(b)) => exact(a, &b.to_string()),
            (Value::Integer(a), Value::Decimal(b)) => exact(&a.to_string(), b),
            (Value::Decimal(a), Value::Real(b)) => float(a).total_cmp(b),
            (Value::Real(a), Value::Decimal(b)) => a.total_cmp(&float(b)),
            (Value::Boolean(a), Value::Boolean(b)) => a.cmp(b),
            (Value::Text(a), Value::Text(b)) => a.cmp(b),
            (Value::Blob(a), Value::Blob(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
    }
}

/// How the value viewer shows a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    Text,
    Json,
    Hex,
}

impl ViewMode {
    pub fn label(self) -> &'static str { match self { ViewMode::Text => "Text", ViewMode::Json => "JSON", ViewMode::Hex => "Hex" } }
    pub fn next(self) -> Self { match self { ViewMode::Text => ViewMode::Json, ViewMode::Json => ViewMode::Hex, ViewMode::Hex => ViewMode::Text } }
}

/// An exact number's value as a float, NaN when it has none; `NaN` and `±Infinity` as themselves.
pub fn float(text: &str) -> f64 { text.trim().parse().unwrap_or(f64::NAN) }

/// An exact number in parts: `-Infinity`, a finite value (negative, whole digits, fraction digits, both without
/// their insignificant zeros), `Infinity`, `NaN`; anything else is `None`.
#[derive(PartialEq, Eq)]
pub(crate) enum Exact<'a> {
    NegativeInfinity,
    Finite(bool, &'a str, &'a str),
    Infinity,
    NaN,
}

pub(crate) fn parts(text: &str) -> Option<Exact<'_>> {
    let text = text.trim();
    let (negative, digits) = match text.strip_prefix('-') { Some(rest) => (true, rest), None => (false, text.strip_prefix('+').unwrap_or(text)) };
    if digits.eq_ignore_ascii_case("nan") { return Some(Exact::NaN); }
    if digits.eq_ignore_ascii_case("infinity") || digits.eq_ignore_ascii_case("inf") {
        return Some(if negative { Exact::NegativeInfinity } else { Exact::Infinity });
    }
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() || !whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit()) { return None; }
    let (whole, fraction) = (whole.trim_start_matches('0'), fraction.trim_end_matches('0'));
    // Zero has no sign.
    Some(Exact::Finite(negative && !(whole.is_empty() && fraction.is_empty()), whole, fraction))
}

/// Two exact numbers by value, digit by digit, so no precision is lost: `-Infinity`, finite values, `Infinity`, then
/// `NaN` (PostgreSQL's order). Text that is no number sorts after them, by its text.
fn exact(a: &str, b: &str) -> Ordering {
    let rank = |e: &Option<Exact>| match e {
        Some(Exact::NegativeInfinity) => 0,
        Some(Exact::Finite(..)) => 1,
        Some(Exact::Infinity) => 2,
        Some(Exact::NaN) => 3,
        None => 4,
    };
    match (parts(a), parts(b)) {
        (Some(Exact::Finite(na, wa, fa)), Some(Exact::Finite(nb, wb, fb))) => {
            let magnitude = wa.len().cmp(&wb.len()).then_with(|| wa.cmp(wb)).then_with(|| fa.cmp(fb));
            match (na, nb) {
                (false, false) => magnitude,
                (true, true) => magnitude.reverse(),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
            }
        }
        (x, y) if rank(&x) == 4 && rank(&y) == 4 => a.cmp(b),
        (x, y) => rank(&x).cmp(&rank(&y)),
    }
}

/// A float as SQLite prints it: whole numbers keep `.0`.
fn real(r: f64) -> String {
    if r.is_finite() && r.fract() == 0.0 && r.abs() < 1e15 { format!("{r:.1}") } else { r.to_string() }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    /// The type the database declared, if any (SQLite has none for expressions).
    pub declared: Option<String>,
}

/// A result's rows as fetched so far, within [`MAX_ROWS`] and [`MAX_BYTES`].
#[derive(Clone, Debug, Default)]
pub struct Rows {
    columns: Vec<Column>,
    rows: Vec<Vec<Value>>,
    bytes: usize,
    /// Per column, its fetched integers, reals, texts, blobs and booleans: kept as pages arrive, so headers need no scan.
    counts: Vec<[usize; 5]>,
    /// The database has rows not fetched yet.
    pub more: bool,
    /// The bound stopped fetching: the rest of the result is not kept.
    pub truncated: bool,
    /// Its cursor ended while the database had further rows.
    pub cut: bool,
}

impl Rows {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns, ..Self::default() }
    }

    /// Columns without rows of their own, their values' `counts` as another's: a comparison's.
    pub(crate) fn headed(columns: Vec<Column>, counts: Vec<[usize; 5]>) -> Self { Self { columns, counts, ..Self::default() } }
    /// Column `i`'s fetched integers, reals, texts, blobs and booleans.
    pub(crate) fn counts(&self, i: usize) -> [usize; 5] { self.counts.get(i).copied().unwrap_or_default() }

    pub fn columns(&self) -> &[Column] { &self.columns }
    pub fn rows(&self) -> &[Vec<Value>] { &self.rows }
    pub fn len(&self) -> usize { self.rows.len() }
    pub fn is_empty(&self) -> bool { self.rows.is_empty() }

    /// Its cursor ended: the rows fetched stay, and no more come.
    pub fn end(&mut self) {
        self.cut |= self.more;
        self.more = false;
    }

    /// The memory its rows take, about.
    pub fn held(&self) -> usize { self.bytes + self.rows.len() * (size_of::<Vec<Value>>() + self.columns.len() * size_of::<Value>()) }

    /// Adds a fetched page; `more`: the database has further rows. Past a bound the rest is dropped and the result
    /// says it is truncated. Returns whether the result can fetch again.
    pub fn add(&mut self, page: Vec<Vec<Value>>, more: bool) -> bool {
        for row in page {
            let size: usize = row.iter().map(Value::size).sum();
            if self.rows.len() >= MAX_ROWS || self.bytes + size > MAX_BYTES {
                self.truncated = true;
                break;
            }
            self.bytes += size;
            if self.counts.len() < row.len() { self.counts.resize(row.len(), [0; 5]); }
            for (value, counts) in row.iter().zip(&mut self.counts) {
                match value {
                    Value::Integer(_) => counts[0] += 1,
                    Value::Real(_) | Value::Decimal(_) => counts[1] += 1,
                    Value::Text(_) => counts[2] += 1,
                    Value::Blob(_) => counts[3] += 1,
                    Value::Boolean(_) => counts[4] += 1,
                    Value::Null => {}
                }
            }
            self.rows.push(row);
        }
        self.truncated |= more && self.rows.len() >= MAX_ROWS;
        self.more = more && !self.truncated;
        self.more
    }

    /// Value `column` of fetched row `row` is now `value` (an edit applied), its counts and size kept current.
    pub fn set(&mut self, row: usize, column: usize, value: Value) {
        let Some(cell) = self.rows.get_mut(row).and_then(|r| r.get_mut(column)) else { return };
        let old = std::mem::replace(cell, value);
        self.bytes = (self.bytes + cell.size()).saturating_sub(old.size());
        if let Some(counts) = self.counts.get_mut(column) {
            for (v, add) in [(&old, false), (&*cell, true)] {
                let slot = match v { Value::Integer(_) => 0, Value::Real(_) | Value::Decimal(_) => 1, Value::Text(_) => 2, Value::Blob(_) => 3, Value::Boolean(_) => 4, Value::Null => continue };
                counts[slot] = if add { counts[slot] + 1 } else { counts[slot].saturating_sub(1) };
            }
        }
    }

    /// A row inserted in the table, after the fetched ones.
    pub fn push(&mut self, row: Vec<Value>) {
        let more = self.more;
        self.add(vec![row], more);
        self.more = more;
    }

    /// Removes fetched rows `gone` (deleted from the table).
    pub fn remove(&mut self, gone: &std::collections::BTreeSet<usize>) {
        for &r in gone.iter().rev() {
            if r >= self.rows.len() { continue; }
            let row = self.rows.remove(r);
            for (column, v) in row.iter().enumerate() {
                self.bytes = self.bytes.saturating_sub(v.size());
                let slot = match v { Value::Integer(_) => 0, Value::Real(_) | Value::Decimal(_) => 1, Value::Text(_) => 2, Value::Blob(_) => 3, Value::Boolean(_) => 4, Value::Null => continue };
                if let Some(c) = self.counts.get_mut(column) { c[slot] = c[slot].saturating_sub(1); }
            }
        }
    }

    /// Column `i`'s type for its header: as declared, else the storage class most of its fetched values have.
    pub fn type_label(&self, i: usize) -> Cow<'_, str> {
        if let Some(declared) = self.columns.get(i).and_then(|c| c.declared.as_deref()) { return Cow::Borrowed(declared); }
        let counts = self.counts.get(i).copied().unwrap_or_default();
        let names = ["integer", "real", "text", "blob", "boolean"];
        // Integers among reals are still numbers: such a column is real.
        if counts[1] > 0 && counts[2] == 0 && counts[3] == 0 && counts[4] == 0 { return Cow::Borrowed("real"); }
        counts.iter().enumerate().max_by_key(|(_, n)| **n).filter(|(_, n)| **n > 0).map_or(Cow::Borrowed("null"), |(i, _)| Cow::Borrowed(names[i]))
    }

    /// Whether column `i`'s fetched values are only numbers, NULL aside, and at least one: a chart can plot it.
    pub fn only_numbers(&self, i: usize) -> bool {
        self.counts.get(i).is_some_and(|c| c[0] + c[1] > 0 && c[2] + c[3] + c[4] == 0)
    }

    /// Whether column `i` holds numbers, so the grid aligns it right: its fetched values are only numbers, or with
    /// none fetched (NULL aside), its declared type is a number type. A name merely holding `int` or `num`, such as
    /// PostgreSQL's `point`, `interval` or `int4range`, is not.
    pub fn numeric(&self, i: usize) -> bool {
        let counts = self.counts.get(i).copied().unwrap_or_default();
        if counts.iter().any(|n| *n > 0) { return self.only_numbers(i); }
        let Some(declared) = self.columns.get(i).and_then(|c| c.declared.as_deref()) else { return false };
        let base = declared.split('(').next().unwrap_or_default().trim().to_ascii_lowercase();
        NUMBER_TYPES.contains(&base.as_str())
    }
}

/// Declared types that hold numbers, as SQLite, PostgreSQL, Redshift and DuckDB name them (lower case, without a
/// precision).
const NUMBER_TYPES: &[&str] = &[
    "int", "integer", "tinyint", "smallint", "mediumint", "bigint", "hugeint", "int2", "int4", "int8", "big int",
    "unsigned big int", "utinyint", "usmallint", "uinteger", "ubigint", "uhugeint", "serial", "smallserial",
    "bigserial", "oid", "real", "float", "float4", "float8", "double", "double precision", "numeric", "decimal",
    "number",
];

/// The grid's view of a result: an order and a filter over the fetched rows, never the rows themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// Sorted by this column, ascending or not.
    pub sort: Option<(usize, bool)>,
    /// Rows with a value whose shown text holds this, case ignored; NULL is no text and matches no filter.
    pub filter: String,
    /// Per column, the text its value must hold (case ignored), `=text` for exactly it, or `NULL` for NULL.
    pub columns: std::collections::BTreeMap<usize, String>,
    /// Only the rows behind a mark on the chart.
    pub only: Option<Only>,
}

/// The fetched rows behind a mark, ascending, and its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Only {
    pub name: String,
    pub rows: std::sync::Arc<[u32]>,
}

/// Whether `value` passes a column filter.
fn passes(value: &Value, filter: &str) -> bool {
    if filter.eq_ignore_ascii_case("null") { return *value == Value::Null; }
    if *value == Value::Null { return false; }
    let shown = value.display();
    match filter.strip_prefix('=') {
        Some(exact) => shown == exact || value.full() == exact,
        None => shown.to_lowercase().contains(&filter.to_lowercase()),
    }
}

impl View {
    /// The fetched rows in this view's order, as indices.
    pub fn order(&self, rows: &Rows) -> Vec<usize> {
        let shown = |r: usize| self.only.as_ref().is_none_or(|o| u32::try_from(r).is_ok_and(|r| o.rows.binary_search(&r).is_ok()));
        self.order_of((0..rows.len()).filter(|&r| shown(r)), rows.columns.len(), |r, c| rows.rows[r].get(c), |_, _| None)
    }

    /// As [`View::order`], of `lines` whose values `value` gives, `width` of each; `was` gives an earlier value shown
    /// beside one, which a filter finds too.
    pub(crate) fn order_of<'a>(&self, lines: impl Iterator<Item = usize>, width: usize, value: impl Fn(usize, usize) -> Option<&'a Value>, was: impl Fn(usize, usize) -> Option<&'a Value>) -> Vec<usize> {
        let filter = self.filter.to_lowercase();
        let holds = |v: &Value| *v != Value::Null && v.display().to_lowercase().contains(&filter);
        let mut order: Vec<usize> = lines.filter(|&r| filter.is_empty() || (0..width).any(|c| value(r, c).is_some_and(holds) || was(r, c).is_some_and(holds)))
            .filter(|&r| self.columns.iter().all(|(c, f)| value(r, *c).is_some_and(|v| passes(v, f)) || was(r, *c).is_some_and(|v| passes(v, f)))).collect();
        if let Some((column, ascending)) = self.sort {
            order.sort_by(|&a, &b| {
                let (x, y) = (value(a, column).unwrap_or(&Value::Null), value(b, column).unwrap_or(&Value::Null));
                let o = x.compare(y);
                if ascending { o } else { o.reverse() }
            });
        }
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Value { Value::Text(s.into()) }

    #[test]
    fn null_and_empty_text_differ_and_values_display_on_one_line() {
        assert_eq!(Value::Null.display(), "NULL");
        assert_eq!(text("").display(), "");
        assert_ne!(Value::Null.display(), text("").display());
        assert_eq!(Value::Real(2.0).display(), "2.0");
        assert_eq!(Value::Real(0.1).display(), "0.1");
        assert_eq!(text("{\"a\":\n[1,2]}").display(), "{\"a\":↵[1,2]}");
        assert_eq!(text("{\"a\":[1,2]}").full(), "{\n  \"a\": [\n    1,\n    2\n  ]\n}");
        assert_eq!(Value::Blob(vec![0, 255]).display(), "x'00ff'");
    }

    #[test]
    fn the_viewer_shows_text_json_and_hex_and_edits_keep_counts() {
        let v = text("{\"a\":1}");
        assert_eq!(v.viewed(ViewMode::Text), "{\"a\":1}");
        assert_eq!(v.viewed(ViewMode::Json), "{\n  \"a\": 1\n}");
        assert_eq!(text("ab").viewed(ViewMode::Hex), format!("00000000  61 62{}  ab", " ".repeat(42)));
        assert!(text("x").viewed(ViewMode::Json).starts_with("Not JSON"));
        let mut rows = Rows::new(vec![Column { name: "n".into(), declared: None }]);
        rows.add(vec![vec![Value::Integer(1)], vec![text("a")]], false);
        rows.set(1, 0, Value::Integer(2));
        assert!(rows.only_numbers(0));
        rows.remove(&[0].into_iter().collect());
        assert_eq!(rows.rows(), [vec![Value::Integer(2)]]);
    }

    #[test]
    fn numeric_columns_sort_numerically_and_mixed_columns_by_storage_class() {
        let mut rows = Rows::new(vec![Column { name: "n".into(), declared: None }]);
        rows.add([Value::Integer(10), Value::Real(9.5), Value::Integer(100), Value::Null, Value::Integer(2)].into_iter().map(|v| vec![v]).collect(), false);
        assert_eq!(rows.type_label(0), "real");
        assert!(rows.numeric(0));
        let view = View { sort: Some((0, true)), ..View::default() };
        let shown: Vec<_> = view.order(&rows).into_iter().map(|r| rows.rows()[r][0].display().into_owned()).collect();
        assert_eq!(shown, ["NULL", "2", "9.5", "10", "100"]);
        let mixed = [text("b"), Value::Blob(vec![1]), Value::Integer(3), Value::Null, text("a")];
        let mut sorted = mixed.to_vec();
        sorted.sort_by(Value::compare);
        assert_eq!(sorted, [Value::Null, Value::Integer(3), text("a"), text("b"), Value::Blob(vec![1])]);
        // NULL is no text: a filter never matches it; numbers match their shown text.
        assert!(View { filter: "NUL".into(), ..View::default() }.order(&rows).is_empty());
        assert_eq!(View { filter: "9.".into(), ..View::default() }.order(&rows), [1]);
        // A column filter: text it holds, exactly it, or NULL.
        let only = |f: &str| View { columns: [(0, f.to_owned())].into_iter().collect(), ..View::default() }.order(&rows);
        assert_eq!((only("10"), only("=10"), only("null"), only("=9.5")), (vec![0, 2], vec![0], vec![3], vec![1]));
    }

    #[test]
    fn exact_numbers_sort_by_value_and_keep_their_text() {
        let decimal = |s: &str| Value::Decimal(s.into());
        let mut rows = Rows::new(vec![Column { name: "amount".into(), declared: Some("DECIMAL(10,2)".into()) }]);
        let page = ["959.00", "1.37", "100.01", "10.96", "109.60", "9.59"].map(|s| vec![decimal(s)]).to_vec();
        rows.add(page, false);
        assert!(rows.numeric(0) && rows.only_numbers(0), "a decimal column is a number column");
        let sorted = |rows: &Rows, ascending| View { sort: Some((0, ascending)), ..View::default() }.order(rows).into_iter()
            .map(|r| rows.rows()[r][0].display().into_owned()).collect::<Vec<_>>();
        assert_eq!(sorted(&rows, true), ["1.37", "9.59", "10.96", "100.01", "109.60", "959.00"]);
        assert_eq!(sorted(&rows, false), ["959.00", "109.60", "100.01", "10.96", "9.59", "1.37"]);
        assert_eq!(decimal("1.10").display(), "1.10", "the server's digits are shown");
        assert_eq!(crate::export::text(&decimal("12345678901234567890.123456789")), "12345678901234567890.123456789");
        // Beyond a float's precision, signs, zeros, NaN, the infinities and NULL, in one deterministic order.
        let mut values = ["NaN", "-0.000", "Infinity", "12345678901234567890.2", "-Infinity", "-1.5", "12345678901234567890.1",
            "-10", "0.5", "0.49", "1e3x"].map(decimal).to_vec();
        values.extend([Value::Null, Value::Integer(-2), Value::Real(0.25), Value::Integer(i64::MAX)]);
        values.sort_by(Value::compare);
        let shown: Vec<_> = values.iter().map(|v| v.display().into_owned()).collect();
        assert_eq!(shown, ["NULL", "-Infinity", "-10", "-2", "-1.5", "-0.000", "0.25", "0.49", "0.5", "9223372036854775807",
            "12345678901234567890.1", "12345678901234567890.2", "Infinity", "NaN", "1e3x"]);
        // A HUGEINT past 64 bits sorts after the largest 64-bit integer, before a negative one's past.
        let mut huge = [decimal("170141183460469231731687303715884105727"), Value::Integer(i64::MAX), decimal("-18446744073709551616")];
        huge.sort_by(Value::compare);
        assert_eq!(huge.map(|v| v.display().into_owned()), ["-18446744073709551616", "9223372036854775807", "170141183460469231731687303715884105727"]);
    }

    #[test]
    fn only_number_columns_align_right_whatever_their_type_name_holds() {
        let column = |declared: &str| Column { name: "c".into(), declared: Some(declared.into()) };
        let mut rows = Rows::new(["point", "interval", "int4range", "numeric(10,2)", "int4", "INTEGER", "point", "DOUBLE PRECISION", "money"]
            .map(column).to_vec());
        rows.add(vec![vec![text("(1,2)"), text("1 day"), text("[1,5)"), Value::Decimal("1.50".into()), Value::Integer(1), Value::Integer(2)]], false);
        let numeric: Vec<bool> = (0..9).map(|i| rows.numeric(i)).collect();
        // Fetched values decide; with none fetched, the declared type, by its whole name.
        assert_eq!(numeric, [false, false, false, true, true, true, false, true, false]);
    }

    #[test]
    fn a_result_stops_at_its_row_bound_and_says_it_is_truncated() {
        let mut rows = Rows::new(vec![Column { name: "x".into(), declared: Some("INTEGER".into()) }]);
        let page = || (0..PAGE).map(|i| vec![Value::Integer(i as i64)]).collect::<Vec<_>>();
        let mut pages = 0;
        while rows.add(page(), true) { pages += 1; }
        assert_eq!((pages + 1, rows.len()), (MAX_ROWS / PAGE, MAX_ROWS));
        assert!(rows.truncated && !rows.more);
        assert_eq!(rows.type_label(0), "INTEGER");
        let mut big = Rows::new(vec![Column { name: "t".into(), declared: None }]);
        big.add((0..70).map(|_| vec![text(&"x".repeat(1 << 20))]).collect(), true);
        assert_eq!((big.len(), big.truncated, big.more), (64, true, false));
    }
}
