//! A result as a chart: its settings, and the points and axis ranges both adapters draw, computed from the fetched
//! rows in the grid's view once per change of the rows, the view or the settings.
use std::{borrow::Cow, collections::HashMap};

use crate::{Command, dates::{Period, civil, date, local}, group::{Aggregate, aggregate, group}, result::{Column, Rows, Value}};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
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

/// How the rows at one place of a chart become one value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Measure {
    /// Each row while no two share a place, else their sum, or their average when the Y columns read as rates.
    #[default]
    Auto,
    Each,
    With(Aggregate),
}

/// The order of a bar chart's categories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Fetched,
    /// The greatest first.
    Value,
    Name,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Fetched, Sort::Value, Sort::Name];

    pub fn label(self) -> &'static str { match self { Sort::Fetched => "As Fetched", Sort::Value => "By Value", Sort::Name => "By Name" } }
}

/// The numbers of greatest categories a chart can be narrowed to, the rest as [`OTHER`].
pub const TOPS: [usize; 3] = [5, 10, 20];
/// What the categories or series folded into one are called.
pub const OTHER: &str = "Other";

/// What a chart plots: its kind, the X column, the Y columns, a column whose values split the rows into series, and how
/// rows are grouped. A setting the kind or X has no use for is kept, and applies again when it has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chart {
    pub kind: Kind,
    pub x: usize,
    pub ys: Vec<usize>,
    pub series: Option<usize>,
    pub value: Measure,
    /// Dates on X, grouped by calendar period.
    pub by: Option<Period>,
    pub sort: Sort,
    pub top: Option<usize>,
}

/// A setting stepped through its choices; the Y columns are ticked instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Kind,
    X,
    Series,
    Value,
    By,
    Sort,
    Top,
}

/// A setting as both adapters show it: its choice, and the commands of the ones before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub label: &'static str,
    pub shown: String,
    pub back: Command,
    pub next: Command,
}

/// Why a column cannot be a Y column.
pub const NOT_NUMERIC: &str = "Not numeric: a chart plots numbers";
/// The most series a chart draws for each Y column; further ones become [`OTHER`] when rows are grouped, else are not drawn.
pub const MAX_SERIES: usize = 16;
/// A histogram's bins.
pub const BINS: usize = 20;
/// The most categories a chart draws over labels, the first in its order; rows of later ones are not plotted.
pub const MAX_CATEGORIES: usize = 1000;

/// How the X axis reads its values.
#[derive(Clone, Debug, PartialEq)]
pub enum Axis {
    Number,
    /// Days since 1970-01-01 in UTC, from `YYYY-MM-DD` text with an optional time and UTC offset.
    Date,
    /// Categories, or calendar periods without gaps, at 0, 1, 2…
    Labels(Vec<String>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    pub name: String,
    pub points: Vec<(f64, f64)>,
    /// Each point's value as computed, when rows were grouped: sums keep digits a float would lose.
    pub values: Vec<Value>,
    /// Several series folded into one.
    pub other: bool,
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
    /// Series past [`MAX_SERIES`], not drawn.
    pub more_series: usize,
    /// How rows sharing a place were made one, or none when each row is a point.
    pub value: Option<Aggregate>,
    /// The calendar period X counts, when it does.
    pub period: Option<Period>,
    /// Whether the X column holds dates, so they can be grouped by period.
    pub dates: bool,
    /// Whether a date drawn has a time of day, which its label then shows.
    pub times: bool,
    /// The axes' titles, Y then X: what is drawn, how it was computed.
    pub titles: (String, String),
    /// Rows this result has beyond the fetched ones, if any: they can be fetched, or are past its bound.
    pub partial: Option<Partial>,
    /// The first date's UTC offset, in days: dates are placed in UTC and labelled in the time the rows show.
    pub shift: f64,
    /// Why nothing can be drawn: no Y column, or one that is not numeric.
    pub problem: Option<&'static str>,
}

/// Why a chart shows part of its result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Partial {
    /// This many rows are fetched, and more can be.
    Fetched(usize),
    /// The result stopped at its bound after this many.
    Bound(usize),
}

/// The values under the pointer: the X position snapped to the nearest category or point, its label, and each
/// series' value there.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub x: f64,
    pub label: String,
    /// By series index, as text in full.
    pub values: Vec<(usize, String)>,
}

/// Whether column `i` holds only numbers among its fetched values, and at least one.
pub fn numeric(rows: &Rows, i: usize) -> bool { rows.only_numbers(i) }

pub const TOO_MANY_PERIODS: &str = "More than 1,000 periods: choose a longer one";
/// Why a histogram has no X column.
pub const HISTOGRAM_X: &str = "A histogram bins its Y columns";
const EACH_ROW: &str = "Bars at one place cover each other: choose how rows become one value";
const NOT_GROUPED: &str = "This kind of chart does not group rows";
const NO_DATES: &str = "The X column holds no dates";
const NO_CATEGORIES: &str = "Only a bar chart's categories are ordered";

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

/// A number short enough for an axis label: `12`, `0.25`, `12.5k`, `3M`; one that a suffix would round is in full.
pub fn short(v: f64) -> String {
    let trimmed = |v: f64| { let s = format!("{v:.2}"); if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s } };
    let size = v.abs();
    if v != 0.0 && (size < 1e-3 || size >= 1e15) { return format!("{v:.2e}"); }
    for (unit, suffix) in [(1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "k")] {
        // Thousands from ten on: 2026 is as likely a year.
        if size < unit * if unit == 1e3 { 10.0 } else { 1.0 } { continue; }
        let hundredths = v / unit * 100.0;
        if (hundredths - hundredths.round()).abs() < 1e-6 { return format!("{}{suffix}", trimmed(v / unit)); }
        break;
    }
    trimmed(v)
}

/// A number in full, without the digits a float adds of its own.
fn plain(v: f64) -> String {
    if v != 0.0 && (v.abs() < 1e-6 || v.abs() >= 1e15) { return format!("{v:e}"); }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Whether a column's name says its values are averaged, not added: `conversion_rate`, `Avg price`, not `generated`.
fn rate(name: &str) -> bool {
    name.split(|c: char| !c.is_alphanumeric())
        .any(|word| ["avg", "average", "mean", "rate", "ratio", "pct", "percent", "percentage"].iter().any(|r| word.eq_ignore_ascii_case(r)))
}

/// Distinct names numbered in order of first appearance; NULL is apart from the text `NULL`.
#[derive(Default)]
struct Names<'a> {
    index: HashMap<Cow<'a, str>, usize>,
    null: Option<usize>,
    /// Each one's first row.
    first: Vec<usize>,
}

impl<'a> Names<'a> {
    fn of(&mut self, value: &'a Value, row: usize) -> usize {
        let next = self.first.len();
        let at = match value { Value::Null => *self.null.get_or_insert(next), v => *self.index.entry(v.display()).or_insert(next) };
        if at == next { self.first.push(row); }
        at
    }

    fn len(&self) -> usize { self.first.len() }
}

/// A row's place: its series and its X, or its category's number.
type Place = (usize, f64);

/// Fetched rows with their places, every series and category numbered by first appearance.
struct Placed<'a> {
    rows: &'a Rows,
    places: Vec<(usize, Place)>,
    /// The Y columns, or none to count rows.
    ys: Vec<Option<usize>>,
}

impl Placed<'_> {
    /// The first Y column's value for each of `n` parts of the rows, for ordering them: nothing is least.
    fn ranks(&self, n: usize, part: impl Fn(Place) -> usize, how: Aggregate) -> Vec<f64> {
        let mut ranks = vec![f64::NEG_INFINITY; n];
        for g in group(self.places.iter().map(|(r, place)| (part(*place), *r))) {
            if let Some(v) = number(&aggregate(self.rows, &g.rows, self.ys.first().copied().flatten(), how)) { ranks[g.key] = v; }
        }
        ranks
    }
}

/// The parts of a chart, series or categories, that are drawn: each found one's slot, and the slots' names.
#[derive(Default)]
struct Slots {
    of: Vec<Option<usize>>,
    names: Vec<String>,
    /// The last slot holds several.
    other: bool,
    /// The parts not drawn.
    more: usize,
}

/// The `n` of `parts` ranked greatest, in the order they were, and the rest.
fn greatest(mut parts: Vec<usize>, ranks: &[f64], n: usize) -> (Vec<usize>, Vec<usize>) {
    parts.sort_by(|a, b| ranks[*b].total_cmp(&ranks[*a]).then(a.cmp(b)));
    let rest = parts.split_off(n.min(parts.len()));
    parts.sort_unstable();
    (parts, rest)
}

impl Chart {
    /// A first chart for a result: X the first column that is not numeric (else the first), Y the numeric columns
    /// besides it; a line over numbers or dates, bars over labels. A lone numeric column is a histogram of it.
    pub fn guess(rows: &Rows) -> Self {
        let width = rows.columns().len();
        let x = (0..width).find(|&i| !numeric(rows, i)).unwrap_or(0);
        let ys: Vec<usize> = (0..width).filter(|&i| i != x && numeric(rows, i)).collect();
        if ys.is_empty() && let Some(y) = (0..width).find(|&i| numeric(rows, i)) {
            return Self { kind: Kind::Histogram, x, ys: vec![y], ..Self::default() };
        }
        let kind = match axis_of(rows, x) {
            Axis::Labels(_) => Kind::Bar,
            _ => Kind::Line,
        };
        Self { kind, x, ys, ..Self::default() }
    }

    /// Whether this kind puts rows that share a place together.
    fn groups(&self) -> bool { match self.kind { Kind::Bar | Kind::Line => true, Kind::Scatter | Kind::Histogram => false } }

    /// Whether what is drawn counts values, which need not be numbers.
    fn counts(&self) -> bool { self.groups() && matches!(self.value, Measure::With(how) if !how.numeric()) }

    /// Why column `y` cannot be a Y column of this chart, if not.
    pub fn y_ready(&self, rows: &Rows, y: usize) -> Result<(), &'static str> {
        if y >= rows.columns().len() { return Err("No such column"); }
        if y == self.x && self.kind != Kind::Histogram { return Err("This is the X column"); }
        if !self.counts() && !numeric(rows, y) { return Err(NOT_NUMERIC); }
        Ok(())
    }

    /// Why this chart, drawn as `plot`, cannot take the setting `command` makes, if not.
    pub fn setting_ready(&self, command: &Command, rows: &Rows, plot: &Plot) -> Result<(), &'static str> {
        let width = rows.columns().len();
        match command {
            Command::ChartX(_) if self.kind == Kind::Histogram => Err(HISTOGRAM_X),
            Command::ChartX(i) | Command::ChartSeries(Some(i)) if *i >= width => Err("No such column"),
            Command::ChartY(i) => self.y_ready(rows, *i),
            Command::ChartValue(_) if !self.groups() => Err(NOT_GROUPED),
            Command::ChartValue(Measure::Each) if self.kind != Kind::Line => Err(EACH_ROW),
            Command::ChartBy(_) if !self.groups() => Err(NOT_GROUPED),
            Command::ChartBy(_) if !plot.dates => Err(NO_DATES),
            Command::ChartSort(_) | Command::ChartTop(_) if self.kind != Kind::Bar || plot.period.is_some() => Err(NO_CATEGORIES),
            _ => Ok(()),
        }
    }

    /// Makes the setting `command` says; any other command changes nothing.
    pub(crate) fn set(&mut self, command: &Command) {
        match command {
            Command::ChartKind(kind) => self.set_kind(*kind),
            Command::ChartX(x) => self.set_x(*x),
            Command::ChartSeries(series) => self.series = *series,
            Command::ChartY(y) => self.toggle_y(*y),
            Command::ChartValue(value) => self.value = *value,
            Command::ChartBy(by) => self.by = *by,
            Command::ChartSort(sort) => self.sort = *sort,
            Command::ChartTop(top) => self.top = *top,
            _ => {}
        }
    }

    /// The settings that change this chart, drawn as `plot`, in the order both adapters list them.
    pub fn settings(&self, plot: &Plot) -> Vec<Setting> {
        let mut settings = vec![Setting::Kind, Setting::X, Setting::Series];
        if self.groups() { settings.push(Setting::Value); }
        if self.groups() && plot.dates { settings.push(Setting::By); }
        if self.kind == Kind::Bar && plot.period.is_none() { settings.extend([Setting::Sort, Setting::Top]); }
        settings
    }

    /// Setting `setting` with its choice and the ones beside it, the last followed by the first.
    pub fn picker(&self, setting: Setting, columns: &[Column], plot: &Plot) -> Picker {
        /// The choices before and after `now`.
        fn beside<T: Copy + PartialEq>(all: &[T], now: T) -> (T, T) {
            let n = all.len();
            let at = all.iter().position(|c| *c == now).unwrap_or(0);
            (all[(at + n - 1) % n], all[(at + 1) % n])
        }
        let name = |i: usize| columns.get(i).map_or(String::new(), |c| c.name.clone());
        let width = columns.len().max(1);
        match setting {
            Setting::Kind => {
                let (back, next) = beside(&Kind::ALL, self.kind);
                Picker { label: "Kind", shown: self.kind.label().to_owned(), back: Command::ChartKind(back), next: Command::ChartKind(next) }
            }
            Setting::X => Picker {
                label: "X",
                shown: if self.kind == Kind::Histogram { "—".to_owned() } else { name(self.x) },
                back: Command::ChartX((self.x + width - 1) % width),
                next: Command::ChartX((self.x + 1) % width),
            },
            Setting::Series => {
                let all: Vec<Option<usize>> = std::iter::once(None).chain((0..columns.len()).map(Some)).collect();
                let (back, next) = beside(&all, self.series);
                Picker { label: "Series", shown: self.series.map_or("none".to_owned(), name), back: Command::ChartSeries(back), next: Command::ChartSeries(next) }
            }
            Setting::Value => {
                let mut all = vec![Measure::Auto];
                if self.kind == Kind::Line { all.push(Measure::Each); }
                all.extend(Aggregate::ALL.map(Measure::With));
                let (back, next) = beside(&all, self.value);
                let drawn = plot.value.map_or("Each Row", Aggregate::label);
                let shown = match self.value { Measure::With(how) => how.label().to_owned(), Measure::Each if self.kind == Kind::Line => "Each Row".to_owned(), _ => format!("Auto ({drawn})") };
                Picker { label: "Value", shown, back: Command::ChartValue(back), next: Command::ChartValue(next) }
            }
            Setting::By => {
                let all: Vec<Option<Period>> = std::iter::once(None).chain(Period::ALL.map(Some)).collect();
                let (back, next) = beside(&all, self.by);
                Picker { label: "By", shown: self.by.map_or("As Is", Period::label).to_owned(), back: Command::ChartBy(back), next: Command::ChartBy(next) }
            }
            Setting::Sort => {
                let (back, next) = beside(&Sort::ALL, self.sort);
                Picker { label: "Sort", shown: self.sort.label().to_owned(), back: Command::ChartSort(back), next: Command::ChartSort(next) }
            }
            Setting::Top => {
                let all: Vec<Option<usize>> = std::iter::once(None).chain(TOPS.map(Some)).collect();
                let (back, next) = beside(&all, self.top);
                Picker { label: "Top", shown: self.top.map_or("All".to_owned(), |n| n.to_string()), back: Command::ChartTop(back), next: Command::ChartTop(next) }
            }
        }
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
        if self.ys.is_empty() && !(self.groups() && self.value == Measure::With(Aggregate::Count)) { return Err("Choose a Y column"); }
        if !self.counts() && self.ys.iter().any(|&y| !numeric(rows, y)) { return Err(NOT_NUMERIC); }
        Ok(())
    }

    /// The points of the rows `order` (fetched rows, in the grid's view order).
    pub fn plot(&self, rows: &Rows, order: &[usize]) -> Plot {
        let all = rows.rows();
        let read = axis_of(rows, self.x);
        let dates = read == Axis::Date;
        let histogram = self.kind == Kind::Histogram;
        let period = self.by.filter(|_| dates && self.groups());
        // Bars stand in categories whatever X holds.
        let categorical = !histogram && period.is_none() && (self.kind == Kind::Bar || matches!(read, Axis::Labels(_)));
        let mut problem = self.ready(rows).err();

        let (mut keys, mut categories) = (Names::default(), Names::default());
        let mut shift = None;
        let mut places: Vec<(usize, Place)> = Vec::with_capacity(order.len());
        for &r in order {
            let Some(row) = all.get(r) else { continue };
            let x = match (row.get(self.x), period) {
                _ if histogram => Some(0.0),
                (Some(Value::Text(t)), Some(period)) => local(t).map(|(at, offset)| period.of(at + offset) as f64),
                (_, Some(_)) => None,
                (Some(v), _) if categorical => Some(categories.of(v, r) as f64),
                (Some(Value::Text(t)), _) if dates => local(t).map(|(at, offset)| { shift.get_or_insert(offset); at }),
                (v, _) => v.and_then(number),
            };
            let Some(x) = x else { continue };
            places.push((r, (self.series.and_then(|s| row.get(s)).map_or(0, |v| keys.of(v, r)), x)));
        }

        let times = read == Axis::Date && !categorical && !histogram && period.is_none()
            && places.iter().any(|(_, (_, x))| ((x + shift.unwrap_or(0.0)) * 1440.0).round().rem_euclid(1440.0) != 0.0);
        let mut names = Vec::new();
        if let Some(period) = period && !places.is_empty() {
            // Every period from the first to the last, so one without rows keeps its place.
            let (first, last) = range(places.iter().map(|(_, (_, n))| *n));
            if last - first >= MAX_CATEGORIES as f64 {
                problem = problem.or(Some(TOO_MANY_PERIODS));
                places.clear();
            } else {
                names = (first as i64..=last as i64).map(|n| period.name(n)).collect();
                for (_, (_, n)) in &mut places { *n -= first; }
            }
        }

        let ys = if self.ys.is_empty() && problem.is_none() { vec![None] } else { self.ys.iter().copied().map(Some).collect() };
        let placed = Placed { rows, places, ys };
        let rates = !self.ys.is_empty() && self.ys.iter().all(|&y| rows.columns().get(y).is_some_and(|c| rate(&c.name)));
        let guess = if rates { Aggregate::Average } else { Aggregate::Sum };
        let chosen = match self.value { Measure::With(how) if self.groups() => Some(how), _ => None };
        let mut more = 0;
        let mut slots = None;
        if categorical {
            let cut = self.categories(&placed, &categories, chosen.unwrap_or(guess));
            (names, more) = (cut.names, cut.more);
            slots = Some(cut.of);
        }
        let slot = |x: f64| match &slots { None => Some(x), Some(of) => of[x as usize].map(|at| at as f64) };

        // Each row a point, unless a choice, a fold or a shared place makes groups of them.
        let folds = names.last().is_some_and(|_| self.top.is_some_and(|n| self.kind == Kind::Bar && categorical && categories.len() > n));
        let mut how = chosen.or(folds.then_some(guess));
        let mut series = None;
        if how.is_none() {
            let parts = self.series_slots(&placed, &keys, None);
            let points = each(&placed, &parts, slot, self.kind == Kind::Line);
            let auto = self.groups() && (self.value != Measure::Each || self.kind != Kind::Line);
            if auto && points.0.iter().any(|p| shared(p, names.len())) { how = Some(guess); } else { series = Some((parts, points)); }
        }
        let (parts, (points, plotted), values) = match (series, how) {
            (Some((parts, points)), _) => (parts, points, Vec::new()),
            (None, how) => {
                let how = how.unwrap_or(guess);
                let parts = self.series_slots(&placed, &keys, Some(how));
                let (points, values, plotted) = grouped(&placed, &parts, slot, how);
                (parts, (points, plotted), values)
            }
        };

        let mut values = values.into_iter();
        let mut series: Vec<Series> = points.into_iter().enumerate().map(|(i, points)| {
            let (part, y) = (i / placed.ys.len(), placed.ys[i % placed.ys.len()]);
            let column = y.map_or("rows".to_owned(), |y| rows.columns()[y].name.clone());
            let name = match self.series {
                None => column,
                Some(_) if placed.ys.len() == 1 => parts.names[part].clone(),
                Some(_) => format!("{column} · {}", parts.names[part]),
            };
            Series { name, points, values: values.next().unwrap_or_default(), other: parts.other && part + 1 == parts.names.len() }
        }).collect();

        let (x, y) = if histogram { histogram_bins(&mut series) } else {
            let y = range(series.iter().flat_map(|s| s.points.iter().map(|p| p.1)));
            let labelled = categorical || period.is_some();
            (if labelled { (-0.5, names.len().max(1) as f64 - 0.5) } else { pad(range(series.iter().flat_map(|s| s.points.iter().map(|p| p.0)))) }, y)
        };
        let y = if matches!(self.kind, Kind::Bar | Kind::Histogram) { (y.0.min(0.0), y.1.max(0.0)) } else { y };
        let axis = if histogram { Axis::Number } else if categorical || period.is_some() { Axis::Labels(names) } else { read };
        let partial = if rows.truncated { Some(Partial::Bound(rows.len())) } else if rows.more { Some(Partial::Fetched(rows.len())) } else { None };
        Plot {
            kind: self.kind, series, axis, x, y: nice(pad(y), 5), plotted, more, more_series: parts.more, value: how, period, dates, times,
            titles: self.titles(rows, how, period), partial, shift: shift.unwrap_or(0.0), problem,
        }
    }

    /// The titles of the Y axis, with how its values were made, and of the X axis.
    fn titles(&self, rows: &Rows, how: Option<Aggregate>, period: Option<Period>) -> (String, String) {
        let name = |i: usize| rows.columns().get(i).map_or(String::new(), |c| c.name.clone());
        let ys = self.ys.iter().map(|y| name(*y)).collect::<Vec<_>>().join(", ");
        if self.kind == Kind::Histogram { return ("count".to_owned(), ys); }
        let y = match how {
            Some(_) if self.ys.is_empty() => "count of rows".to_owned(),
            Some(how) => format!("{} of {ys}", how.label().to_lowercase()),
            None => ys,
        };
        (y, period.map_or_else(|| name(self.x), |p| format!("{} by {}", name(self.x), p.label().to_lowercase())))
    }

    /// The categories drawn, in this chart's order; for bars, the ones past [`Chart::top`] are one, at the end.
    fn categories(&self, placed: &Placed, found: &Names, how: Aggregate) -> Slots {
        let value = |c: usize| placed.rows.rows().get(found.first[c]).and_then(|r| r.get(self.x)).unwrap_or(&Value::Null);
        let bars = self.kind == Kind::Bar;
        let top = self.top.filter(|n| bars && found.len() > *n);
        let ranks = if bars && (top.is_some() || self.sort == Sort::Value) { placed.ranks(found.len(), |(_, x)| x as usize, how) } else { Vec::new() };
        let mut drawn: Vec<usize> = (0..found.len()).collect();
        let mut folded = Vec::new();
        if let Some(n) = top { (drawn, folded) = greatest(drawn, &ranks, n); }
        match self.sort {
            Sort::Value if bars => drawn.sort_by(|a, b| ranks[*b].total_cmp(&ranks[*a])),
            Sort::Name if bars => drawn.sort_by(|a, b| value(*a).compare(value(*b))),
            _ => {}
        }
        let more = drawn.len().saturating_sub(MAX_CATEGORIES);
        drawn.truncate(MAX_CATEGORIES);
        slots(found.len(), &drawn, &folded, more, |c| value(c).display().into_owned())
    }

    /// The series drawn: the first [`MAX_SERIES`], or with `how` rows are grouped, the greatest and the rest as one.
    fn series_slots(&self, placed: &Placed, found: &Names, how: Option<Aggregate>) -> Slots {
        let name = |k: usize| self.series.and_then(|s| placed.rows.rows().get(*found.first.get(k)?)?.get(s)).map_or(String::new(), |v| v.display().into_owned());
        let n = found.len().max(1);
        let mut drawn: Vec<usize> = (0..n).collect();
        let mut folded = Vec::new();
        if n > MAX_SERIES && let Some(how) = how { (drawn, folded) = greatest(drawn, &placed.ranks(n, |(k, _)| k, how), MAX_SERIES - 1); }
        let more = drawn.len().saturating_sub(MAX_SERIES);
        drawn.truncate(MAX_SERIES);
        slots(n, &drawn, &folded, more, name)
    }
}

/// `drawn` in their slots of `n` parts, and `folded` together in one after them.
fn slots(n: usize, drawn: &[usize], folded: &[usize], more: usize, name: impl Fn(usize) -> String) -> Slots {
    let mut of = vec![None; n];
    for (slot, part) in drawn.iter().enumerate() { of[*part] = Some(slot); }
    for part in folded { of[*part] = Some(drawn.len()); }
    let other = !folded.is_empty();
    Slots { of, names: drawn.iter().map(|part| name(*part)).chain(other.then(|| OTHER.to_owned())).collect(), other, more }
}

/// A point for each row and Y column, by series then column, in X order when `sorted`; and how many rows gave one.
fn each(placed: &Placed, series: &Slots, slot: impl Fn(f64) -> Option<f64>, sorted: bool) -> (Vec<Vec<(f64, f64)>>, usize) {
    let mut points = vec![Vec::new(); series.names.len() * placed.ys.len()];
    let mut plotted = 0;
    for (r, (k, x)) in &placed.places {
        let (Some(k), Some(x)) = (series.of[*k], slot(*x)) else { continue };
        let row = &placed.rows.rows()[*r];
        let mut any = false;
        for (n, y) in placed.ys.iter().enumerate() {
            let Some(y) = y.and_then(|y| row.get(y)).and_then(number) else { continue };
            points[k * placed.ys.len() + n].push((x, y));
            any = true;
        }
        plotted += usize::from(any);
    }
    if sorted { for p in &mut points { p.sort_by(|a, b| a.0.total_cmp(&b.0)); } }
    (points, plotted)
}

/// Whether two of a series' points share an X: one of `categories`, or with none, points in order.
fn shared(points: &[(f64, f64)], categories: usize) -> bool {
    if categories == 0 { return points.windows(2).any(|w| w[0].0 == w[1].0); }
    let mut seen = vec![false; categories];
    points.iter().any(|(x, _)| std::mem::replace(&mut seen[*x as usize], true))
}

/// A point for each place and Y column, by series then column in X order, with its value as computed; and how many
/// rows gave one something.
#[allow(clippy::type_complexity)]
fn grouped(placed: &Placed, series: &Slots, slot: impl Fn(f64) -> Option<f64>, how: Aggregate) -> (Vec<Vec<(f64, f64)>>, Vec<Vec<Value>>, usize) {
    let mut groups = group(placed.places.iter().filter_map(|(r, (k, x))| Some(((series.of[*k]?, (slot(*x)? + 0.0).to_bits()), *r))));
    groups.sort_by(|a, b| a.key.0.cmp(&b.key.0).then(f64::from_bits(a.key.1).total_cmp(&f64::from_bits(b.key.1))));
    let counted = |v: &Value| if how.numeric() { number(v).is_some() } else { *v != Value::Null };
    let n = series.names.len() * placed.ys.len();
    let (mut points, mut values, mut plotted) = (vec![Vec::new(); n], vec![Vec::new(); n], 0);
    for g in &groups {
        plotted += g.rows.iter().filter(|&&r| placed.ys.iter().any(|y| y.is_none_or(|y| placed.rows.rows()[r as usize].get(y).is_some_and(counted)))).count();
        for (n, y) in placed.ys.iter().enumerate() {
            let value = aggregate(placed.rows, &g.rows, *y, how);
            let Some(at) = number(&value) else { continue };
            points[g.key.0 * placed.ys.len() + n].push((f64::from_bits(g.key.1), at));
            values[g.key.0 * placed.ys.len() + n].push(value);
        }
    }
    (points, values, plotted)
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
fn histogram_bins(series: &mut [Series]) -> ((f64, f64), (f64, f64)) {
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
    /// The X axis' label at `v`: a number, a date (with its time when the axis spans few days), or the nearest category.
    pub fn x_label(&self, v: f64) -> String {
        match &self.axis {
            Axis::Number => short(v),
            Axis::Date if self.times && self.x.1 - self.x.0 < 3.0 => self.moment(v),
            Axis::Date => Period::Day.name(Period::Day.of(v + self.shift)),
            Axis::Labels(labels) => labels.get(v.round().max(0.0) as usize).cloned().unwrap_or_default(),
        }
    }

    /// A date with its time to the minute, in the time the rows show.
    fn moment(&self, v: f64) -> String {
        let minutes = ((v + self.shift) * 1440.0).round() as i64;
        let (y, m, d) = civil(minutes.div_euclid(1440));
        let minutes = minutes.rem_euclid(1440);
        format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", minutes / 60, minutes % 60)
    }

    pub fn y_label(&self, v: f64) -> String { short(v) }

    /// Series `i`'s points in the runs a line is drawn through: it stops at a period without a value.
    pub fn runs(&self, i: usize) -> impl Iterator<Item = &[(f64, f64)]> {
        let whole = self.period.is_none();
        self.series[i].points.chunk_by(move |a, b| whole || b.0 - a.0 < 1.5)
    }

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
        let values: Vec<(usize, String)> = self.series.iter().enumerate().filter_map(|(i, s)| {
            let mut there = s.points.iter().enumerate().filter(|(_, p)| p.0 == at);
            let (n, point) = there.next()?;
            let text = match s.values.get(n) { Some(v @ (Value::Integer(_) | Value::Decimal(_))) => v.display().into_owned(), _ => plain(point.1) };
            // Points drawn one over another: the first, and how many more.
            Some((i, match there.count() { 0 => text, n => format!("{text} (+{n} more)") }))
        }).collect();
        if values.is_empty() { return None; }
        let label = match (self.kind, &self.axis) {
            (Kind::Histogram, _) => {
                let half = (self.x.1 - self.x.0) / BINS as f64 / 2.0;
                format!("{} to {}", short(at - half), short(at + half))
            }
            (_, Axis::Date) if self.times => self.moment(at),
            (_, Axis::Number) => plain(at),
            _ => self.x_label(at),
        };
        Some(Hover { x: at, label, values })
    }

    /// The line under the chart: what it plots, and what it leaves out.
    pub fn summary(&self) -> String {
        let mut line = format!("{} chart · plotted {} {}", self.kind.label(), self.plotted, if self.plotted == 1 { "row" } else { "rows" });
        match self.partial {
            Some(Partial::Fetched(n)) => line += &format!(" · first {n} rows only: Fetch All reads the rest"),
            Some(Partial::Bound(n)) => line += &format!(" · first {n} rows only"),
            None => {}
        }
        if self.more_series > 0 { line += &format!(" · first {MAX_SERIES} series, {} more not drawn", self.more_series); }
        if self.more > 0 { line += &format!(" · first {MAX_CATEGORIES} categories, {} more not drawn", self.more); }
        line
    }

    /// Series `i`'s colour: dim for the one that stands for several.
    pub fn color(&self, palette: &lenz_content::theme::Palette, i: usize) -> u32 {
        if self.series.get(i).is_some_and(|s| s.other) { palette.dim } else { color(palette, i) }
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
    use crate::dates::days;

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
        assert_eq!(chart, Chart { kind: Kind::Line, x: 0, ys: vec![1], series: None, ..Chart::default() });
        let plot = chart.plot(&r, &[0, 1, 2, 3]);
        let day = |d| days(2026, 1, d) as f64;
        assert_eq!(plot.series, [Series { name: "total".into(), points: vec![(day(1), 2.0), (day(3), 5.0)], values: vec![], other: false }]);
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
        let bar = Chart { kind: Kind::Bar, x: 0, ys: vec![1], series: Some(2), ..Chart::default() }.plot(&r, &[0, 1, 2]);
        assert_eq!(bar.axis, Axis::Labels(vec!["Oslo".into(), "Kyoto".into()]));
        assert_eq!(bar.series.iter().map(|s| (s.name.as_str(), s.points.clone())).collect::<Vec<_>>(),
            [("a", vec![(0.0, 3.0)]), ("b", vec![(1.0, -1.0), (0.0, 4.0)])]);
        assert_eq!((bar.x, bar.y), ((-0.5, 1.5), (-1.0, 4.0)));
        assert_eq!(bar.x_label(1.2), "Kyoto");
        let histogram = Chart { kind: Kind::Histogram, x: 0, ys: vec![1], series: None, ..Chart::default() }.plot(&r, &[0, 1, 2]);
        assert_eq!(histogram.series[0].points.len(), BINS);
        assert_eq!(histogram.series[0].points.iter().map(|p| p.1).sum::<f64>(), 3.0);
        assert_eq!((histogram.x, histogram.y), ((-1.0, 4.0), (0.0, 1.0)));
        // The view's order and filter choose the rows.
        assert_eq!(Chart { kind: Kind::Scatter, x: 1, ys: vec![1], series: None, ..Chart::default() }.plot(&r, &[2]).plotted, 1);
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
        assert_eq!(Chart::guess(&r), Chart { kind: Kind::Histogram, x: 0, ys: vec![0], series: None, ..Chart::default() });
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
        let bar = Chart { kind: Kind::Bar, x: 0, ys: vec![1, 2], series: None, ..Chart::default() }.plot(&r, &[0, 1]);
        assert_eq!(bar.hover(0.7), Some(Hover { x: 1.0, label: "Kyoto".into(), values: vec![(0, "5".into())] }));
        assert_eq!(bar.hover(-3.0).map(|h| h.values), Some(vec![(0, "3".into()), (1, "7".into())]));
        let line = Chart { kind: Kind::Line, x: 1, ys: vec![2], series: None, ..Chart::default() }.plot(&r, &[0, 1]);
        assert_eq!(line.hover(100.0).map(|h| (h.x, h.values)), Some((3.0, vec![(0, "7".into())])));
        let none = Chart { kind: Kind::Line, x: 1, ys: vec![], series: None, ..Chart::default() }.plot(&r, &[0, 1]);
        assert_eq!(none.hover(3.0), None);
    }

    fn orders() -> Rows {
        rows(&["country", "total", "day", "channel"], [("GR", 100, "2026-01-31", "web"), ("GR", 40, "2026-03-01", "shop"), ("DE", 70, "2026-03-31", "web"), ("FR", 30, "2026-01-01", "web")]
            .into_iter().map(|(c, n, d, ch)| vec![text(c), Value::Integer(n), text(d), text(ch)]).collect())
    }
    fn whole(chart: &Chart, rows: &Rows) -> Plot { chart.plot(rows, &(0..rows.len()).collect::<Vec<_>>()) }
    fn labels(plot: &Plot) -> Vec<&str> { let Axis::Labels(l) = &plot.axis else { panic!("labels") }; l.iter().map(String::as_str).collect() }
    fn ys(plot: &Plot, i: usize) -> Vec<f64> { plot.series[i].points.iter().map(|p| p.1).collect() }

    #[test]
    fn rows_that_share_a_place_are_summed_and_the_title_says_so() {
        let r = orders();
        let mut c = Chart { x: 0, ys: vec![1], ..Chart::default() };
        let plot = whole(&c, &r);
        assert_eq!((labels(&plot), ys(&plot, 0), plot.value, plot.plotted), (vec!["GR", "DE", "FR"], vec![140.0, 70.0, 30.0], Some(Aggregate::Sum), 4));
        assert_eq!(plot.titles, ("sum of total".into(), "country".into()));
        assert_eq!(plot.hover(0.0).unwrap().values, [(0, "140".into())]);
        // One row for each country: as it is, untitled.
        let once = c.plot(&r, &[0, 2, 3]);
        assert_eq!((once.value, once.titles.0.as_str()), (None, "total"));
        for (how, expected) in [(Aggregate::Average, [70.0, 70.0, 30.0]), (Aggregate::Count, [2.0, 1.0, 1.0]), (Aggregate::Max, [100.0, 70.0, 30.0]), (Aggregate::Min, [40.0, 70.0, 30.0])] {
            c.value = Measure::With(how);
            assert_eq!(ys(&whole(&c, &r), 0), expected, "{}", how.label());
        }
        // A count needs no Y column, and takes one of text.
        (c.value, c.ys) = (Measure::With(Aggregate::Count), vec![]);
        let count = whole(&c, &r);
        assert_eq!((count.problem, ys(&count, 0), count.titles.0.as_str()), (None, vec![2.0, 1.0, 1.0], "count of rows"));
        (c.value, c.ys) = (Measure::With(Aggregate::CountDistinct), vec![3]);
        assert_eq!((c.y_ready(&r, 3), ys(&whole(&c, &r), 0)), (Ok(()), vec![2.0, 1.0, 1.0]));
        c.value = Measure::Auto;
        assert_eq!(whole(&c, &r).problem, Some(NOT_NUMERIC));
        // Series are places of their own.
        let split = whole(&Chart { x: 0, ys: vec![1], series: Some(3), ..Chart::default() }, &r);
        assert_eq!((split.value, ys(&split, 0), ys(&split, 1)), (None, vec![100.0, 70.0, 30.0], vec![40.0]));
    }

    #[test]
    fn a_rate_is_averaged_and_a_name_that_only_holds_one_is_not() {
        for (name, how) in [("conversion_rate", Aggregate::Average), ("Avg price", Aggregate::Average), ("generated", Aggregate::Sum), ("separate_total", Aggregate::Sum)] {
            let r = rows(&["k", name], vec![vec![text("a"), Value::Integer(1)], vec![text("a"), Value::Integer(2)]]);
            assert_eq!(whole(&Chart::guess(&r), &r).value, Some(how), "{name}");
        }
    }

    #[test]
    fn dates_group_by_period_and_one_without_rows_keeps_its_place() {
        let r = orders();
        let c = Chart { x: 2, ys: vec![1], by: Some(Period::Month), ..Chart::default() };
        let bars = whole(&c, &r);
        assert_eq!((labels(&bars), bars.series[0].points.clone()), (vec!["2026-01", "2026-02", "2026-03"], vec![(0.0, 130.0), (2.0, 110.0)]));
        assert_eq!(bars.titles, ("sum of total".into(), "day by month".into()));
        assert_eq!(bars.hover(1.0), None, "no value in February");
        let line = whole(&Chart { kind: Kind::Line, ..c.clone() }, &r);
        assert_eq!(line.runs(0).map(<[_]>::len).collect::<Vec<_>>(), [1, 1], "the line stops at February");
        assert_eq!(labels(&whole(&Chart { by: Some(Period::Quarter), ..c.clone() }, &r)), ["2026 Q1"]);
        // Too many hours to draw; a column without dates ignores the period, which is kept.
        let long = rows(&["at", "n"], vec![vec![text("2020-01-01"), Value::Integer(1)], vec![text("2026-01-01"), Value::Integer(1)]]);
        let hours = whole(&Chart { x: 0, ys: vec![1], by: Some(Period::Hour), ..Chart::default() }, &long);
        assert_eq!((hours.problem, hours.plotted), (Some(TOO_MANY_PERIODS), 0));
        let other = whole(&Chart { x: 0, ..c }, &r);
        assert_eq!((other.period, other.dates), (None, false));
    }

    #[test]
    fn categories_sort_and_the_rest_past_the_top_are_one_over_their_rows() {
        let r = rows(&["k", "avg"], [("b", 1), ("a", 9), ("c", 4), ("d", 2), ("d", 4), ("e", 0), ("f", 0), ("g", 3)].into_iter().map(|(k, v)| vec![text(k), Value::Integer(v)]).collect());
        let c = |sort, top| Chart { x: 0, ys: vec![1], sort, top, ..Chart::default() };
        assert_eq!(labels(&whole(&c(Sort::Value, None), &r)), ["a", "c", "d", "g", "b", "e", "f"]);
        assert_eq!(labels(&whole(&c(Sort::Name, None), &r)), ["a", "b", "c", "d", "e", "f", "g"]);
        let top = whole(&c(Sort::Fetched, Some(5)), &r);
        assert_eq!((labels(&top), top.value), (vec!["b", "a", "c", "d", "g", OTHER], Some(Aggregate::Average)));
        assert_eq!(ys(&top, 0), [1.0, 9.0, 4.0, 3.0, 3.0, 0.0]);
        // Sums with their rest add up to the whole; a rest's average is over its rows, not its groups.
        let sum = whole(&Chart { value: Measure::With(Aggregate::Sum), ..c(Sort::Value, Some(5)) }, &r);
        assert_eq!(ys(&sum, 0).iter().sum::<f64>(), 23.0);
        let mut few = rows(&["k", "avg"], (0..6).flat_map(|k| vec![vec![text(&k.to_string()), Value::Integer(100 - k)]; 1]).collect());
        few.add([1, 1, 1, 9].map(|v| vec![text(if v == 9 { "x" } else { "y" }), Value::Integer(v)]).to_vec(), false);
        assert_eq!(ys(&whole(&c(Sort::Fetched, Some(5)), &few), 0)[5], (95.0 + 1.0 + 1.0 + 1.0 + 9.0) / 5.0);
        // Numbers sort as numbers.
        let n = rows(&["n", "v"], [10, 9, 100].map(|n| vec![Value::Integer(n), Value::Integer(1)]).to_vec());
        assert_eq!(labels(&whole(&c(Sort::Name, None), &n)), ["9", "10", "100"]);
    }

    #[test]
    fn series_past_the_sixteenth_are_counted_or_folded_never_lost() {
        let data = |repeat: usize| rows(&["k", "v", "s"], (0..20 * repeat).map(|i| vec![text("a"), Value::Integer((i % 20) as i64), text(&format!("s{}", i % 20))]).collect());
        let c = Chart { x: 0, ys: vec![1], series: Some(2), ..Chart::default() };
        let once = whole(&c, &data(1));
        assert_eq!((once.series.len(), once.more_series), (16, 4));
        assert!(once.summary().ends_with("first 16 series, 4 more not drawn"), "{}", once.summary());
        let folded = whole(&c, &data(2));
        assert_eq!((folded.series.len(), folded.more_series, folded.series[0].name.as_str(), folded.series[15].name.as_str(), folded.series[15].other), (16, 0, "s5", OTHER, true));
        assert_eq!(folded.series.iter().map(|s| s.points[0].1).sum::<f64>(), 380.0);
    }

    #[test]
    fn nulls_group_apart_from_text_and_sums_show_every_digit() {
        let d = |s: &str| Value::Decimal(s.into());
        let r = rows(&["k", "v"], vec![vec![Value::Null, d("0.10")], vec![text("NULL"), Value::Null], vec![Value::Null, d("12345678901234567890.05")]]);
        let plot = whole(&Chart { x: 0, ys: vec![1], ..Chart::default() }, &r);
        assert_eq!((labels(&plot), plot.series[0].points.len()), (vec!["NULL", "NULL"], 1), "a group of NULLs has no mark");
        assert_eq!(plot.hover(0.0).unwrap().values, [(0, "12345678901234567890.15".into())]);
    }

    #[test]
    fn settings_step_through_choices_that_apply_and_come_back() {
        let r = orders();
        let mut c = Chart { x: 2, ys: vec![1], ..Chart::default() };
        assert_eq!(c.settings(&whole(&c, &r)), [Setting::Kind, Setting::X, Setting::Series, Setting::Value, Setting::By, Setting::Sort, Setting::Top]);
        // Every step forward and back again is one the chart takes, and the way round ends where it began.
        for setting in c.settings(&whole(&c, &r)) {
            let (start, mut n) = (c.clone(), 0);
            loop {
                let next = c.picker(setting, r.columns(), &whole(&c, &r)).next;
                assert_eq!(c.setting_ready(&next, &r, &whole(&c, &r)), Ok(()), "{next:?}");
                let from = c.clone();
                c.set(&next);
                let back = c.picker(setting, r.columns(), &whole(&c, &r)).back;
                let mut undone = c.clone();
                undone.set(&back);
                if setting != Setting::X { assert_eq!(undone, from, "{back:?}"); }
                n += 1;
                if n > 12 || (c.kind, c.x, c.series, c.value, c.by, c.sort, c.top) == (start.kind, start.x, start.series, start.value, start.by, start.sort, start.top) { break; }
            }
            assert!(n > 1 && n <= 12, "{setting:?}");
            c = start;
        }
        c.by = Some(Period::Month);
        assert_eq!(c.settings(&whole(&c, &r)), [Setting::Kind, Setting::X, Setting::Series, Setting::Value, Setting::By]);
        let plot = whole(&c, &r);
        assert_eq!(c.setting_ready(&Command::ChartTop(Some(5)), &r, &plot), Err(NO_CATEGORIES));
        assert_eq!(c.setting_ready(&Command::ChartValue(Measure::Each), &r, &plot), Err(EACH_ROW));
        c.set_kind(Kind::Scatter);
        assert_eq!(c.setting_ready(&Command::ChartBy(None), &r, &whole(&c, &r)), Err(NOT_GROUPED));
        assert_eq!((whole(&c, &r).value, c.by), (None, Some(Period::Month)), "kept for a kind that groups");
        // Each Row on a line draws both rows of a day, which bars then group again.
        let twice = rows(&["d", "v"], vec![vec![text("2026-01-01"), Value::Integer(1)], vec![text("2026-01-01"), Value::Integer(2)]]);
        let mut line = Chart::guess(&twice);
        assert_eq!(ys(&whole(&line, &twice), 0), [3.0]);
        line.value = Measure::Each;
        let plot = whole(&line, &twice);
        assert_eq!((ys(&plot, 0), plot.hover(0.0).unwrap().values), (vec![1.0, 2.0], vec![(0, "1 (+1 more)".into())]));
        line.set_kind(Kind::Bar);
        assert_eq!(ys(&whole(&line, &twice), 0), [3.0]);
    }

    #[test]
    fn numbers_and_times_are_short_but_never_the_wrong_one() {
        for (v, s) in [(0.0, "0"), (12.0, "12"), (0.25, "0.25"), (2026.0, "2026"), (12_500.0, "12.5k"), (10_512.0, "10512"), (1e6, "1M"), (1_234_567.0, "1234567"), (-3.25e9, "-3.25B"), (2e12, "2T"), (1e20, "1.00e20"), (0.0001, "1.00e-4")] {
            assert_eq!(short(v), s);
        }
        assert_eq!((plain(0.1 + 0.2), plain(10.0), plain(1234.5)), ("0.3".into(), "10".into(), "1234.5".into()));
        let r = rows(&["at", "n"], [("08:00", 1), ("17:30", 2)].map(|(t, n)| vec![text(&format!("2026-03-01 {t}:00+02")), Value::Integer(n)]).to_vec());
        let plot = whole(&Chart::guess(&r), &r);
        assert_eq!((plot.x_label(plot.x.0), plot.hover(plot.x.1).unwrap().label), ("2026-03-01 08:00".into(), "2026-03-01 17:30".into()));
        // Dates alone have no time to show, however few.
        let r = rows(&["day", "n"], [1, 2].map(|d| vec![text(&format!("2026-03-0{d}")), Value::Integer(d)]).to_vec());
        let plot = whole(&Chart::guess(&r), &r);
        assert_eq!((plot.x_label(plot.x.0), plot.hover(plot.x.1).unwrap().label), ("2026-03-01".into(), "2026-03-02".into()));
    }

    #[test]
    fn part_of_a_result_says_so_whatever_the_kind() {
        let mut r = orders();
        r.add(vec![], true);
        for kind in Kind::ALL {
            let plot = whole(&Chart { kind, ..Chart::guess(&r) }, &r);
            assert!(plot.summary().contains("first 4 rows only"), "{}", plot.summary());
        }
    }

    /// Times the four first kinds over 200,000 rows without a shared place: run in release, `-- --ignored --nocapture`.
    #[test]
    #[ignore = "a benchmark"]
    fn plot_bench() {
        for n in [1_000i64, 50_000, 200_000] {
            let at = |i: i64| { let (y, m, d) = civil(i / 1440); format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:00", i / 60 % 24, i % 60) };
            let r = rows(&["at", "id", "v", "name"], (0..n).map(|i| vec![text(&at(i)), Value::Integer(i), Value::Real(((i * 7919) % 1000) as f64), text(&format!("name-{i}"))]).collect());
            let order: Vec<usize> = (0..r.len()).collect();
            for (label, kind, x) in [("line, dates", Kind::Line, 0), ("line, numbers", Kind::Line, 1), ("scatter", Kind::Scatter, 1), ("bar, labels", Kind::Bar, 3), ("histogram", Kind::Histogram, 0)] {
                let mut c = Chart::guess(&r);
                (c.kind, c.x, c.ys) = (kind, x, vec![2]);
                let mut ms: Vec<f64> = (0..15).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(c.plot(&r, &order)); t.elapsed().as_secs_f64() * 1e3 }).collect();
                ms.sort_by(f64::total_cmp);
                println!("BENCH {n:>6} {label:<14} median {:.3} ms, min {:.3}, max {:.3}", ms[7], ms[0], ms[14]);
            }
        }
    }

    /// Times grouping 200,000 rows, as [`plot_bench`] times drawing them.
    #[test]
    #[ignore = "a benchmark"]
    fn group_bench() {
        let n = 200_000i64;
        let at = |i: i64| { let (y, m, d) = civil(i / 1440); format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:00", i / 60 % 24, i % 60) };
        let r = rows(&["at", "v", "few", "many"], (0..n).map(|i| vec![text(&at(i)), Value::Decimal(format!("{}.{:02}", (i * 7919) % 1000, i % 100)), text(&format!("k{}", i % 12)), text(&format!("m{}", i % 50_000))]).collect());
        let c = Chart { ys: vec![1], ..Chart::default() };
        for (label, c) in [("by day", Chart { x: 0, by: Some(Period::Day), ..c.clone() }), ("12 categories", Chart { x: 2, ..c.clone() }), ("50,000 categories", Chart { x: 3, ..c.clone() }),
            ("50,000, top 10", Chart { x: 3, top: Some(10), sort: Sort::Value, ..c.clone() }), ("12 by 50,000 series", Chart { x: 2, series: Some(3), ..c.clone() })] {
            let mut ms: Vec<f64> = (0..9).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(whole(&c, &r)); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH {n:>6} {label:<20} median {:.3} ms, min {:.3}, max {:.3}", ms[4], ms[0], ms[8]);
        }
    }
}
