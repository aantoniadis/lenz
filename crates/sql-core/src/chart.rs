//! A result as a chart: its settings, and the points and axis ranges both adapters draw, computed from the fetched
//! rows in the grid's view once per change of the rows, the view or the settings.
use std::{borrow::Cow, collections::HashMap};

use lenz_content::theme::{Palette, mix};

use crate::{Command, colors::{Colors, Hue, Inks, Named}, dates::{Period, civil, date, local}, group::{Aggregate, aggregate, group}, pivot::{self, Pivot, Set, Share, Table}, result::{Column, Rows, Value}};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Bar,
    /// Bars along lines, their categories' names down the side.
    HorizontalBar,
    Line,
    /// A line filled to the ones under it.
    Area,
    /// The Y columns as bars, the last as a line on an axis of its own.
    BarLine,
    Pie,
    /// A pie with the whole in its middle.
    Donut,
    /// X by the series column, a value's place in the range as a shade.
    Heatmap,
    /// One value; over dates grouped by period, the last one and its change.
    Number,
    Scatter,
    /// The Y columns' values counted in equal bins; X is not used.
    Histogram,
    /// Totals by X down the side and the series column across the top.
    Pivot,
}

impl Kind {
    pub const ALL: [Kind; 12] = [Kind::Bar, Kind::HorizontalBar, Kind::Line, Kind::Area, Kind::BarLine, Kind::Pie, Kind::Donut, Kind::Heatmap,
        Kind::Number, Kind::Scatter, Kind::Histogram, Kind::Pivot];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Bar => "Bar",
            Kind::HorizontalBar => "Horizontal Bar",
            Kind::Line => "Line",
            Kind::Area => "Area",
            Kind::BarLine => "Bar and Line",
            Kind::Pie => "Pie",
            Kind::Donut => "Donut",
            Kind::Heatmap => "Heatmap",
            Kind::Number => "Number",
            Kind::Scatter => "Scatter",
            Kind::Histogram => "Histogram",
            Kind::Pivot => "Pivot Table",
        }
    }

    /// What it is for, in the list of kinds.
    pub fn about(self) -> &'static str {
        match self {
            Kind::Bar => "Compares categories; Stack puts series on each other",
            Kind::HorizontalBar => "The same along lines, with room for long names",
            Kind::Line => "Change over dates or numbers",
            Kind::Area => "How parts and their sum change",
            Kind::BarLine => "Two measures, each on an axis of its own",
            Kind::Pie => "Parts of a whole",
            Kind::Donut => "Parts of a whole, with the total",
            Kind::Heatmap => "A value for each pair of categories",
            Kind::Number => "One value, or the last period and its change",
            Kind::Scatter => "How two numbers relate",
            Kind::Histogram => "How often values occur",
            Kind::Pivot => "Totals by one column down and another across",
        }
    }

    /// The settings that change it, besides the kind and X, whatever the columns hold.
    fn uses(self) -> &'static [Setting] {
        use Setting::{By, Series, Sort, Stack, Top, Value};
        match self {
            Kind::Bar | Kind::HorizontalBar => &[Series, Stack, Value, By, Sort, Top],
            Kind::Line => &[Series, Value, By],
            Kind::Area => &[Series, Stack, Value, By],
            Kind::BarLine => &[Value, By, Sort, Top],
            Kind::Pie | Kind::Donut => &[Value],
            Kind::Heatmap => &[Series, Value, By],
            Kind::Number => &[Value, By],
            Kind::Scatter | Kind::Histogram => &[Series],
            Kind::Pivot => &[Series, Value, By, Sort],
        }
    }

    /// Whether each X value has a place of its own beside the last, whatever X holds.
    fn categorical(self) -> bool { matches!(self, Kind::Bar | Kind::HorizontalBar | Kind::BarLine | Kind::Pie | Kind::Donut | Kind::Heatmap) }

    /// Whether it draws the first Y column alone.
    fn single(self) -> bool { matches!(self, Kind::Pie | Kind::Donut | Kind::Heatmap | Kind::Number) }

    fn round(self) -> bool { matches!(self, Kind::Pie | Kind::Donut) }
}

/// How the series of bars or areas share a place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stack {
    /// Beside each other; areas are stacked all the same.
    #[default]
    Beside,
    Stacked,
    /// Stacked, each as its part of their sum.
    Percent,
}

impl Stack {
    pub fn label(self) -> &'static str { match self { Stack::Beside => "Side by Side", Stack::Stacked => "Stacked", Stack::Percent => "100%" } }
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
    pub stack: Stack,
    /// The Y column that X took, and its place among them.
    pub aside: Option<(usize, usize)>,
    /// Periods the X axis reaches over at least, by number: the charts of a dashboard share theirs.
    pub span: Option<(i64, i64)>,
    pub colors: Colors,
    /// The series, bars and slices with a colour of their own.
    pub inks: Named,
    /// What only a pivot table has.
    pub pivot: Pivot,
}

/// A setting stepped through its choices; the Y columns are ticked instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Kind,
    X,
    Series,
    Stack,
    Value,
    By,
    Sort,
    Top,
    Colors,
    /// The pivot's columns inside X.
    Within(usize),
    /// How the pivot's value column of this place becomes one.
    Of(usize),
    Share,
    Totals,
    Shade,
}

impl Setting {
    /// The command that lists its choices, where a list says more than their names.
    pub fn list(self) -> Option<Command> {
        match self {
            Setting::Kind => Some(Command::ChooseChartKind),
            Setting::Colors => Some(Command::ChooseColors),
            Setting::X | Setting::Series | Setting::Stack | Setting::Value | Setting::By | Setting::Sort | Setting::Top
                | Setting::Within(_) | Setting::Of(_) | Setting::Share | Setting::Totals | Setting::Shade => None,
        }
    }
}

/// A setting as both adapters show it: its choice, and the commands of the ones before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Picker {
    pub label: Cow<'static, str>,
    pub shown: String,
    pub back: Command,
    pub next: Command,
}

/// Why a column cannot be a Y column.
pub const NOT_NUMERIC: &str = "Not numeric: a chart plots numbers";
/// The most series a chart draws for each Y column; further ones become [`OTHER`] when rows are grouped, else are not drawn.
pub const MAX_SERIES: usize = 16;
/// The most parts a stack or a pie shows, which are told apart by colour alone: the last is [`OTHER`] when there are more.
pub const PARTS: usize = 7;
/// The most lines a heatmap draws.
const MAX_LINES: usize = 100;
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
    /// Where each point starts, when it stands on another series: its value is from there to the point.
    pub from: Vec<f64>,
    /// A line over bars, on [`Plot::second`].
    pub line: bool,
}

/// What a chart draws.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// [`Plot::series`] over an X and a Y axis.
    Axes,
    Slices(Slices),
    Grid(Grid),
    Number(Number),
    Table(Table),
}

/// A pie, from the top clockwise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slices {
    pub slices: Vec<Slice>,
    pub total: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slice {
    pub name: String,
    pub value: String,
    /// `12%`; the slices' add up to 100.
    pub percent: String,
    /// Where it starts and ends, in turns.
    pub from: f64,
    pub to: f64,
    pub other: bool,
}

/// A heatmap: the values at X places (the plot's axis) on named lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Grid {
    pub lines: Vec<String>,
    /// By line, then X place.
    pub cells: Vec<Vec<Option<Cell>>>,
    pub range: (f64, f64),
    /// The column its values are of.
    pub of: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub value: f64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Number {
    pub value: String,
    /// The period it is of, if of one.
    pub label: Option<String>,
    /// Its change from the period before, or why it is not compared.
    pub change: Option<String>,
}

/// The axis at the right, of the lines over bars.
#[derive(Clone, Debug, PartialEq)]
pub struct Second {
    pub range: (f64, f64),
    pub title: String,
}

/// A place the pointer is over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    X(f64),
    Slice(usize),
    /// A heatmap's X place and line, or a pivot's column and line.
    Cell(usize, usize),
}

// Places come from a plot, whose numbers are finite.
impl Eq for Spot {}

/// A chart ready to draw: its series, axis ranges and the rows it plots.
#[derive(Clone, Debug, PartialEq)]
pub struct Plot {
    pub kind: Kind,
    pub shape: Shape,
    pub series: Vec<Series>,
    pub axis: Axis,
    pub x: (f64, f64),
    pub y: (f64, f64),
    pub second: Option<Second>,
    /// Whether Y is a part of the whole, 0 to 100.
    pub percent: bool,
    /// Fetched rows that gave at least one point.
    pub plotted: usize,
    /// Categories past [`MAX_CATEGORIES`], not drawn.
    pub more: usize,
    /// Series past [`MAX_SERIES`], not drawn.
    pub more_series: usize,
    /// How rows sharing a place were made one, the first Y column's when each has its own; none when each row is a point.
    pub value: Option<Aggregate>,
    /// The calendar period X counts, when it does.
    pub period: Option<Period>,
    /// Which of the theme's series colours each series or slice has, where it is not its place's.
    pub tint: Vec<usize>,
    pub colors: Colors,
    /// The parts with a colour of their own.
    pub own: Vec<Option<Hue>>,
    /// Its titles stand beside it already: only the names of two Y axes are drawn.
    pub bare: bool,
    /// The number of the first period on X.
    pub first: i64,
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

/// The values under the pointer: the nearest place that has one, its label, and each series' value there.
#[derive(Clone, Debug, PartialEq)]
pub struct Hover {
    pub at: Spot,
    pub label: String,
    /// By colour index, as text in full.
    pub values: Vec<(usize, String)>,
}

/// Whether column `i` holds only numbers among its fetched values, and at least one.
pub fn numeric(rows: &Rows, i: usize) -> bool { rows.only_numbers(i) }

pub const TOO_MANY_PERIODS: &str = "More than 1,000 periods: choose a longer one";
/// Why a histogram has no X column.
pub const HISTOGRAM_X: &str = "A histogram bins its Y columns";
const EACH_ROW: &str = "Bars at one place cover each other: choose how rows become one value";
const NOT_USED: &str = "This kind of chart does not use it";
const NO_DATES: &str = "The X column holds no dates";
const NO_CATEGORIES: &str = "Periods stay in their order";
const NOT_PARTS: &str = "Only a sum or a count has parts that add up: change Value";
const NEGATIVE: &str = "Parts of a whole cannot be negative: choose Bar";
const NOTHING: &str = "The values add up to zero, so they have no parts";
const NO_LINES: &str = "Choose a Series column for the heatmap's lines";
const TWO_YS: &str = "Choose two Y columns: bars, and a line";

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

pub(crate) fn number(value: &Value) -> Option<f64> {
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
pub(crate) fn plain(v: f64) -> String {
    if v != 0.0 && (v.abs() < 1e-6 || v.abs() >= 1e15) { return format!("{v:e}"); }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Whether a column's name says its values are averaged, not added: `conversion_rate`, `Avg price`, not `generated`.
pub(crate) fn rate(name: &str) -> bool {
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
    fn groups(&self) -> bool { self.kind.uses().contains(&Setting::Value) }

    /// The Y columns drawn: all, or the first.
    pub fn plotted(&self) -> &[usize] { &self.ys[..if self.kind.single() { self.ys.len().min(1) } else { self.ys.len() }] }

    /// The column that splits the rows, for a kind that has series.
    pub(crate) fn split(&self) -> Option<usize> { self.series.filter(|_| self.kind.uses().contains(&Setting::Series)) }

    /// Whether the series stand on each other, and as parts of 100.
    fn stacked(&self) -> Option<bool> {
        match (self.kind, self.stack) {
            (Kind::Bar | Kind::HorizontalBar | Kind::Area, Stack::Percent) => Some(true),
            (Kind::Area, _) | (Kind::Bar | Kind::HorizontalBar, Stack::Stacked) => Some(false),
            _ => None,
        }
    }

    /// The ways of stacking this kind has.
    fn stacks(&self) -> &'static [Stack] { if self.kind == Kind::Area { &[Stack::Stacked, Stack::Percent] } else { &[Stack::Beside, Stack::Stacked, Stack::Percent] } }

    /// Whether what is drawn counts values, which need not be numbers.
    fn counts(&self) -> bool { self.groups() && matches!(self.value, Measure::With(how) if !how.numeric()) }

    /// Why column `y` cannot be a Y column of this chart, if not.
    pub fn y_ready(&self, rows: &Rows, y: usize) -> Result<(), &'static str> {
        if y >= rows.columns().len() { return Err("No such column"); }
        if self.kind == Kind::Pivot {
            if self.levels().contains(&y) || self.across() == Some(y) { return Err("It names the rows or the columns"); }
            return if self.ys.len() >= pivot::MAX_VALUES && !self.ys.contains(&y) { Err("A pivot table has four values at most") } else { Ok(()) };
        }
        if y == self.x && self.kind != Kind::Histogram { return Err("This is the X column"); }
        if !self.counts() && !numeric(rows, y) { return Err(NOT_NUMERIC); }
        Ok(())
    }

    /// Why this chart, drawn as `plot`, cannot take the setting `command` makes, if not.
    pub fn setting_ready(&self, command: &Command, rows: &Rows, plot: &Plot) -> Result<(), &'static str> {
        let width = rows.columns().len();
        match command {
            Command::ChartX(_) if self.kind == Kind::Histogram => Err(HISTOGRAM_X),
            Command::Pivot(set) => self.pivot_ready(set, rows, plot),
            Command::ChartTop(_) if self.kind == Kind::Pivot => Err(NOT_USED),
            Command::ChartX(i) | Command::ChartSeries(Some(i)) if *i >= width => Err("No such column"),
            Command::ChartY(i) => self.y_ready(rows, *i),
            Command::ChartSeries(_) if !self.kind.uses().contains(&Setting::Series) => Err(NOT_USED),
            Command::ChartValue(_) if !self.groups() => Err(NOT_USED),
            Command::ChartValue(Measure::Each) if self.kind != Kind::Line => Err(EACH_ROW),
            Command::ChartValue(Measure::With(how)) if (self.stacked().is_some() || self.kind.round()) && !how.adds_up() => Err(NOT_PARTS),
            Command::ChartStack(stack) if !self.kind.uses().contains(&Setting::Stack) || !self.stacks().contains(stack) => Err(NOT_USED),
            Command::ChartStack(stack) if *stack != Stack::Beside && plot.value.is_some_and(|how| !how.adds_up()) => Err(NOT_PARTS),
            Command::ChartBy(_) if !self.kind.uses().contains(&Setting::By) => Err(NOT_USED),
            Command::ChartBy(_) if !plot.dates => Err(NO_DATES),
            Command::ChartSort(_) | Command::ChartTop(_) if !self.kind.uses().contains(&Setting::Sort) => Err(NOT_USED),
            Command::ChartSort(_) | Command::ChartTop(_) if plot.period.is_some() => Err(NO_CATEGORIES),
            Command::ChartColors(_) | Command::ChartInk { .. } if !self.colored() => Err(NOT_USED),
            _ => Ok(()),
        }
    }

    /// Makes the setting `command` says; any other command changes nothing.
    pub(crate) fn set(&mut self, command: &Command) {
        if self.kind == Kind::Pivot && let Command::ChartX(x) = command { self.trade(*x); }
        match command {
            Command::ChartKind(kind) => {
                let before = (self.kind != Kind::Pivot).then(|| self.ys.clone());
                if before.is_none() && *kind != Kind::Pivot && let Some((had, left)) = self.pivot.had.take() && self.ys == left { self.ys = had; }
                self.set_kind(*kind);
                if let Some(had) = before && self.kind == Kind::Pivot {
                    self.tidy();
                    self.pivot.had = (self.ys != had).then(|| (had, self.ys.clone()));
                }
            }
            Command::ChartX(x) => { self.set_x(*x); self.pivot.closed.clear(); }
            Command::ChartSeries(series) => { self.series = *series; self.inks.clear(); self.pivot.order = None; }
            Command::ChartY(y) => self.toggle_y(*y),
            Command::ChartValue(value) => self.value = *value,
            Command::ChartBy(by) => self.by = *by,
            Command::ChartSort(sort) => { self.sort = *sort; self.pivot.order = None; }
            Command::ChartTop(top) => self.top = *top,
            Command::ChartStack(stack) => self.stack = *stack,
            Command::ChartColors(colors) => self.colors = *colors,
            Command::ChartInk { part, hue } => crate::colors::set(&mut self.inks, part, *hue),
            _ => {}
        }
        if self.kind == Kind::Pivot { self.tidy(); }
    }

    /// The settings that change this chart, drawn as `plot`, in the order both adapters list them.
    pub fn settings(&self, plot: &Plot) -> Vec<Setting> {
        let fits = |setting: &&Setting| match setting {
            Setting::By => plot.dates,
            Setting::Sort | Setting::Top => plot.period.is_none(),
            _ => true,
        };
        if self.kind == Kind::Pivot {
            let more = self.pivot.within[0].is_some().then_some(Setting::Within(1));
            return [Setting::Kind, Setting::X, Setting::Within(0)].into_iter().chain(more).chain([Setting::Series]).chain(plot.dates.then_some(Setting::By))
                .chain((0..self.ys.len().min(pivot::MAX_VALUES)).map(Setting::Of)).chain([Setting::Share, Setting::Sort, Setting::Totals, Setting::Shade]).chain(self.colored().then_some(Setting::Colors)).collect();
        }
        [Setting::Kind, Setting::X].iter().chain(self.kind.uses().iter().filter(fits)).copied().chain(self.colored().then_some(Setting::Colors)).collect()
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
        let table = self.kind == Kind::Pivot;
        // A step never takes a value column: it would be gone from the values at the next one. Unticked, it is free.
        let columned = |label: &'static str, now: Option<usize>, not: &[usize], command: &dyn Fn(Option<usize>) -> Command| {
            let all: Vec<Option<usize>> = std::iter::once(None).chain((0..columns.len()).filter(|c| !not.contains(c) && !self.ys.contains(c)).map(Some)).collect();
            let (back, next) = beside(&all, now);
            Picker { label: label.into(), shown: now.map_or("none".to_owned(), name), back: command(back), next: command(next) }
        };
        let either = |label: &'static str, on: bool, set: &dyn Fn(bool) -> Set| Picker { label: label.into(), shown: if on { "On" } else { "Off" }.into(), back: Command::Pivot(set(!on)), next: Command::Pivot(set(!on)) };
        match setting {
            Setting::Within(n) => {
                let not: Vec<usize> = std::iter::once(self.x).chain(self.pivot.within.iter().take(n).copied().flatten()).chain(self.series).collect();
                columned(if n == 0 { "Inside" } else { "Inside 2" }, self.pivot.within.get(n).copied().flatten(), &not, &|c| Command::Pivot(Set::Within(n, c)))
            }
            Setting::Of(n) => {
                let y = self.ys.get(n).copied().unwrap_or(0);
                let how = match &plot.shape { Shape::Table(t) => t.hows.get(n).copied(), _ => None }.unwrap_or(Aggregate::Sum);
                let all: Vec<Aggregate> = Aggregate::ALL.into_iter().filter(|a| !a.numeric() || !matches!(&plot.shape, Shape::Table(t) if t.words.contains(&y))).collect();
                let (back, next) = beside(&all, how);
                Picker { label: name(y).into(), shown: how.label().to_owned(), back: Command::Pivot(Set::Of(y, back)), next: Command::Pivot(Set::Of(y, next)) }
            }
            Setting::Share => {
                let all: Vec<Share> = Share::ALL.into_iter().filter(|s| *s != Share::Row || self.across().is_some()).collect();
                let (back, next) = beside(&all, self.pivot.share);
                Picker { label: "Show".into(), shown: self.pivot.share.label().to_owned(), back: Command::Pivot(Set::Share(back)), next: Command::Pivot(Set::Share(next)) }
            }
            Setting::Totals => either("Totals", !self.pivot.bare, &Set::Totals),
            Setting::Shade => either("Shade", self.pivot.shaded, &Set::Shade),
            Setting::Series if table => columned("Columns", self.across(), &self.levels(), &Command::ChartSeries),
            Setting::Sort if table => {
                let (back, next) = beside(&[Sort::Name, Sort::Value], if self.sort == Sort::Value { Sort::Value } else { Sort::Name });
                let shown = match &self.pivot.order { Some((head, up)) => format!("{head} {}", if *up { '↑' } else { '↓' }), None if self.sort == Sort::Value => Sort::Value.label().into(), None => Sort::Name.label().into() };
                Picker { label: "Sort".into(), shown, back: Command::ChartSort(back), next: Command::ChartSort(next) }
            }
            Setting::Kind => {
                let (back, next) = beside(&Kind::ALL, self.kind);
                Picker { label: "Kind".into(), shown: self.kind.label().to_owned(), back: Command::ChartKind(back), next: Command::ChartKind(next) }
            }
            Setting::X if table => {
                let all: Vec<usize> = (0..columns.len()).filter(|c| !self.ys.contains(c)).collect();
                let (back, next) = if all.is_empty() { (self.x, self.x) } else { beside(&all, self.x) };
                Picker { label: "Rows".into(), shown: name(self.x), back: Command::ChartX(back), next: Command::ChartX(next) }
            }
            Setting::X => Picker {
                label: "X".into(),
                shown: if self.kind == Kind::Histogram { "—".to_owned() } else { name(self.x) },
                back: Command::ChartX((self.x + width - 1) % width),
                next: Command::ChartX((self.x + 1) % width),
            },
            Setting::Series => {
                let all: Vec<Option<usize>> = std::iter::once(None).chain((0..columns.len()).map(Some)).collect();
                let (back, next) = beside(&all, self.series);
                Picker { label: "Series".into(), shown: self.series.map_or("none".to_owned(), name), back: Command::ChartSeries(back), next: Command::ChartSeries(next) }
            }
            Setting::Value => {
                let mut all = vec![Measure::Auto];
                if self.kind == Kind::Line { all.push(Measure::Each); }
                let parts = self.stacked().is_some() || self.kind.round();
                all.extend(Aggregate::ALL.into_iter().filter(|how| !parts || how.adds_up()).map(Measure::With));
                let (back, next) = beside(&all, self.value);
                let drawn = plot.value.map_or("Each Row", Aggregate::label);
                let shown = match self.value { Measure::With(how) => how.label().to_owned(), Measure::Each if self.kind == Kind::Line => "Each Row".to_owned(), _ => format!("Auto ({drawn})") };
                Picker { label: "Value".into(), shown, back: Command::ChartValue(back), next: Command::ChartValue(next) }
            }
            Setting::By => {
                let all: Vec<Option<Period>> = std::iter::once(None).chain(Period::ALL.map(Some)).collect();
                let (back, next) = beside(&all, self.by);
                Picker { label: "By".into(), shown: self.by.map_or("As Is", Period::label).to_owned(), back: Command::ChartBy(back), next: Command::ChartBy(next) }
            }
            Setting::Stack => {
                let now = if self.stacked() == Some(false) { Stack::Stacked } else { self.stack };
                let (back, next) = beside(self.stacks(), now);
                Picker { label: "Stack".into(), shown: now.label().to_owned(), back: Command::ChartStack(back), next: Command::ChartStack(next) }
            }
            Setting::Colors => {
                let (back, next) = beside(&Colors::ALL, self.colors);
                Picker { label: "Colors".into(), shown: self.colors.label().to_owned(), back: Command::ChartColors(back), next: Command::ChartColors(next) }
            }
            Setting::Sort => {
                let (back, next) = beside(&Sort::ALL, self.sort);
                Picker { label: "Sort".into(), shown: self.sort.label().to_owned(), back: Command::ChartSort(back), next: Command::ChartSort(next) }
            }
            Setting::Top => {
                let all: Vec<Option<usize>> = std::iter::once(None).chain(TOPS.map(Some)).collect();
                let (back, next) = beside(&all, self.top);
                Picker { label: "Top".into(), shown: self.top.map_or("All".to_owned(), |n| n.to_string()), back: Command::ChartTop(back), next: Command::ChartTop(next) }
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
        if self.kind == Kind::Histogram { return; }
        // A Y column that X takes comes back once X moves on, as when X steps through the columns.
        if let Some((at, y)) = self.aside.take_if(|(_, y)| *y != x) && !self.ys.contains(&y) { self.ys.insert(at.min(self.ys.len()), y); }
        if let Some(at) = self.ys.iter().position(|y| *y == x) { self.aside = Some((at, self.ys.remove(at))); }
    }

    /// Plots column `y`, or stops plotting it.
    pub fn toggle_y(&mut self, y: usize) {
        self.aside = None;
        // A kind of one Y column takes the new one in place of the last.
        if self.kind.single() {
            match (self.ys.iter().position(|i| *i == y), self.ys.first_mut()) {
                (Some(0), _) => self.ys.clear(),
                (Some(at), _) => self.ys.swap(0, at),
                // The others stay for the kinds that draw them.
                (None, Some(first)) => *first = y,
                (None, None) => self.ys.push(y),
            }
            return;
        }
        match self.ys.iter().position(|c| *c == y) {
            Some(at) => { self.ys.remove(at); }
            None => { self.ys.push(y); self.ys.sort_unstable(); }
        }
    }

    /// Why this pivot, drawn as `plot`, cannot take the setting `set`, if not.
    fn pivot_ready(&self, set: &Set, rows: &Rows, plot: &Plot) -> Result<(), &'static str> {
        let Shape::Table(t) = &plot.shape else { return Err("Only a pivot table has this") };
        match set {
            Set::Within(_, Some(c)) if *c >= rows.columns().len() => Err("No such column"),
            Set::Within(_, Some(c)) if *c == self.x || Some(*c) == self.across() => Err("It names the rows or the columns"),
            Set::Within(1, Some(_)) if self.pivot.within[0].is_none() => Err("Choose the column inside the rows first"),
            Set::Of(y, _) if !self.ys.contains(y) => Err("It is no value of the pivot table"),
            Set::Of(y, how) if how.numeric() && !numeric(rows, *y) => Err("Only numbers have a sum, an average, a least and a greatest"),
            Set::Share(share) if *share != Share::Value && !self.parts_add_up(rows) => Err("Only sums and counts are parts of a total"),
            Set::Share(Share::Row) if self.across().is_none() => Err("Choose a Columns column first"),
            Set::Order(c) if *c >= t.heads.len() => Err("No such column"),
            Set::Fold(l) if t.lines.get(*l).is_none_or(|l| l.open.is_none()) => Err("No lines are inside it"),
            _ => Ok(()),
        }
    }

    /// Why this chart cannot be drawn, if not.
    pub fn ready(&self, rows: &Rows) -> Result<(), &'static str> {
        if self.kind == Kind::Pivot { return Ok(()); }
        if self.ys.is_empty() && !(self.groups() && self.value == Measure::With(Aggregate::Count)) { return Err("Choose a Y column"); }
        if !self.counts() && self.plotted().iter().any(|&y| !numeric(rows, y)) { return Err(NOT_NUMERIC); }
        if self.kind == Kind::BarLine && self.ys.len() < 2 { return Err(TWO_YS); }
        if self.kind == Kind::Heatmap && self.series.is_none() { return Err(NO_LINES); }
        Ok(())
    }

    /// What this chart draws of the rows `order` (fetched rows, in the grid's view order).
    pub fn plot(&self, rows: &Rows, order: &[usize]) -> Plot {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() / 86_400.0);
        self.plot_at(rows, order, now)
    }

    /// [`Chart::plot`] at the moment `now`, in days since 1970-01-01.
    fn plot_at(&self, rows: &Rows, order: &[usize], now: f64) -> Plot { self.draw(rows, order, now, None) }

    /// Where [`Chart::plot`] puts each row it draws: the row, its part among the series column's values, and its X.
    pub(crate) fn places(&self, rows: &Rows, order: &[usize]) -> Vec<(usize, usize, f64)> {
        let mut places = Vec::new();
        self.draw(rows, order, 0.0, Some(&mut places));
        places
    }

    /// The pivot table as a plot.
    fn pivot_plot(&self, rows: &Rows, order: &[usize]) -> Plot {
        let (table, more_series, more, dates) = self.table(rows, order);
        let name = |c: usize| rows.columns().get(c).map_or(String::new(), |c| c.name.clone());
        let mut measures: Vec<&str> = Vec::new();
        for h in &table.heads { if !measures.contains(&h.value.as_str()) { measures.push(&h.value); } }
        let titles = (measures.join(", "), self.levels().into_iter().chain(self.across()).map(name).collect::<Vec<_>>().join(", "));
        let problem = table.lines.is_empty().then_some("No rows for a pivot table");
        let mut plot = Plot {
            kind: self.kind, axis: Axis::Labels(Vec::new()), x: (-0.5, 0.5), y: (0.0, 1.0), shape: Shape::Table(table), series: Vec::new(), second: None, percent: false, plotted: order.iter().filter(|r| **r < rows.len()).count(),
            more, more_series, value: None, period: None, tint: Vec::new(), colors: Colors::Theme, own: Vec::new(), bare: false, first: 0, dates, times: false, titles, partial: partial(rows), shift: 0.0, problem,
        };
        plot.paint(self.colors, &[&self.inks]);
        plot
    }

    fn draw(&self, rows: &Rows, order: &[usize], now: f64, seen: Option<&mut Vec<(usize, usize, f64)>>) -> Plot {
        if self.kind == Kind::Pivot { return self.pivot_plot(rows, order); }
        let all = rows.rows();
        let read = axis_of(rows, self.x);
        let dates = read == Axis::Date;
        let histogram = self.kind == Kind::Histogram;
        let split = self.split();
        let period = self.by.filter(|_| dates && self.kind.uses().contains(&Setting::By));
        // Every row in one place: X is not used.
        let one = histogram || self.kind == Kind::Number && period.is_none();
        let categorical = !one && period.is_none() && (self.kind.categorical() || matches!(read, Axis::Labels(_)));
        let mut problem = self.ready(rows).err();

        let (mut keys, mut categories) = (Names::default(), Names::default());
        let mut shift = None;
        let mut places: Vec<(usize, Place)> = Vec::with_capacity(order.len());
        for &r in order {
            let Some(row) = all.get(r) else { continue };
            let x = match (row.get(self.x), period) {
                _ if one => Some(0.0),
                (Some(Value::Text(t)), Some(period)) => local(t).map(|(at, offset)| { shift.get_or_insert(offset); period.of(at + offset) as f64 }),
                (_, Some(_)) => None,
                (Some(v), _) if categorical => Some(categories.of(v, r) as f64),
                (Some(Value::Text(t)), _) if dates => local(t).map(|(at, offset)| { shift.get_or_insert(offset); at }),
                (v, _) => v.and_then(number),
            };
            let Some(x) = x else { continue };
            places.push((r, (split.and_then(|s| row.get(s)).map_or(0, |v| keys.of(v, r)), x)));
        }

        let times = read == Axis::Date && !categorical && !one && period.is_none()
            && places.iter().any(|(_, (_, x))| ((x + shift.unwrap_or(0.0)) * 1440.0).round().rem_euclid(1440.0) != 0.0);
        let mut names = Vec::new();
        let mut first_period = 0;
        if let Some(period) = period && !places.is_empty() {
            // Every period from the first to the last, so one without rows keeps its place.
            let (first, last) = range(places.iter().map(|(_, (_, n))| *n));
            let (first, last) = self.span.map_or((first, last), |(a, b)| (first.min(a as f64), last.max(b as f64)));
            if last - first >= MAX_CATEGORIES as f64 {
                problem = problem.or(Some(TOO_MANY_PERIODS));
                places.clear();
            } else {
                first_period = first as i64;
                names = (first as i64..=last as i64).map(|n| period.name(n)).collect();
                for (_, (_, n)) in &mut places { *n -= first; }
            }
        }

        let ys: Vec<Option<usize>> = if self.ys.is_empty() && problem.is_none() { vec![None] } else { self.plotted().iter().copied().map(Some).collect() };
        // Left to itself, each column by what its name says it is.
        let guess = |y: &Option<usize>| if y.and_then(|y| rows.columns().get(y)).is_some_and(|c| rate(&c.name)) { Aggregate::Average } else { Aggregate::Sum };
        let chosen = match self.value { Measure::With(how) if self.groups() => Some(how), _ => None };
        let hows: Vec<Aggregate> = ys.iter().map(|y| chosen.unwrap_or(guess(y))).collect();
        let how = hows.first().copied().unwrap_or(Aggregate::Sum);
        let placed = Placed { rows, places, ys };
        let mut more = 0;
        let mut slots = None;
        let mut folded = 0;
        if categorical {
            let cut = self.categories(&placed, &categories, how);
            (names, more) = (cut.names, cut.more);
            if cut.other { folded = categories.len() + 1 - names.len(); }
            slots = Some(cut.of);
        }
        let slot = |x: f64| match &slots { None => Some(x), Some(of) => of[x as usize].map(|at| at as f64) };

        // Each row a point, unless a choice, a fold or a shared place makes groups of them.
        let cap = if self.kind == Kind::Heatmap { MAX_LINES } else if self.stacked().is_some() { PARTS } else { MAX_SERIES };
        let mut grouping = chosen.is_some() || folded > 0 || self.stacked().is_some() && keys.len() > cap;
        let mut series = None;
        if !grouping {
            let parts = self.series_slots(&placed, &keys, cap, None);
            let points = each(&placed, &parts, slot, matches!(self.kind, Kind::Line | Kind::Area));
            let auto = self.groups() && (self.value != Measure::Each || self.kind != Kind::Line);
            grouping = auto && points.0.iter().any(|p| shared(p, names.len()));
            // The kinds that write their values out take them exact, each row a group of its own.
            if !grouping && !self.kind.single() { series = Some((parts, points)); }
        }
        let (parts, (points, plotted), values) = match series {
            Some((parts, points)) => (parts, points, Vec::new()),
            None => {
                let parts = self.series_slots(&placed, &keys, cap, Some(how));
                let (points, values, plotted) = grouped(&placed, &parts, slot, &hows);
                (parts, (points, plotted), values)
            }
        };

        if let Some(seen) = seen { seen.extend(placed.places.iter().filter_map(|(r, (k, x))| Some((*r, parts.of[*k]?, slot(*x)?)))); }

        let mut values = values.into_iter();
        let mut series: Vec<Series> = points.into_iter().enumerate().map(|(i, points)| {
            let (part, n) = (i / placed.ys.len(), i % placed.ys.len());
            let column = placed.ys[n].map_or("rows".to_owned(), |y| rows.columns()[y].name.clone());
            let name = match split {
                None => column,
                Some(_) if placed.ys.len() == 1 => parts.names[part].clone(),
                Some(_) => format!("{column} · {}", parts.names[part]),
            };
            Series { name, points, values: values.next().unwrap_or_default(), other: parts.other && part + 1 == parts.names.len(), from: Vec::new(),
                line: self.kind == Kind::BarLine && n + 1 == placed.ys.len() }
        }).collect();

        let titles = self.titles(rows, grouping.then_some(hows.as_slice()), period);
        let percent = self.stacked() == Some(true);
        if self.stacked().is_some() || self.kind.round() {
            if grouping && hows.iter().any(|how| !how.adds_up()) { problem = problem.or(Some(NOT_PARTS)); }
            if (percent || self.kind != Kind::Bar && self.kind != Kind::HorizontalBar) && series.iter().any(|s| s.points.iter().any(|p| p.1 < 0.0)) { problem = problem.or(Some(NEGATIVE)); }
        }
        if self.stacked().is_some() && problem.is_none() { stack(&mut series, self.kind == Kind::Area, percent); }
        let (x, y) = if histogram { histogram_bins(&mut series) } else {
            let y = range(series.iter().filter(|s| !s.line).flat_map(|s| s.points.iter().map(|p| p.1).chain(s.from.iter().copied())));
            let labelled = categorical || period.is_some();
            (if labelled { (-0.5, names.len().max(1) as f64 - 0.5) } else { pad(range(series.iter().flat_map(|s| s.points.iter().map(|p| p.0)))) }, y)
        };
        let from_zero = |y: (f64, f64)| (y.0.min(0.0), y.1.max(0.0));
        let y = if matches!(self.kind, Kind::Line | Kind::Scatter) { y } else { from_zero(y) };
        let second = (self.kind == Kind::BarLine && problem.is_none()).then(|| Second {
            range: nice(pad(from_zero(range(series.iter().filter(|s| s.line).flat_map(|s| s.points.iter().map(|p| p.1))))), 5),
            title: titles.2,
        });
        let shape = match self.kind {
            _ if problem.is_some() => Shape::Axes,
            Kind::Pie | Kind::Donut => match slices(&placed, &series, &names, folded, how) {
                Ok(s) => Shape::Slices(s),
                Err(why) => { problem = Some(why); Shape::Axes }
            },
            Kind::Heatmap => Shape::Grid(grid(&series, names.len(), self.plotted().first().and_then(|y| rows.columns().get(*y)).map_or("rows".into(), |c| c.name.clone()))),
            Kind::Number => match headline(&series, &names, period.map(|p| (now + shift.unwrap_or(0.0)) < p.start(first_period + names.len() as i64))) {
                Some(n) => Shape::Number(n),
                None => { problem = Some("No value to show"); Shape::Axes }
            },
            Kind::Bar | Kind::HorizontalBar | Kind::Line | Kind::Area | Kind::BarLine | Kind::Scatter | Kind::Histogram | Kind::Pivot => Shape::Axes,
        };
        let axis = if one { Axis::Number } else if categorical || period.is_some() { Axis::Labels(names) } else { read };
        let mut plot = Plot {
            kind: self.kind, shape, series, axis, x, y: if percent { (0.0, 100.0) } else { nice(pad(y), 5) }, second, percent, plotted, more,
            more_series: parts.more, value: grouping.then_some(how), period, tint: Vec::new(), colors: Colors::Theme, own: Vec::new(), bare: false, first: first_period, dates, times, titles: (titles.0, titles.1), partial: partial(rows), shift: shift.unwrap_or(0.0), problem,
        };
        plot.paint(self.colors, &[&self.inks]);
        plot
    }

    /// The titles of the Y axis, with how its values were made, of the X axis, and of the second Y axis.
    fn titles(&self, rows: &Rows, hows: Option<&[Aggregate]>, period: Option<Period>) -> (String, String, String) {
        let name = |i: usize| rows.columns().get(i).map_or(String::new(), |c| c.name.clone());
        let ys: Vec<String> = self.plotted().iter().map(|y| name(*y)).collect();
        if self.kind == Kind::Histogram { return ("count".to_owned(), ys.join(", "), String::new()); }
        let lower = |how: Aggregate| how.label().to_lowercase();
        let of = |range: std::ops::Range<usize>| match hows.and_then(|h| h.get(range.clone())) {
            _ if self.ys.is_empty() => "count of rows".to_owned(),
            Some(h) if h.windows(2).all(|w| w[0] == w[1]) && !h.is_empty() => format!("{} of {}", lower(h[0]), ys[range].join(", ")),
            Some(h) => h.iter().zip(&ys[range]).map(|(how, y)| format!("{} of {y}", lower(*how))).collect::<Vec<_>>().join(", "),
            None => ys[range].join(", "),
        };
        let bars = if self.kind == Kind::BarLine { ys.len().saturating_sub(1) } else { ys.len() };
        let x = period.map_or_else(|| name(self.x), |p| format!("{} by {}", name(self.x), p.label().to_lowercase()));
        (of(0..bars), x, if bars < ys.len() { of(bars..ys.len()) } else { String::new() })
    }

    /// The categories drawn, in this chart's order; for bars, the ones past [`Chart::top`] are one, at the end.
    fn categories(&self, placed: &Placed, found: &Names, how: Aggregate) -> Slots {
        let value = |c: usize| placed.rows.rows().get(found.first[c]).and_then(|r| r.get(self.x)).unwrap_or(&Value::Null);
        // A pie's greatest slices come first; a heatmap's numbers run in their order; other kinds do as told, or as fetched.
        let (sort, top) = match self.kind {
            _ if self.kind.round() => (Sort::Value, (found.len() > PARTS).then_some(PARTS - 1)),
            Kind::Heatmap if numeric(placed.rows, self.x) => (Sort::Name, None),
            _ if self.kind.uses().contains(&Setting::Sort) => (self.sort, self.top.filter(|n| found.len() > *n)),
            _ => (Sort::Fetched, None),
        };
        let ranks = if top.is_some() || sort == Sort::Value { placed.ranks(found.len(), |(_, x)| x as usize, how) } else { Vec::new() };
        let mut drawn: Vec<usize> = (0..found.len()).collect();
        let mut folded = Vec::new();
        if let Some(n) = top { (drawn, folded) = greatest(drawn, &ranks, n); }
        match sort {
            Sort::Value => drawn.sort_by(|a, b| ranks[*b].total_cmp(&ranks[*a])),
            Sort::Name => drawn.sort_by(|a, b| value(*a).compare(value(*b))),
            Sort::Fetched => {}
        }
        let more = drawn.len().saturating_sub(MAX_CATEGORIES);
        drawn.truncate(MAX_CATEGORIES);
        slots(found.len(), &drawn, &folded, more, |c| value(c).display().into_owned())
    }

    /// The series drawn: the first `cap`, or with `how` rows are grouped, the greatest and the rest as one. A heatmap's
    /// lines are never one, which its shades would be lost to, and numbers run in their order.
    fn series_slots(&self, placed: &Placed, found: &Names, cap: usize, how: Option<Aggregate>) -> Slots {
        let value = |k: usize| placed.rows.rows().get(*found.first.get(k)?)?.get(self.split()?);
        let n = found.len().max(1);
        let mut drawn: Vec<usize> = (0..n).collect();
        let mut folded = Vec::new();
        if self.kind == Kind::Heatmap {
            if self.split().is_some_and(|s| numeric(placed.rows, s)) { drawn.sort_by(|a, b| value(*a).unwrap_or(&Value::Null).compare(value(*b).unwrap_or(&Value::Null))); }
        } else if n > cap && let Some(how) = how {
            (drawn, folded) = greatest(drawn, &placed.ranks(n, |(k, _)| k, how), cap - 1);
        }
        let more = drawn.len().saturating_sub(cap);
        drawn.truncate(cap);
        slots(n, &drawn, &folded, more, |k| value(k).map_or(String::new(), |v| v.display().into_owned()))
    }
}

fn partial(rows: &Rows) -> Option<Partial> {
    if rows.truncated { Some(Partial::Bound(rows.len())) } else if rows.more || rows.cut { Some(Partial::Fetched(rows.len())) } else { None }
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
fn grouped(placed: &Placed, series: &Slots, slot: impl Fn(f64) -> Option<f64>, hows: &[Aggregate]) -> (Vec<Vec<(f64, f64)>>, Vec<Vec<Value>>, usize) {
    let mut groups = group(placed.places.iter().filter_map(|(r, (k, x))| Some(((series.of[*k]?, (slot(*x)? + 0.0).to_bits()), *r))));
    groups.sort_by(|a, b| a.key.0.cmp(&b.key.0).then(f64::from_bits(a.key.1).total_cmp(&f64::from_bits(b.key.1))));
    let counted = |v: &Value, how: Aggregate| if how.numeric() { number(v).is_some() } else { *v != Value::Null };
    let n = series.names.len() * placed.ys.len();
    let (mut points, mut values, mut plotted) = (vec![Vec::new(); n], vec![Vec::new(); n], 0);
    for g in &groups {
        plotted += g.rows.iter().filter(|&&r| placed.ys.iter().zip(hows).any(|(y, how)| y.is_none_or(|y| placed.rows.rows()[r as usize].get(y).is_some_and(|v| counted(v, *how))))).count();
        for (n, (y, how)) in placed.ys.iter().zip(hows).enumerate() {
            let value = aggregate(placed.rows, &g.rows, *y, *how);
            let Some(at) = number(&value) else { continue };
            points[g.key.0 * placed.ys.len() + n].push((f64::from_bits(g.key.1), at));
            values[g.key.0 * placed.ys.len() + n].push(value);
        }
    }
    (points, values, plotted)
}

/// Puts each series' points on the ones before it, those under zero downwards; as parts of 100 when `percent`. Areas
/// (`fill`) have a point wherever another has, or their edges would cross.
fn stack(series: &mut [Series], fill: bool, percent: bool) {
    let mut xs: Vec<f64> = series.iter().flat_map(|s| s.points.iter().map(|p| p.0)).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let index = |x: f64| xs.partition_point(|at| *at < x);
    let mut totals = vec![0.0; xs.len()];
    for (x, y) in series.iter().flat_map(|s| &s.points) { totals[index(*x)] += y; }
    let (mut up, mut down) = (vec![0.0; xs.len()], vec![0.0; xs.len()]);
    for s in series {
        if s.values.is_empty() { s.values = s.points.iter().map(|p| Value::Real(p.1)).collect(); }
        if fill && s.points.len() < xs.len() {
            let mut own = s.points.iter().copied().zip(std::mem::take(&mut s.values)).peekable();
            // A place filled in has no value to show.
            (s.points, s.values) = xs.iter().map(|&x| own.next_if(|(p, _)| p.0 == x).unwrap_or(((x, 0.0), Value::Null))).unzip();
        }
        s.from = Vec::with_capacity(s.points.len());
        for (x, y) in &mut s.points {
            let at = index(*x);
            let part = if !percent { *y } else if totals[at] > 0.0 { *y / totals[at] * 100.0 } else { 0.0 };
            let side = if part < 0.0 { &mut down } else { &mut up };
            s.from.push(side[at]);
            side[at] += part;
            *y = side[at];
        }
    }
}

/// `value` as the pointer shows it: every digit when it is exact.
pub(crate) fn full(value: &Value, or: f64) -> String { match value { Value::Integer(_) | Value::Decimal(_) => value.display().into_owned(), _ => plain(or) } }

/// The parts in whole percents that add up to 100: the ones rounded down the most get what is left.
fn percents(parts: &[f64]) -> Vec<String> {
    let mut whole: Vec<u32> = parts.iter().map(|p| (p * 100.0).floor() as u32).collect();
    let mut by: Vec<usize> = (0..parts.len()).collect();
    by.sort_by(|a, b| (parts[*b] * 100.0).fract().total_cmp(&(parts[*a] * 100.0).fract()));
    let left = 100u32.saturating_sub(whole.iter().sum()) as usize;
    for i in by.into_iter().take(left) { whole[i] += 1; }
    whole.iter().zip(parts).map(|(w, p)| if *w == 0 && *p > 0.0 { "<1%".to_owned() } else { format!("{w}%") }).collect()
}

/// The points of a series with their values, along X.
fn along(s: &Series) -> Vec<((f64, f64), String)> {
    let mut all: Vec<_> = s.points.iter().enumerate().map(|(i, p)| (*p, full(s.values.get(i).unwrap_or(&Value::Null), p.1))).collect();
    all.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
    all
}

/// The one series as slices of its sum; the last stands for `folded` categories, if any.
fn slices(placed: &Placed, series: &[Series], names: &[String], folded: usize, how: Aggregate) -> Result<Slices, &'static str> {
    let points = series.first().map(along).unwrap_or_default();
    let sum: f64 = points.iter().map(|(p, _)| p.1).sum();
    if sum.is_nan() || sum <= 0.0 { return Err(NOTHING); }
    let shares: Vec<f64> = points.iter().map(|(p, _)| p.1 / sum).collect();
    let mut at = 0.0;
    let slices = points.into_iter().zip(percents(&shares)).zip(&shares).map(|(((p, value), percent), share)| {
        let from = at;
        at += share;
        let other = folded > 0 && p.0 as usize + 1 == names.len();
        let name = names.get(p.0 as usize).cloned().unwrap_or_default();
        Slice { name: if other { format!("{name} ({folded})") } else { name }, value, percent, from, to: at, other }
    }).collect();
    let rows: Vec<u32> = placed.places.iter().filter_map(|(r, _)| u32::try_from(*r).ok()).collect();
    let total = aggregate(placed.rows, &rows, placed.ys.first().copied().flatten(), if how.adds_up() { how } else { Aggregate::Sum });
    Ok(Slices { slices, total: full(&total, sum) })
}

/// The series as lines of `width` cells.
fn grid(series: &[Series], width: usize, of: String) -> Grid {
    let mut cells = vec![vec![None; width]; series.len()];
    for (line, s) in cells.iter_mut().zip(series) {
        for (i, (x, y)) in s.points.iter().enumerate() {
            if let Some(cell) = line.get_mut(*x as usize) { *cell = Some(Cell { value: *y, text: full(s.values.get(i).unwrap_or(&Value::Null), *y) }); }
        }
    }
    Grid { lines: series.iter().map(|s| s.name.clone()).collect(), cells, range: range(series.iter().flat_map(|s| s.points.iter().map(|p| p.1))), of }
}

/// The last period's value and its change from the one before, or the only value. A period still `running` is not
/// compared: part of a month is less than a month.
fn headline(series: &[Series], names: &[String], running: Option<bool>) -> Option<Number> {
    let points = along(series.first()?);
    let last = points.len().checked_sub(1)?;
    let ((at, now), value) = points[last].clone();
    let Some(running) = running else { return Some(Number { value, ..Number::default() }) };
    let name = names.get(at as usize)?;
    if running && at as usize + 1 == names.len() { return Some(Number { value, label: Some(format!("{name} so far")), change: None }); }
    let change = last.checked_sub(1).map(|i| points[i].0).filter(|p| p.0 == at - 1.0).map(|(before, was)| {
        let sign = if now > was { "+" } else { "" };
        let part = if was == 0.0 { String::new() } else { format!(" ({sign}{}%)", plain(((now - was) / was.abs() * 1000.0).round() / 10.0)) };
        format!("{sign}{}{part} from {}", plain(now - was), names.get(before as usize).map_or("", String::as_str))
    });
    Some(Number { value, label: Some(name.clone()), change })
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

/// Whether column `c` holds dates, with or without NULLs.
pub(crate) fn dated(rows: &Rows, c: usize) -> bool { axis_of(rows, c) == Axis::Date }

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

    pub fn y_label(&self, v: f64) -> String { if self.percent { format!("{}%", short(v)) } else { short(v) } }

    /// What value `i` under the pointer is of.
    pub fn name(&self, i: usize) -> &str { match self.shape { Shape::Axes => self.series.get(i).map_or("", |s| &s.name), Shape::Table(_) => "", _ => &self.titles.0 } }

    /// The axes' titles to draw, Y then X: none when they stand beside the chart already.
    pub fn drawn_titles(&self) -> (&str, &str) { if self.bare && self.second.is_none() { ("", "") } else { (&self.titles.0, &self.titles.1) } }

    /// Series `i`'s points in the runs a line is drawn through: it stops at a period without a value.
    pub fn runs(&self, i: usize) -> impl Iterator<Item = &[(f64, f64)]> {
        let whole = self.period.is_none();
        self.series[i].points.chunk_by(move |a, b| whole || b.0 - a.0 < 1.5)
    }

    /// Series `i`'s runs as an area is filled through them: each point's X, where it starts and where it ends.
    pub fn bands(&self, i: usize) -> impl Iterator<Item = Vec<(f64, f64, f64)>> {
        let mut from = self.series[i].from.iter();
        self.runs(i).map(move |run| run.iter().map(|&(x, y)| (x, from.next().copied().unwrap_or(0.0), y)).collect())
    }

    /// How many lines a chart that is read down has; it scrolls when they do not fit.
    pub fn down(&self) -> Option<usize> { if let Shape::Table(t) = &self.shape { Some(t.lines.len()) } else { self.lines().map(<[String]>::len) } }

    /// The names of the lines of horizontal bars and heatmaps.
    pub fn lines(&self) -> Option<&[String]> {
        match (&self.shape, &self.axis) {
            (Shape::Grid(g), _) => Some(&g.lines),
            (Shape::Axes, Axis::Labels(names)) if self.kind == Kind::HorizontalBar && self.problem.is_none() => Some(names),
            _ => None,
        }
    }

    /// Every how many of the X labels to show, `band` characters from one to the next: all of them, shortened to their
    /// band, unless that leaves next to nothing or makes neighbours, such as dates, read the same.
    pub fn label_every(&self, band: f64) -> usize {
        let Axis::Labels(names) = &self.axis else { return 1 };
        every(names, self.period.is_some(), band)
    }

    /// What the colours stand for, by colour index, where it is not the Y columns alone.
    pub fn legend(&self, chart: &Chart) -> Vec<(usize, String)> {
        match &self.shape {
            Shape::Slices(s) => s.slices.iter().enumerate().map(|(i, s)| (i, format!("{} · {}", s.name, s.percent))).collect(),
            Shape::Axes if chart.split().is_some() => self.series.iter().enumerate().map(|(i, s)| (i, s.name.clone())).collect(),
            Shape::Axes | Shape::Grid(_) | Shape::Number(_) | Shape::Table(_) => Vec::new(),
        }
    }

    /// What is nearest `spot`: a slice, a cell with a value, or the category or points at an X position with each series'
    /// value there; `None` with nothing there.
    pub fn hover(&self, spot: Spot) -> Option<Hover> {
        let x = match (&self.shape, spot) {
            (Shape::Slices(s), Spot::Slice(i)) => {
                let slice = s.slices.get(i)?;
                return Some(Hover { at: spot, label: slice.name.clone(), values: vec![(i, format!("{} · {}", slice.value, slice.percent))] });
            }
            (Shape::Grid(g), Spot::Cell(x, line)) => {
                let cell = g.cells.get(line)?.get(x)?.as_ref()?;
                return Some(Hover { at: spot, label: format!("{} · {}", g.lines.get(line)?, self.x_label(x as f64)), values: vec![(0, cell.text.clone())] });
            }
            (Shape::Table(t), Spot::Cell(column, line)) => {
                let (l, head) = (t.lines.get(line)?, t.heads.get(column)?);
                return Some(Hover { at: spot, label: format!("{} · {}", l.path, head.label()), values: vec![(0, t.text(l.cell(column)?))] });
            }
            (Shape::Axes, Spot::X(x)) => x,
            _ => return None,
        };
        let at = match (&self.axis, self.kind) {
            (Axis::Labels(labels), _) if !labels.is_empty() => x.round().clamp(0.0, labels.len() as f64 - 1.0),
            _ => {
                let mut best: Option<f64> = None;
                for s in &self.series {
                    // A line's points are sorted by X, so its nearest is found by halves.
                    let near = if matches!(self.kind, Kind::Line | Kind::Area) {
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
            let text = match s.values.get(n) {
                None => plain(point.1),
                // A place an area only passes through.
                Some(Value::Null) => return None,
                Some(Value::Real(v)) => plain(*v),
                Some(v) => full(v, point.1),
            };
            let text = if self.percent { format!("{text} · {}%", plain(((point.1 - s.from.get(n).unwrap_or(&0.0)) * 10.0).round() / 10.0)) } else { text };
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
        Some(Hover { at: Spot::X(at), label, values })
    }

    /// The line under the chart: what it plots, and what it leaves out.
    pub fn summary(&self) -> String {
        let rows = |n: usize| format!("{n} {}", if n == 1 { "row" } else { "rows" });
        let mut line = if self.kind == Kind::Pivot { format!("Pivot table of {}", rows(self.plotted)) } else { format!("{} chart · plotted {}", self.kind.label(), rows(self.plotted)) };
        match self.partial {
            Some(Partial::Fetched(n)) => line += &format!(" · first {n} rows only: Fetch All reads the rest"),
            Some(Partial::Bound(n)) => line += &format!(" · first {n} rows only"),
            None => {}
        }
        if self.kind == Kind::Pivot {
            if self.more_series > 0 { line += &format!(" · {} columns with the fewest rows are {OTHER}", self.more_series); }
            if self.more > 0 { line += &format!(" · first {} lines, {} more not shown", pivot::MAX_LINES, self.more); }
            return line;
        }
        if self.more_series > 0 { line += &format!(" · first {} {}, {} more not drawn", self.series.len(), if self.kind == Kind::Heatmap { "lines" } else { "series" }, self.more_series); }
        if self.more > 0 { line += &format!(" · first {MAX_CATEGORIES} categories, {} more not drawn", self.more); }
        line
    }

    /// Series or slice `i`'s colour: dim for the one that stands for several.
    pub fn color(&self, palette: &Palette, i: usize) -> u32 {
        let other = match &self.shape { Shape::Slices(s) => s.slices.get(i).is_some_and(|s| s.other), _ => self.series.get(i).is_some_and(|s| s.other) };
        match self.inks(i) { Inks::Of(..) if other => palette.dim, inks => inks.list(palette).first().copied().unwrap_or(palette.accent) }
    }

    /// The names of what has a colour of its own to give: series, slices, or a heatmap's values.
    pub fn parts(&self) -> Vec<String> {
        match &self.shape {
            Shape::Slices(s) => s.slices.iter().map(|s| s.name.clone()).collect(),
            Shape::Axes => self.series.iter().map(|s| s.name.clone()).collect(),
            Shape::Grid(g) => vec![g.of.clone()],
            // The shades' one colour, where there are any.
            Shape::Table(t) => if t.shaded { vec!["Cells".to_owned()] } else { Vec::new() },
            Shape::Number(_) => Vec::new(),
        }
    }

    /// Y column `n`'s colour, where its values have one.
    pub fn y_color(&self, palette: &Palette, n: usize) -> u32 { if self.shape == Shape::Axes { self.color(palette, n) } else { palette.fg } }
}

/// The first line of a chart of `lines` that scrolls, moved by a key; the drawing keeps it where lines are left.
pub fn scroll(first: usize, lines: usize, to: crate::GridMove) -> Option<usize> {
    use crate::GridMove as G;
    Some(match to {
        G::Up => first.saturating_sub(1),
        G::Down => first + 1,
        G::PageUp(page) => first.saturating_sub(page),
        G::PageDown(page) => first + page,
        G::First => 0,
        G::Last => lines,
        G::Left | G::Right => return None,
    }.min(lines))
}

/// A donut's hole, as a part of its radius.
pub const HOLE: f64 = 0.58;

impl Slices {
    /// The slice at `x` right of and `y` below the centre, in radii, outside a hole of radius `hole`.
    pub fn at(&self, x: f64, y: f64, hole: f64) -> Option<usize> {
        let away = x.hypot(y);
        if away > 1.0 || away < hole { return None; }
        let turn = (x.atan2(-y) / std::f64::consts::TAU).rem_euclid(1.0);
        // The last ends at 1 but for what adding up rounds off.
        Some(self.slices.iter().position(|s| turn < s.to).unwrap_or(self.slices.len().checked_sub(1)?))
    }
}

impl Plot {
    /// The colour of a heatmap's `value`: from the background to the palette's first by its place in the range; with
    /// values on both sides of zero, towards red under it and blue over it, as far as the farther one.
    pub fn shade(&self, palette: &Palette, value: f64) -> u32 {
        let (lo, hi) = match &self.shape { Shape::Grid(g) => g.range, Shape::Table(t) => t.range, _ => (0.0, 0.0) };
        if lo < 0.0 && hi > 0.0 {
            let far = hi.max(-lo);
            return mix(mix(palette.bg, palette.dim, 0.15), if value < 0.0 { palette.terminal[1] } else { palette.terminal[4] }, (value.abs() / far) as f32);
        }
        // One value alone is the whole range.
        let part = if hi > lo { (value - lo) / (hi - lo) } else { 1.0 };
        mix(palette.bg, self.color(palette, 0), 0.12 + 0.88 * part as f32)
    }
}

/// The colour of text on `shade`: the theme's text or background, whichever is seen better.
pub fn ink(palette: &Palette, shade: u32) -> u32 {
    let light = |c: u32| 0.299 * f64::from(c >> 16 & 255) + 0.587 * f64::from(c >> 8 & 255) + 0.114 * f64::from(c & 255);
    if (light(palette.fg) - light(shade)).abs() >= (light(palette.bg) - light(shade)).abs() { palette.fg } else { palette.bg }
}

/// [`Plot::label_every`] of `names`, which are never cut when `whole`.
fn every(names: &[String], whole: bool, band: f64) -> usize {
    // What a label shows of its beginning, beside its `…` and the space after it.
    let shown = (band - 2.0).max(0.0) as usize;
    let longest = names.iter().map(|n| lenz_content::display::field_width(n)).max().unwrap_or(1);
    let alike = longest as f64 + 1.0 > band
        && names.windows(2).any(|n| n[0] != n[1] && n[0].chars().take(shown).eq(n[1].chars().take(shown)));
    let wants = if whole || alike { longest.min(24) as f64 + 2.0 } else if band >= 4.0 { 1.0 } else { 6.0 };
    (wants / band.max(0.1)).ceil().max(1.0) as usize
}

/// How many colours there are for series.
pub const COLORS: usize = 7;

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
        assert_eq!(plot.series, [Series { name: "total".into(), points: vec![(day(1), 2.0), (day(3), 5.0)], values: vec![], other: false, from: vec![], line: false }]);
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
        assert_eq!(bar.hover(Spot::X(0.7)), Some(Hover { at: Spot::X(1.0), label: "Kyoto".into(), values: vec![(0, "5".into())] }));
        assert_eq!(bar.hover(Spot::X(-3.0)).map(|h| h.values), Some(vec![(0, "3".into()), (1, "7".into())]));
        let line = Chart { kind: Kind::Line, x: 1, ys: vec![2], series: None, ..Chart::default() }.plot(&r, &[0, 1]);
        assert_eq!(line.hover(Spot::X(100.0)).map(|h| (h.at, h.values)), Some((Spot::X(3.0), vec![(0, "7".into())])));
        let none = Chart { kind: Kind::Line, x: 1, ys: vec![], series: None, ..Chart::default() }.plot(&r, &[0, 1]);
        assert_eq!(none.hover(Spot::X(3.0)), None);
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
        assert_eq!(plot.hover(Spot::X(0.0)).unwrap().values, [(0, "140".into())]);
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
        assert_eq!(bars.hover(Spot::X(1.0)), None, "no value in February");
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
        assert_eq!(plot.hover(Spot::X(0.0)).unwrap().values, [(0, "12345678901234567890.15".into())]);
    }

    #[test]
    fn settings_step_through_choices_that_apply_and_come_back() {
        let r = orders();
        let mut c = Chart { x: 2, ys: vec![1], ..Chart::default() };
        assert_eq!(c.settings(&whole(&c, &r)), [Setting::Kind, Setting::X, Setting::Series, Setting::Stack, Setting::Value, Setting::By, Setting::Sort, Setting::Top, Setting::Colors]);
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
                if n > 12 || (c.kind, c.x, c.series, c.value, c.by, c.sort, c.top, c.stack, c.colors) == (start.kind, start.x, start.series, start.value, start.by, start.sort, start.top, start.stack, start.colors) { break; }
            }
            assert!(n > 1 && n <= 12, "{setting:?}");
            c = start;
        }
        c.by = Some(Period::Month);
        assert_eq!(c.settings(&whole(&c, &r)), [Setting::Kind, Setting::X, Setting::Series, Setting::Stack, Setting::Value, Setting::By, Setting::Colors]);
        let plot = whole(&c, &r);
        assert_eq!(c.setting_ready(&Command::ChartTop(Some(5)), &r, &plot), Err(NO_CATEGORIES));
        assert_eq!(c.setting_ready(&Command::ChartValue(Measure::Each), &r, &plot), Err(EACH_ROW));
        c.set_kind(Kind::Scatter);
        assert_eq!(c.setting_ready(&Command::ChartBy(None), &r, &whole(&c, &r)), Err(NOT_USED));
        assert_eq!((whole(&c, &r).value, c.by), (None, Some(Period::Month)), "kept for a kind that groups");
        // Each Row on a line draws both rows of a day, which bars then group again.
        let twice = rows(&["d", "v"], vec![vec![text("2026-01-01"), Value::Integer(1)], vec![text("2026-01-01"), Value::Integer(2)]]);
        let mut line = Chart::guess(&twice);
        assert_eq!(ys(&whole(&line, &twice), 0), [3.0]);
        line.value = Measure::Each;
        let plot = whole(&line, &twice);
        assert_eq!((ys(&plot, 0), plot.hover(Spot::X(0.0)).unwrap().values), (vec![1.0, 2.0], vec![(0, "1 (+1 more)".into())]));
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
        assert_eq!((plot.x_label(plot.x.0), plot.hover(Spot::X(plot.x.1)).unwrap().label), ("2026-03-01 08:00".into(), "2026-03-01 17:30".into()));
        // Dates alone have no time to show, however few.
        let r = rows(&["day", "n"], [1, 2].map(|d| vec![text(&format!("2026-03-0{d}")), Value::Integer(d)]).to_vec());
        let plot = whole(&Chart::guess(&r), &r);
        assert_eq!((plot.x_label(plot.x.0), plot.hover(Spot::X(plot.x.1)).unwrap().label), ("2026-03-01".into(), "2026-03-02".into()));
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
            ("50,000, top 10", Chart { x: 3, top: Some(10), sort: Sort::Value, ..c.clone() }), ("12 by 50,000 series", Chart { x: 2, series: Some(3), ..c.clone() }),
            ("area, days by 12", Chart { kind: Kind::Area, x: 0, by: Some(Period::Day), series: Some(2), ..c.clone() }), ("pie of 50,000", Chart { kind: Kind::Pie, x: 3, ..c.clone() }),
            ("heatmap, days by 12", Chart { kind: Kind::Heatmap, x: 0, by: Some(Period::Day), series: Some(2), ..c.clone() }), ("bars that lie, 50,000", Chart { kind: Kind::HorizontalBar, x: 3, ..c.clone() }),
            ("number", Chart { kind: Kind::Number, x: 0, by: Some(Period::Day), ..c.clone() })] {
            let mut ms: Vec<f64> = (0..9).map(|_| { let t = std::time::Instant::now(); std::hint::black_box(whole(&c, &r)); t.elapsed().as_secs_f64() * 1e3 }).collect();
            ms.sort_by(f64::total_cmp);
            println!("BENCH {n:>6} {label:<20} median {:.3} ms, min {:.3}, max {:.3}", ms[4], ms[0], ms[8]);
        }
    }

    fn ints(columns: &[&str], data: &[(&str, &str, i64)]) -> Rows {
        rows(columns, data.iter().map(|(a, b, n)| vec![text(a), text(b), Value::Integer(*n)]).collect())
    }

    fn drawn(chart: &Chart, r: &Rows) -> Plot { chart.plot(r, &(0..r.len()).collect::<Vec<_>>()) }

    fn parts(plot: &Plot) -> &Slices { match &plot.shape { Shape::Slices(s) => s, other => panic!("{other:?} {:?}", plot.problem) } }

    #[test]
    fn stacked_parts_stand_on_each_other_and_hundred_percent_fills_the_height() {
        let r = ints(&["city", "kind", "n"], &[("Oslo", "a", 3), ("Oslo", "b", 1), ("Kyoto", "a", -2), ("Kyoto", "b", 4), ("Kyoto", "c", -1)]);
        let bars = Chart { kind: Kind::Bar, x: 0, ys: vec![2], series: Some(1), stack: Stack::Stacked, ..Chart::default() };
        let plot = drawn(&bars, &r);
        let of = |p: &Plot, i: usize| p.series[i].points.iter().zip(&p.series[i].from).map(|(p, f)| (p.0, *f, p.1)).collect::<Vec<_>>();
        assert_eq!(of(&plot, 0), [(0.0, 0.0, 3.0), (1.0, 0.0, -2.0)]);
        assert_eq!(of(&plot, 1), [(0.0, 3.0, 4.0), (1.0, 0.0, 4.0)], "above zero on what is above");
        assert_eq!(of(&plot, 2), [(1.0, -2.0, -3.0)], "below zero under what is below");
        assert!(plot.y.0 <= -3.0 && plot.y.1 >= 4.0, "{:?}", plot.y);
        // The pointer shows a part's own value, not where it ends.
        assert_eq!(plot.hover(Spot::X(1.0)).unwrap().values, [(0, "-2".to_owned()), (1, "4".to_owned()), (2, "-1".to_owned())]);
        assert_eq!(drawn(&Chart { stack: Stack::Percent, ..bars.clone() }, &r).problem, Some(NEGATIVE));
        assert_eq!(drawn(&Chart { kind: Kind::Area, ..bars.clone() }, &r).problem, Some(NEGATIVE));

        let r = ints(&["city", "kind", "n"], &[("Oslo", "a", 3), ("Oslo", "b", 1), ("Kyoto", "b", 5)]);
        let plot = drawn(&Chart { stack: Stack::Percent, ..bars.clone() }, &r);
        assert_eq!((plot.y, plot.percent, plot.y_label(75.0)), ((0.0, 100.0), true, "75%".to_owned()));
        assert_eq!((of(&plot, 0), of(&plot, 1)), (vec![(0.0, 0.0, 75.0)], vec![(0.0, 75.0, 100.0), (1.0, 0.0, 100.0)]));
        assert_eq!(plot.hover(Spot::X(0.0)).unwrap().values, [(0, "3 · 75%".to_owned()), (1, "1 · 25%".to_owned())]);
        // Averages do not add up, whichever setting is changed last.
        let mean = Command::ChartValue(Measure::With(Aggregate::Average));
        assert_eq!(Chart { stack: Stack::Stacked, ..bars.clone() }.setting_ready(&mean, &r, &plot), Err(NOT_PARTS));
        let beside = Chart { stack: Stack::Beside, value: Measure::With(Aggregate::Average), ..bars.clone() };
        assert_eq!(beside.setting_ready(&Command::ChartStack(Stack::Stacked), &r, &drawn(&beside, &r)), Err(NOT_PARTS));
        assert_eq!(drawn(&Chart { stack: Stack::Stacked, ..beside }, &r).problem, Some(NOT_PARTS), "nor by changing the kind");
    }

    #[test]
    fn an_area_passes_through_places_a_series_has_no_rows_at() {
        let r = ints(&["day", "kind", "n"], &[("2026-01-01", "a", 3), ("2026-01-02", "a", 2), ("2026-01-02", "b", 1), ("2026-01-03", "a", 4)]);
        let plot = drawn(&Chart { kind: Kind::Area, x: 0, ys: vec![2], series: Some(1), ..Chart::default() }, &r);
        assert_eq!(plot.problem, None);
        let b = &plot.series[1];
        assert_eq!((b.points.iter().map(|p| p.1).collect::<Vec<_>>(), b.from.as_slice()), (vec![3.0, 3.0, 4.0], &[3.0, 2.0, 4.0][..]));
        let first = days(2026, 1, 1) as f64;
        assert_eq!(plot.hover(Spot::X(first)).unwrap().values, [(0, "3".to_owned())], "no value where it has none");
        assert_eq!(plot.hover(Spot::X(first + 1.0)).unwrap().values.len(), 2);
    }

    #[test]
    fn stacks_and_pies_fold_what_colours_cannot_tell_apart() {
        let r = rows(&["x", "k", "n"], (1..=9).map(|k| vec![text("one"), text(&format!("k{k}")), Value::Integer(k)]).collect());
        let plot = drawn(&Chart { kind: Kind::Bar, x: 0, ys: vec![2], series: Some(1), stack: Stack::Stacked, ..Chart::default() }, &r);
        assert_eq!(plot.series.len(), PARTS);
        assert!(plot.series.last().unwrap().other);
        assert_eq!(plot.series.last().unwrap().points, [(0.0, 45.0)], "the whole is kept");
        for (n, slices, last) in [(1, 1, "k1"), (7, 7, "k1"), (8, 7, "Other (2)"), (9, 7, "Other (3)")] {
            let r = rows(&["k", "n"], (1..=n).map(|k| vec![text(&format!("k{k}")), Value::Integer(k)]).collect());
            let plot = drawn(&Chart { kind: Kind::Pie, x: 0, ys: vec![1], ..Chart::default() }, &r);
            let pie = parts(&plot);
            assert_eq!((pie.slices.len(), pie.slices.last().unwrap().name.as_str()), (slices, last));
            assert_eq!(pie.slices[0].name, format!("k{n}"), "the greatest first");
            assert_eq!(pie.total, (n * (n + 1) / 2).to_string());
            assert!((pie.slices.last().unwrap().to - 1.0).abs() < 1e-9);
            assert_eq!(pie.slices.iter().map(|s| s.percent.trim_end_matches('%').parse::<u32>().unwrap()).sum::<u32>(), 100);
        }
    }

    #[test]
    fn a_pie_shows_exact_values_and_refuses_what_has_no_parts() {
        let pie = Chart { kind: Kind::Donut, x: 0, ys: vec![1], ..Chart::default() };
        let of = |values: &[&str]| rows(&["k", "n"], values.iter().enumerate().map(|(i, v)| vec![text(&format!("k{i}")), Value::Decimal((*v).into())]).collect());
        let plot = drawn(&pie, &of(&["0.10", "0.20", "99.70"]));
        let s = parts(&plot);
        assert_eq!((s.total.as_str(), s.slices[0].value.as_str(), s.slices[0].percent.as_str()), ("100.00", "99.70", "100%"));
        assert_eq!(s.slices[2].percent, "<1%", "a tiny slice is not nothing");
        assert_eq!(plot.hover(Spot::Slice(0)), Some(Hover { at: Spot::Slice(0), label: "k2".into(), values: vec![(0, "99.70 · 100%".into())] }));
        assert_eq!((plot.hover(Spot::Slice(3)), plot.hover(Spot::X(0.0))), (None, None));
        assert_eq!(percents(&[1.0 / 3.0; 3]), ["34%", "33%", "33%"]);
        assert_eq!(drawn(&pie, &of(&["1", "-1"])).problem, Some(NEGATIVE));
        assert_eq!(drawn(&pie, &of(&["0", "0"])).problem, Some(NOTHING));
        let mean = Chart { value: Measure::With(Aggregate::Average), ..pie.clone() };
        assert_eq!(drawn(&mean, &of(&["1", "2"])).problem, Some(NOT_PARTS));
        // Without a Y column, it counts rows.
        let plot = drawn(&Chart { ys: vec![], value: Measure::With(Aggregate::Count), ..pie }, &rows(&["k"], ["a", "b", "a"].map(|k| vec![text(k)]).to_vec()));
        assert_eq!((parts(&plot).slices[0].name.as_str(), parts(&plot).slices[0].value.as_str(), parts(&plot).total.as_str()), ("a", "2", "3"));
    }

    #[test]
    fn bars_and_a_line_have_an_axis_each() {
        let r = rows(&["k", "total", "rate"], vec![vec![text("a"), Value::Integer(900), Value::Real(0.5)], vec![text("a"), Value::Integer(100), Value::Real(0.1)],
            vec![text("b"), Value::Integer(500), Value::Real(0.2)]]);
        let chart = Chart { kind: Kind::BarLine, x: 0, ys: vec![1, 2], ..Chart::default() };
        let plot = drawn(&chart, &r);
        let second = plot.second.clone().unwrap();
        assert_eq!((plot.series[0].line, plot.series[1].line, plot.y), (false, true, (0.0, 1000.0)));
        assert_eq!((plot.titles.0.as_str(), second.title.as_str()), ("sum of total", "average of rate"), "each by its own name");
        assert!(second.range.0 == 0.0 && second.range.1 < 1.0, "{second:?}");
        assert_eq!(drawn(&Chart { ys: vec![1], ..chart.clone() }, &r).problem, Some(TWO_YS));
        assert_eq!(drawn(&Chart { kind: Kind::Bar, ..chart }, &r).second, None);
    }

    #[test]
    fn a_heatmap_has_a_cell_for_each_pair() {
        let r = rows(&["hour", "day", "n"], [(10, 2, 5), (9, 1, 1), (10, 2, 2), (9, 2, 4)].map(|(h, d, n)| vec![Value::Integer(h), Value::Integer(d), Value::Integer(n)]).to_vec());
        let chart = Chart { kind: Kind::Heatmap, x: 0, ys: vec![2], series: Some(1), ..Chart::default() };
        let plot = drawn(&chart, &r);
        let Shape::Grid(g) = &plot.shape else { panic!("{:?}", plot.problem) };
        assert_eq!((g.lines.as_slice(), &plot.axis), (&["1".to_owned(), "2".to_owned()][..], &Axis::Labels(vec!["9".into(), "10".into()])), "numbers in their order");
        let values: Vec<Vec<Option<&str>>> = g.cells.iter().map(|l| l.iter().map(|c| c.as_ref().map(|c| c.text.as_str())).collect()).collect();
        assert_eq!(values, [vec![Some("1"), None], vec![Some("4"), Some("7")]]);
        assert_eq!(plot.hover(Spot::Cell(1, 1)).map(|h| (h.label, h.values)), Some(("2 · 10".into(), vec![(0, "7".into())])));
        assert_eq!((plot.hover(Spot::Cell(1, 0)), plot.hover(Spot::Cell(9, 9))), (None, None));
        for p in [&lenz_content::theme::DARCULA, &lenz_content::theme::LIGHT] {
            assert_eq!(plot.shade(p, 7.0), p.accent);
            assert_ne!(plot.shade(p, 1.0), p.bg, "the least is still seen");
            let around = Plot { shape: Shape::Grid(Grid { range: (-2.0, 4.0), ..Grid::default() }), ..plot.clone() };
            assert_ne!(around.shade(p, -2.0), around.shade(p, 2.0), "either side of zero has its hue");
        }
        assert_eq!(drawn(&Chart { series: None, ..chart }, &r).problem, Some(NO_LINES));
    }

    #[test]
    fn a_number_is_the_whole_or_the_last_period_and_its_change() {
        let r = rows(&["at", "n"], [("2026-01-05", 10), ("2026-01-20", 10), ("2026-02-03", 25), ("2026-03-02", 5)].map(|(d, n)| vec![text(d), Value::Integer(n)]).to_vec());
        let order = [0, 1, 2, 3];
        let one = Chart { kind: Kind::Number, x: 0, ys: vec![1], ..Chart::default() };
        let number = |c: &Chart, order: &[usize], now: i64| match c.plot_at(&r, order, now as f64).shape { Shape::Number(n) => n, other => panic!("{other:?}") };
        assert_eq!(number(&one, &order, 0), Number { value: "50".into(), ..Number::default() });
        let monthly = Chart { by: Some(Period::Month), ..one };
        assert_eq!(number(&monthly, &order, days(2026, 3, 15)), Number { value: "5".into(), label: Some("2026-03 so far".into()), change: None });
        assert_eq!(number(&monthly, &order, days(2026, 4, 1)), Number { value: "5".into(), label: Some("2026-03".into()), change: Some("-20 (-80%) from 2026-02".into()) });
        assert_eq!(number(&monthly, &order[..3], days(2026, 4, 1)).change.as_deref(), Some("+5 (+25%) from 2026-01"));
        assert_eq!(number(&monthly, &[0, 3], days(2026, 4, 1)).change, None, "the month before had no rows");
    }

    #[test]
    fn each_kind_draws_or_says_why_whatever_was_set_before() {
        let r = rows(&["day", "city", "a", "b"], (0..40).map(|i| vec![text(&format!("2026-01-{:02}", i % 28 + 1)), text(["Oslo", "Kyoto", "Lima"][i % 3]), Value::Integer(i as i64), Value::Real(i as f64 / 2.0)]).collect());
        for kind in Kind::ALL {
            for (x, series) in [(0, Some(1)), (1, None), (2, Some(1))] {
                for value in [Measure::Auto, Measure::Each, Measure::With(Aggregate::Average)] {
                    for stack in [Stack::Beside, Stack::Stacked, Stack::Percent] {
                        for by in [None, Some(Period::Week)] {
                            let c = Chart { kind, x, ys: vec![2, 3], series, value, by, stack, top: Some(5), ..Chart::default() };
                            let plot = drawn(&c, &r);
                            assert!(plot.y.0 < plot.y.1 && plot.x.0 < plot.x.1, "{c:?}: {:?} {:?}", plot.x, plot.y);
                            let family = match kind {
                                _ if plot.problem.is_some() => matches!(plot.shape, Shape::Axes),
                                Kind::Pie | Kind::Donut => matches!(plot.shape, Shape::Slices(_)),
                                Kind::Heatmap => matches!(plot.shape, Shape::Grid(_)),
                                Kind::Number => matches!(plot.shape, Shape::Number(_)),
                                Kind::Pivot => matches!(&plot.shape, Shape::Table(t) if !t.lines.is_empty()),
                                _ => matches!(plot.shape, Shape::Axes) && !plot.series.is_empty(),
                            };
                            assert!(family, "{c:?}: {:?}", plot.shape);
                            // Every setting shown steps to one that is allowed, or says why not; the steps come round.
                            for setting in c.settings(&plot) { let p = c.picker(setting, r.columns(), &plot); assert!(!p.shown.is_empty(), "{setting:?}"); }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn neighbouring_colours_differ_in_every_theme() {
        for p in lenz_content::theme::builtin_entries().iter().map(|e| &*e.palette) {
            let all: std::collections::BTreeSet<u32> = Colors::Theme.list(p).into_iter().collect();
            assert_eq!(all.len(), PARTS);
            assert!(!all.contains(&p.dim), "Other has its own");
        }
    }

    #[test]
    fn a_y_column_that_x_steps_over_comes_back() {
        let mut c = Chart { x: 0, ys: vec![2, 1], ..Chart::default() };
        c.set_x(1);
        assert_eq!(c.ys, [2]);
        c.set_x(2);
        assert_eq!(c.ys, [1], "the last one X left, without the one it takes");
        c.set_x(3);
        assert_eq!(c.ys, [2, 1]);
        c.set_x(1);
        c.toggle_y(2);
        c.set_x(0);
        assert_eq!(c.ys, [0usize; 0], "a choice made since stays");
    }

    #[test]
    fn labels_that_would_read_alike_are_shown_whole_and_fewer() {
        let names = |names: [&str; 3]| names.map(str::to_owned);
        let days = names(["2026-01-01", "2026-02-01", "2026-03-01"]);
        assert_eq!([7.0, 9.0, 11.0].map(|band| every(&days, false, band)), [2, 1, 1]);
        assert_eq!(every(&days, true, 9.0), 2);
        let cities = names(["Athens", "Barcelona", "Copenhagen"]);
        assert_eq!([1.0, 3.0, 4.0, 20.0].map(|band| every(&cities, false, band)), [12, 2, 1, 1]);
    }

    #[test]
    fn a_place_in_a_pie_is_its_slice_and_text_on_a_cell_is_seen() {
        let r = rows(&["k", "n"], [("a", 2), ("b", 1), ("c", 1)].map(|(k, n)| vec![text(k), Value::Integer(n)]).to_vec());
        let plot = drawn(&Chart { kind: Kind::Pie, x: 0, ys: vec![1], ..Chart::default() }, &r);
        let pie = parts(&plot);
        // Clockwise from the top: a is the right half, b the lower left, c the upper left.
        for ((x, y), slice) in [((0.5, -0.5), Some(0)), ((0.5, 0.5), Some(0)), ((-0.5, 0.5), Some(1)), ((-0.5, -0.5), Some(2)), ((-1e-12, -0.5), Some(2)), ((0.9, 0.9), None)] {
            assert_eq!(pie.at(x, y, 0.0), slice, "{x} {y}");
        }
        assert_eq!((pie.at(0.1, 0.1, HOLE), pie.at(0.9, 0.0, HOLE)), (None, Some(0)));
        assert_eq!(plot.legend(&Chart::default())[0], (0, "a · 50%".to_owned()));
        for p in [&lenz_content::theme::DARCULA, &lenz_content::theme::LIGHT] {
            assert_eq!(ink(p, p.bg), p.fg);
            assert_eq!(ink(p, p.fg), p.bg);
        }
    }
}
