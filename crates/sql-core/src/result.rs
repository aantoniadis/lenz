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
}

impl Value {
    fn size(&self) -> usize {
        match self {
            Value::Text(t) => t.len(),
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
            Value::Text(t) => Cow::Borrowed(t),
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

    fn rank(&self) -> u8 {
        match self {
            Value::Null => 0,
            Value::Boolean(_) => 1,
            Value::Integer(_) | Value::Real(_) => 2,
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
            (Value::Boolean(a), Value::Boolean(b)) => a.cmp(b),
            (Value::Text(a), Value::Text(b)) => a.cmp(b),
            (Value::Blob(a), Value::Blob(b)) => a.cmp(b),
            _ => self.rank().cmp(&other.rank()),
        }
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
}

impl Rows {
    pub fn new(columns: Vec<Column>) -> Self {
        Self { columns, ..Self::default() }
    }

    pub fn columns(&self) -> &[Column] { &self.columns }
    pub fn rows(&self) -> &[Vec<Value>] { &self.rows }
    pub fn len(&self) -> usize { self.rows.len() }
    pub fn is_empty(&self) -> bool { self.rows.is_empty() }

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
                    Value::Real(_) => counts[1] += 1,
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

    /// Whether column `i` holds numbers, so the grid aligns it right.
    pub fn numeric(&self, i: usize) -> bool {
        let label = self.type_label(i).to_ascii_lowercase();
        ["int", "real", "floa", "doub", "num", "dec"].iter().any(|t| label.contains(t))
    }
}

/// The grid's view of a result: an order and a filter over the fetched rows, never the rows themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    /// Sorted by this column, ascending or not.
    pub sort: Option<(usize, bool)>,
    /// Rows with a value whose shown text holds this, case ignored; NULL is no text and matches no filter.
    pub filter: String,
}

impl View {
    /// The fetched rows in this view's order, as indices.
    pub fn order(&self, rows: &Rows) -> Vec<usize> {
        let filter = self.filter.to_lowercase();
        let mut order: Vec<usize> = (0..rows.len()).filter(|&r| filter.is_empty() || rows.rows[r].iter().any(|v| *v != Value::Null && v.display().to_lowercase().contains(&filter))).collect();
        if let Some((column, ascending)) = self.sort {
            order.sort_by(|&a, &b| {
                let (x, y) = (rows.rows[a].get(column).unwrap_or(&Value::Null), rows.rows[b].get(column).unwrap_or(&Value::Null));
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
    fn numeric_columns_sort_numerically_and_mixed_columns_by_storage_class() {
        let mut rows = Rows::new(vec![Column { name: "n".into(), declared: None }]);
        rows.add([Value::Integer(10), Value::Real(9.5), Value::Integer(100), Value::Null, Value::Integer(2)].into_iter().map(|v| vec![v]).collect(), false);
        assert_eq!(rows.type_label(0), "real");
        assert!(rows.numeric(0));
        let view = View { sort: Some((0, true)), filter: String::new() };
        let shown: Vec<_> = view.order(&rows).into_iter().map(|r| rows.rows()[r][0].display().into_owned()).collect();
        assert_eq!(shown, ["NULL", "2", "9.5", "10", "100"]);
        let mixed = [text("b"), Value::Blob(vec![1]), Value::Integer(3), Value::Null, text("a")];
        let mut sorted = mixed.to_vec();
        sorted.sort_by(Value::compare);
        assert_eq!(sorted, [Value::Null, Value::Integer(3), text("a"), text("b"), Value::Blob(vec![1])]);
        // NULL is no text: a filter never matches it; numbers match their shown text.
        assert!(View { sort: None, filter: "NUL".into() }.order(&rows).is_empty());
        assert_eq!(View { sort: None, filter: "9.".into() }.order(&rows), [1]);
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
