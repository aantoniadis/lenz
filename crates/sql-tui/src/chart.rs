//! The results pane's chart view in cells: the heading's Table | Chart toggle and Export, the chart (braille
//! lines and points, half-block bars, areas and pies) on round ticks with every label that fits, and its side bar of clickable rows
//! that change it, each change drawn at once. The settings and their availability are the core's.
use lenz_content::theme::{Palette, mix};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use sql_core::{
    Command, Sql, Statement, mark::{Corner, Marked}, pivot::{Part, Table},
    chart::{self, Axis, Grid, Kind, Number, Plot, Shape, Slices, Spot},
};
use std::ops::Range;
use lenz_terminal_ui::frame;
use unicode_width::UnicodeWidthStr;

use super::{clip, fill, put, row, style};

/// Where the last draw put what the pointer can be over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hit {
    /// The X range across the plot's cells.
    Across(Rect, (f64, f64)),
    /// Categories down the plot from `first`, `band` lines each.
    Down { at: Rect, first: usize, band: u16 },
    /// A pie's cells with its radius and its hole's, or the bar in its place; and the list of its slices, a line each.
    Slices { round: Option<(Rect, f64, f64)>, bar: Option<Rect>, list: Rect },
    /// A heatmap's cells, `width` by `band`, from line `first`.
    Cells { at: Rect, width: u16, band: u16, first: usize },
    /// A pivot table's cells, `width` wide, its lines' names from `names` and its headings on line `head`.
    Table { at: Rect, names: u16, head: u16, width: u16, first: Corner },
}

pub(crate) type PlotAt = Option<Hit>;

/// The width of [`controls`].
pub(crate) const CONTROLS: u16 = 7 + 7 + 1 + 8;

/// The heading's Table | Chart toggle and Export in `cells`, [`CONTROLS`] wide, each clickable one listed in `at`.
pub(crate) fn controls(sql: &Sql, session: &code_core::session::Session, s: &Statement, buf: &mut Buffer, cells: Rect, p: &Palette, at: &mut Vec<(Rect, Command)>) {
    let charted = s.plot.is_some();
    let off = mix(p.dim, p.header_bg, 0.45);
    let ready = |c: &Command| sql.ready(c, session).is_ok();
    let mut x = cells.x;
    for (label, on, command, ready) in [
        (" Table ", !charted, Command::ShowTable, true),
        (" Chart ", charted, Command::ShowChart, ready(&Command::ShowChart)),
        (" Export ", false, Command::ExportResult, ready(&Command::ExportResult)),
    ] {
        if command == Command::ExportResult { x += 1; }
        let w = label.width() as u16;
        let cell = Rect { x, width: w, ..cells };
        put(buf, cell, label, if on { frame::on(p).add_modifier(Modifier::BOLD) } else { style(if ready { p.fg } else { off }, p.header_bg) });
        // The shown segment does nothing; a refused one says why.
        if !on { at.push((cell, command)); }
        x += w;
    }
}

/// The shown result's chart and its side bar in `area`: the bar beside a wide chart at the core's width, behind a
/// line (`edge`) dragged to resize it; above a narrow chart; none when hidden or in a tiny pane (Enter's Edit Chart…
/// still changes it).
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw(sql: &Sql, session: &code_core::session::Session, s: &Statement, plot: &Plot, hover: Option<Spot>, first: &mut Corner, buf: &mut Buffer, area: Rect,
    p: &Palette, at: &mut Vec<(Rect, Command)>, edge: &mut Rect) -> PlotAt {
    *edge = Rect::default();
    let Some(c) = &s.chart else { return None };
    let layout = sql.layout();
    let side = layout.bar_cells(f32::from(area.width)).filter(|_| area.height >= 4).map(|w| w as u16);
    let (bar, chart_area) = if let Some(w) = side {
        *edge = Rect { x: area.right() - w - 1, width: 1, ..area };
        for y in edge.y..edge.bottom() { put(buf, Rect { y, ..*edge }, "│", style(p.border, p.bg)); }
        (Rect { x: area.right() - w, width: w, ..area }, Rect { width: area.width - w - 1, ..area })
    } else if !layout.bar_shown {
        (Rect::default(), area)
    } else if area.height >= 7 && area.width >= 20 {
        // Three lines of pickers when the pane is tall enough, else one.
        let h = if area.height >= 12 { 4 } else { 2 };
        (Rect { height: h, ..area }, Rect { y: area.y + h, height: area.height - h, ..area })
    } else {
        (Rect::default(), area)
    };
    if !bar.is_empty() { side_bar(sql, session, s, c, plot, buf, bar, side.is_some(), p, at); }
    draw_plot(buf, chart_area, plot, (hover, s.mark.as_ref().map_or(&[], |m| std::slice::from_ref(&m.0))), first, p)
}

/// The way to the settings the side bar has no room for.
const MORE: &str = " More… ";

/// The settings as rows (`tall`) or a few lines: the pickers this chart uses (‹ steps back; the name and › forward),
/// then the Y columns with their series' colours, which are the legend too, then a series column's values.
#[allow(clippy::too_many_arguments)]
fn side_bar(sql: &Sql, session: &code_core::session::Session, s: &Statement, c: &chart::Chart, plot: &Plot, buf: &mut Buffer, area: Rect,
    tall: bool, p: &Palette, at: &mut Vec<(Rect, Command)>) {
    let bg = p.sidebar_bg;
    fill(buf, area, style(p.fg, bg));
    let columns = s.rows.columns();
    let off = mix(p.dim, bg, 0.45);
    let settings = c.settings(plot);
    // Short of rows, the first three pickers, the Y columns and the series' colours go before the other pickers, and
    // the last row leads to the rest in Edit Chart….
    // The slices are listed beside the pie.
    let legend = if plot.shape == Shape::Axes { plot.legend(c) } else { Vec::new() };
    let below = 1 + columns.len() + if legend.is_empty() { 0 } else { 1 + legend.len() };
    let bottom = area.bottom();
    let mut cut = tall && settings.len() + below > usize::from(area.height);
    let area = if cut { Rect { height: area.height - 1, ..area } } else { area };
    let fit = if cut { usize::from(area.height).saturating_sub(below).clamp(3, settings.len().max(3)) } else { settings.len() };
    let pickers = settings.into_iter().take(fit).map(|setting| {
        let picker = c.picker(setting, columns, plot);
        let ready = sql.ready(&picker.next, session).is_ok();
        (setting, picker, ready)
    });
    // Wide: a row each, the names in a column. Narrow: over the lines above the Y columns', each as long as it needs.
    let mut line = 0;
    let mut x = area.x;
    // A pivot's settings have longer names, some of them columns'.
    let names = if c.kind == Kind::Pivot { 10 } else { 8 };
    for (setting, chart::Picker { label, shown, back, next }, ready) in pickers {
        let label = format!(" {label}");
        let label = clip(&label, usize::from(names) - 1);
        let fg = if ready { p.fg } else { off };
        let (cell, name_w) = if tall {
            if line >= area.height { break; }
            let cell = row(area, line);
            line += 1;
            (cell, area.width.saturating_sub(names + 4))
        } else {
            let name_w = (shown.width() as u16).min(14);
            let w = label.width() as u16 + 6 + name_w;
            if x > area.x && x + w > area.right() && line + 2 < area.height { (x, line) = (area.x, line + 1); }
            let cell = Rect { x, width: w.min(area.right().saturating_sub(x)), ..row(area, line) };
            x = cell.right() + 1;
            (cell, name_w)
        };
        if cell.width < 10 { cut = true; continue; }
        let label_w = if tall { names } else { label.width() as u16 + 1 };
        put(buf, cell, &label, style(p.dim, bg));
        let back_at = Rect { x: cell.x + label_w, width: 2, ..cell };
        let name_at = Rect { x: back_at.right(), width: name_w.min(cell.right().saturating_sub(back_at.right() + 2)), ..cell };
        let next_at = Rect { x: name_at.right(), width: 2, ..cell };
        put(buf, back_at, "‹ ", style(fg, bg));
        put(buf, name_at, &clip(&shown, usize::from(name_at.width)), style(fg, bg).add_modifier(Modifier::BOLD));
        put(buf, next_at, " ›", style(fg, bg));
        at.push((back_at, back));
        // The kind's name lists them all; › steps on, as for the others.
        if let Some(list) = setting.list() {
            at.push((name_at, list));
            at.push((next_at, next));
        } else {
            at.push((Rect { width: name_at.width + 2, ..name_at }, next));
        }
    }
    // The Y columns: ■ in its series' colour when plotted, □ when it can be, dimmed when not (a click says why).
    if tall && line < area.height {
        put(buf, row(area, line), " Y", style(p.dim, bg));
        line += 1;
    }
    let mut x = area.x + 1;
    let mut chip_row = if tall { line } else { area.height - 1 };
    for (i, column) in columns.iter().enumerate() {
        let ready = sql.ready(&Command::ChartY(i), session).is_ok();
        let plotted = c.plotted().iter().position(|y| *y == i);
        let (mark, mark_fg) = match plotted { Some(n) => ("■", plot.y_color(p, n)), None => ("□", if ready { p.dim } else { off }) };
        let text_w = (column.name.width() as u16).min(area.width.saturating_sub(4));
        let cell = if tall {
            if chip_row >= area.height { break; }
            let cell = Rect { x: area.x + 1, width: area.width - 1, ..row(area, chip_row) };
            chip_row += 1;
            cell
        } else {
            // The last cells of the line are More…'s.
            if x + 2 + text_w + MORE.width() as u16 > area.right() || chip_row >= area.height { cut = true; break; }
            let cell = Rect { x, width: 2 + text_w, ..row(area, chip_row) };
            x = cell.right() + 2;
            cell
        };
        put(buf, cell, mark, style(mark_fg, bg));
        put(buf, Rect { x: cell.x + 2, width: cell.width.saturating_sub(2), ..cell }, &clip(&column.name, usize::from(cell.width.saturating_sub(2))),
            style(if ready { p.fg } else { off }, bg));
        at.push((cell, Command::ChartY(i)));
    }
    if cut && sql.ready(&Command::ChartResult, session).is_ok() {
        let w = (MORE.width() as u16).min(area.width);
        let cell = Rect { x: if tall { area.x } else { area.right() - w }, y: bottom - 1, width: w, height: 1 };
        put(buf, cell, MORE, style(p.accent, bg));
        at.push((cell, Command::ChartResult));
    }
    // A series column's values and their colours.
    if tall && !legend.is_empty() && chip_row + 1 < area.height {
        put(buf, row(area, chip_row), " Series", style(p.dim, bg));
        for (line, (n, name)) in (chip_row + 1..area.height).zip(legend) {
            let cell = Rect { x: area.x + 1, width: area.width - 1, ..row(area, line) };
            put(buf, cell, "■", style(plot.color(p, n), bg));
            at.push((cell, Command::ChooseInk(n)));
            put(buf, Rect { x: cell.x + 2, width: cell.width.saturating_sub(2), ..cell }, &clip(&name, usize::from(cell.width.saturating_sub(2))), style(p.fg, bg));
        }
    }
}

/// Half-block pixels over cells, two to a cell and about square, from the top left.
struct Pixels {
    at: Rect,
    colors: Vec<Option<u32>>,
}

impl Pixels {
    fn new(at: Rect) -> Self { Self { at, colors: vec![None; usize::from(at.width) * usize::from(at.height) * 2] } }

    fn fill(&mut self, x: Range<i32>, y: Range<i32>, color: u32) {
        let (w, h) = (i32::from(self.at.width), i32::from(self.at.height) * 2);
        for y in y.start.max(0)..y.end.min(h) {
            for x in x.start.max(0)..x.end.min(w) { self.colors[(y * w + x) as usize] = Some(color); }
        }
    }

    fn draw(&self, buf: &mut Buffer) {
        let w = usize::from(self.at.width);
        for (line, pair) in self.colors.chunks_exact((w * 2).max(1)).enumerate() {
            let (upper, lower) = pair.split_at(w);
            for (x, colors) in upper.iter().zip(lower).enumerate() {
                let cell = &mut buf[(self.at.x + x as u16, self.at.y + line as u16)];
                match colors {
                    (None, None) => {}
                    (Some(a), Some(b)) if a == b => { cell.set_symbol("█").set_fg(Color::from_u32(*a)); }
                    (Some(a), Some(b)) => { cell.set_symbol("▀").set_fg(Color::from_u32(*a)).set_bg(Color::from_u32(*b)); }
                    (Some(a), None) => { cell.set_symbol("▀").set_fg(Color::from_u32(*a)); }
                    (None, Some(b)) => { cell.set_symbol("▄").set_fg(Color::from_u32(*b)); }
                }
            }
        }
    }
}

fn span((a, b): (f64, f64)) -> f64 { if b > a { b - a } else { 1.0 } }

/// `text` in the middle of `line`, cut to it.
fn centred(buf: &mut Buffer, line: Rect, text: &str, style: Style) {
    let text = clip(text, usize::from(line.width));
    let w = text.width() as u16;
    put(buf, Rect { x: line.x + (line.width - w.min(line.width)) / 2, width: w, ..line }, &text, style);
}

/// The most round ticks of `range` that fit `n` lines, one every other.
fn ticks_in(range: (f64, f64), lines: u16) -> Vec<f64> {
    let fit = usize::from(lines / 2).max(2);
    (1..=5).rev().map(|n| chart::ticks(range, n)).find(|t| t.len() <= fit && t.len() >= 2).unwrap_or_else(|| vec![range.0, range.1])
}

/// The plot in `area`, each shape in its own way. `first` is the first line of one that scrolls, kept within it.
/// Returns where it went, for the pointer; none when there is nothing to point at, which it says.
pub(crate) fn draw_plot(buf: &mut Buffer, area: Rect, plot: &Plot, (hover, marks): (Option<Spot>, &[Marked]), first: &mut Corner, p: &Palette) -> PlotAt {
    let hit = draw_shape(buf, area, plot, (hover, marks), first, p)?;
    if !marks.is_empty() && !matches!(hit, Hit::Table { .. }) { show_marks(buf, area, plot, hit, marks, p); }
    Some(hit)
}

fn draw_shape(buf: &mut Buffer, area: Rect, plot: &Plot, (hover, marks): (Option<Spot>, &[Marked]), first: &mut Corner, p: &Palette) -> PlotAt {
    if let Some(problem) = plot.problem {
        if area.height > 0 { centred(buf, row(area, area.height / 2), problem, style(p.dim, p.bg)); }
        return None;
    }
    if area.height < 4 || area.width < 12 { return None; }
    match &plot.shape {
        Shape::Table(t) => draw_pivot(buf, area, plot, t, (hover, marks), first, p),
        Shape::Axes if plot.kind == Kind::HorizontalBar => draw_lines(buf, area, plot, hover, first, p),
        Shape::Axes => draw_axes(buf, area, plot, hover, p),
        Shape::Slices(s) => draw_slices(buf, area, plot, s, hover, p),
        Shape::Grid(g) => draw_grid(buf, area, plot, g, hover, first, p),
        Shape::Number(n) => { draw_number(buf, area, plot, n, p); None }
    }
}

/// The Y title over round Y ticks with faint rules, the series (braille lines and points, half-block bars and areas, in
/// the theme's series colours), the X labels (every category when they fit) and the X title.
fn draw_axes(buf: &mut Buffer, area: Rect, plot: &Plot, hover: Option<Spot>, p: &Palette) -> PlotAt {
    let y_title = plot.drawn_titles().0;
    let dim = style(p.dim, p.bg);
    let body_h = area.height - 2;
    let ys = ticks_in(plot.y, body_h);
    let labels: Vec<String> = ys.iter().map(|v| plot.y_label(*v)).collect();
    let label_w = labels.iter().map(|l| l.width()).max().unwrap_or(1) as u16;
    let second = plot.second.as_ref().map(|s| (s, ticks_in(s.range, body_h).into_iter().map(|v| (v, chart::short(v))).collect::<Vec<_>>()));
    let second_w = second.as_ref().map_or(0, |(_, ticks)| ticks.iter().map(|(_, l)| l.width()).max().unwrap_or(1) as u16 + 1);
    if area.width < label_w + second_w + 8 { return None; }
    let plot_at = Rect { x: area.x + label_w + 2, y: area.y + 1, width: area.width - label_w - second_w - 3, height: body_h };
    let line_in = |v: f64, range: (f64, f64)| plot_at.y + ((range.1 - v) / span(range) * f64::from(plot_at.height - 1)).round().clamp(0.0, f64::from(plot_at.height - 1)) as u16;
    let line_of = |v: f64| line_in(v, plot.y);
    let col_of = |x: f64| plot_at.x as f64 + (x - plot.x.0) / span(plot.x) * f64::from(plot_at.width);
    // With two axes, each title has the colour of what it measures beside it.
    match &second {
        None => put(buf, row(area, 0), &format!(" {y_title}"), dim),
        Some((s, ticks)) => {
            let half = usize::from(area.width / 2).saturating_sub(3);
            put(buf, row(area, 0), " ■", style(plot.color(p, 0), p.bg));
            put(buf, Rect { x: area.x + 3, width: area.width - 3, ..row(area, 0) }, &clip(y_title, half), dim);
            let title = clip(&s.title, half);
            let x = area.right().saturating_sub(title.width() as u16 + 3);
            put(buf, Rect { x, width: 2, ..row(area, 0) }, "⎯ ", style(plot.color(p, plot.series.len().saturating_sub(1)), p.bg));
            put(buf, Rect { x: x + 2, width: area.right().saturating_sub(x + 2), ..row(area, 0) }, &title, dim);
            for (v, label) in ticks { put(buf, Rect { x: plot_at.right() + 1, y: line_in(*v, s.range), width: label.width() as u16, height: 1 }, label, dim); }
        }
    }
    for (v, label) in ys.iter().zip(&labels) {
        put(buf, Rect { x: area.x + 1 + label_w - label.width() as u16, y: line_of(*v), width: label.width() as u16, height: 1 }, label, dim);
    }
    let unit = match plot.kind {
        Kind::Histogram => span(plot.x) / chart::BINS as f64,
        _ if matches!(plot.axis, Axis::Labels(_)) => 1.0,
        _ => 0.0,
    };
    let halves = f64::from(plot_at.height) * 2.0;
    let half_of = |v: f64| ((plot.y.1 - v) / span(plot.y) * halves).round().clamp(0.0, halves) as i32;
    let left = f64::from(plot_at.x);
    match plot.kind {
        Kind::Bar | Kind::Histogram | Kind::BarLine => {
            // Side by side in the category's band or on each other, with a gap between bands.
            let band = col_of(plot.x.0 + unit) - col_of(plot.x.0);
            let bars = plot.series.iter().filter(|s| !s.line).count();
            let stacked = plot.series.iter().any(|s| !s.from.is_empty());
            let count = if stacked { 1.0 } else { bars.max(1) as f64 };
            let each = ((band * if plot.kind == Kind::Histogram { 0.9 } else { 0.7 }) / count).floor().max(1.0);
            let mut pixels = Pixels::new(plot_at);
            for (i, s) in plot.series.iter().enumerate().filter(|(_, s)| !s.line) {
                for (n, &(x, y)) in s.points.iter().enumerate() {
                    let at = if stacked { 0.0 } else { i as f64 };
                    let start = (col_of(x) - left - each * count / 2.0 + each * at).round();
                    let (a, b) = (half_of(s.from.get(n).copied().unwrap_or(0.0)), half_of(y));
                    pixels.fill(start as i32..(start + each) as i32, a.min(b)..a.max(b), plot.color(p, i));
                }
            }
            pixels.draw(buf);
        }
        Kind::Area => {
            let mut pixels = Pixels::new(plot_at);
            for i in 0..plot.series.len() {
                for run in plot.bands(i) {
                    let columns = run.first().zip(run.last()).map_or(0..0, |(a, b)| (col_of(a.0) - left).floor() as i32..(col_of(b.0) - left).ceil().max((col_of(a.0) - left).floor() + 1.0) as i32);
                    for column in columns {
                        let x = plot.x.0 + (f64::from(column) + 0.5) / f64::from(plot_at.width) * span(plot.x);
                        let after = run.partition_point(|p| p.0 < x).min(run.len() - 1);
                        let (a, b) = (run[after.saturating_sub(1)], run[after]);
                        let part = if b.0 > a.0 { ((x - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) } else { 1.0 };
                        let (from, to) = (half_of(a.1 + (b.1 - a.1) * part), half_of(a.2 + (b.2 - a.2) * part));
                        pixels.fill(column..column + 1, to.min(from)..from.max(to), plot.color(p, i));
                    }
                }
            }
            pixels.draw(buf);
        }
        Kind::Line | Kind::Scatter => {}
        // Drawn by their shape, not here.
        Kind::HorizontalBar | Kind::Pie | Kind::Donut | Kind::Heatmap | Kind::Number | Kind::Pivot => {}
    }
    if matches!(plot.kind, Kind::Line | Kind::Scatter | Kind::BarLine) { draw_strokes(buf, plot_at, plot, p); }
    // The ticks' rules and the pointer's column behind the series: on the cells they left blank.
    let behind = |buf: &mut Buffer, x: u16, y: u16, symbol: &str, fg: u32| {
        let cell = &mut buf[(x, y)];
        if cell.symbol() == " " || cell.symbol() == "\u{2800}" { cell.set_symbol(symbol).set_style(style(fg, p.bg)); }
    };
    let rule = mix(p.bg, p.dim, 0.3);
    for v in &ys {
        for x in plot_at.x..plot_at.right() { behind(buf, x, line_of(*v), "┈", rule); }
    }
    if let Some(Spot::X(x)) = hover {
        let x = (col_of(x).floor() as u16).clamp(plot_at.x, plot_at.right() - 1);
        for y in plot_at.y..plot_at.bottom() { behind(buf, x, y, "│", mix(p.bg, p.dim, 0.6)); }
    }
    x_labels(buf, area, plot, &col_of, plot_at.width, second.is_none().then(|| area.x + 1 + y_title.width() as u16), p);
    Some(Hit::Across(plot_at, plot.x))
}

/// The lines and points in braille, over what is drawn.
fn draw_strokes(buf: &mut Buffer, plot_at: Rect, plot: &Plot, p: &Palette) {
    use ratatui::{symbols::Marker, widgets::{Axis as RAxis, Chart, Dataset, GraphType, Widget}};
    let graph = if plot.kind == Kind::Scatter { GraphType::Scatter } else { GraphType::Line };
    // A line on the second axis, on the first one's scale.
    let scaled: Vec<(usize, Vec<(f64, f64)>)> = plot.second.iter().flat_map(|second| (0..plot.series.len()).filter(|i| plot.series[*i].line)
        .flat_map(move |i| plot.runs(i).map(move |run| (i, run.iter().map(|(x, y)| (*x, plot.y.0 + (y - second.range.0) / span(second.range) * span(plot.y))).collect())))).collect();
    let own = (0..plot.series.len()).filter(|_| plot.second.is_none()).flat_map(|i| plot.runs(i).map(move |run| (i, run)));
    let datasets = own.chain(scaled.iter().map(|(i, run)| (*i, run.as_slice()))).map(|(i, points)| Dataset::default().marker(Marker::Braille).graph_type(graph)
        .style(Style::default().fg(Color::from_u32(plot.color(p, i)))).data(points)).collect();
    let mut over = Buffer::empty(plot_at);
    Chart::new(datasets)
        .x_axis(RAxis::default().bounds([plot.x.0, plot.x.1]))
        .y_axis(RAxis::default().bounds([plot.y.0, plot.y.1]))
        .render(plot_at, &mut over);
    for y in plot_at.y..plot_at.bottom() {
        for x in plot_at.x..plot_at.right() {
            let drawn = &over[(x, y)];
            if matches!(drawn.symbol(), " " | "\u{2800}") { continue; }
            let cell = &mut buf[(x, y)];
            // Over a bar, the bar stays behind the line.
            if cell.symbol() == "█" { cell.set_bg(cell.fg); }
            cell.set_symbol(drawn.symbol()).set_fg(drawn.fg);
        }
    }
}

/// The X labels on the last row, never over each other: every category when they fit, else round values. The X title
/// follows them at the right, or ends the first row from `over` on when they leave it no room.
fn x_labels(buf: &mut Buffer, area: Rect, plot: &Plot, col_of: &dyn Fn(f64) -> f64, width: u16, over: Option<u16>, p: &Palette) {
    let title = plot.drawn_titles().1;
    let dim = style(p.dim, p.bg);
    let labels_at = row(area, area.height - 1);
    let title_w = title.width() as u16;
    let title_x = labels_at.right().saturating_sub(title_w + 1).max(labels_at.x);
    // Round values can do without the last; each category is wanted.
    let room_for_title = !matches!(plot.axis, Axis::Labels(_)) && title_w > 0;
    let mut end = labels_at.x;
    let mut label = |buf: &mut Buffer, center: f64, text: &str, room: usize| {
        let text = clip(text, room.max(1));
        let w = text.width() as u16;
        let x = (center - f64::from(w) / 2.0).round().max(f64::from(labels_at.x)) as u16;
        if x < end || x + w > labels_at.right() || room_for_title && x + w + 1 > title_x { return; }
        put(buf, Rect { x, width: w, ..labels_at }, &text, dim);
        end = x + w + 1;
    };
    match &plot.axis {
        Axis::Labels(names) if plot.kind != Kind::Histogram => {
            let band = col_of(1.0) - col_of(0.0);
            let every = plot.label_every(band);
            for (n, name) in names.iter().enumerate().step_by(every) {
                label(buf, col_of(n as f64), name, (band * every as f64 - 1.0).floor() as usize);
            }
        }
        _ => {
            let widest = [plot.x.0, plot.x.1].iter().map(|v| plot.x_label(*v).width()).max().unwrap_or(4) + 3;
            let n = (usize::from(width) / widest).clamp(1, 10);
            for k in 0..=n {
                let v = plot.x.0 + span(plot.x) * k as f64 / n as f64;
                label(buf, col_of(v), &plot.x_label(v), usize::MAX);
            }
        }
    }
    let line = if title_x >= end { labels_at } else if over.is_some_and(|from| title_x > from) { row(area, 0) } else { return };
    put(buf, Rect { x: title_x, width: title_w.min(labels_at.width), ..line }, title, dim);
}

/// `first` within the lines that `shown` at a time leave to scroll, and how many are above and below, in words.
fn scrolled(first: &mut usize, lines: usize, shown: usize) -> Option<String> {
    *first = (*first).min(lines.saturating_sub(shown));
    (lines > shown).then(|| format!(" ↑{} ↓{} ", *first, lines - shown - *first))
}

/// Horizontal bars: a line or more for each category, its name before its bars, and the values under them.
fn draw_lines(buf: &mut Buffer, area: Rect, plot: &Plot, hover: Option<Spot>, first: &mut Corner, p: &Palette) -> PlotAt {
    let dim = style(p.dim, p.bg);
    let names = plot.lines()?;
    let (value_title, name_title) = plot.drawn_titles();
    let label_w = names.iter().map(|n| n.width()).max().unwrap_or(1).min(usize::from(area.width / 3)).max(1) as u16;
    if area.width < label_w + 8 { return None; }
    put(buf, row(area, 0), &format!(" {name_title}"), dim);
    let at = Rect { x: area.x + label_w + 2, y: area.y + 1, width: area.width - label_w - 3, height: area.height - 2 };
    let stacked = plot.series.iter().any(|s| !s.from.is_empty());
    let bars = if stacked { 1 } else { plot.series.len().max(1) };
    // The least that shows each bar, up to three lines; one half-block of each band stays free where there is room.
    let least = (bars as u16).div_ceil(2);
    let band = (at.height / names.len().max(1) as u16).clamp(least, least.max(3)).min(at.height);
    let shown = usize::from(at.height / band);
    if let Some(more) = scrolled(&mut first.line, names.len(), shown) {
        let w = more.width() as u16;
        put(buf, Rect { x: area.right().saturating_sub(w), width: w, ..row(area, 0) }, &more, dim);
    }
    let column = |v: f64| ((v - plot.y.0) / span(plot.y) * f64::from(at.width)).round() as i32;
    let ticks = chart::ticks(plot.y, usize::from(at.width / 10).clamp(1, 8));
    let thick = ((i32::from(band) * 2 - 1).max(bars as i32) / bars as i32).max(1);
    let mut pixels = Pixels::new(at);
    for (i, s) in plot.series.iter().enumerate() {
        for (n, &(x, y)) in s.points.iter().enumerate() {
            let Some(line) = (x as usize).checked_sub(first.line).filter(|l| *l < shown) else { continue };
            let top = line as i32 * i32::from(band) * 2 + if stacked { 0 } else { i as i32 * thick };
            let (a, b) = (column(s.from.get(n).copied().unwrap_or(0.0)), column(y));
            pixels.fill(a.min(b)..a.max(b), top..top + thick, plot.color(p, i));
        }
    }
    pixels.draw(buf);
    let last = shown.min(names.len() - (first.line).min(names.len()));
    let rule = mix(p.bg, p.dim, 0.3);
    for v in &ticks {
        let x = at.x + (column(*v).clamp(0, i32::from(at.width) - 1)) as u16;
        for y in at.y..at.y + (last as u16 * band).min(at.height) {
            let cell = &mut buf[(x, y)];
            if cell.symbol() == " " { cell.set_symbol("┊").set_style(style(rule, p.bg)); }
        }
    }
    for (line, name) in names.iter().skip(first.line).take(shown).enumerate() {
        let name = clip(name, usize::from(label_w));
        let w = name.width() as u16;
        let on = hover == Some(Spot::X((first.line + line) as f64));
        put(buf, Rect { x: area.x + 1 + label_w - w, y: at.y + line as u16 * band, width: w, height: 1 }, &name, if on { style(p.fg, p.bg).add_modifier(Modifier::BOLD) } else { dim });
    }
    // The values on the last line, then what they are.
    let labels_at = row(area, area.height - 1);
    let title_w = (value_title.width() as u16).min(area.width);
    let title_x = area.right().saturating_sub(title_w + 1).max(area.x);
    put(buf, Rect { x: title_x, width: title_w, ..labels_at }, value_title, dim);
    let mut end = area.x;
    for v in &ticks {
        let label = plot.y_label(*v);
        let w = label.width() as u16;
        let x = (i32::from(at.x) + column(*v) - i32::from(w) / 2).max(i32::from(area.x)) as u16;
        if x < end || x + w + 1 > title_x { continue; }
        put(buf, Rect { x, width: w, ..labels_at }, &label, dim);
        end = x + w + 1;
    }
    Some(Hit::Down { at, first: first.line, band })
}

/// A pie as round as cells allow, with each slice's name. Where both do not fit, one bar in the same parts.
fn draw_slices(buf: &mut Buffer, area: Rect, plot: &Plot, s: &Slices, hover: Option<Spot>, p: &Palette) -> PlotAt {
    let dim = style(p.dim, p.bg);
    let donut = plot.kind == Kind::Donut;
    let over = match hover { Some(Spot::Slice(i)) => s.slices.get(i), _ => None };
    let body = Rect { y: area.y + 1, height: area.height - 1, ..area };
    let lines = s.slices.len() as u16;
    let name_w = s.slices.iter().map(|s| s.name.width()).max().unwrap_or(0) as u16;
    let whole: Vec<String> = s.slices.iter().map(|s| format!("{}  {:>4}", s.value, s.percent)).collect();
    let short: Vec<String> = s.slices.iter().map(|s| format!("{:>4}", s.percent)).collect();
    let widest = |values: &[String]| values.iter().map(|v| v.width()).max().unwrap_or(0) as u16;
    // Each slice's name and numbers stand beside the pie, or its name and percent, or under it; the colours alone would
    // not say what they are.
    let beside = |values: &[String], name_w: u16| {
        let w = name_w + widest(values) + 5;
        (area.width >= w + 16 && body.height >= lines.max(7)).then(|| {
            let pie = Rect { width: area.width - w, ..body };
            (pie, Rect { x: pie.right(), y: body.y + (body.height - lines) / 2, width: w, height: lines })
        })
    };
    let under = || (area.width >= 16 && body.height >= lines + 8).then(|| {
        let pie = Rect { height: body.height - lines, ..body };
        (pie, Rect { y: pie.bottom(), height: lines, ..body })
    });
    let (place, values) = match (beside(&whole, name_w.min(24)), beside(&short, name_w.min(14))) {
        (Some(at), _) => (Some(at), whole),
        (None, Some(at)) => (Some(at), short),
        (None, None) => (under(), if area.width >= name_w.min(24) + widest(&whole) + 5 { whole } else { short }),
    };
    let value_w = widest(&values);
    let small = place.is_none();
    let (pie, list) = place.unwrap_or((Rect { height: 1, ..body }, Rect { y: body.y + 1, height: body.height - 1, ..body }));
    put(buf, row(area, 0), &format!(" {}{}", if plot.bare { String::new() } else { format!("{} by {}", plot.titles.0, plot.titles.1) }, if small && !plot.bare { " · too small for a pie" } else { "" }), dim);
    let hole = if donut { chart::HOLE } else { 0.0 };
    let mut round = None;
    if small {
        let mut pixels = Pixels::new(pie);
        let column = |turn: f64| (turn * f64::from(pie.width)).round() as i32;
        for (i, slice) in s.slices.iter().enumerate() { pixels.fill(column(slice.from)..column(slice.to), 0..2, plot.color(p, i)); }
        pixels.draw(buf);
    } else {
        // In half-blocks, with a column free on each side.
        let r = (f64::from(pie.width - 2) / 2.0).min(f64::from(pie.height));
        let centre = (f64::from(pie.width) / 2.0, f64::from(pie.height));
        let mut pixels = Pixels::new(pie);
        for y in 0..i32::from(pie.height) * 2 {
            for x in 0..i32::from(pie.width) {
                if let Some(i) = s.at((f64::from(x) + 0.5 - centre.0) / r, (f64::from(y) + 0.5 - centre.1) / r, hole) { pixels.fill(x..x + 1, y..y + 1, plot.color(p, i)); }
            }
        }
        pixels.draw(buf);
        round = Some((pie, r, hole));
        if donut {
            // The whole in the middle; while a slice is pointed at, that slice.
            let w = ((r * hole * 2.0) as u16).saturating_sub(2).min(pie.width);
            let line = Rect { x: pie.x + (pie.width - w) / 2, width: w, ..row(pie, pie.height / 2) };
            let (value, name) = over.map_or((s.total.as_str(), "total"), |o| (o.value.as_str(), o.name.as_str()));
            if value.width() <= usize::from(w) { centred(buf, line, value, style(p.fg, p.bg).add_modifier(Modifier::BOLD)); }
            if w >= 6 && r * hole >= 4.0 { centred(buf, Rect { y: line.y + 1, ..line }, name, dim); }
        }
    }
    for (i, slice) in s.slices.iter().enumerate().take(usize::from(list.height)) {
        let line = Rect { x: list.x + 1, width: list.width - 1, ..row(list, i as u16) };
        let on = hover == Some(Spot::Slice(i));
        let text = if on { style(p.fg, p.bg).add_modifier(Modifier::BOLD) } else { style(p.fg, p.bg) };
        put(buf, line, "■", style(plot.color(p, i), p.bg));
        let value_x = line.right().saturating_sub(value_w + 1).max(line.x + 2);
        put(buf, Rect { x: line.x + 2, width: value_x.saturating_sub(line.x + 3), ..line }, &clip(&slice.name, usize::from(value_x.saturating_sub(line.x + 3))), text);
        put(buf, Rect { x: value_x, width: line.right().saturating_sub(value_x), ..line }, &format!("{:>1$}", values[i], usize::from(value_w)), if on { text } else { dim });
    }
    Some(Hit::Slices { round, bar: small.then_some(pie), list })
}

/// A heatmap: a line for each value of the series column, a cell for each X place, two columns wide at least where they
/// fit, with its value once there is room. The shades' ends stand over it.
fn draw_grid(buf: &mut Buffer, area: Rect, plot: &Plot, g: &Grid, hover: Option<Spot>, first: &mut Corner, p: &Palette) -> PlotAt {
    let dim = style(p.dim, p.bg);
    let columns = g.cells.first().map_or(0, Vec::len).max(1);
    let label_w = g.lines.iter().map(|n| n.width()).max().unwrap_or(1).min(usize::from(area.width / 3)).max(1) as u16;
    if area.width < label_w + 8 { return None; }
    let room = area.width - label_w - 3;
    let width = (room / columns.min(usize::from(room)) as u16).clamp(1, 12);
    let columns = columns.min(usize::from(room / width));
    let at = Rect { x: area.x + label_w + 2, y: area.y + 1, width: columns as u16 * width, height: area.height - 2 };
    let band = (at.height / g.lines.len().clamp(1, usize::from(at.height)) as u16).clamp(1, 3);
    let shown = usize::from(at.height / band);
    let more = scrolled(&mut first.line, g.lines.len(), shown).unwrap_or_default();
    // What is shown, then the scale at the right.
    let scale_w = draw_scale(buf, area, plot, g.range, "", p);
    let cut = g.cells.first().map_or(0, Vec::len) - columns;
    let cut = if cut > 0 { format!(" · {cut} more at the right") } else { String::new() };
    put(buf, Rect { width: area.width.saturating_sub(scale_w), ..row(area, 0) }, &clip(&format!(" {}{more}{cut}", plot.drawn_titles().0), usize::from(area.width.saturating_sub(scale_w))), dim);
    for (line, (name, cells)) in g.lines.iter().zip(&g.cells).skip(first.line).take(shown).enumerate() {
        let y = at.y + line as u16 * band;
        let text = clip(name, usize::from(label_w));
        put(buf, Rect { x: area.x + 1 + label_w - text.width() as u16, y, width: text.width() as u16, height: 1 }, &text, dim);
        for (n, cell) in cells.iter().take(columns).enumerate() {
            let Some(cell) = cell else { continue };
            let shade = plot.shade(p, cell.value);
            // A column free between cells wide enough.
            let over = hover == Some(Spot::Cell(n, first.line + line));
            let place = Rect { x: at.x + n as u16 * width, y, width: if width > 2 { width - 1 } else { width }, height: band };
            fill(buf, place, style(chart::ink(p, shade), shade));
            let value = chart::short(cell.value);
            let text = if width >= 6 && value.width() <= usize::from(place.width) { value.as_str() } else if over { "•" } else { "" };
            let look = style(chart::ink(p, shade), shade);
            centred(buf, row(place, band / 2), text, if over { look.add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else { look });
        }
    }
    x_labels(buf, area, plot, &|x| f64::from(at.x) + (x + 0.5) * f64::from(width), at.width, None, p);
    Some(Hit::Cells { at, width, band, first: first.line })
}

/// A pivot table: its headings and the names of its lines stay while its cells scroll.
fn draw_pivot(buf: &mut Buffer, area: Rect, plot: &Plot, t: &Table, (hover, marks): (Option<Spot>, &[Marked]), first: &mut Corner, p: &Palette) -> PlotAt {
    let dim = style(p.dim, p.bg);
    let width = (t.width + 2).min(usize::from(area.width - 6)) as u16;
    let full = (t.names() + 1).min(usize::from(area.width)) as u16;
    let names_w = full.min((area.width * 2 / 5).max(6)).min(area.width - width - 1).max(4);
    let columns = usize::from((area.width - 1 - names_w) / width).clamp(1, t.heads.len().max(1));
    // What the columns leave over goes to names that were cut.
    let names_w = names_w.max(full.min((area.width - 1).saturating_sub(columns as u16 * width)));
    let (x, left) = (area.x + 1, area.x + 1 + names_w);
    let two = t.two_heads() && area.height >= 6;
    let top = area.y + 2 + u16::from(two);
    let fits = usize::from(area.bottom() - top);
    *first = first.kept((t.lines.len(), t.heads.len()), (fits, columns));
    // What the cells are, what is scrolled away, and the shades.
    let mut said: Vec<String> = Vec::new();
    if t.heads.iter().any(|h| h.group.is_some()) && !t.two_heads() && !plot.drawn_titles().0.is_empty() { said.push(plot.drawn_titles().0.to_owned()); }
    said.extend(scrolled(&mut first.line, t.lines.len(), fits).map(|s| s.trim().to_owned()));
    if columns < t.heads.len() { said.push(format!("columns {}–{} of {}", first.column + 1, first.column + columns, t.heads.len())); }
    let scale_w = if t.shaded { draw_scale(buf, area, plot, t.range, if t.percent { "%" } else { "" }, p) } else { 0 };
    put(buf, Rect { width: area.width.saturating_sub(scale_w), ..row(area, 0) }, &clip(&format!(" {}", said.join(" · ")), usize::from(area.width.saturating_sub(scale_w))), dim);
    let shown = first.column..(first.column + columns).min(t.heads.len());
    let at = Rect { x: left, y: top, width: shown.len() as u16 * width, height: fits.min(t.lines.len() - first.line) as u16 };
    let place = |c: usize, y: u16| Rect { x: left + (c - first.column) as u16 * width, y, width, height: 1 };
    let to_right = |buf: &mut Buffer, at: Rect, text: &str, look: Style| {
        let text = clip(text, usize::from(at.width.saturating_sub(1)));
        let w = text.width() as u16;
        put(buf, Rect { x: at.right() - w, width: w, ..at }, &text, look);
    };
    let head = top - 1;
    let under = |look: Style| look.add_modifier(Modifier::UNDERLINED);
    put(buf, Rect { x, y: head, width: at.right() - x, height: 1 }, &" ".repeat(usize::from(at.right() - x)), under(dim));
    put(buf, Rect { x, y: head, width: names_w, height: 1 }, &clip(&t.corner(), usize::from(names_w - 1)), under(dim));
    if two {
        // Each value across stands over its measures.
        let mut c = first.column;
        for same in t.heads[shown.clone()].chunk_by(|a, b| a.group == b.group && a.total == b.total) {
            let over = Rect { width: same.len() as u16 * width, ..place(c, head - 1) };
            centred(buf, Rect { x: over.x + 1, width: over.width - 1, ..over }, same[0].group.as_deref().unwrap_or_default(), style(p.fg, p.bg));
            c += same.len();
        }
    }
    for c in shown.clone() {
        let (group, measure) = t.head(c);
        let sign = match t.order { Some((o, up)) if o == c => if up { " ↑" } else { " ↓" }, _ => "" };
        // With no line for the values across, each stands before its measure.
        let name = match measure { Some(m) if !two => format!("{group} {m}"), Some(m) => m.to_owned(), None => group.to_owned() };
        let name = clip(&name, usize::from(width - 1).saturating_sub(sign.width())) + sign;
        to_right(buf, place(c, head), &name, under(if sign.is_empty() { dim } else { style(p.fg, p.bg) }));
    }
    let pointed = match hover { Some(Spot::Cell(c, l)) => Some((c, l)), _ => None };
    let inner = t.levels.len() - 1;
    for (n, line) in t.lines.iter().enumerate().skip(first.line).take(fits) {
        let y = top + (n - first.line) as u16;
        let sums = line.total || line.open.is_some();
        let bg = mix(p.bg, p.fg, if pointed.is_some_and(|o| o.1 == n) { 0.12 } else if sums { 0.06 } else { 0.0 });
        fill(buf, Rect { x, y, width: at.right() - x, height: 1 }, style(p.fg, bg));
        let indent = (t.indent(line) as u16).min(names_w - 2);
        // On a dashboard its lines stay as they were saved.
        if let Some(open) = line.open.filter(|_| !plot.bare) { put(buf, Rect { x: x + indent.saturating_sub(2), y, width: 1, height: 1 }, if open { "▾" } else { "▸" }, style(p.dim, bg)); }
        let look = style(if line.null { p.dim } else { p.fg }, bg);
        put(buf, Rect { x: x + indent, y, width: names_w - indent, height: 1 }, &clip(&line.name, usize::from(names_w - indent - 1)), if line.total { look.add_modifier(Modifier::BOLD) } else { look });
        for c in shown.clone() {
            let place = place(c, y);
            let mut bg = bg;
            let cell = line.cell(c);
            if t.shaded && line.depth == inner && !line.total && !t.heads[c].total && let Some(cell) = cell { bg = plot.shade(p, cell.at); }
            let marked = marks.iter().any(|m| m.holds(Spot::Cell(c, n)));
            if marked { bg = mix(bg, p.accent, 0.35); }
            // A column of the background between shades.
            let own = Rect { x: place.x + 1, width: place.width - 1, ..place };
            let look = style(if bg == p.bg { p.fg } else { chart::ink(p, bg) }, bg);
            fill(buf, own, look);
            if let Some(cell) = cell {
                let look = if pointed == Some((c, n)) { look.add_modifier(Modifier::BOLD | Modifier::UNDERLINED) } else if line.total { look.add_modifier(Modifier::BOLD) } else { look };
                to_right(buf, own, &t.text(cell), look);
            }
        }
    }
    Some(Hit::Table { at, names: x, head, width, first: *first })
}

/// The shades from the least to the greatest at the right of the first line; the cells they take.
fn draw_scale(buf: &mut Buffer, area: Rect, plot: &Plot, range: (f64, f64), unit: &str, p: &Palette) -> u16 {
    let (lo, hi) = (chart::short(range.0) + unit, chart::short(range.1) + unit);
    let dim = style(p.dim, p.bg);
    let w = (lo.width() + hi.width() + 10) as u16;
    if w >= area.width { return w; }
    let x = area.right() - w;
    put(buf, Rect { x, width: lo.width() as u16, ..row(area, 0) }, &lo, dim);
    for n in 0..8 {
        let shade = plot.shade(p, range.0 + (range.1 - range.0) * f64::from(n) / 7.0);
        buf[(x + lo.width() as u16 + 1 + n, area.y)].set_symbol(" ").set_bg(Color::from_u32(shade));
    }
    put(buf, Rect { x: x + lo.width() as u16 + 10, width: hi.width() as u16, ..row(area, 0) }, &hi, dim);
    w
}

/// The digits of a large number, five half-blocks high and three wide, a bit for each from the left.
fn glyph(c: char) -> Option<[u8; 5]> {
    Some(match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 7, 1, 7],
        '4' => [5, 5, 7, 1, 1],
        '5' => [7, 4, 7, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '7' => [7, 1, 1, 1, 1],
        '8' => [7, 5, 7, 5, 7],
        '9' => [7, 5, 7, 1, 7],
        '-' => [0, 0, 7, 0, 0],
        '.' => [0, 0, 0, 0, 2],
        _ => return None,
    })
}

/// One value in large digits where there is room, with its period over it and its change under it.
fn draw_number(buf: &mut Buffer, area: Rect, plot: &Plot, n: &Number, p: &Palette) {
    let dim = style(p.dim, p.bg);
    put(buf, row(area, 0), &format!(" {}", plot.drawn_titles().0), dim);
    let digits: Option<Vec<[u8; 5]>> = n.value.chars().map(glyph).collect();
    let count = n.value.chars().count() as u16;
    let extra = u16::from(n.label.is_some()) + u16::from(n.change.is_some());
    // As large as fits, in whole steps: three lines of cells at the least.
    let scale = (area.width.saturating_sub(2) / (count * 4).max(1)).min((area.height.saturating_sub(extra + 3)) * 2 / 5).min(3);
    let digits = digits.filter(|_| scale > 0);
    let height = if digits.is_some() { (scale * 5).div_ceil(2) } else { 1 };
    let mut y = area.y + 1 + (area.height - 1).saturating_sub(height + extra + u16::from(extra > 0)) / 2;
    let line = |y: u16| Rect { y, height: 1, ..area };
    if let Some(label) = &n.label { centred(buf, line(y), label, dim); y += 1; }
    match digits {
        None => centred(buf, line(y), &n.value, style(p.fg, p.bg).add_modifier(Modifier::BOLD)),
        Some(digits) => {
            let w = count * 4 * scale - scale;
            let mut pixels = Pixels::new(Rect { x: area.x + (area.width - w) / 2, y, width: w, height });
            let s = i32::from(scale);
            for (i, digit) in digits.iter().enumerate() {
                for (r, bits) in digit.iter().enumerate() {
                    for c in (0..3).filter(|c| bits & (4 >> c) != 0) {
                        let (x, y) = ((i as i32 * 4 + c) * s, r as i32 * s);
                        pixels.fill(x..x + s, y..y + s, p.fg);
                    }
                }
            }
            pixels.draw(buf);
        }
    }
    y += height + 1;
    if let Some(change) = &n.change && y < area.bottom() { centred(buf, line(y), change, style(p.fg, p.bg)); }
}

/// The values under the pointer, for the summary line: the place, then each series' value.
pub(crate) fn readout(plot: &Plot, hover: Option<Spot>) -> Option<String> {
    let h = plot.hover(hover?)?;
    let values: Vec<String> = h.values.iter().map(|(i, v)| format!("{} {v}", plot.name(*i)).trim_start().to_owned()).collect();
    Some(format!("{} · {}", h.label, values.join(" · ")))
}

/// What the last drawn plot has under a cell of the screen, snapped to its category or nearest point.
pub(crate) fn hovered(plot: &Plot, at: PlotAt, column: u16, line: u16) -> Option<Spot> { plot.hover(under(plot, at?, column, line)?).map(|h| h.at) }

/// The place at a cell of a plot drawn at `at`, whether or not anything is drawn there.
fn under(plot: &Plot, at: Hit, column: u16, line: u16) -> Option<Spot> {
    let inside = |r: Rect| column >= r.x && column < r.right() && line >= r.y && line < r.bottom();
    Some(match at {
        Hit::Across(r, x) if inside(r) => Spot::X(x.0 + (f64::from(column - r.x) + 0.5) / f64::from(r.width) * (x.1 - x.0)),
        Hit::Down { at, first, band } if line >= at.y && line < at.bottom() && column < at.right() => {
            let n = first + usize::from((line - at.y) / band);
            if n >= plot.lines()?.len() { return None; }
            Spot::X(n as f64)
        }
        Hit::Cells { at, width, band, first } if inside(at) => Spot::Cell(usize::from((column - at.x) / width), first + usize::from((line - at.y) / band)),
        Hit::Table { at, width, first, .. } if inside(at) => Spot::Cell(first.column + usize::from((column - at.x) / width), first.line + usize::from(line - at.y)),
        Hit::Slices { list, .. } if inside(list) => Spot::Slice(usize::from(line - list.y)),
        Hit::Slices { round: Some((r, radius, hole)), .. } if inside(r) => {
            let Shape::Slices(s) = &plot.shape else { return None };
            let (x, y) = (f64::from(column - r.x) + 0.5 - f64::from(r.width) / 2.0, f64::from(line - r.y) * 2.0 + 1.0 - f64::from(r.height));
            Spot::Slice(s.at(x / radius, y / radius, hole)?)
        }
        Hit::Slices { bar: Some(r), .. } if inside(r) => {
            let Shape::Slices(s) = &plot.shape else { return None };
            Spot::Slice(s.slices.iter().position(|s| (f64::from(column - r.x) + 0.5) / f64::from(r.width) < s.to)?)
        }
        _ => return None,
    })
}

/// How many lines and columns of a chart that scrolls are shown.
pub(crate) fn shown(at: PlotAt) -> Option<(usize, usize)> {
    match at? {
        Hit::Down { at, band, .. } | Hit::Cells { at, band, .. } => Some((usize::from(at.height / band.max(1)).max(1), 1)),
        Hit::Table { at, width, .. } => Some((usize::from(at.height.max(1)), usize::from(at.width / width.max(1)).max(1))),
        Hit::Across(..) | Hit::Slices { .. } => None,
    }
}

/// What of a pivot table beside its cells is at a cell of the screen.
pub(crate) fn part(plot: &Plot, at: PlotAt, column: u16, line: u16) -> Option<(&Table, Part)> {
    let (Shape::Table(t), Hit::Table { at, names, head, width, first }) = (&plot.shape, at?) else { return None };
    if line == head && column >= at.x && column < at.right() { return Some((t, Part::Head(first.column + usize::from((column - at.x) / width)))); }
    if column < names || column >= at.x || line < at.y || line >= at.bottom() { return None; }
    let n = first.line + usize::from(line - at.y);
    let one = t.lines.get(n)?;
    Some((t, if one.open.is_some() && usize::from(column - names) < t.indent(one) { Part::Fold(n) } else { Part::Name(n) }))
}

/// Fades what `marks` leave out of the plot drawn at `hit` in `area`, and shades the marked parts of an X axis.
fn show_marks(buf: &mut Buffer, area: Rect, plot: &Plot, hit: Hit, marks: &[Marked], p: &Palette) {
    // The columns each marks on an X axis, none for a mark that is of a series alone.
    let columns: Vec<Option<Range<u16>>> = marks.iter().map(|mark| match hit {
        Hit::Across(r, x) => plot.mark_span(mark).map(|(a, b)| {
            let column = |v: f64| (f64::from(r.x) + (v - x.0) / span(x) * f64::from(r.width)).clamp(f64::from(r.x), f64::from(r.right() - 1));
            let from = column(a).floor() as u16;
            from..(column(b).ceil() as u16).max(from + 1)
        }),
        _ => None,
    }).collect();
    let others: Vec<u32> = if marks.iter().all(|m| m.series.is_some()) { (0..plot.series.len()).filter(|i| !marks.iter().any(|m| m.series == Some(*i))).map(|i| plot.color(p, i)).collect() } else { Vec::new() };
    let shade = mix(p.bg, p.accent, 0.18);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            let Some(spot) = under(plot, hit, x, y) else { continue };
            let within = marks.iter().zip(&columns).any(|(m, c)| c.as_ref().map_or_else(|| m.holds(spot), |c| c.contains(&x)));
            let cell = &mut buf[(x, y)];
            let faded = |c: Color| match c {
                Color::Rgb(r, g, b) => {
                    let c = u32::from_be_bytes([0, r, g, b]);
                    if within && !others.contains(&c) { Color::from_u32(c) } else { Color::from_u32(mix(c, p.bg, 0.7)) }
                }
                other => other,
            };
            cell.fg = faded(cell.fg);
            cell.bg = if within && columns.iter().any(Option::is_some) && cell.bg == Color::from_u32(p.bg) { Color::from_u32(shade) } else { faded(cell.bg) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sql_core::{chart::{Chart, Stack}, dates::Period, result::{Column, Rows, Value}};

    /// Two months of sales in three cities with a long name, some days without any.
    fn sales() -> Rows {
        let columns = ["day", "city", "total", "rate", "hour"].map(|name| Column { name: name.into(), declared: None }).to_vec();
        let mut rows = Rows::new(columns);
        let cities = ["Oslo", "Kyoto", "San Cristóbal de La Laguna", "東京都", "Lima", "Rome", "Paris", "Bern", "Cairo"];
        rows.add((0..90i64).filter(|i| i % 11 != 3).map(|i| vec![
            Value::Text(format!("2026-{:02}-{:02}", 1 + i / 30, 1 + i % 28)), Value::Text(cities[(i * i % 9) as usize].into()),
            Value::Integer(20 + (i * 37) % 90), Value::Real((i % 13) as f64 / 13.0), Value::Integer(i % 8),
        ]).collect(), false);
        rows
    }

    fn every_kind() -> Vec<(&'static str, Chart)> {
        let of = |kind| Chart { kind, x: 1, ys: vec![2], ..Chart::default() };
        vec![
            ("bars", of(Kind::Bar)),
            ("stacked", Chart { x: 0, series: Some(1), stack: Stack::Stacked, by: Some(Period::Month), ..of(Kind::Bar) }),
            ("percent", Chart { x: 0, series: Some(1), stack: Stack::Percent, by: Some(Period::Week), ..of(Kind::Bar) }),
            ("horizontal", of(Kind::HorizontalBar)),
            ("horizontal series", Chart { series: Some(4), ..of(Kind::HorizontalBar) }),
            ("line", Chart { x: 0, ..of(Kind::Line) }),
            ("area", Chart { x: 0, series: Some(1), by: Some(Period::Week), ..of(Kind::Area) }),
            ("bar and line", Chart { ys: vec![2, 3], ..of(Kind::BarLine) }),
            ("pie", of(Kind::Pie)),
            ("donut", of(Kind::Donut)),
            ("heatmap", Chart { x: 4, series: Some(1), ..of(Kind::Heatmap) }),
            ("number", of(Kind::Number)),
            ("monthly number", Chart { x: 0, by: Some(Period::Month), ..of(Kind::Number) }),
            ("scatter", Chart { x: 4, ..of(Kind::Scatter) }),
            ("histogram", of(Kind::Histogram)),
        ]
    }

    fn drawn(plot: &Plot, w: u16, h: u16, hover: Option<Spot>, first: &mut Corner) -> (Vec<String>, PlotAt) {
        let area = Rect::new(0, 0, w, h);
        let mut buf = Buffer::empty(area);
        let at = draw_plot(&mut buf, area, plot, (hover, &[]), first, &lenz_content::theme::DARCULA);
        ((0..h).map(|y| (0..w).map(|x| buf[(x, y)].symbol()).collect::<String>()).collect(), at)
    }

    #[test]
    fn every_kind_draws_at_every_size_and_what_it_draws_can_be_pointed_at() {
        let rows = sales();
        let order: Vec<usize> = (0..rows.len()).collect();
        for (name, chart) in every_kind() {
            let plot = chart.plot(&rows, &order);
            assert_eq!(plot.problem, None, "{name}");
            for (w, h) in [(120, 40), (76, 18), (34, 11), (20, 8), (12, 4), (11, 9), (3, 2), (1, 1), (0, 0)] {
                let mut first = Corner { line: usize::MAX, column: usize::MAX };
                let (screen, at) = drawn(&plot, w, h, None, &mut first);
                if w >= 34 { assert!(screen.iter().any(|l| l.contains("sum of total")) || chart.kind == Kind::Scatter || chart.kind == Kind::Histogram, "{name} {w}x{h}: {screen:#?}"); }
                let spots: Vec<Spot> = (0..w * h).filter_map(|n| hovered(&plot, at, n % w, n / w)).collect();
                if w >= 34 { assert_eq!(spots.is_empty(), chart.kind == Kind::Number, "{name} {w}x{h}"); }
                for spot in [spots.first(), spots.last()].into_iter().flatten() {
                    assert!(readout(&plot, Some(*spot)).is_some(), "{name}: {spot:?}");
                    assert_eq!(drawn(&plot, w, h, Some(*spot), &mut first).1, at, "{name}: pointing moves nothing");
                }
            }
        }
    }

    #[test]
    fn a_pie_names_its_slices_and_becomes_a_bar_where_it_does_not_fit() {
        let rows = sales();
        let order: Vec<usize> = (0..rows.len()).collect();
        let of = |kind| Chart { kind, x: 1, ys: vec![2], ..Chart::default() }.plot(&rows, &order);
        let (pie, donut) = (of(Kind::Pie), of(Kind::Donut));
        let Shape::Slices(s) = &donut.shape else { panic!("slices") };
        for (w, h, whole) in [(76, 18, true), (34, 11, false), (24, 20, true), (44, 6, true), (18, 6, false)] {
            let (screen, at) = drawn(&pie, w, h, None, &mut Corner::default());
            for slice in &s.slices {
                assert!(screen.iter().any(|l| l.contains(&slice.name) && l.contains(&slice.percent) && (!whole || l.contains(&slice.value))), "{w}x{h} {slice:?}: {screen:#?}");
            }
            if w != 18 { assert_eq!(screen[0].contains("too small"), h == 6, "{screen:#?}"); }
            // The list names what the pointer is over; so does the pie, whose first slice starts at the top.
            let Some(Hit::Slices { round, list, .. }) = at else { panic!("{at:?}") };
            assert_eq!(hovered(&pie, at, list.x + 1, list.y + 1), Some(Spot::Slice(1)));
            if let Some((r, ..)) = round { assert_eq!(hovered(&pie, at, r.x + r.width / 2 + 1, r.y + r.height / 2 - 3), Some(Spot::Slice(0))); }
        }
        // A donut's middle has the whole, or the slice pointed at.
        let middle = |hover| drawn(&donut, 76, 18, hover, &mut Corner::default()).0[9].chars().take(50).collect::<String>();
        assert!(middle(None).contains(&s.total), "{}", middle(None));
        assert!(middle(Some(Spot::Slice(1))).contains(&s.slices[1].value));
    }

    #[test]
    fn a_chart_read_down_scrolls_to_its_last_line() {
        let mut rows = Rows::new(["k", "v"].map(|name| Column { name: name.into(), declared: None }).to_vec());
        rows.add((0..40).map(|i| vec![Value::Text(format!("name {i:02}")), Value::Integer(i + 1)]).collect(), false);
        let plot = Chart { kind: Kind::HorizontalBar, x: 0, ys: vec![1], ..Chart::default() }.plot(&rows, &(0..40).collect::<Vec<_>>());
        let mut first = Corner::default();
        let (screen, at) = drawn(&plot, 50, 12, None, &mut first);
        assert!(screen[1].contains("name 00") && screen[0].contains("↑0 ↓30"), "{screen:#?}");
        assert_eq!(hovered(&plot, at, 20, 3), Some(Spot::X(2.0)));
        first.line = sql_core::chart::scroll(first.line, 40, sql_core::GridMove::Last).unwrap();
        let (screen, at) = drawn(&plot, 50, 12, None, &mut first);
        assert_eq!(first.line, 30, "kept where lines are left");
        assert!(screen[10].contains("name 39") && screen[0].contains("↑30 ↓0"), "{screen:#?}");
        assert_eq!(hovered(&plot, at, 20, 3), Some(Spot::X(32.0)));
        drawn(&plot, 50, 50, None, &mut first);
        assert_eq!(first.line, 0, "a taller window shows them all");
    }
}
