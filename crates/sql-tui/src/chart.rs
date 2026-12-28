//! The results pane's chart view in cells: the heading's Table | Chart toggle and Export, the chart (braille
//! lines and points, half-block bars) on round ticks with every label that fits, and its side bar of clickable rows
//! that change it, each change drawn at once. The settings and their availability are the core's.
use lenz_content::theme::{Palette, mix};
use ratatui::{buffer::Buffer, layout::Rect, style::{Color, Modifier, Style}};
use sql_core::{
    Command, Sql, Statement,
    chart::{self, Axis, Kind, Plot},
};
use lenz_terminal_ui::frame;
use unicode_width::UnicodeWidthStr;

use super::{clip, fill, put, row, style};

/// Where the last draw put the plot's cells and the X range drawn across them, for the pointer.
pub(crate) type PlotAt = Option<(Rect, (f64, f64))>;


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
pub(crate) fn draw(sql: &Sql, session: &code_core::session::Session, s: &Statement, plot: &Plot, hover: Option<f64>, buf: &mut Buffer, area: Rect,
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
    draw_plot(buf, chart_area, plot, hover, p)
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
    let below = 1 + columns.len() + if c.series.is_some() { 1 + plot.series.len() } else { 0 };
    let bottom = area.bottom();
    let mut cut = tall && settings.len() + below > usize::from(area.height);
    let area = if cut { Rect { height: area.height - 1, ..area } } else { area };
    let fit = if cut { usize::from(area.height).saturating_sub(below).clamp(3, settings.len().max(3)) } else { settings.len() };
    let pickers = settings.into_iter().take(fit).map(|setting| {
        let picker = c.picker(setting, columns, plot);
        let ready = sql.ready(&picker.next, session).is_ok();
        (picker, ready)
    });
    // Wide: a row each, the names in a column. Narrow: over the lines above the Y columns', each as long as it needs.
    let mut line = 0;
    let mut x = area.x;
    for (chart::Picker { label, shown, back, next }, ready) in pickers {
        let label = format!(" {label}");
        let fg = if ready { p.fg } else { off };
        let (cell, name_w) = if tall {
            if line >= area.height { break; }
            let cell = row(area, line);
            line += 1;
            (cell, area.width.saturating_sub(12))
        } else {
            let name_w = (shown.width() as u16).min(14);
            let w = label.width() as u16 + 6 + name_w;
            if x > area.x && x + w > area.right() && line + 2 < area.height { (x, line) = (area.x, line + 1); }
            let cell = Rect { x, width: w.min(area.right().saturating_sub(x)), ..row(area, line) };
            x = cell.right() + 1;
            (cell, name_w)
        };
        if cell.width < 10 { cut = true; continue; }
        let label_w = if tall { 8 } else { label.width() as u16 + 1 };
        put(buf, cell, &label, style(p.dim, bg));
        let back_at = Rect { x: cell.x + label_w, width: 2, ..cell };
        let name_at = Rect { x: back_at.right(), width: name_w.min(cell.right().saturating_sub(back_at.right() + 2)), ..cell };
        let next_at = Rect { x: name_at.right(), width: 2, ..cell };
        put(buf, back_at, "‹ ", style(fg, bg));
        put(buf, name_at, &clip(&shown, usize::from(name_at.width)), style(fg, bg).add_modifier(Modifier::BOLD));
        put(buf, next_at, " ›", style(fg, bg));
        at.push((back_at, back));
        at.push((Rect { width: name_at.width + 2, ..name_at }, next));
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
        let plotted = c.ys.iter().position(|y| *y == i);
        let (mark, mark_fg) = match plotted { Some(n) => ("■", chart::color(p, n)), None => ("□", if ready { p.dim } else { off }) };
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
    if tall && c.series.is_some() && chip_row + 1 < area.height {
        put(buf, row(area, chip_row), " Series", style(p.dim, bg));
        for (n, series) in plot.series.iter().enumerate() {
            let line = chip_row + 1 + n as u16;
            if line >= area.height { break; }
            let cell = Rect { x: area.x + 1, width: area.width - 1, ..row(area, line) };
            put(buf, cell, "■", style(plot.color(p, n), bg));
            put(buf, Rect { x: cell.x + 2, width: cell.width.saturating_sub(2), ..cell }, &clip(&series.name, usize::from(cell.width.saturating_sub(2))), style(p.fg, bg));
        }
    }
}

/// The plot in `area`: the Y title over round Y ticks with faint rules, the series (braille lines and points or
/// half-block bars, in the theme's series colours), the X labels (every category when they fit) and the X title.
/// Returns where the plot went, for the pointer; none when there is nothing to draw, which it says.
pub(crate) fn draw_plot(buf: &mut Buffer, area: Rect, plot: &Plot, hover: Option<f64>, p: &Palette) -> PlotAt {
    use ratatui::{symbols::Marker, widgets::{Axis as RAxis, Chart, Dataset, GraphType, Widget}};
    let (y_title, x_title) = &plot.titles;
    let dim = style(p.dim, p.bg);
    if let Some(problem) = plot.problem {
        if area.height > 0 {
            let w = (problem.width() as u16).min(area.width);
            put(buf, Rect { x: area.x + (area.width - w) / 2, width: w, ..row(area, area.height / 2) }, problem, dim);
        }
        return None;
    }
    if area.height < 4 || area.width < 12 { return None; }
    put(buf, row(area, 0), &format!(" {y_title}"), dim);
    let body_h = area.height - 2;
    // The most round ticks that fit one every other row.
    let fit = usize::from(body_h / 2).max(2);
    let ys = (1..=5).rev().map(|n| chart::ticks(plot.y, n)).find(|t| t.len() <= fit && t.len() >= 2).unwrap_or_else(|| vec![plot.y.0, plot.y.1]);
    let labels: Vec<String> = ys.iter().map(|v| plot.y_label(*v)).collect();
    let label_w = labels.iter().map(|l| l.width()).max().unwrap_or(1) as u16;
    if area.width < label_w + 8 { return None; }
    let plot_at = Rect { x: area.x + label_w + 2, y: area.y + 1, width: area.width - label_w - 3, height: body_h };
    let span = |(a, b): (f64, f64)| if b > a { b - a } else { 1.0 };
    let line_of = |v: f64| plot_at.y + ((plot.y.1 - v) / span(plot.y) * f64::from(plot_at.height - 1)).round().clamp(0.0, f64::from(plot_at.height - 1)) as u16;
    let col_of = |x: f64| plot_at.x as f64 + (x - plot.x.0) / span(plot.x) * f64::from(plot_at.width);
    for (v, label) in ys.iter().zip(&labels) {
        put(buf, Rect { x: area.x + 1 + label_w - label.width() as u16, y: line_of(*v), width: label.width() as u16, height: 1 }, label, dim);
    }
    let unit = match plot.kind {
        Kind::Histogram => span(plot.x) / chart::BINS as f64,
        _ if matches!(plot.axis, Axis::Labels(_)) => 1.0,
        _ => 0.0,
    };
    match plot.kind {
        Kind::Bar | Kind::Histogram => {
            // Half-block bars, each series side by side in its category's band, with a gap between bands.
            let band = col_of(plot.x.0 + unit) - col_of(plot.x.0);
            let count = plot.series.len().max(1) as f64;
            let each = ((band * if plot.kind == Kind::Histogram { 0.9 } else { 0.7 }) / count).floor().max(1.0);
            let halves = f64::from(plot_at.height) * 2.0;
            let half_of = |v: f64| ((v - plot.y.0) / span(plot.y) * halves).round().clamp(0.0, halves) as i32;
            let base = half_of(0.0_f64.clamp(plot.y.0, plot.y.1));
            for (i, s) in plot.series.iter().enumerate() {
                let fg = Color::from_u32(plot.color(p, i));
                for &(x, y) in &s.points {
                    let start = (col_of(x) - each * count / 2.0 + each * i as f64).round();
                    let (lo, hi) = (base.min(half_of(y)), base.max(half_of(y)));
                    for cx in start as i64..(start + each) as i64 {
                        let Ok(cx) = u16::try_from(cx) else { continue };
                        if cx < plot_at.x || cx >= plot_at.right() { continue; }
                        for cell in 0..plot_at.height {
                            let (lower, upper) = (i32::from(cell) * 2, i32::from(cell) * 2 + 1);
                            let symbol = match (lower >= lo && lower < hi, upper >= lo && upper < hi) {
                                (true, true) => "█",
                                (true, false) => "▄",
                                (false, true) => "▀",
                                (false, false) => continue,
                            };
                            buf[(cx, plot_at.bottom() - 1 - cell)].set_symbol(symbol).set_fg(fg);
                        }
                    }
                }
            }
        }
        Kind::Line | Kind::Scatter => {
            let graph = if plot.kind == Kind::Line { GraphType::Line } else { GraphType::Scatter };
            let datasets = (0..plot.series.len()).flat_map(|i| plot.runs(i).map(move |points| Dataset::default().marker(Marker::Braille).graph_type(graph)
                .style(Style::default().fg(Color::from_u32(plot.color(p, i)))).data(points))).collect();
            // The chart's canvas paints its background: the theme's, not the terminal's.
            Chart::new(datasets)
                .style(style(p.fg, p.bg))
                .x_axis(RAxis::default().bounds([plot.x.0, plot.x.1]))
                .y_axis(RAxis::default().bounds([plot.y.0, plot.y.1]))
                .render(plot_at, buf);
        }
    }
    // The ticks' rules and the pointer's column behind the series: on the cells they left blank.
    let behind = |buf: &mut Buffer, x: u16, y: u16, symbol: &str, fg: u32| {
        let cell = &mut buf[(x, y)];
        if cell.symbol() == " " || cell.symbol() == "\u{2800}" { cell.set_symbol(symbol).set_style(style(fg, p.bg)); }
    };
    let rule = mix(p.bg, p.dim, 0.3);
    for v in &ys {
        for x in plot_at.x..plot_at.right() { behind(buf, x, line_of(*v), "┈", rule); }
    }
    if let Some(h) = hover.and_then(|x| plot.hover(x)) {
        let x = (col_of(h.x).floor() as u16).clamp(plot_at.x, plot_at.right() - 1);
        for y in plot_at.y..plot_at.bottom() { behind(buf, x, y, "│", mix(p.bg, p.dim, 0.6)); }
    }
    // X labels on the last row, never over each other or the X title.
    let labels_at = row(area, area.height - 1);
    let title_w = x_title.width() as u16;
    let title_x = labels_at.right().saturating_sub(title_w + 1);
    put(buf, Rect { x: title_x, width: title_w, ..labels_at }, x_title, dim);
    let mut end = labels_at.x;
    let mut label = |buf: &mut Buffer, center: f64, text: &str, room: usize| {
        let text = clip(text, room.max(1));
        let w = text.width() as u16;
        let x = (center - f64::from(w) / 2.0).round().max(f64::from(labels_at.x)) as u16;
        if x < end || x + w + 1 > title_x { return; }
        put(buf, Rect { x, width: w, ..labels_at }, &text, dim);
        end = x + w + 1;
    };
    match &plot.axis {
        Axis::Labels(names) if plot.kind != Kind::Histogram => {
            let band = col_of(1.0) - col_of(0.0);
            let every = if band >= 4.0 { 1 } else { (6.0 / band.max(0.1)).ceil() as usize };
            for (n, name) in names.iter().enumerate().step_by(every.max(1)) {
                label(buf, col_of(n as f64), name, (band * every as f64 - 1.0).floor() as usize);
            }
        }
        _ => {
            let widest = [plot.x.0, plot.x.1].iter().map(|v| plot.x_label(*v).width()).max().unwrap_or(4) + 3;
            let n = (usize::from(plot_at.width) / widest).clamp(1, 10);
            for k in 0..=n {
                let v = plot.x.0 + span(plot.x) * k as f64 / n as f64;
                label(buf, col_of(v), &plot.x_label(v), usize::MAX);
            }
        }
    }
    Some((plot_at, plot.x))
}

/// The values under the pointer, for the summary line: the X label, then each series' value.
pub(crate) fn readout(plot: &Plot, hover: Option<f64>) -> Option<String> {
    let h = plot.hover(hover?)?;
    let values: Vec<String> = h.values.iter().map(|(i, v)| format!("{} {v}", plot.series[*i].name)).collect();
    Some(format!("{} · {}", h.label, values.join(" · ")))
}

/// The X value under column `column` of the last drawn plot, snapped to its category or nearest point.
pub(crate) fn hovered(plot: &Plot, at: PlotAt, column: u16, line: u16) -> Option<f64> {
    let (r, (a, b)) = at?;
    if column < r.x || column >= r.right() || line < r.y || line >= r.bottom() { return None; }
    let x = a + (f64::from(column - r.x) + 0.5) / f64::from(r.width) * (b - a);
    plot.hover(x).map(|h| h.x)
}
