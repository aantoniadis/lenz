//! A result as a chart: its settings, and the points and axis ranges both adapters draw, computed from the fetched
//! rows in the grid's view once per change of the rows, the view or the settings.
use crate::result::{Rows, Value};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bar,
    Line,
    Scatter,
    /// The Y columns' values counted in equal bins; X is not used.
    Histogram,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Bar, Kind::Line, Kind::Scatter, Kind::Histogram];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Bar => "Bar",
            Kind::Line => "Line",
            Kind::Scatter => "Scatter",
            Kind::Histogram => "Histogram",
        }
    }
}

/// What a chart plots: its kind, the X column, the Y columns, and a column whose values split the rows into series.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chart {
    pub kind: Kind,
    pub x: usize,
    pub ys: Vec<usize>,
    pub series: Option<usize>,
}

/// Why a column cannot be a Y column.
pub const NOT_NUMERIC: &str = "Not numeric: a chart plots numbers";
/// The most series a chart draws; rows of further series values are not plotted.
pub const MAX_SERIES: usize = 16;
/// A histogram's bins.
pub const BINS: usize = 20;
/// The most categories a chart draws over labels, in order of first appearance; rows of later ones are not plotted.
pub const MAX_CATEGORIES: usize = 1000;

/// How the X axis reads its values.
#[derive(Clone, Debug, PartialEq)]
pub enum Axis {
    Number,
    /// Days since 1970-01-01 in UTC, from `YYYY-MM-DD` text with an optional time and UTC offset.
    Date,
    /// Categories in order of first appearance, at 0, 1, 2…
    Labels(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub points: Vec<(f64, f64)>,
}

/// A chart ready to draw: its series, axis ranges and the rows it plots.
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub kind: Kind,
    pub series: Vec<Series>,
    pub axis: Axis,
    pub x: (f64, f64),
    pub y: (f64, f64),
    /// Fetched rows that gave at least one point.
    pub plotted: usize,
    /// Categories past [`MAX_CATEGORIES`], not drawn.
    pub more: usize,
    /// The first date's UTC offset, in days: dates are placed in UTC and labelled in the time the rows show.
    pub shift: f64,
    /// Why nothing can be drawn: no Y column, or one that is not numeric.
    pub problem: Option<&'static str>,
}

/// The values under the pointer: the X position snapped to the nearest category or point, its label, and each
/// series' value there.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub x: f64,
    pub label: String,
    /// By series index.
    pub values: Vec<(usize, f64)>,
}

/// Whether column `i` holds only numbers among its fetched values, and at least one.
pub fn numeric(rows: &Rows, i: usize) -> bool { rows.only_numbers(i) }

/// Why a result's fetched rows cannot be charted, if not.
pub const NO_NUMBERS: &str = "No numeric column to chart";

/// Whether a chart can be guessed for these rows: one with at least one numeric column.
pub fn chartable(rows: &Rows) -> Result<(), &'static str> {
    if (0..rows.columns().len()).any(|i| numeric(rows, i)) { Ok(()) } else { Err(NO_NUMBERS) }
}

/// About `n` round values (1, 2 or 5 times a power of ten apart) from `lo` to `hi`, both included when they are
/// multiples of the step, as [`nice`] makes them.
pub fn ticks((lo, hi): (f64, f64), n: usize) -> Vec<f64> {
    let step = step((lo, hi), n);
    if step.is_nan() || step <= 0.0 || !lo.is_finite() || !hi.is_finite() { return vec![lo, hi]; }
    let first = (lo / step).ceil() as i64;
    let last = (hi / step + 1e-9).floor() as i64;
    (first..=last).take(64).map(|k| k as f64 * step).map(|v| if v.abs() < step * 1e-9 { 0.0 } else { v }).collect()
}

/// The 1-2-5 step for about `n` intervals over the range.
fn step((lo, hi): (f64, f64), n: usize) -> f64 {
    let raw = (hi - lo) / n.max(1) as f64;
    if raw.is_nan() || raw <= 0.0 || !raw.is_finite() { return 0.0; }
    let power = 10f64.powf(raw.log10().floor());
    let off = |s: f64| (s / raw).ln().abs();
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|m| m * power).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap_or(power)
}

/// The range widened to multiples of its 1-2-5 step for about `n` intervals, so gridlines meet its ends.
pub fn nice((lo, hi): (f64, f64), n: usize) -> (f64, f64) {
    let step = step((lo, hi), n);
    if step.is_nan() || step <= 0.0 { return (lo, hi); }
    ((lo / step + 1e-9).floor() * step, (hi / step - 1e-9).ceil() * step)
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(i) => Some(*i as f64),
        Value::Real(r) if r.is_finite() => Some(*r),
        Value::Decimal(t) => Some(crate::result::float(t)).filter(|r| r.is_finite()),
        _ => None,
    }
}

/// Days since 1970-01-01 in UTC of `YYYY-MM-DD`, with an optional `[T ]HH:MM[:SS[.fff]]` as a fraction of the day
/// and a UTC offset after it (`Z`, `±HH`, `±HH:MM`, `±HHMM`, `±HH:MM:SS`, as PostgreSQL's `timestamptz` and DuckDB's
/// `TIMESTAMPTZ` print).
pub fn date(text: &str) -> Option<f64> { local(text).map(|(at, _)| at) }

/// A date in UTC, in days since 1970-01-01, and its UTC offset in days (0 without one). Seconds are summed before
/// the one division, so one instant written with two offsets is one value.
fn local(text: &str) -> Option<(f64, f64)> {
    let b = text.as_bytes();
    if b.len() < 10 || !b[..10].is_ascii() || b[4] != b'-' || b[7] != b'-' { return None; }
    let num = |s: &str| s.parse::<i64>().ok().filter(|_| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()));
    let (y, m, d) = (num(text.get(0..4)?)?, num(text.get(5..7)?)?, num(text.get(8..10)?)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let rest = text.get(10..)?;
    let (time, offset) = if rest.is_empty() { (0.0, 0.0) } else {
        let rest = rest.strip_prefix(['T', ' '])?;
        let (clock, zone) = match rest.find(['Z', '+', '-']) {
            Some(at) => rest.split_at(at),
            None => (rest, ""),
        };
        let mut parts = clock.split(':');
        let h = num(parts.next()?)? as f64;
        let min = num(parts.next()?)? as f64;
        let s = match parts.next() {
            None => 0.0,
            Some(s) if !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit() || c == b'.') => s.parse::<f64>().ok()?,
            Some(_) => return None,
        };
        if parts.next().is_some() { return None; }
        let offset = match zone.as_bytes().first() {
            None => 0.0,
            Some(b'Z') if zone.len() == 1 => 0.0,
            Some(sign @ (b'+' | b'-')) => {
                let digits = zone.get(1..)?;
                let fields: Vec<&str> = if digits.contains(':') { digits.split(':').collect() }
                    else if digits.len() == 4 { vec![digits.get(0..2)?, digits.get(2..4)?] } else { vec![digits] };
                if fields.len() > 3 || fields.iter().any(|f| f.len() != 2) { return None; }
                let seconds = fields.iter().zip([3600.0, 60.0, 1.0]).map(|(f, unit)| num(f).map(|n| n as f64 * unit)).sum::<Option<f64>>()?;
                if *sign == b'-' { -seconds } else { seconds }
            }
            Some(_) => return None,
        };
        (h * 3600.0 + min * 60.0 + s, offset)
    };
    Some(((days(y, m, d) as f64 * 86_400.0 + time - offset) / 86_400.0, offset / 86_400.0))
}

/// Days from 1970-01-01 to a civil date (H. Hinnant's algorithm).
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A number short enough for an axis label.
pub fn short(v: f64) -> String {
    if v != 0.0 && (v.abs() >= 1e6 || v.abs() < 1e-3) { return format!("{v:.2e}"); }
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

impl Chart {
    /// A first chart for a result: X the first column that is not numeric (else the first), Y the numeric columns
    /// besides it; a line over numbers or dates, bars over labels. A lone numeric column is a histogram of it.
    pub fn guess(rows: &Rows) -> Self {
        let width = rows.columns().len();
        let x = (0..width).find(|&i| !numeric(rows, i)).unwrap_or(0);
        let ys: Vec<usize> = (0..width).filter(|&i| i != x && numeric(rows, i)).collect();
        if ys.is_empty() && let Some(y) = (0..width).find(|&i| numeric(rows, i)) {
            return Self { kind: Kind::Histogram, x, ys: vec![y], series: None };
        }
        let kind = match axis_of(rows, x) {
            Axis::Labels(_) => Kind::Bar,
            _ => Kind::Line,
        };
        Self { kind, x, ys, series: None }
    }

    /// Why column `y` cannot be a Y column of this chart, if not.
    pub fn y_ready(&self, rows: &Rows, y: usize) -> Result<(), &'static str> {
        if y >= rows.columns().len() { return Err("No such column"); }
        if y == self.x && self.kind != Kind::Histogram { return Err("This is the X column"); }
        if !numeric(rows, y) { return Err(NOT_NUMERIC); }
        Ok(())
    }

    /// Draws as `kind`: the X column leaves the Y columns unless a histogram, which does not use X.
    pub fn set_kind(&mut self, kind: Kind) {
        self.kind = kind;
        if kind != Kind::Histogram { self.ys.retain(|&y| y != self.x); }
    }

    /// Plots over column `x`, which leaves the Y columns.
    pub fn set_x(&mut self, x: usize) {
        self.x = x;
        if self.kind != Kind::Histogram { self.ys.retain(|&y| y != x); }
    }

    /// Plots column `y`, or stops plotting it.
    pub fn toggle_y(&mut self, y: usize) {
        match self.ys.iter().position(|c| *c == y) {
            Some(at) => { self.ys.remove(at); }
            None => { self.ys.push(y); self.ys.sort_unstable(); }
        }
    }

    /// Why this chart cannot be drawn, if not.
    pub fn ready(&self, rows: &Rows) -> Result<(), &'static str> {
        if self.ys.is_empty() { return Err("Choose a Y column"); }
        if self.ys.iter().any(|&y| !numeric(rows, y)) { return Err(NOT_NUMERIC); }
        Ok(())
    }

    /// The points of the rows `order` (fetched rows, in the grid's view order).
    pub fn plot(&self, rows: &Rows, order: &[usize]) -> Plot {
        let all = rows.rows();
        let axis = if self.kind == Kind::Bar { Axis::Labels(Vec::new()) } else { axis_of(rows, self.x) };
        let mut labels: Vec<String> = Vec::new();
        // Each label's index, so a category is found in one step however many there are.
        let mut index: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut more = 0;
        let mut shift = None;
        let mut keys: Vec<String> = Vec::new();
        // Per series key, then per Y column.
        let mut points: Vec<Vec<Vec<(f64, f64)>>> = Vec::new();
        let mut plotted = 0;
        for &r in order {
            let Some(row) = all.get(r) else { continue };
            let key = self.series.and_then(|s| row.get(s)).map(|v| v.display().into_owned()).unwrap_or_default();
            let k = match keys.iter().position(|k| *k == key) {
                Some(k) => k,
                None if keys.len() < MAX_SERIES => { keys.push(key); points.push(vec![Vec::new(); self.ys.len()]); keys.len() - 1 }
                None => continue,
            };
            let x = match (&axis, row.get(self.x)) {
                _ if self.kind == Kind::Histogram => Some(0.0),
                (Axis::Number, Some(v)) => number(v),
                (Axis::Date, Some(Value::Text(t))) => local(t).map(|(at, offset)| { shift.get_or_insert(offset); at }),
                (Axis::Labels(_), Some(v)) => {
                    let label = v.display();
                    match index.get(label.as_ref()) {
                        // A category past the cap: counted once, not drawn.
                        Some(&usize::MAX) => None,
                        Some(&at) => Some(at as f64),
                        None if labels.len() < MAX_CATEGORIES => {
                            index.insert(label.clone().into_owned(), labels.len());
                            labels.push(label.into_owned());
                            Some((labels.len() - 1) as f64)
                        }
                        None => {
                            index.insert(label.into_owned(), usize::MAX);
                            more += 1;
                            None
                        }
                    }
                }
                _ => None,
            };
            let Some(x) = x else { continue };
            let mut any = false;
            for (n, &y) in self.ys.iter().enumerate() {
                if let Some(y) = row.get(y).and_then(number) {
                    points[k][n].push((x, y));
                    any = true;
                }
            }
            plotted += usize::from(any);
        }
        let names = |k: usize, n: usize| {
            let column = &rows.columns()[self.ys[n]].name;
            match self.series {
                None => column.clone(),
                Some(_) if self.ys.len() == 1 => keys[k].clone(),
                Some(_) => format!("{column} · {}", keys[k]),
            }
        };
        let mut series: Vec<Series> = Vec::new();
        for (k, by_y) in points.into_iter().enumerate() {
            for (n, mut p) in by_y.into_iter().enumerate() {
                if self.kind == Kind::Line { p.sort_by(|a, b| a.0.total_cmp(&b.0)); }
                series.push(Series { name: names(k, n), points: p });
            }
        }
        let axis = match axis { Axis::Labels(_) => Axis::Labels(labels), other => other };
        let (x, y) = match self.kind {
            Kind::Histogram => histogram(&mut series),
            _ => (range(series.iter().flat_map(|s| s.points.iter().map(|p| p.0))), range(series.iter().flat_map(|s| s.points.iter().map(|p| p.1)))),
        };
        let (x, y) = match (&axis, self.kind) {
            (_, Kind::Histogram) => (x, y),
            (Axis::Labels(l), _) => ((-0.5, l.len().max(1) as f64 - 0.5), y),
            _ => (pad(x), y),
        };
        let y = if matches!(self.kind, Kind::Bar | Kind::Histogram) { (y.0.min(0.0), y.1.max(0.0)) } else { y };
        let problem = self.ready(rows).err();
        let axis = if self.kind == Kind::Histogram { Axis::Number } else { axis };
        Plot { kind: self.kind, series, axis, x, y: nice(pad(y), 5), plotted, more, shift: shift.unwrap_or(0.0), problem }
    }
}

/// The values' smallest and largest, or (0, 0) for none.
fn range(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold(None, |r: Option<(f64, f64)>, v| Some(r.map_or((v, v), |(a, b)| (a.min(v), b.max(v))))).unwrap_or((0.0, 0.0))
}

/// A range of one value widened, so it has a length.
fn pad((a, b): (f64, f64)) -> (f64, f64) {
    if a < b { (a, b) } else { (a - 1.0, b + 1.0) }
}

/// Replaces each series' points with its values' counts in [`BINS`] bins over the values' range: the bins' centers
/// and counts. Returns the X and Y ranges.
fn histogram(series: &mut [Series]) -> ((f64, f64), (f64, f64)) {
    let (lo, hi) = pad(range(series.iter().flat_map(|s| s.points.iter().map(|p| p.1))));
    let width = (hi - lo) / BINS as f64;
    let mut top = 0.0f64;
    for s in series.iter_mut() {
        let mut counts = [0usize; BINS];
        for &(_, v) in &s.points { counts[(((v - lo) / width) as usize).min(BINS - 1)] += 1; }
        s.points = counts.iter().enumerate().map(|(i, &c)| (lo + width * (i as f64 + 0.5), c as f64)).collect();
        top = top.max(counts.iter().copied().max().unwrap_or(0) as f64);
    }
    ((lo, hi), (0.0, top))
}

/// How column `x`'s fetched values read as an axis: numbers, dates, else labels.
fn axis_of(rows: &Rows, x: usize) -> Axis {
    if numeric(rows, x) { return Axis::Number; }
    let mut any = false;
    for row in rows.rows() {
        match row.get(x) {
            Some(Value::Text(t)) if date(t).is_some() => any = true,
            Some(Value::Null) | None => {}
            _ => return Axis::Labels(Vec::new()),
        }
    }
    if any { Axis::Date } else { Axis::Labels(Vec::new()) }
}

impl Plot {
    /// The X axis' label at `v`: a number, a date, or the nearest category.
    pub fn x_label(&self, v: f64) -> String {
        match &self.axis {
            Axis::Number => short(v),
            Axis::Date => {
                let (y, m, d) = civil((v + self.shift).floor() as i64);
                format!("{y:04}-{m:02}-{d:02}")
            }
            Axis::Labels(labels) => labels.get(v.round().max(0.0) as usize).cloned().unwrap_or_default(),
        }
    }

    pub fn y_label(&self, v: f64) -> String { short(v) }

    /// The categories or points nearest X position `x`, and each series' value there; `None` with nothing plotted.
    pub fn hover(&self, x: f64) -> Option<Hover> {
        let at = match (&self.axis, self.kind) {
            (Axis::Labels(labels), _) if !labels.is_empty() => x.round().clamp(0.0, labels.len() as f64 - 1.0),
            _ => {
                let mut best: Option<f64> = None;
                for s in &self.series {
                    // A line's points are sorted by X, so its nearest is found by halves.
                    let near = if self.kind == Kind::Line {
                        let i = s.points.partition_point(|p| p.0 < x);
                        [i.checked_sub(1), Some(i)].into_iter().flatten().filter_map(|i| s.points.get(i)).map(|p| p.0)
                            .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
                    } else {
                        s.points.iter().map(|p| p.0).min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
                    };
                    if let Some(n) = near && best.is_none_or(|b| (n - x).abs() < (b - x).abs()) { best = Some(n); }
                }
                best?
            }
        };
        let values: Vec<(usize, f64)> = self.series.iter().enumerate()
            .filter_map(|(i, s)| s.points.iter().find(|p| p.0 == at).map(|p| (i, p.1))).collect();
        if values.is_empty() { return None; }
        let label = match self.kind {
            Kind::Histogram => {
                let half = (self.x.1 - self.x.0) / BINS as f64 / 2.0;
                format!("{} to {}", short(at - half), short(at + half))
            }
            _ => self.x_label(at),
        };
        Some(Hover { x: at, label, values })
    }

    /// The line under the chart: what it plots.
    pub fn summary(&self) -> String {
        let rows = format!("{} chart · plotted {} {}", self.kind.label(), self.plotted, if self.plotted == 1 { "row" } else { "rows" });
        if self.more == 0 { return rows; }
        format!("{rows} · first {MAX_CATEGORIES} categories, {} more not drawn", self.more)
    }
}

/// Series `i`'s colour from the theme: its accent, then the terminal palette's blue, green, yellow, magenta, cyan, red.
pub fn color(palette: &lenz_content::theme::Palette, i: usize) -> u32 {
    let t = &palette.terminal;
    [palette.accent, t[4], t[2], t[3], t[5], t[6], t[1]][i % 7]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Column;

    fn rows(columns: &[&str], data: Vec<Vec<Value>>) -> Rows {
        let mut rows = Rows::new(columns.iter().map(|c| Column { name: (*c).to_owned(), declared: None }).collect());
        rows.add(data, false);
        rows
    }

    fn text(s: &str) -> Value { Value::Text(s.into()) }

    #[test]
    fn dates_read_and_print_as_days() {
        assert_eq!(date("1970-01-01"), Some(0.0));
        assert_eq!(date("2000-03-01"), Some(11_017.0));
        assert_eq!(date("2026-12-07 12:00"), Some(days(2026, 12, 7) as f64 + 0.5));
        assert_eq!(date("2026-12-07T06:00:00Z"), Some(days(2026, 12, 7) as f64 + 0.25));
        for bad in ["2026-13-01", "2026-1-01", "hello", "2026-12-07x", "", "2026-01-0é", "2026-é-01"] { assert_eq!(date(bad), None, "{bad}"); }
        assert_eq!(civil(days(1999, 12, 31)), (1999, 12, 31));
        assert_eq!(civil(days(2024, 2, 29)), (2024, 2, 29));
    }

    #[test]
    fn dates_with_a_utc_offset_are_dates_placed_in_utc_and_labelled_as_shown() {
        let day = |y, m, d| days(y, m, d) as f64;
        assert_eq!(date("2024-01-15 10:00:00+00"), Some(day(2024, 1, 15) + 10.0 / 24.0));
        assert_eq!(date("2024-01-15 10:00:00.123+01"), date("2024-01-15T09:00:00.123Z"));
        assert_eq!(date("2024-01-15T10:00:00+01:00"), date("2024-01-15 09:00Z"));
        assert_eq!(date("2024-01-15 10:00+0100"), date("2024-01-15 09:00"));
        assert_eq!(date("2024-01-15 00:00:00-05:30"), Some(day(2024, 1, 15) + 5.5 / 24.0));
        assert_eq!(date("1880-01-01 00:00:00+00:53:28"), Some(day(1880, 1, 1) - (53.0 * 60.0 + 28.0) / 86_400.0));
        for bad in ["2024-01-15 10:00:00+1", "2024-01-15 10:00:00+01:00:00:00", "2024-01-15 10:00:00 UTC", "2024-01-15 10:00:00+ab",
            "2024-01-15 10:00:00ZZ", "2024-01-15 10:00:00:00", "2024-01-15 10:"] {
            assert_eq!(date(bad), None, "{bad}");
        }
        // A timestamptz column: a line in time order, its labels the dates the rows show.
        let at = |d: u32| text(&format!("2024-01-{d:02} 00:30:00+01"));
        let r = rows(&["at", "n"], (0..5).map(|d| vec![at(15 - d), Value::Integer(i64::from(d))]).collect());
        let chart = Chart::guess(&r);
        assert_eq!(chart.kind, Kind::Line);
        let plot = chart.plot(&r, &(0..r.len()).collect::<Vec<_>>());
        assert_eq!(plot.axis, Axis::Date);
        let xs: Vec<f64> = plot.series[0].points.iter().map(|p| p.0).collect();
        assert!(xs.windows(2).all(|w| w[0] < w[1]), "in time order");
        assert_eq!(plot.x_label(xs[0]), "2024-01-11", "the shown date, not UTC's 2024-01-10");
    }

    #[test]
    fn exact_numbers_chart_as_numbers() {
        let decimal = |s: &str| Value::Decimal(s.into());
        let r = rows(&["day", "total"], vec![vec![text("Mon"), decimal("10.50")], vec![text("Tue"), decimal("NaN")], vec![text("Wed"), decimal("1.25")]]);
        assert_eq!(chartable(&r), Ok(()));
        let chart = Chart::guess(&r);
        assert_eq!((chart.kind, chart.ys.as_slice()), (Kind::Bar, &[1][..]));
        let plot = chart.plot(&r, &[0, 1, 2]);
        assert_eq!(plot.series[0].points, [(0.0, 10.5), (2.0, 1.25)], "NaN has no point");
        let only = rows(&["sum"], vec![vec![decimal("3.50")], vec![decimal("4")]]);
        assert_eq!((chartable(&only), Chart::guess(&only).kind), (Ok(()), Kind::Histogram));
    }

    #[test]
    fn many_categories_plot_in_linear_time_and_draw_the_first_thousand() {
        let mut timings = Vec::new();
        for n in [5_000usize, 50_000, 200_000] {
            let r = rows(&["k", "v"], (0..n).map(|i| vec![text(&format!("key-{}", n - i)), Value::Integer(i as i64)]).collect());
            let chart = Chart::guess(&r);
            let order: Vec<usize> = (0..n).collect();
            let start = std::time::Instant::now();
            let plot = chart.plot(&r, &order);
            timings.push((n, start.elapsed()));
            let Axis::Labels(labels) = &plot.axis else { panic!("labels") };
            assert_eq!((labels.len(), plot.more, plot.plotted), (MAX_CATEGORIES, n - MAX_CATEGORIES, MAX_CATEGORIES));
            assert!(plot.summary().ends_with(&format!("first 1000 categories, {} more not drawn", n - MAX_CATEGORIES)));
        }
        eprintln!("plot timings: {timings:?}");
        // Linear: forty times the rows in well under the square's 1600 times the time (debug builds included).
        assert!(timings[2].1 < timings[0].1 * 200 + std::time::Duration::from_millis(50), "{timings:?}");
        // A repeated category past the cap is counted once.
        let r = rows(&["k", "v"], (0..2 * (MAX_CATEGORIES + 3)).map(|i| vec![text(&format!("k{}", i % (MAX_CATEGORIES + 3))), Value::Integer(1)]).collect());
        assert_eq!(Chart::guess(&r).plot(&r, &(0..r.len()).collect::<Vec<_>>()).more, 3);
    }

    #[test]
    fn a_date_and_a_number_make_one_line_over_the_rows_range() {
        let r = rows(&["day", "total", "city"], vec![
            vec![text("2026-01-03"), Value::Real(5.0), text("Oslo")],
            vec![text("2026-01-01"), Value::Integer(2), text("Oslo")],
            vec![text("2026-01-02"), Value::Null, text("Kyoto")],
            vec![Value::Null, Value::Integer(9), text("Kyoto")],
        ]);
        let chart = Chart::guess(&r);
        assert_eq!(chart, Chart { kind: Kind::Line, x: 0, ys: vec![1], series: None });
        let plot = chart.plot(&r, &[0, 1, 2, 3]);
        let day = |d| days(2026, 1, d) as f64;
        assert_eq!(plot.series, [Series { name: "total".into(), points: vec![(day(1), 2.0), (day(3), 5.0)] }]);
        assert_eq!((plot.x, plot.y, plot.plotted), ((day(1), day(3)), (2.0, 5.0), 2));
        assert_eq!(plot.x_label(day(3)), "2026-01-03");
        assert_eq!(Chart { ys: vec![2], ..chart.clone() }.ready(&r), Err(NOT_NUMERIC));
        assert_eq!(Chart { ys: vec![], ..chart }.ready(&r), Err("Choose a Y column"));
    }

    #[test]
    fn bars_series_and_histograms() {
        let r = rows(&["city", "n", "kind"], vec![
            vec![text("Oslo"), Value::Integer(3), text("a")],
            vec![text("Kyoto"), Value::Integer(-1), text("b")],
            vec![text("Oslo"), Value::Integer(4), text("b")],
        ]);
        let bar = Chart { kind: Kind::Bar, x: 0, ys: vec![1], series: Some(2) }.plot(&r, &[0, 1, 2]);
        assert_eq!(bar.axis, Axis::Labels(vec!["Oslo".into(), "Kyoto".into()]));
        assert_eq!(bar.series.iter().map(|s| (s.name.as_str(), s.points.clone())).collect::<Vec<_>>(),
            [("a", vec![(0.0, 3.0)]), ("b", vec![(1.0, -1.0), (0.0, 4.0)])]);
        assert_eq!((bar.x, bar.y), ((-0.5, 1.5), (-1.0, 4.0)));
        assert_eq!(bar.x_label(1.2), "Kyoto");
        let histogram = Chart { kind: Kind::Histogram, x: 0, ys: vec![1], series: None }.plot(&r, &[0, 1, 2]);
        assert_eq!(histogram.series[0].points.len(), BINS);
        assert_eq!(histogram.series[0].points.iter().map(|p| p.1).sum::<f64>(), 3.0);
        assert_eq!((histogram.x, histogram.y), ((-1.0, 4.0), (0.0, 1.0)));
        // The view's order and filter choose the rows.
        assert_eq!(Chart { kind: Kind::Scatter, x: 1, ys: vec![1], series: None }.plot(&r, &[2]).plotted, 1);
    }

    #[test]
    fn ticks_are_round_steps_and_a_nice_range_ends_on_them() {
        assert_eq!(nice((0.0, 51.0), 5), (0.0, 60.0));
        assert_eq!(ticks((0.0, 60.0), 5), [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0]);
        assert_eq!(nice((97_754.0, 113_767.85), 5), (95_000.0, 115_000.0));
        assert_eq!(ticks((-1.0, 4.0), 5), [-1.0, 0.0, 1.0, 2.0, 3.0, 4.0]);
        assert_eq!(ticks((0.0, 1.0), 4), [0.0, 0.2, 0.4, 0.6000000000000001, 0.8, 1.0]);
        assert_eq!(nice((3.0, 3.0), 5), (3.0, 3.0), "an empty range stays");
        assert_eq!(ticks((f64::NAN, 1.0), 5).len(), 2);
    }

    #[test]
    fn a_lone_number_column_guesses_a_histogram_and_text_alone_no_chart() {
        let r = rows(&["n"], vec![vec![Value::Integer(1)], vec![Value::Integer(4)]]);
        assert_eq!(Chart::guess(&r), Chart { kind: Kind::Histogram, x: 0, ys: vec![0], series: None });
        assert_eq!(chartable(&r), Ok(()));
        let t = rows(&["city"], vec![vec![text("Oslo")]]);
        assert_eq!(chartable(&t), Err(NO_NUMBERS));
        let mut c = Chart::guess(&r);
        c.set_kind(Kind::Bar);
        assert_eq!(c.ys, Vec::<usize>::new(), "a bar chart's X column is no Y column");
        assert_eq!(c.plot(&r, &[0, 1]).problem, Some("Choose a Y column"));
        assert_eq!(c.y_ready(&r, 0), Err("This is the X column"));
    }

    #[test]
    fn hovering_snaps_to_a_category_or_the_nearest_point() {
        let r = rows(&["city", "n", "m"], vec![
            vec![text("Oslo"), Value::Integer(3), Value::Integer(7)],
            vec![text("Kyoto"), Value::Integer(5), Value::Null],
        ]);
        let bar = Chart { kind: Kind::Bar, x: 0, ys: vec![1, 2], series: None }.plot(&r, &[0, 1]);
        assert_eq!(bar.hover(0.7), Some(Hover { x: 1.0, label: "Kyoto".into(), values: vec![(0, 5.0)] }));
        assert_eq!(bar.hover(-3.0).map(|h| h.values), Some(vec![(0, 3.0), (1, 7.0)]));
        let line = Chart { kind: Kind::Line, x: 1, ys: vec![2], series: None }.plot(&r, &[0, 1]);
        assert_eq!(line.hover(100.0).map(|h| (h.x, h.values)), Some((3.0, vec![(0, 7.0)])));
        let none = Chart { kind: Kind::Line, x: 1, ys: vec![], series: None }.plot(&r, &[0, 1]);
        assert_eq!(none.hover(3.0), None);
    }
}
