//! Fetched rows put into groups and each group's values into one, as `GROUP BY` does. It knows nothing of drawing:
//! charts give it their X and series as the key, and each group keeps its rows, for whoever asks what is behind it.
use std::{collections::{HashMap, HashSet, hash_map::Entry}, hash::Hash};

use crate::result::{Exact, Rows, Value, float, parts};

/// How a group's values become one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aggregate {
    Sum,
    Average,
    Count,
    CountDistinct,
    Min,
    Max,
}

impl Aggregate {
    pub const ALL: [Aggregate; 6] = [Aggregate::Sum, Aggregate::Average, Aggregate::Count, Aggregate::CountDistinct, Aggregate::Min, Aggregate::Max];

    pub fn label(self) -> &'static str {
        match self {
            Aggregate::Sum => "Sum",
            Aggregate::Average => "Average",
            Aggregate::Count => "Count",
            Aggregate::CountDistinct => "Count Distinct",
            Aggregate::Min => "Min",
            Aggregate::Max => "Max",
        }
    }

    /// Whether the groups' values add up to the whole's, so they can be stacked or cut from a pie.
    pub fn adds_up(self) -> bool { matches!(self, Aggregate::Sum | Aggregate::Count) }

    /// Whether it reads numbers only.
    pub fn numeric(self) -> bool { !matches!(self, Aggregate::Count | Aggregate::CountDistinct) }
}

/// Rows with the same key, as indices into the fetched rows in the order given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group<K> {
    pub key: K,
    pub rows: Vec<u32>,
}

/// Keyed rows as groups, in order of first appearance.
pub fn group<K: Hash + Eq + Clone>(keyed: impl IntoIterator<Item = (K, usize)>) -> Vec<Group<K>> {
    let mut groups: Vec<Group<K>> = Vec::new();
    let mut index: HashMap<K, usize> = HashMap::new();
    for (key, row) in keyed {
        let Ok(row) = u32::try_from(row) else { continue };
        match index.entry(key) {
            Entry::Occupied(e) => groups[*e.get()].rows.push(row),
            Entry::Vacant(e) => {
                groups.push(Group { key: e.key().clone(), rows: vec![row] });
                e.insert(groups.len() - 1);
            }
        }
    }
    groups
}

/// `column`'s values in the rows `members` as one, as SQL has it: NULL is left out, and all NULL is NULL (a count is
/// 0). Whole and exact numbers sum exactly up to 38 digits; an average is a float. Without a column, Count counts rows.
pub fn aggregate(rows: &Rows, members: &[u32], column: Option<usize>, how: Aggregate) -> Value {
    let Some(column) = column else { return if how == Aggregate::Count { count(members.len()) } else { Value::Null } };
    of(members.iter().filter_map(|&r| rows.rows().get(r as usize)?.get(column)), how)
}

/// As [`aggregate`], of the values themselves.
pub(crate) fn of<'a>(values: impl Iterator<Item = &'a Value>, how: Aggregate) -> Value {
    let values = values.filter(|v| **v != Value::Null);
    match how {
        Aggregate::Count => count(values.count()),
        Aggregate::CountDistinct => count(values.map(Same::of).collect::<HashSet<_>>().len()),
        Aggregate::Min => values.filter(|v| number(v)).min_by(|a, b| a.compare(b)).cloned().unwrap_or(Value::Null),
        Aggregate::Max => values.filter(|v| number(v)).max_by(|a, b| a.compare(b)).cloned().unwrap_or(Value::Null),
        Aggregate::Sum => sum(values).0,
        Aggregate::Average => match sum(values) {
            (_, 0) => Value::Null,
            (total, n) => Value::Real(real(&total) / n as f64),
        },
    }
}

fn count(n: usize) -> Value { Value::Integer(i64::try_from(n).unwrap_or(i64::MAX)) }

fn number(value: &Value) -> bool { matches!(value, Value::Integer(_) | Value::Real(_) | Value::Decimal(_)) }

fn real(value: &Value) -> f64 {
    match value { Value::Integer(i) => *i as f64, Value::Real(r) => *r, Value::Decimal(t) => float(t), _ => f64::NAN }
}

/// What makes two values the same one: `1`, `1.0` and `1.00` are.
#[derive(PartialEq, Eq, Hash)]
enum Same<'a> {
    Number(bool, String, &'a str),
    Float(u64),
    Boolean(bool),
    Text(&'a str),
    Blob(&'a [u8]),
}

impl<'a> Same<'a> {
    fn of(value: &'a Value) -> Self {
        match value {
            Value::Integer(i) => Same::Number(*i < 0, digits(i.unsigned_abs().into()), ""),
            Value::Real(r) if r.fract() == 0.0 && r.abs() < 1e15 => Same::Number(*r < 0.0, digits(r.abs() as u128), ""),
            Value::Real(r) => Same::Float(r.to_bits()),
            Value::Decimal(t) => match parts(t) { Some(Exact::Finite(negative, whole, fraction)) => Same::Number(negative, whole.to_owned(), fraction), _ => Same::Text(t) },
            Value::Boolean(b) => Same::Boolean(*b),
            Value::Text(t) => Same::Text(t),
            Value::Blob(b) => Same::Blob(b),
            Value::Null => Same::Text(""),
        }
    }
}

/// A whole number's digits as [`parts`] gives them: none for zero.
fn digits(n: u128) -> String { if n == 0 { String::new() } else { n.to_string() } }

/// A sum as `units` of `10^-scale`.
#[derive(Clone, Copy, Default)]
struct Fixed { units: i128, scale: u32 }

impl Fixed {
    fn of(value: &Value) -> Option<Self> {
        match value {
            Value::Integer(i) => Some(Self { units: (*i).into(), scale: 0 }),
            Value::Decimal(t) => {
                let Some(Exact::Finite(negative, whole, fraction)) = parts(t) else { return None };
                let mut units: i128 = 0;
                for b in whole.bytes().chain(fraction.bytes()) { units = units.checked_mul(10)?.checked_add((b - b'0').into())?; }
                // As many decimals as were written, as PostgreSQL's sum has: 99.70 and 0.30 make 100.00.
                let scale = t.trim().split_once('.').map_or(0, |(_, written)| written.len());
                units = units.checked_mul(10i128.checked_pow(u32::try_from(scale - fraction.len()).ok()?)?)?;
                Some(Self { units: if negative { -units } else { units }, scale: u32::try_from(scale).ok()? })
            }
            _ => None,
        }
    }

    fn add(self, other: Self) -> Option<Self> {
        let scale = self.scale.max(other.scale);
        let at = |f: Self| f.units.checked_mul(10i128.checked_pow(scale - f.scale)?);
        Some(Self { units: at(self)?.checked_add(at(other)?)?, scale })
    }

    /// Its digits with the point `scale` from the end.
    fn text(self) -> String {
        let mut digits = self.units.unsigned_abs().to_string();
        let scale = self.scale as usize;
        if scale > 0 {
            if digits.len() <= scale { digits.insert_str(0, &"0".repeat(scale + 1 - digits.len())); }
            digits.insert(digits.len() - scale, '.');
        }
        if self.units < 0 { digits.insert(0, '-'); }
        digits
    }
}

/// The numbers of `values` summed, and how many there were: exact while all of them are and it fits, else a float.
fn sum<'a>(values: impl Iterator<Item = &'a Value>) -> (Value, usize) {
    let (mut fixed, mut whole) = (Some(Fixed::default()), true);
    // The float sum carries what each addition rounds off (Neumaier).
    let (mut total, mut lost) = (0.0f64, 0.0f64);
    let mut n = 0;
    for value in values.filter(|v| number(v)) {
        n += 1;
        whole &= matches!(value, Value::Integer(_));
        fixed = fixed.and_then(|f| f.add(Fixed::of(value)?));
        let x = real(value);
        let next = total + x;
        lost += if total.abs() >= x.abs() { (total - next) + x } else { (x - next) + total };
        total = next;
    }
    let float = if total.is_finite() { total + lost } else { total };
    let value = match fixed {
        _ if n == 0 => Value::Null,
        Some(f) if whole => i64::try_from(f.units).map_or_else(|_| Value::Decimal(f.text()), Value::Integer),
        Some(f) => Value::Decimal(f.text()),
        None => Value::Real(float),
    };
    (value, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    fn rows(data: Vec<Vec<Value>>) -> Rows {
        let mut rows = Rows::new(["k", "v"].map(|name| Column { name: name.into(), declared: None }).to_vec());
        rows.add(data, false);
        rows
    }

    fn text(s: &str) -> Value { Value::Text(s.into()) }
    fn exact(s: &str) -> Value { Value::Decimal(s.into()) }
    fn all(rows: &Rows) -> Vec<u32> { (0..rows.len() as u32).collect() }
    fn of(values: Vec<Value>, how: Aggregate) -> Value {
        let rows = rows(values.into_iter().map(|v| vec![Value::Null, v]).collect());
        aggregate(&rows, &all(&rows), Some(1), how)
    }

    #[test]
    fn every_aggregate_answers_as_sqlite_does() {
        let values = [Some(5.5), None, Some(-3.25), Some(0.1), Some(0.2), Some(1e15), Some(-1e15), Some(5.5), Some(0.0), None];
        let data: Vec<Vec<Value>> = values.iter().enumerate()
            // Group 2 holds NULLs alone; NULL is a key of its own.
            .map(|(i, v)| vec![if i == 7 { Value::Null } else { Value::Integer([0, 2, 0, 1, 1, 0, 0, 0, 1, 2][i]) }, v.map_or(Value::Null, Value::Real)]).collect();
        let whole: Vec<Vec<Value>> = (0..60).map(|i| vec![Value::Integer(i % 7), if i % 5 == 0 { Value::Null } else { Value::Integer(i * i - 900) }]).collect();
        for data in [data, whole] {
            let db = rusqlite::Connection::open_in_memory().unwrap();
            db.execute_batch("CREATE TABLE t (k, v)").unwrap();
            let sql = |v: &Value| match v { Value::Integer(i) => rusqlite::types::Value::Integer(*i), Value::Real(r) => rusqlite::types::Value::Real(*r), _ => rusqlite::types::Value::Null };
            for row in &data { db.execute("INSERT INTO t VALUES (?, ?)", [sql(&row[0]), sql(&row[1])]).unwrap(); }
            let rows = rows(data);
            let groups = group(rows.rows().iter().enumerate().map(|(i, r)| (r[0].display().into_owned(), i)));
            for (how, name) in [(Aggregate::Sum, "SUM(v)"), (Aggregate::Average, "AVG(v)"), (Aggregate::Count, "COUNT(v)"), (Aggregate::CountDistinct, "COUNT(DISTINCT v)"), (Aggregate::Min, "MIN(v)"), (Aggregate::Max, "MAX(v)")] {
                let mut found = 0;
                let mut query = db.prepare(&format!("SELECT COALESCE(CAST(k AS TEXT), 'NULL'), {name} FROM t GROUP BY k")).unwrap();
                let answers = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, rusqlite::types::Value>(1)?))).unwrap();
                for (key, theirs) in answers.map(Result::unwrap) {
                    let mine = aggregate(&rows, &groups.iter().find(|g| g.key == key).unwrap().rows, Some(1), how);
                    assert_eq!(sql(&mine), theirs, "{name} of {key}");
                    found += 1;
                }
                assert_eq!(found, groups.len(), "{name}");
            }
        }
    }

    #[test]
    fn groups_keep_their_order_and_their_rows() {
        let groups = group([("b", 4), ("a", 1), ("b", 0), ("c", 3), ("a", 2)]).into_iter().map(|g| (g.key, g.rows)).collect::<Vec<_>>();
        assert_eq!(groups, [("b", vec![4, 0]), ("a", vec![1, 2]), ("c", vec![3])]);
        assert!(group(Vec::<((), usize)>::new()).is_empty());
    }

    #[test]
    fn exact_numbers_sum_exactly() {
        assert_eq!(of(vec![exact("0.1"), exact("0.2"), Value::Integer(1)], Aggregate::Sum), exact("1.3"));
        assert_eq!(of(vec![exact("99.70"), exact("-0.30"), exact("0.60")], Aggregate::Sum), exact("100.00"), "the decimals written");
        assert_eq!(of(vec![exact("-0.05"), exact("0.049")], Aggregate::Sum), exact("-0.001"));
        assert_eq!(of(vec![exact("12345678901234567890.01"), exact("0.99")], Aggregate::Sum), exact("12345678901234567891.00"));
        assert_eq!(of(vec![Value::Integer(i64::MAX), Value::Integer(1)], Aggregate::Sum), exact("9223372036854775808"), "past 64 bits");
        // Past what fits: a float, not a wrong digit.
        let Value::Real(r) = of(vec![exact(&"9".repeat(39)), Value::Integer(1)], Aggregate::Sum) else { panic!("a float") };
        assert!((r / 1e39 - 1.0).abs() < 1e-12);
        assert!(matches!(of(vec![exact("NaN"), Value::Integer(1)], Aggregate::Sum), Value::Real(r) if r.is_nan()), "as PostgreSQL has it");
    }

    #[test]
    fn min_max_and_distinct_go_by_value() {
        let values = || vec![exact("10.50"), exact("9.5"), exact("10.5"), Value::Integer(10), exact("-0.0"), Value::Integer(0)];
        assert_eq!(of(values(), Aggregate::Max), exact("10.5"));
        assert!(matches!(of(values(), Aggregate::Min), Value::Integer(0) | Value::Decimal(_)));
        assert_eq!(of(values(), Aggregate::CountDistinct), Value::Integer(4), "10.50 is 10.5 and -0.0 is 0");
        assert_eq!(of(vec![text("a"), text("a"), text("")], Aggregate::CountDistinct), Value::Integer(2));
        assert_eq!(of(vec![text("a")], Aggregate::Sum), Value::Null, "no number to sum");
    }

    #[test]
    fn rows_are_counted_without_a_column() {
        let rows = rows(vec![vec![Value::Null, Value::Null]; 3]);
        assert_eq!(aggregate(&rows, &all(&rows), None, Aggregate::Count), Value::Integer(3));
        assert_eq!(aggregate(&rows, &all(&rows), Some(1), Aggregate::Count), Value::Integer(0));
        assert_eq!(aggregate(&rows, &all(&rows), None, Aggregate::Sum), Value::Null);
    }
}
