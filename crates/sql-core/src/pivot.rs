//! Pivot tables: one column's values down the side, up to two more inside it, another's across the top, and a value of
//! the rows in each cell. A pivot is a kind of chart, so it is saved, put on dashboards and drawn by an agent as one.
//! Totals are counted from the rows behind them, not from the cells: an average of averages is no average.
use std::{borrow::Cow, collections::HashMap};

use crate::{chart::{Chart, Kind, Measure, OTHER, Sort, plain}, dates::{Period, local}, group::{self, Aggregate}, mark::Marked, result::{Rows, Value}};

/// The most values across the top; those with the fewest rows are [`OTHER`] when there are more.
pub const MAX_ACROSS: usize = 100;
/// The most lines, the first in their order.
pub const MAX_LINES: usize = 50_000;
/// The most value columns.
pub const MAX_VALUES: usize = 4;
/// What the line and the columns of everything are called.
pub const TOTAL: &str = "Total";
/// Between the names a line is under, and between a column's value and its measure.
const DOT: &str = " · ";

/// What each number is shown as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Share {
    #[default]
    Value,
    /// Its part of the line's total.
    Row,
    /// Its part of the column's total.
    Column,
    All,
}

impl Share {
    pub const ALL: [Share; 4] = [Share::Value, Share::Row, Share::Column, Share::All];

    pub fn label(self) -> &'static str { match self { Share::Value => "Value", Share::Row => "% of Row", Share::Column => "% of Column", Share::All => "% of All" } }

    /// Its name in a file's line and for an agent.
    pub(crate) fn word(self) -> &'static str { match self { Share::Value => "value", Share::Row => "row", Share::Column => "column", Share::All => "all" } }
}

/// The settings a pivot has beside a chart's: X is its first row column, the series its columns, the Y columns its values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pivot {
    /// The columns inside X, and inside that.
    pub within: [Option<usize>; 2],
    /// How value columns become one, where it was chosen.
    pub hows: Vec<(usize, Aggregate)>,
    pub share: Share,
    /// Without the line and the columns of totals.
    pub bare: bool,
    pub shaded: bool,
    /// The heading whose values order the lines, and whether the least come first.
    pub order: Option<(String, bool)>,
    /// The lines closed over the ones inside them.
    pub closed: Vec<String>,
    /// The Y columns the chart had and those left of them, when it became a pivot table: another kind has them all again.
    pub(crate) had: Option<(Vec<usize>, Vec<usize>)>,
}

/// A change of a pivot's own settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Set {
    Within(usize, Option<usize>),
    /// How this value column becomes one.
    Of(usize, Aggregate),
    Share(Share),
    Totals(bool),
    Shade(bool),
    /// Orders the lines by this column of the table: the greatest first, then the least, then by name.
    Order(usize),
    /// Closes this line over the ones inside it, or opens it.
    Fold(usize),
}

/// A pivot ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// The names of the row columns, outermost first.
    pub levels: Vec<String>,
    pub heads: Vec<Head>,
    pub lines: Vec<Line>,
    /// The least and greatest of the cells that are no totals.
    pub range: (f64, f64),
    /// Whether the cells are parts of 100.
    pub percent: bool,
    /// Whether a line has others inside it.
    pub folds: bool,
    pub shaded: bool,
    /// The characters the widest cell or a fair part of its heading takes.
    pub width: usize,
    names: usize,
    /// The heading that orders the lines, and whether the least come first.
    pub order: Option<(usize, bool)>,
    /// How each value column became one.
    pub hows: Vec<Aggregate>,
    /// The value columns that hold other than numbers.
    pub words: Vec<usize>,
    /// Fetched rows, by line, and the column value of each.
    behind: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    /// The value across the top; none without a column there.
    pub group: Option<String>,
    /// What is counted: "sum of total".
    pub value: String,
    pub total: bool,
    /// The value across the top, by its place; none for a total.
    slot: Option<u32>,
}

impl Head {
    pub fn label(&self) -> String { self.group.as_ref().map_or_else(|| self.value.clone(), |g| format!("{g}{DOT}{}", self.value)) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub name: String,
    pub depth: usize,
    /// The lines it is under and itself: "Greece · Athens".
    pub path: String,
    /// Whether the lines inside it show, when it has any.
    pub open: Option<bool>,
    pub total: bool,
    pub null: bool,
    /// By column; one without rows is not there.
    cells: Vec<(u32, Cell)>,
    /// Its rows, in [`Table::behind`].
    rows: (usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub at: f64,
    pub value: Value,
}

/// What of a pivot beside its cells can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Head(usize),
    Name(usize),
    /// The sign before a line's name that closes or opens it.
    Fold(usize),
}

impl Line {
    pub fn cell(&self, column: usize) -> Option<&Cell> { self.cells.binary_search_by_key(&column, |(c, _)| *c as usize).ok().and_then(|i| self.cells.get(i)).map(|(_, c)| c) }
}

impl Table {
    /// A cell as it is drawn: thousands apart, an average without the digits nobody reads.
    pub fn text(&self, cell: &Cell) -> String {
        if self.percent { return format!("{:.1}%", cell.at); }
        match &cell.value {
            Value::Real(r) => { let by = if r.abs() >= 1.0 { 100.0 } else { 10_000.0 }; crate::dash::cross::grouped(&plain((r * by).round() / by)) }
            v => crate::dash::cross::grouped(&v.display()),
        }
    }

    /// Whether a line of the headings holds the values across the top, over the measures.
    pub fn two_heads(&self) -> bool { self.heads.iter().any(|h| h.group.is_some()) && self.heads.windows(2).any(|h| h[0].value != h[1].value) }

    /// The names of the row columns, as the heading over the lines.
    pub fn corner(&self) -> String { self.levels.join(DOT) }

    /// A heading as it is drawn, over the measures when there are several of them.
    pub fn head(&self, column: usize) -> (&str, Option<&str>) {
        let Some(h) = self.heads.get(column) else { return ("", None) };
        match &h.group { Some(g) if self.two_heads() => (g, Some(&h.value)), Some(g) => (g, None), None => (&h.value, None) }
    }

    /// The columns and lines `mark` covers, first and last.
    fn covers(&self, mark: &Marked) -> Option<((usize, usize), (usize, usize))> {
        let (crate::chart::Spot::Cell(a, l), crate::chart::Spot::Cell(b, m)) = (mark.from, mark.to) else { return None };
        (a.max(b) < self.heads.len() && l.max(m) < self.lines.len()).then_some(((a.min(b), a.max(b)), (l.min(m), l.max(m))))
    }

    /// All the cells of a heading or a line, as a mark.
    pub fn mark_of(&self, part: Part) -> Marked {
        use crate::chart::Spot::Cell;
        let (from, to) = match part {
            Part::Head(c) => (Cell(c, 0), Cell(c, self.lines.len().saturating_sub(1))),
            Part::Name(l) | Part::Fold(l) => (Cell(0, l), Cell(self.heads.len().saturating_sub(1), l)),
        };
        Marked { from, to, series: None }
    }

    /// What pressing `part` of the shown pivot does: a heading sorts, a name marks its line.
    pub fn press(&self, part: Part) -> crate::Command {
        match part {
            Part::Head(c) => crate::Command::Pivot(Set::Order(c)),
            Part::Fold(l) => crate::Command::Pivot(Set::Fold(l)),
            Part::Name(_) => crate::Command::MarkChart(Some(self.mark_of(part))),
        }
    }

    /// The characters the names take with the signs before them.
    pub fn names(&self) -> usize { self.names }

    /// The characters before a line's name: two for each it is under, and two for the sign where any line has one.
    pub fn indent(&self, line: &Line) -> usize { (line.depth + usize::from(self.folds)) * 2 }

    pub(crate) fn mark_name(&self, mark: &Marked) -> Option<String> {
        let ((a, b), (l, m)) = self.covers(mark)?;
        let between = |a: String, b: String| if a == b { a } else { format!("{a} – {b}") };
        let lines = between(self.lines[l].path.clone(), self.lines[m].path.clone());
        if a == 0 && b + 1 == self.heads.len() { return Some(lines); }
        Some(format!("{lines}{DOT}{}", between(self.heads[a].label(), self.heads[b].label())))
    }

    /// The cell called `name`, wherever its line and column stand now.
    pub(crate) fn find(&self, name: &str) -> Option<Marked> {
        let mut lines = self.lines.iter().enumerate().filter(|(_, l)| name.starts_with(&l.path));
        lines.find_map(|(l, _)| (0..self.heads.len()).map(|c| Marked::at(crate::chart::Spot::Cell(c, l))).find(|m| self.mark_name(m).as_deref() == Some(name)))
    }

    /// The fetched rows behind `mark`, ascending.
    pub(crate) fn rows_behind(&self, mark: &Marked) -> Vec<u32> {
        let Some(((a, b), (l, m))) = self.covers(mark) else { return Vec::new() };
        let heads = &self.heads[a..=b];
        let all = heads.iter().any(|h| h.slot.is_none());
        let mut rows: Vec<u32> = self.lines[l..=m].iter().filter_map(|line| self.behind.get(line.rows.0..line.rows.1)).flatten()
            .filter(|(_, slot)| all || heads.iter().any(|h| h.slot == Some(*slot))).map(|(r, _)| *r).collect();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    /// How many of the row columns, and whether the column across, tell the marked rows from the others.
    pub(crate) fn told_apart(&self, mark: &Marked) -> (usize, bool) {
        let Some(((a, b), (l, m))) = self.covers(mark) else { return (0, false) };
        let deep = self.lines[l..=m].iter().map(|line| if line.total { 0 } else { line.depth + 1 }).min().unwrap_or(0);
        (deep, self.heads[a..=b].iter().all(|h| h.slot.is_some() && h.group.is_some()))
    }

    /// The marked cells with their line and column.
    pub(crate) fn points(&self, mark: &Marked, most: usize) -> Vec<[String; 3]> {
        let Some(((a, b), (l, m))) = self.covers(mark) else { return Vec::new() };
        self.lines[l..=m].iter().flat_map(|line| (a..=b).filter_map(move |c| Some([line.path.clone(), self.heads[c].label(), self.text(line.cell(c)?)]))).take(most).collect()
    }

    /// A column's name in a file or a copy: its measure is only said beside others.
    fn named(&self, column: usize) -> String {
        match self.head(column) { (group, Some(value)) => format!("{group}{DOT}{value}"), (name, None) => name.to_owned() }
    }

    /// What closes and opens around `line`: itself, or for a line with none inside the one it is in.
    pub(crate) fn folding(&self, line: usize) -> Option<usize> {
        let depth = self.lines.get(line).filter(|l| !l.total)?.depth;
        (0..=line).rev().find(|l| self.lines[*l].open.is_some() && (*l == line || self.lines[*l].depth < depth))
    }

    /// A value for each row column that `line` is in: the names it is under, its own, and `Total` where it sums the next.
    fn places<'a>(&'a self, line: &'a Line, under: &mut [Value]) -> impl Iterator<Item = Value> + use<'a> {
        if !line.total && let Some(at) = under.get_mut(line.depth) { *at = if line.null { Value::Null } else { Value::Text(line.name.clone()) }; }
        let own = if line.total { 0 } else { line.depth + 1 };
        let under = under.to_vec();
        (0..self.levels.len()).map(move |i| if i < own { under[i].clone() } else if i == own { Value::Text(TOTAL.into()) } else { Value::Null })
    }

    /// The marked cells, or all, as tab-separated text: a value alone is its digits as they are, more have their headings,
    /// and a column for each row column, as a spreadsheet takes them.
    pub(crate) fn copied(&self, mark: Option<&Marked>) -> String {
        let whole = ((0, self.heads.len().saturating_sub(1)), (0, self.lines.len().saturating_sub(1)));
        let Some(((a, b), (l, m))) = mark.map_or(Some(whole), |m| self.covers(m)) else { return String::new() };
        let raw = |line: &Line, c: usize| line.cell(c).map_or(String::new(), |c| crate::export::text(&c.value));
        let Some(lines) = self.lines.get(l..=m) else { return String::new() };
        if mark.is_some() && a == b && l == m { return raw(&lines[0], a); }
        let field = |text: &str| crate::export::field(text, '\t');
        let names = self.levels.iter().map(|l| field(l)).chain((a..=b).map(|c| field(&self.named(c)))).collect::<Vec<_>>().join("\t");
        // The names over the first line may be above the marked ones.
        let mut under = vec![Value::Null; self.levels.len()];
        for line in &self.lines[..l] { drop(self.places(line, &mut under)); }
        std::iter::once(names).chain(lines.iter().map(|line| {
            let places: Vec<String> = self.places(line, &mut under).map(|v| field(&crate::export::text(&v))).collect();
            places.into_iter().chain((a..=b).map(|c| field(&raw(line, c)))).collect::<Vec<_>>().join("\t")
        })).collect::<Vec<_>>().join("\n")
    }

    /// The table for a file: a column for each row column, then the cells. Subtotals are left out, unless totals show.
    pub(crate) fn rows(&self, totals: bool) -> (Vec<String>, Vec<Vec<Value>>) {
        let names = self.levels.iter().cloned().chain((0..self.heads.len()).map(|c| self.named(c))).collect();
        let mut under: Vec<Value> = vec![Value::Null; self.levels.len()];
        let mut out = Vec::new();
        for line in &self.lines {
            let places = self.places(line, &mut under);
            let leaf = !line.total && line.depth + 1 == self.levels.len();
            if !leaf && !totals { continue; }
            out.push(places.chain((0..self.heads.len()).map(|c| line.cell(c).map_or(Value::Null, |c| c.value.clone()))).collect());
        }
        (names, out)
    }
}

/// A column's values as places in their order, for each row of the view.
struct Level {
    of: Vec<u32>,
    names: Vec<String>,
    null: Option<usize>,
}

impl Level {
    /// Numbers and dates in their order, text by its letters, NULL first; dates by `period`, when they all are dates.
    fn read(rows: &Rows, order: &[usize], column: usize, period: Option<Period>) -> Self {
        let value = |r: usize| rows.rows().get(r).and_then(|row| row.get(column)).unwrap_or(&Value::Null);
        let mut of = Vec::with_capacity(order.len());
        let mut index: HashMap<Cow<str>, u32> = HashMap::new();
        let mut periods: HashMap<i64, u32> = HashMap::new();
        let mut null = None;
        // Each one's first row, and its period.
        let mut found: Vec<(usize, i64)> = Vec::new();
        for &r in order {
            let next = found.len() as u32;
            let (at, n) = match (value(r), period) {
                (Value::Null, _) => (*null.get_or_insert(next), i64::MIN),
                (Value::Text(t), Some(p)) if let Some((at, offset)) = local(t) => { let n = p.of(at + offset); (*periods.entry(n).or_insert(next), n) }
                (v, _) => (*index.entry(v.display()).or_insert(next), 0),
            };
            if at == next { found.push((r, n)); }
            of.push(at);
        }
        let mut sorted: Vec<usize> = (0..found.len()).collect();
        sorted.sort_by(|a, b| if period.is_some() { found[*a].1.cmp(&found[*b].1) } else { value(found[*a].0).compare(value(found[*b].0)) });
        let mut place = vec![0u32; found.len()];
        for (at, i) in sorted.iter().enumerate() { place[*i] = at as u32; }
        for at in &mut of { *at = place[*at as usize]; }
        let names = sorted.iter().map(|i| match (found[*i], period) { ((_, i64::MIN), _) | (_, None) => value(found[*i].0).display().into_owned(), ((_, n), Some(p)) => p.name(n) }).collect();
        Self { of, names, null: null.map(|i| place[i as usize] as usize) }
    }

    /// Folds the values with the fewest rows past `most` into one at the end; how many.
    fn fold(&mut self, most: usize) -> usize {
        let n = self.names.len();
        if n <= most { return 0; }
        let mut counts = vec![0usize; n];
        for at in &self.of { counts[*at as usize] += 1; }
        let mut by: Vec<usize> = (0..n).collect();
        by.sort_by(|a, b| counts[*b].cmp(&counts[*a]).then(a.cmp(b)));
        let mut kept = vec![false; n];
        for i in by.into_iter().take(most - 1) { kept[i] = true; }
        let mut to = vec![most as u32 - 1; n];
        for (slot, i) in (0..n).filter(|i| kept[*i]).enumerate() { to[i] = slot as u32; }
        for at in &mut self.of { *at = to[*at as usize]; }
        let mut names: Vec<String> = std::mem::take(&mut self.names).into_iter().zip(&kept).filter(|(_, k)| **k).map(|(n, _)| n).collect();
        names.push(OTHER.into());
        self.names = names;
        self.null = None;
        n + 1 - most
    }
}

/// What a pivot is made from: the rows in the order of its lines.
struct Made<'a> {
    levels: Vec<Level>,
    /// Each row's places down the side as one number.
    keys: Vec<u64>,
    behind: Vec<(u32, u32)>,
    values: Vec<(Option<usize>, Aggregate)>,
    /// Each value column in the order of the lines, side by side: every total reads it again.
    columns: Vec<Column<'a>>,
    /// The places across; none without a column there.
    across: usize,
}

enum Column<'a> { Rows, Own(Vec<Value>), Of(Vec<&'a Value>) }

impl<'a> Column<'a> {
    fn read(rows: &'a Rows, behind: &[(u32, u32)], column: Option<usize>) -> Self {
        let Some(column) = column else { return Column::Rows };
        let value = |r: u32| rows.rows().get(r as usize).and_then(|row| row.get(column)).unwrap_or(&Value::Null);
        // Text and exact numbers have their own memory.
        let plain = |v: &Value| matches!(v, Value::Null | Value::Integer(_) | Value::Real(_) | Value::Boolean(_));
        let mut own = Vec::with_capacity(behind.len());
        for (r, _) in behind {
            let v = value(*r);
            if !plain(v) { return Column::Of(behind.iter().map(|(r, _)| value(*r)).collect()); }
            own.push(v.clone());
        }
        Column::Own(own)
    }

    fn fold(&self, places: impl ExactSizeIterator<Item = usize>, how: Aggregate) -> Value {
        match self {
            Column::Rows => Value::Integer(places.len() as i64),
            Column::Own(all) => group::of(places.filter_map(|i| all.get(i)), how),
            Column::Of(all) => group::of(places.filter_map(|i| all.get(i).copied()), how),
        }
    }
}

struct Node {
    depth: usize,
    /// Its value's place in its column; none for the line of totals.
    name: Option<usize>,
    range: (usize, usize),
    /// By the place across and the value, `across` for all of them.
    cells: Vec<(u32, Cell)>,
    inside: Vec<Node>,
}

impl Made<'_> {
    /// The cells of the rows in `range`, which are sorted by the place across when `leaf`.
    fn cells(&self, range: (usize, usize), leaf: bool) -> Vec<(u32, Cell)> {
        let mut out = Vec::new();
        let mut add = |slot: usize, value: Value, n: usize| if let Some(at) = crate::chart::number(&value) { out.push(((slot * self.values.len() + n) as u32, Cell { at, value })); };
        let how = |n: usize| self.values[n].1;
        if self.across > 0 && leaf {
            let mut at = range.0;
            for same in self.behind[range.0..range.1].chunk_by(|a, b| a.1 == b.1) {
                for (n, c) in self.columns.iter().enumerate() { add(same[0].1 as usize, c.fold(at..at + same.len(), how(n)), n); }
                at += same.len();
            }
        } else if self.across > 0 {
            let mut places: Vec<Vec<usize>> = vec![Vec::new(); self.across];
            for (i, (_, slot)) in self.behind[range.0..range.1].iter().enumerate() { if let Some(p) = places.get_mut(*slot as usize) { p.push(range.0 + i); } }
            for (slot, places) in places.iter().enumerate().filter(|(_, p)| !p.is_empty()) {
                for (n, c) in self.columns.iter().enumerate() { add(slot, c.fold(places.iter().copied(), how(n)), n); }
            }
        }
        for (n, c) in self.columns.iter().enumerate() { add(self.across, c.fold(range.0..range.1, how(n)), n); }
        out
    }

    fn node(&self, depth: usize, name: Option<usize>, range: (usize, usize)) -> Node {
        let deep = self.levels.len();
        let mut inside = Vec::new();
        let next = name.map_or(0, |_| depth + 1);
        if next < deep {
            let shift = 18 * (deep - 1 - next);
            let mut at = range.0;
            for same in self.keys[range.0..range.1].chunk_by(|a, b| a >> shift == b >> shift) {
                let place = (same[0] >> shift & 0x3_ffff) as usize;
                inside.push(self.node(next, Some(place), (at, at + same.len())));
                at += same.len();
            }
        }
        Node { depth, name, range, cells: self.cells(range, next == deep), inside }
    }
}

fn cell(cells: &[(u32, Cell)], at: usize) -> Option<&Cell> { cells.binary_search_by_key(&at, |(c, _)| *c as usize).ok().map(|i| &cells[i].1) }

/// The characters `at` takes, near enough to lay the columns out.
fn long(cell: &Cell, percent: bool) -> usize {
    let whole = if cell.at.abs() >= 1.0 { cell.at.abs().log10().floor() as usize + 1 } else { 1 };
    let rest = match &cell.value { _ if percent => 3, Value::Real(r) if r.fract() != 0.0 => if r.abs() >= 1.0 { 3 } else { 5 }, Value::Decimal(d) => d.split_once('.').map_or(0, |(_, f)| f.len() + 1), _ => 0 };
    whole + (whole - 1) / 3 + rest + usize::from(cell.at < 0.0)
}

impl Chart {
    /// The columns down the side, outermost first.
    pub(crate) fn levels(&self) -> Vec<usize> {
        let mut out = vec![self.x];
        for c in self.pivot.within.into_iter().flatten() { if !out.contains(&c) { out.push(c); } }
        out
    }

    /// The column across the top, unless it is down the side.
    pub(crate) fn across(&self) -> Option<usize> { self.series.filter(|s| !self.levels().contains(s)) }

    /// How value column `y` becomes one: as chosen for it, or for all, or what its name and values say.
    pub(crate) fn how_of(&self, rows: &Rows, y: usize) -> Aggregate {
        let numbers = crate::chart::numeric(rows, y);
        match (self.pivot.hows.iter().find(|(c, _)| *c == y), self.value) {
            (Some((_, how)), _) => *how,
            (_, Measure::With(how)) if numbers || !how.numeric() => how,
            _ if !numbers => Aggregate::Count,
            _ if rows.columns().get(y).is_some_and(|c| crate::chart::rate(&c.name)) => Aggregate::Average,
            _ => Aggregate::Sum,
        }
    }

    /// Whether every value adds up, so that each is a part of the totals.
    pub(crate) fn parts_add_up(&self, rows: &Rows) -> bool { self.ys.iter().take(MAX_VALUES).all(|y| self.how_of(rows, *y).adds_up()) }

    /// The pivot a result opens with: its first column whose values repeat down the side, the next with few across.
    pub(crate) fn first_pivot(rows: &Rows, order: &[usize], ys: Vec<usize>) -> Self {
        let width = rows.columns().len();
        let n = order.len().min(5_000);
        let distinct: Vec<usize> = (0..width).map(|c| Level::read(rows, &order[..n], c, None).names.len()).collect();
        let dated = |c: usize| rows.rows().iter().find_map(|r| match r.get(c) { Some(Value::Null) | None => None, Some(Value::Text(t)) => Some(local(t).is_some()), _ => Some(false) }) == Some(true);
        let names: Vec<usize> = (0..width).filter(|c| !ys.contains(c) && !dated(*c)).collect();
        let repeats = |c: &usize| distinct[*c] > 1 && distinct[*c] * 2 <= n;
        let date = (0..width).find(|c| dated(*c) && !ys.contains(c));
        let x = names.iter().copied().find(repeats).or(date).or(names.first().copied()).unwrap_or(0);
        let across = names.iter().copied().find(|c| *c != x && repeats(c) && distinct[*c] <= 12);
        Self { kind: Kind::Pivot, x, series: across, by: Some(Period::Month), ys: ys.into_iter().filter(|y| *y != x).take(MAX_VALUES).collect(), ..Self::default() }
    }

    /// Before X moves to `x`: where that column was, X's comes.
    pub(crate) fn trade(&mut self, x: usize) {
        if self.series == Some(x) { self.series = Some(self.x); }
        for c in &mut self.pivot.within { if *c == Some(x) { *c = Some(self.x); } }
    }

    /// Leaves each column one place: down the side, across, or a value.
    pub(crate) fn tidy(&mut self) {
        let [a, b] = self.pivot.within;
        let a = a.filter(|a| *a != self.x);
        let b = b.filter(|b| *b != self.x && Some(*b) != a);
        self.pivot.within = if a.is_none() { [b, None] } else { [a, b] };
        self.series = self.across();
        let (levels, across) = (self.levels(), self.series);
        self.ys.retain(|y| !levels.contains(y) && Some(*y) != across);
        if self.across().is_none() && self.pivot.share == Share::Row { self.pivot.share = Share::Value; }
    }

    /// Changes a setting of the pivot drawn as `table`.
    pub(crate) fn set_pivot(&mut self, set: &Set, table: Option<&Table>) {
        let p = &mut self.pivot;
        match set {
            Set::Within(n, column) => if let Some(at) = p.within.get_mut(*n) {
                *at = *column;
                p.closed.clear();
            },
            Set::Of(y, how) => { p.hows.retain(|(c, _)| c != y); p.hows.push((*y, *how)); p.order = None; }
            Set::Share(share) => p.share = *share,
            Set::Totals(on) => p.bare = !on,
            Set::Shade(on) => p.shaded = *on,
            Set::Order(column) => {
                let Some(name) = table.and_then(|t| t.heads.get(*column)).map(Head::label) else { return };
                p.order = match p.order.take() { Some((n, false)) if n == name => Some((name, true)), Some((n, true)) if n == name => None, _ => Some((name, false)) };
                self.sort = Sort::Name;
            }
            Set::Fold(line) => if let Some(line) = table.and_then(|t| t.lines.get(*line)).filter(|l| l.open.is_some()) {
                match p.closed.iter().position(|c| *c == line.path) { Some(at) => { p.closed.remove(at); } None => p.closed.push(line.path.clone()) }
            },
        }
        self.tidy();
    }

    /// The pivot of the rows `order`; how many values across are one, how many lines are left out, and whether a column
    /// down the side or across has dates.
    pub(crate) fn table(&self, rows: &Rows, order: &[usize]) -> (Table, usize, usize, bool) {
        let (down, across) = (self.levels(), self.across());
        let dates = down.iter().chain(&across).map(|c| crate::chart::dated(rows, *c)).collect::<Vec<_>>();
        let read = |c: usize, i: usize| Level::read(rows, order, c, self.by.filter(|_| dates[i]));
        let levels: Vec<Level> = down.iter().enumerate().map(|(i, c)| read(*c, i)).collect();
        let mut top = across.map(|c| read(c, down.len()));
        let folded = top.as_mut().map_or(0, |t| t.fold(MAX_ACROSS));
        let mut placed: Vec<(u64, u32, u32)> = order.iter().enumerate().filter_map(|(i, r)| {
            // Fetched rows are at most 200,000: 18 bits a column.
            let key = levels.iter().fold(0u64, |k, l| k << 18 | u64::from(l.of[i]));
            Some((key, top.as_ref().map_or(0, |t| t.of[i]), u32::try_from(*r).ok().filter(|r| (*r as usize) < rows.len())?))
        }).collect();
        placed.sort_unstable();
        let name = |i: usize| rows.columns().get(i).map_or("", |c| c.name.as_str());
        let values: Vec<(Option<usize>, Aggregate)> = if self.ys.is_empty() { vec![(None, Aggregate::Count)] } else { self.ys.iter().take(MAX_VALUES).map(|y| (Some(*y), self.how_of(rows, *y))).collect() };
        let nv = values.len();
        let behind: Vec<(u32, u32)> = placed.iter().map(|(_, slot, r)| (*r, *slot)).collect();
        let columns = values.iter().map(|(c, _)| Column::read(rows, &behind, *c)).collect();
        let made = Made { levels, keys: placed.iter().map(|(k, ..)| *k).collect(), behind, columns, across: top.as_ref().map_or(0, |t| t.names.len()), values };
        let mut whole = made.node(0, None, (0, placed.len()));

        // Every heading, the totals last; without a column across, the values are the totals.
        let mut heads: Vec<Head> = Vec::new();
        let measure = |(c, how): &(Option<usize>, Aggregate)| c.map_or("rows".to_owned(), |c| format!("{} of {}", how.label().to_lowercase(), name(c)));
        if let Some(t) = &top {
            for (slot, group) in t.names.iter().enumerate() { heads.extend(made.values.iter().map(|v| Head { group: Some(group.clone()), value: measure(v), total: false, slot: Some(slot as u32) })); }
            if !self.pivot.bare { heads.extend(made.values.iter().map(|v| Head { group: Some(TOTAL.into()), value: measure(v), total: true, slot: None })); }
        } else { heads.extend(made.values.iter().map(|v| Head { group: None, value: measure(v), total: false, slot: None })); }
        let sums = made.across * nv;
        // Where a heading's cells are: without a column across, among the totals.
        let at = |head: usize| if top.is_some() { head } else { sums + head };

        let ordered = self.pivot.order.as_ref().and_then(|(label, up)| Some((heads.iter().position(|h| h.label() == *label)?, *up)));
        if let Some((column, up)) = ordered.map(|(h, up)| (at(h), up)).or((self.sort == Sort::Value).then_some((sums, false))) { arrange(&mut whole, column, up); }

        let share = self.pivot.share;
        let percent = share != Share::Value && made.values.iter().all(|v| v.1.adds_up()) && (share != Share::Row || top.is_some());
        let shown = |node: &Node| -> Vec<(u32, Cell)> {
            (0..heads.len()).filter_map(|h| {
                let c = cell(&node.cells, at(h))?;
                if !percent { return Some((h as u32, c.clone())); }
                let of = match share { Share::Row => cell(&node.cells, sums + h % nv), Share::Column => cell(&whole.cells, at(h)), _ => cell(&whole.cells, sums + h % nv) }?.at;
                let part = if of == 0.0 { return None } else { c.at / of * 100.0 };
                Some((h as u32, Cell { at: part, value: Value::Real(part) }))
            }).collect()
        };
        let mut lines = Vec::new();
        let mut left_out = 0;
        let mut waiting: Vec<(&Node, String)> = whole.inside.iter().rev().map(|n| (n, String::new())).collect();
        while let Some((node, under)) = waiting.pop() {
            if lines.len() == MAX_LINES { left_out += 1; continue; }
            let level = &made.levels[node.depth];
            let place = node.name.unwrap_or(0);
            let name = level.names[place].clone();
            let path = if under.is_empty() { name.clone() } else { format!("{under}{DOT}{name}") };
            let open = (!node.inside.is_empty()).then(|| !self.pivot.closed.contains(&path));
            if open == Some(true) { waiting.extend(node.inside.iter().rev().map(|n| (n, path.clone()))); }
            lines.push(Line { name, depth: node.depth, path, open, total: false, null: level.null == Some(place), cells: shown(node), rows: node.range });
        }
        if !self.pivot.bare && lines.len() > 1 {
            lines.push(Line { name: TOTAL.into(), depth: 0, path: TOTAL.into(), open: None, total: true, null: false, cells: shown(&whole), rows: whole.range });
        }
        let inner = down.len() - 1;
        let plain_cells = || lines.iter().filter(|l| !l.total && l.depth == inner).flat_map(|l| &l.cells).filter(|(c, _)| !heads[*c as usize].total);
        let range = plain_cells().fold(None, |r: Option<(f64, f64)>, (_, c)| Some(r.map_or((c.at, c.at), |(a, b)| (a.min(c.at), b.max(c.at))))).unwrap_or((0.0, 0.0));
        let mut table = Table { levels: down.iter().map(|c| name(*c).to_owned()).collect(), range, percent, folds: down.len() > 1, shaded: self.pivot.shaded,
            names: lines.iter().map(|l| lenz_content::display::field_width(&l.name) + (l.depth + usize::from(down.len() > 1)) * 2).max().unwrap_or(0).max(lenz_content::display::field_width(&down.iter().map(|c| name(*c)).collect::<Vec<_>>().join(DOT))),
            width: lines.iter().flat_map(|l| &l.cells).map(|(_, c)| long(c, percent)).max().unwrap_or(0), order: ordered, hows: made.values.iter().map(|v| v.1).collect(),
            words: self.ys.iter().copied().filter(|y| !crate::chart::numeric(rows, *y)).collect(), heads, lines, behind: made.behind };
        let longest = (0..table.heads.len()).map(|c| { let (a, b) = table.head(c); lenz_content::display::field_width(a).max(b.map_or(0, lenz_content::display::field_width)) }).max().unwrap_or(0);
        table.width = table.width.max((longest + 1).min(16)).max(5);
        (table, folded, left_out, dates.contains(&true))
    }
}

/// Puts the lines inside each line in the order of their cell at `column`; those without one last.
fn arrange(node: &mut Node, column: usize, up: bool) {
    for n in &mut node.inside { arrange(n, column, up); }
    node.inside.sort_by(|a, b| match (cell(&a.cells, column), cell(&b.cells, column)) {
        (Some(a), Some(b)) if up => a.value.compare(&b.value),
        (Some(a), Some(b)) => b.value.compare(&a.value),
        (a, b) => a.is_none().cmp(&b.is_none()),
    });
}
