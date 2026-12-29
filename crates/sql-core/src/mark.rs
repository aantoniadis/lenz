//! Places marked on a chart: a range along it and one series or all, named as the pointer names them, and the rows
//! behind them.
use crate::{GridMove, chart::{Axis, BINS, Chart, Kind, Plot, Shape, Spot}, result::Rows};

/// The places from one end to the other, whichever is first, of one series or of all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marked {
    pub from: Spot,
    pub to: Spot,
    pub series: Option<usize>,
}

impl Marked {
    pub fn at(spot: Spot) -> Self { Self { from: spot, to: spot, series: None } }

    /// Whether `spot` is within it.
    pub fn holds(&self, spot: Spot) -> bool {
        let within = |a: usize, b: usize, i: usize| a.min(b) <= i && i <= a.max(b);
        match (self.from, self.to, spot) {
            (Spot::X(a), Spot::X(b), Spot::X(x)) => a.min(b) <= x && x <= a.max(b),
            (Spot::Slice(a), Spot::Slice(b), Spot::Slice(i)) => within(a, b, i),
            (Spot::Cell(a, l), Spot::Cell(b, m), Spot::Cell(x, line)) => within(a, b, x) && within(l, m, line),
            _ => false,
        }
    }

    /// Its ends along X, if it is on axes.
    pub fn span(&self) -> Option<(f64, f64)> {
        match (self.from, self.to) { (Spot::X(a), Spot::X(b)) => Some((a.min(b), a.max(b))), _ => None }
    }
}

/// `a` and `b` as a range in words, or once when they are one.
fn between(a: String, b: String) -> String { if a == b { a } else { format!("{a} – {b}") } }

impl Plot {
    /// What `mark` marks, in words ("2026-03 – 2026-04 · revenue"); `None` when this plot has no such places.
    pub fn mark_name(&self, mark: &Marked) -> Option<String> {
        if self.problem.is_some() { return None; }
        if let Shape::Table(t) = &self.shape { return t.mark_name(mark); }
        let series = match mark.series { Some(i) => format!(" · {}", self.series.get(i)?.name), None => String::new() };
        let label = |spot: Spot| self.hover(spot).filter(|h| h.at == spot).map(|h| h.label);
        let name = match (mark.from, mark.to) {
            (Spot::X(a), Spot::X(b)) => between(label(Spot::X(a.min(b)))?, label(Spot::X(a.max(b)))?),
            (Spot::Slice(a), Spot::Slice(b)) => between(label(Spot::Slice(a.min(b)))?, label(Spot::Slice(a.max(b)))?),
            (Spot::Cell(a, l), Spot::Cell(b, m)) => {
                let Shape::Grid(g) = &self.shape else { return None };
                let (width, x) = (g.cells.first()?.len(), |x: usize| self.x_label(x as f64));
                if a.max(b) >= width { return None; }
                format!("{} · {}", between(g.lines.get(l.min(m))?.clone(), g.lines.get(l.max(m))?.clone()), between(x(a.min(b)), x(a.max(b))))
            }
            _ => return None,
        };
        Some(name + &series)
    }

    /// The points `mark` marks: where each is, its series and its value, `most` at most.
    pub fn marked_points(&self, mark: &Marked, most: usize) -> Vec<[String; 3]> {
        let spots: Vec<Spot> = match &self.shape {
            Shape::Table(t) => return t.points(mark, most),
            Shape::Slices(s) => (0..s.slices.len()).map(Spot::Slice).collect(),
            Shape::Grid(g) => g.cells.iter().enumerate().flat_map(|(line, cells)| (0..cells.len()).map(move |x| Spot::Cell(x, line))).collect(),
            Shape::Axes => {
                let mut xs: Vec<f64> = self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0)).filter(|x| mark.holds(Spot::X(*x))).collect();
                xs.sort_by(f64::total_cmp);
                xs.dedup();
                xs.into_iter().map(Spot::X).collect()
            }
            Shape::Number(_) => Vec::new(),
        };
        spots.into_iter().filter(|s| mark.holds(*s)).filter_map(|s| self.hover(s))
            .flat_map(|h| h.values.into_iter().map(move |(i, v)| (i, h.label.clone(), v)))
            .filter(|(i, ..)| mark.series.is_none_or(|s| s == *i))
            .map(|(i, label, v)| [label, if matches!(self.shape, Shape::Axes) { self.name(i).to_string() } else { String::new() }, v])
            .take(most).collect()
    }

    /// What `mark` marks and, when it is one place, the values there.
    pub fn mark_line(&self, mark: &Marked) -> Option<String> {
        let name = self.mark_name(mark)?;
        let values: Vec<String> = self.hover(mark.to).filter(|_| mark.from == mark.to).map_or(Vec::new(), |h| h.values).into_iter()
            .filter(|(i, _)| mark.series.is_none_or(|s| s == *i))
            .map(|(i, v)| if mark.series.is_some() || self.series.len() < 2 { v } else { format!("{} {v}", self.name(i)) }).collect();
        Some(if values.is_empty() { name } else { format!("{name} · {}", values.join(" · ")) })
    }

    /// The part of the X axis `mark` covers, its first and last bands whole.
    pub fn mark_span(&self, mark: &Marked) -> Option<(f64, f64)> {
        let (a, b) = mark.span()?;
        let half = match (self.kind, &self.axis) {
            (Kind::Histogram, _) => (self.x.1 - self.x.0) / BINS as f64 / 2.0,
            (_, Axis::Labels(_)) => 0.5,
            _ => 0.0,
        };
        Some((a - half, b + half))
    }

    /// The line `spot` is on, of a chart that is read down.
    pub fn line_of(&self, spot: Spot) -> Option<usize> {
        self.down()?;
        match spot { Spot::X(x) => Some(x as usize), Spot::Cell(_, line) => Some(line), Spot::Slice(_) => None }
    }

    /// The mark after an arrow key: along the chart to the next place, or across it to the next series. `extend` moves
    /// one end alone. Without a mark, the first place, or the last going back.
    pub fn step(&self, mark: Option<Marked>, to: GridMove, extend: bool) -> Option<Marked> {
        if self.problem.is_some() { return None; }
        let (forward, vertical) = match to {
            GridMove::Up => (false, true),
            GridMove::Down => (true, true),
            GridMove::Left => (false, false),
            GridMove::Right => (true, false),
            GridMove::PageUp(_) | GridMove::PageDown(_) | GridMove::First | GridMove::Last => return None,
        };
        let moved = |spot: Spot| match mark { Some(m) => Marked { from: if extend { m.from } else { spot }, to: spot, series: m.series }, None => Marked::at(spot) };
        let next = |i: usize, n: usize| if forward { (i + 1).min(n.saturating_sub(1)) } else { i.saturating_sub(1) };
        match &self.shape {
            Shape::Number(_) => None,
            Shape::Table(t) => {
                let Some(Spot::Cell(x, line)) = mark.map(|m| m.to) else { return Some(Marked::at(Spot::Cell(0, 0))) };
                Some(moved(if vertical { Spot::Cell(x, next(line, t.lines.len())) } else { Spot::Cell(next(x, t.heads.len()), line) }))
            }
            Shape::Slices(s) => Some(moved(Spot::Slice(match mark.map(|m| m.to) {
                Some(Spot::Slice(i)) => next(i, s.slices.len()),
                _ if forward => 0,
                _ => s.slices.len().checked_sub(1)?,
            }))),
            Shape::Grid(g) => {
                let width = g.cells.first()?.len();
                let Some(Spot::Cell(x, line)) = mark.map(|m| m.to) else {
                    // The first cell that has a value.
                    return g.cells.iter().enumerate().find_map(|(line, cells)| Some(Marked::at(Spot::Cell(cells.iter().position(Option::is_some)?, line))));
                };
                Some(moved(if vertical { Spot::Cell(x, next(line, g.cells.len())) } else { Spot::Cell(next(x, width), line) }))
            }
            Shape::Axes => {
                let xs = || self.series.iter().flat_map(|s| s.points.iter().map(|p| p.0));
                let Some(Marked { to: Spot::X(x), .. }) = mark else {
                    return Some(Marked::at(Spot::X(if forward { xs().min_by(f64::total_cmp)? } else { xs().max_by(f64::total_cmp)? })));
                };
                if vertical != (self.kind == Kind::HorizontalBar) {
                    let m = mark?;
                    // All of them come before the first and after the last.
                    let series = match (m.series, forward) {
                        _ if self.series.len() < 2 => None,
                        (None, true) => Some(0),
                        (None, false) => Some(self.series.len() - 1),
                        (Some(i), true) => Some(i + 1).filter(|i| *i < self.series.len()),
                        (Some(i), false) => i.checked_sub(1),
                    };
                    return Some(Marked { series, ..m });
                }
                let near = if forward { xs().filter(|p| *p > x).min_by(f64::total_cmp) } else { xs().filter(|p| *p < x).max_by(f64::total_cmp) };
                Some(moved(Spot::X(near.unwrap_or(x))))
            }
        }
    }
}

/// Where a chart that scrolls starts: its first line, and a pivot table's first column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Corner { pub line: usize, pub column: usize }

impl Corner {
    /// Moved no further than it takes to show `spot` of `plot` among `shown` lines and columns.
    pub fn follow(self, plot: &Plot, (lines, columns): (usize, usize), spot: Spot) -> Self {
        let line = plot.line_of(spot).map_or(self.line, |l| follow(self.line, lines, l));
        let column = match (&plot.shape, spot) { (Shape::Table(_), Spot::Cell(c, _)) => follow(self.column, columns, c), _ => self.column };
        Self { line, column }
    }

    /// Within the lines and columns that so many shown at a time leave to scroll.
    pub fn kept(self, (lines, columns): (usize, usize), (shown, across): (usize, usize)) -> Self {
        Self { line: self.line.min(lines.saturating_sub(shown)), column: self.column.min(columns.saturating_sub(across)) }
    }
}

/// The first line shown, moved no further than it takes to show `line` among `shown`.
pub fn follow(first: usize, shown: usize, line: usize) -> usize { if line < first { line } else { first.max((line + 1).saturating_sub(shown)) } }

/// The fetched rows of `order` behind `mark` on `plot`, which is `chart` drawn from them, ascending.
pub(crate) fn rows_behind(chart: &Chart, plot: &Plot, mark: &Marked, rows: &Rows, order: &[usize]) -> Vec<u32> {
    if let Shape::Table(t) = &plot.shape { return t.rows_behind(mark); }
    let columns = chart.plotted().len().max(1);
    let part = mark.series.map(|i| i / columns);
    let mut behind: Vec<u32> = if plot.kind == Kind::Histogram {
        // The bin each value fell in, as the plot counted it.
        let (lo, hi) = plot.x;
        let width = (hi - lo) / BINS as f64;
        chart.places(rows, order).into_iter().filter(|(r, k, _)| part.is_none_or(|p| p == *k) && chart.plotted().iter().enumerate().any(|(n, y)| {
            mark.series.is_none_or(|i| i % columns == n) && rows.rows().get(*r).and_then(|row| row.get(*y)).and_then(crate::chart::number)
                .is_some_and(|v| mark.holds(Spot::X(lo + width * (((v - lo) / width) as usize).min(BINS - 1) as f64 + width * 0.5)))
        })).filter_map(|(r, ..)| u32::try_from(r).ok()).collect()
    } else {
        // A slice's place among the categories: slices follow them.
        let slices: Vec<f64> = if let Shape::Slices(_) = plot.shape {
            let mut xs: Vec<f64> = plot.series.first().map_or(Vec::new(), |s| s.points.iter().map(|p| p.0).collect());
            xs.sort_by(f64::total_cmp);
            xs
        } else { Vec::new() };
        chart.places(rows, order).into_iter().filter(|(_, k, x)| part.is_none_or(|p| p == *k) && match &plot.shape {
            Shape::Slices(_) => slices.iter().position(|at| at == x).is_some_and(|i| mark.holds(Spot::Slice(i))),
            Shape::Grid(_) => mark.holds(Spot::Cell(*x as usize, *k)),
            Shape::Axes => mark.holds(Spot::X(*x)),
            Shape::Number(_) | Shape::Table(_) => false,
        }).filter_map(|(r, ..)| u32::try_from(r).ok()).collect()
    };
    behind.sort_unstable();
    behind
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{chart::{Sort, Stack}, dates::Period, group::Aggregate, result::{Column, Value}};

    /// 60 rows over 2 cities, 9 kinds, 60 days and numbers, some of them NULL.
    fn rows() -> Rows {
        let mut rows = Rows::new(["day", "city", "kind", "n", "m"].map(|name| Column { name: name.into(), declared: None }).to_vec());
        rows.add((0..60i64).map(|i| {
            let (y, m, d) = crate::dates::civil(20_454 + i);
            vec![Value::Text(format!("{y:04}-{m:02}-{d:02}")), Value::Text(["Oslo", "Kyoto"][i as usize % 2].into()), Value::Text(format!("k{}", i * i % 9)),
                if i % 13 == 5 { Value::Null } else { Value::Integer(1 + i * 7 % 31) }, Value::Integer(i % 5)]
        }).collect(), false);
        rows
    }

    /// Every place of `plot`, one mark for each.
    fn all(plot: &Plot) -> Vec<Marked> {
        let mut marks = Vec::new();
        let mut mark = plot.step(None, GridMove::Right, false);
        if let Shape::Grid(g) = &plot.shape {
            return g.cells.iter().enumerate().flat_map(|(l, c)| (0..c.len()).filter(move |x| c[*x].is_some()).map(move |x| Marked::at(Spot::Cell(x, l)))).collect();
        }
        let along = if plot.kind == Kind::HorizontalBar { GridMove::Down } else { GridMove::Right };
        while let Some(m) = mark {
            marks.push(m);
            mark = plot.step(Some(m), along, false).filter(|next| *next != m);
        }
        marks
    }

    /// Whatever the kind, the rows behind each place give the value drawn there, and all places together every row drawn.
    #[test]
    fn the_rows_behind_a_place_give_its_value() {
        let r = rows();
        let base = Chart { x: 1, ys: vec![3], ..Chart::default() };
        // Not the fetched order, and not every row.
        let order: Vec<usize> = (0..60).rev().filter(|i| i % 7 != 0).collect();
        for (name, chart) in [
            ("bars", Chart { kind: Kind::Bar, ..base.clone() }),
            ("bars of two columns by kind", Chart { kind: Kind::Bar, ys: vec![3, 4], series: Some(2), ..base.clone() }),
            ("top 3 of 9", Chart { kind: Kind::Bar, x: 2, top: Some(3), sort: Sort::Value, ..base.clone() }),
            ("stacked, folded", Chart { kind: Kind::Bar, series: Some(2), stack: Stack::Stacked, ..base.clone() }),
            ("lying", Chart { kind: Kind::HorizontalBar, x: 2, sort: Sort::Name, ..base.clone() }),
            ("line by month", Chart { kind: Kind::Line, x: 0, by: Some(Period::Month), ..base.clone() }),
            ("area by week", Chart { kind: Kind::Area, x: 0, by: Some(Period::Week), series: Some(1), ..base.clone() }),
            ("line over days", Chart { kind: Kind::Line, x: 0, ..base.clone() }),
            ("bar and line", Chart { kind: Kind::BarLine, ys: vec![3, 4], ..base.clone() }),
            ("pie", Chart { kind: Kind::Pie, x: 2, ..base.clone() }),
            ("donut", Chart { kind: Kind::Donut, ..base.clone() }),
            ("heatmap", Chart { kind: Kind::Heatmap, series: Some(2), ..base.clone() }),
        ] {
            let plot = chart.plot(&r, &order);
            assert_eq!(plot.problem, None, "{name}");
            let mut seen = Vec::new();
            for mark in all(&plot) {
                let behind = rows_behind(&chart, &plot, &mark, &r, &order);
                assert!(plot.mark_name(&mark).is_some() && !behind.is_empty(), "{name}: {mark:?}");
                let value = |column: usize| match crate::group::aggregate(&r, &behind, Some(column), Aggregate::Sum) { Value::Integer(n) => n.to_string(), v => panic!("{v:?}") };
                let hover = plot.hover(mark.from).unwrap();
                if chart.series.is_none() || plot.kind == Kind::Heatmap {
                    assert!(hover.values[0].1.split(" · ").next() == Some(value(3).as_str()), "{name}: {hover:?} {}", value(3));
                } else {
                    // One series of the place, by its own mark.
                    for (i, text) in &hover.values {
                        let one = rows_behind(&chart, &plot, &Marked { series: Some(*i), ..mark }, &r, &order);
                        let column = chart.ys[*i % chart.ys.len()];
                        assert_eq!(*text, match crate::group::aggregate(&r, &one, Some(column), Aggregate::Sum) { Value::Integer(n) => n.to_string(), v => format!("{v:?}") }, "{name}: series {i} at {}", hover.label);
                        assert!(one.iter().all(|r| behind.contains(r)));
                    }
                }
                seen.extend(behind);
            }
            seen.sort_unstable();
            let mut expected: Vec<u32> = order.iter().map(|r| *r as u32).collect();
            expected.sort_unstable();
            seen.dedup();
            // Rows without a number stand behind their place all the same, unless nothing is drawn there.
            assert!(seen.iter().all(|r| expected.contains(r)) && expected.iter().filter(|r| **r % 13 != 5).all(|r| seen.contains(r)), "{name}");
        }
    }

    #[test]
    fn a_histograms_bins_hold_their_rows_and_a_range_adds_up() {
        let r = rows();
        let order: Vec<usize> = (0..60).collect();
        let chart = Chart { kind: Kind::Histogram, ys: vec![3], ..Chart::default() };
        let plot = chart.plot(&r, &order);
        let marks = all(&plot);
        assert_eq!(marks.len(), BINS);
        for m in &marks {
            let Spot::X(x) = m.from else { panic!() };
            let count = plot.series[0].points.iter().find(|p| p.0 == x).unwrap().1;
            assert_eq!(rows_behind(&chart, &plot, m, &r, &order).len() as f64, count);
        }
        let whole = Marked { from: marks[BINS - 1].from, to: marks[0].from, series: None };
        assert_eq!(rows_behind(&chart, &plot, &whole, &r, &order).len(), 55, "all but the 5 NULLs");
    }

    #[test]
    fn arrows_step_extend_and_choose_a_series() {
        let r = rows();
        let order: Vec<usize> = (0..60).collect();
        let chart = Chart { kind: Kind::Line, x: 0, ys: vec![3], series: Some(1), by: Some(Period::Month), ..Chart::default() };
        let plot = chart.plot(&r, &order);
        let first = plot.step(None, GridMove::Right, false).unwrap();
        assert_eq!(plot.mark_name(&first).as_deref(), Some("2026-01"));
        assert_eq!(plot.step(None, GridMove::Left, false).map(|m| m.from), Some(Spot::X(2.0)), "the last month, March");
        assert_eq!(plot.step(Some(first), GridMove::Left, false), Some(first), "it stays at the end");
        let two = plot.step(Some(first), GridMove::Right, true).unwrap();
        assert_eq!(plot.mark_name(&two).as_deref(), Some("2026-01 – 2026-02"));
        let kyoto = plot.step(Some(two), GridMove::Up, false).unwrap();
        assert_eq!(plot.mark_name(&kyoto).as_deref(), Some("2026-01 – 2026-02 · Kyoto"));
        assert_eq!(plot.step(Some(kyoto), GridMove::Down, false).unwrap().series, None);
        assert_eq!(plot.mark_name(&Marked::at(Spot::Slice(0))), None);
        assert!(plot.mark_line(&first).unwrap().starts_with("2026-01 · Oslo "), "{:?}", plot.mark_line(&first));
        assert_eq!((plot.mark_span(&two), plot.mark_line(&two)), (Some((-0.5, 1.5)), plot.mark_name(&two)));
        assert_eq!([follow(0, 5, 3), follow(0, 5, 5), follow(4, 5, 2), follow(4, 5, 6)], [0, 1, 2, 4]);
        // A number has no places.
        let number = Chart { kind: Kind::Number, ..chart }.plot(&r, &order);
        assert_eq!(number.step(None, GridMove::Right, false), None);
        assert!(matches!(plot.axis, Axis::Labels(_)));
    }
}
