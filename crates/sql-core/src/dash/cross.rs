//! What the charts of a dashboard have in common: dates pointed at in one are marked in all, figures are read at them, and
//! what is picked in one filters the others by the column's name.
use std::collections::HashSet;

use crate::{chart::{Axis, Kind, Plot, Shape, Spot, full, plain}, dates, mark::{Marked, rows_behind}, result::{Rows, Value}, statement::Statement};

/// Days since 1970-01-01 in the time the rows show, from one up to another; one moment when they are the same.
pub type Days = (f64, f64);

/// The least part of a day told apart: a millisecond.
const MOMENT: f64 = 1.0 / 86_400_000.0;

/// The most figures a list shows.
pub const FIGURES: usize = 8;

/// A measure at one period.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Figure { pub name: String, pub value: String, pub change: Option<String> }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    /// The period, when they are of one.
    pub of: Option<String>,
    /// The one before, which each change is from.
    pub against: Option<String>,
    pub list: Vec<Figure>,
    /// Measures past [`FIGURES`].
    pub more: usize,
}

/// `text` with its thousands apart, when it is a plain number.
pub fn grouped(text: &str) -> String {
    let (sign, rest) = text.split_at_checked(1).filter(|(sign, _)| matches!(*sign, "-" | "+")).unwrap_or(("", text));
    let (whole, part) = rest.split_once('.').map_or((rest, None), |(a, b)| (a, Some(b)));
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || part.is_some_and(|p| !digits(p)) { return text.to_owned(); }
    let mut out = sign.to_owned();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) { out.push(','); }
        out.push(c);
    }
    if let Some(part) = part { out.push('.'); out.push_str(part); }
    out
}

impl Plot {
    /// The dates `spot` stands for: its whole period, or its moment.
    pub fn days_at(&self, spot: Spot) -> Option<Days> {
        if let Some(period) = self.period {
            let n = self.first + match spot { Spot::X(x) => x.round() as i64, Spot::Cell(x, _) => x as i64, Spot::Slice(_) => return None };
            return Some((period.start(n), period.start(n + 1)));
        }
        match spot { Spot::X(x) if self.axis == Axis::Date => Some((x + self.shift, x + self.shift)), _ => None }
    }

    /// The places that hold `days`, or lie in them; none when this chart has other dates, or none.
    pub fn on_days(&self, (from, to): Days) -> Option<Marked> {
        if self.shape != Shape::Axes || self.problem.is_some() { return None; }
        if let Some(period) = self.period {
            let Axis::Labels(names) = &self.axis else { return None };
            let last = names.len() as i64 - 1;
            let (a, b) = (period.of(from) - self.first, period.of((to - MOMENT).max(from)) - self.first);
            if b < 0 || a > last || last < 0 { return None; }
            return Some(Marked { from: Spot::X(a.max(0) as f64), to: Spot::X(b.min(last) as f64), series: None });
        }
        if self.axis != Axis::Date { return None; }
        let (from, to) = (from - self.shift, to - self.shift);
        let mut held = self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0)).filter(|x| *x >= from && if to > from { *x < to - MOMENT } else { *x <= from + MOMENT });
        let first = held.next()?;
        let (a, b) = held.fold((first, first), |(a, b), x| (a.min(x), b.max(x)));
        Some(Marked { from: Spot::X(a), to: Spot::X(b), series: None })
    }

    /// Each series' value at the last place within `at`, or else at the last whole period, and its change from the
    /// place before.
    pub fn figures(&self, at: Option<Days>, now: f64) -> Figures {
        let mut xs: Vec<f64> = self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0)).collect();
        xs.sort_by(f64::total_cmp);
        xs.dedup();
        let dated = self.period.is_some() || self.axis == Axis::Date;
        let pointed = at.and_then(|d| self.on_days(d)).and_then(|m| m.span()).and_then(|(a, b)| xs.iter().rposition(|x| *x >= a && *x <= b));
        // Part of a month is less than a month.
        let runs = |x: f64| self.period.is_some_and(|p| now + self.shift < p.start(self.first + x as i64 + 1));
        let at = pointed.or_else(|| match xs.len() { 0 => None, _ if !dated => Some(0), n if n > 1 && runs(xs[n - 1]) => Some(n - 2), n => Some(n - 1) });
        let Some(at) = at else { return Figures::default() };
        let before = at.checked_sub(1).filter(|_| dated).map(|i| xs[i]).filter(|b| self.period.is_none() || *b == xs[at] - 1.0);
        let value = |i: usize, x: f64| {
            let s = self.series.get(i)?;
            let n = s.points.iter().position(|p| p.0 == x)?;
            let text = match s.values.get(n) { Some(Value::Null) => return None, Some(v) => full(v, s.points[n].1), None => plain(s.points[n].1) };
            Some((s.points[n].1 - s.from.get(n).unwrap_or(&0.0), text))
        };
        let list = self.series.iter().enumerate().take(FIGURES).map(|(i, s)| {
            let now = value(i, xs[at]);
            let change = now.as_ref().zip(before.and_then(|b| value(i, b))).map(|((now, _), (was, _))| {
                let by = now - was;
                // Its digits, without those a float adds.
                let by = if by.abs() >= 1.0 { (by * 100.0).round() / 100.0 } else { (by * 10_000.0).round() / 10_000.0 };
                format!("{}{}", if by > 0.0 { "+" } else { "" }, grouped(&plain(by)))
            });
            Figure { name: s.name.clone(), value: now.map_or("–".into(), |(v, text)| grouped(&if text.contains('.') { plain((v * 10_000.0).round() / 10_000.0) } else { text })), change }
        }).collect();
        Figures { of: dated.then(|| self.x_label(xs[at])), against: before.map(|b| self.x_label(b)), list, more: self.series.len().saturating_sub(FIGURES) }
    }

    /// The colours' names, where a chart has more than one: the line under its title.
    pub fn names(&self) -> Vec<(usize, &str)> { if self.shape == Shape::Axes && self.series.len() > 1 { self.series.iter().enumerate().map(|(i, s)| (i, s.name.as_str())).collect() } else { Vec::new() } }
}

/// Which rows a pick leaves, by one column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Which { Values(HashSet<String>), Days(Days) }

/// What was picked in one chart.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    /// The chart it was picked in, which keeps all its rows.
    pub tile: usize,
    pub mark: Marked,
    /// Its columns and value, for the heading: `country`, `Germany`.
    pub of: String,
    pub name: String,
    pub(crate) columns: Vec<(String, Which)>,
}

fn key(value: &Value) -> String { if *value == Value::Null { "\0".into() } else { value.display().into_owned() } }

/// The dates of a value, its UTC offset added.
fn day(value: &Value) -> Option<f64> { if let Value::Text(t) = value { dates::local(t).map(|(at, offset)| at + offset) } else { None } }

/// What `mark` picks in the chart of `s`; or, with `series` alone, that series.
pub(crate) fn pick(tile: usize, s: &Statement, mark: Option<Marked>, series: Option<usize>) -> Result<Pick, &'static str> {
    let (Some(chart), Some(plot)) = (&s.chart, &s.plot) else { return Err("Only a chart can be picked in") };
    if plot.problem.is_some() { return Err("This chart draws nothing"); }
    if matches!(plot.kind, Kind::Histogram | Kind::Scatter | Kind::Number) || mark.is_some() && plot.shape == Shape::Axes && plot.axis == Axis::Number { return Err("Pick a category, a slice, a date or a series"); }
    let whole = Marked { from: Spot::X(plot.x.0), to: Spot::X(plot.x.1), series };
    let marked = mark.unwrap_or(whole);
    let behind: Vec<usize> = rows_behind(chart, plot, &marked, &s.rows, &s.order).into_iter().map(|r| r as usize).collect();
    let values = |column: usize| behind.iter().filter_map(|r| s.rows.rows().get(*r)?.get(column)).map(key).collect::<HashSet<_>>();
    let title = |column: usize| s.rows.columns().get(column).map(|c| c.name.clone()).unwrap_or_default();
    let days = |from: Spot, to: Spot| plot.days_at(from).zip(plot.days_at(to)).map(|(a, b)| (a.0.min(b.0), a.1.max(b.1)));
    let mut columns = Vec::new();
    if let Shape::Table(t) = &plot.shape {
        // What tells the marked lines and columns from the others; the totals leave everything.
        let (deep, across) = t.told_apart(&marked);
        columns.extend(chart.levels().into_iter().take(deep).chain(chart.across().filter(|_| across)).map(|c| (title(c), Which::Values(values(c)))));
    } else if let Some(mark) = mark {
        let which = days(mark.from, mark.to).map_or_else(|| Which::Values(values(chart.x)), Which::Days);
        columns.push((title(chart.x), which));
    }
    // A heatmap's lines and a chart's series are the series column's values.
    let split = chart.split().filter(|_| series.is_some() || marked.series.is_some() || matches!(plot.shape, Shape::Grid(_)));
    if let Some(split) = split { columns.push((title(split), Which::Values(values(split)))); }
    if behind.is_empty() || columns.is_empty() { return Err("Nothing is there to pick"); }
    let name = match (mark, series) { (Some(mark), _) => plot.mark_name(&mark), (None, Some(i)) => plot.series.get(i).map(|s| s.name.clone()), _ => None }.ok_or("Nothing is there to pick")?;
    Ok(Pick { tile, mark: marked, of: columns.iter().map(|c| c.0.clone()).collect::<Vec<_>>().join(", "), name, columns })
}

/// The rows of `rows` that `picks` leave, in `order`; and the first column they have none of. Picks of the same columns are
/// either, those of different columns both.
pub(crate) fn left<'a>(rows: &Rows, order: &[usize], picks: impl Iterator<Item = &'a Pick>) -> (Vec<usize>, Option<String>) {
    let mut missing = None;
    // For each set of columns, what any pick of them asks of each.
    type Asked<'a> = Vec<(usize, &'a Which)>;
    let mut tests: Vec<(&str, Vec<Asked>)> = Vec::new();
    for pick in picks {
        let mut test = Vec::new();
        for (name, which) in &pick.columns {
            match rows.columns().iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
                Some(at) => test.push((at, which)),
                None => { missing.get_or_insert_with(|| name.clone()); }
            }
        }
        if test.is_empty() { continue; }
        match tests.iter_mut().find(|(of, _)| *of == pick.of) { Some((_, any)) => any.push(test), None => tests.push((&pick.of, vec![test])) }
    }
    let one = |row: &Vec<Value>, (at, which): &(usize, &Which)| row.get(*at).is_some_and(|v| match which {
        Which::Values(set) => set.contains(&key(v)),
        Which::Days((from, to)) => day(v).is_some_and(|d| d >= from - MOMENT && if to > from { d < to - MOMENT } else { d <= from + MOMENT }),
    });
    let holds = |row: &Vec<Value>| tests.iter().all(|(_, any)| any.iter().any(|test| test.iter().all(|t| one(row, t))));
    (order.iter().copied().filter(|r| rows.rows().get(*r).is_some_and(holds)).collect(), missing)
}

/// The periods charts of the same dates reach over together, for each that has dates: an axis stays as long while picks
/// leave fewer rows.
pub(crate) fn shared(plots: &[&Plot]) -> Vec<Option<(i64, i64)>> {
    let of = |p: &Plot| p.period.filter(|_| p.problem.is_none()).map(|period| (period, p.first, p.first + if let Axis::Labels(names) = &p.axis { names.len() as i64 } else { 1 } - 1));
    let all: Vec<_> = plots.iter().map(|p| of(p)).collect();
    all.iter().map(|one| {
        let (period, first, last) = (*one)?;
        Some(all.iter().flatten().filter(|o| o.0 == period).fold((first, last), |s, o| (s.0.min(o.1), s.1.max(o.2))))
    }).collect()
}
