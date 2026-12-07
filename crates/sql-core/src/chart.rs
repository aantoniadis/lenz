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

/// How the X axis reads its values.
#[derive(Clone, Debug, PartialEq)]
pub enum Axis {
    Number,
    /// Days since 1970-01-01, from `YYYY-MM-DD` text with an optional time.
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
}

/// Whether column `i` holds only numbers among its fetched values, and at least one.
pub fn numeric(rows: &Rows, i: usize) -> bool {
    let mut any = false;
    for row in rows.rows() {
        match row.get(i) {
            Some(Value::Integer(_) | Value::Real(_)) => any = true,
            Some(Value::Null) | None => {}
            Some(_) => return false,
        }
    }
    any
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Integer(i) => Some(*i as f64),
        Value::Real(r) if r.is_finite() => Some(*r),
        _ => None,
    }
}

/// Days since 1970-01-01 of `YYYY-MM-DD`, with an optional `[T ]HH:MM[:SS[.fff]]` as a fraction of the day.
pub fn date(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    if b.len() < 10 || !b[..10].is_ascii() || b[4] != b'-' || b[7] != b'-' { return None; }
    let num = |s: &str| s.parse::<i64>().ok().filter(|_| s.bytes().all(|c| c.is_ascii_digit()));
    let (y, m, d) = (num(text.get(0..4)?)?, num(text.get(5..7)?)?, num(text.get(8..10)?)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None; }
    let rest = text.get(10..)?;
    let time = if rest.is_empty() { 0.0 } else {
        let rest = rest.strip_prefix(['T', ' '])?;
        let mut parts = rest.split(':');
        let h = num(parts.next()?)? as f64;
        let min = num(parts.next()?)? as f64;
        let s = parts.next().map_or(Some(0.0), |s| s.trim_end_matches('Z').parse::<f64>().ok())?;
        (h * 3600.0 + min * 60.0 + s) / 86_400.0
    };
    Some(days(y, m, d) as f64 + time)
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
    /// besides it; a line over numbers or dates, bars over labels.
    pub fn guess(rows: &Rows) -> Self {
        let width = rows.columns().len();
        let x = (0..width).find(|&i| !numeric(rows, i)).unwrap_or(0);
        let ys: Vec<usize> = (0..width).filter(|&i| i != x && numeric(rows, i)).collect();
        let kind = match axis_of(rows, x) {
            Axis::Labels(_) => Kind::Bar,
            _ => Kind::Line,
        };
        Self { kind, x, ys, series: None }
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
                (Axis::Date, Some(Value::Text(t))) => date(t),
                (Axis::Labels(_), Some(v)) => {
                    let label = v.display();
                    Some(labels.iter().position(|l| *l == label).unwrap_or_else(|| { labels.push(label.into_owned()); labels.len() - 1 }) as f64)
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
        Plot { kind: self.kind, series, axis: if self.kind == Kind::Histogram { Axis::Number } else { axis }, x, y: pad(y), plotted }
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
                let (y, m, d) = civil(v.floor() as i64);
                format!("{y:04}-{m:02}-{d:02}")
            }
            Axis::Labels(labels) => labels.get(v.round().max(0.0) as usize).cloned().unwrap_or_default(),
        }
    }

    pub fn y_label(&self, v: f64) -> String { short(v) }

    /// The line under the chart: what it plots.
    pub fn summary(&self) -> String {
        format!("{} chart · plotted {} {}", self.kind.label(), self.plotted, if self.plotted == 1 { "row" } else { "rows" })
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
}
