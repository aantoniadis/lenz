//! The results pane's chart view: the Table | Chart toggle and the Export button in the pane's toolbar, the chart painted
//! from the core's plot, and the side bar beside it that changes the chart (its kind, X, series and Y columns), each
//! change drawn at once. The settings and their availability are the core's; this module presents them.
use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{AnyElement, Bounds, Context, Corners, Div, MouseMoveEvent, SharedString, Stateful, div, point, prelude::*, px, size};
use lenz_content::theme::{Palette, mix};
use lenz_gpui::color;
use sql_core::{
    Command, Statement,
    chart::{self, Kind, Plot},
};

use crate::SqlWindow;

/// Codicons of the embedded Lenz Icons ([`lenz_gpui::icon_font`]): the toggle's, the Export button's and the kinds';
/// the histogram is Lenz Icons' own.
pub(crate) const TABLE: char = '\u{ebb7}';
pub(crate) const CHART: char = '\u{eb03}';
pub(crate) use crate::glyphs::EXPORT as SAVE;
pub(crate) const KINDS: [(Kind, char); 4] = [(Kind::Bar, '\u{eb03}'), (Kind::Line, '\u{ebe2}'), (Kind::Scatter, '\u{ebe3}'), (Kind::Histogram, '\u{e000}')];

/// Where the last paint put the plot, so the pointer's X maps to a value: the plot's left and right ends in pixels
/// and the X range drawn between them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Frame {
    left: f32,
    right: f32,
    x: (f64, f64),
}

pub(crate) type Shared = Rc<Cell<Option<Frame>>>;

impl SqlWindow {
    /// The font codicons are drawn in: the embedded Lenz Icons, registered once. Always one, so the toggle's, the
    /// buttons' and the panel's icons always draw, whatever fonts are installed.
    pub(crate) fn glyphs(&mut self, cx: &mut gpui::App) -> Option<gpui::Font> {
        Some(lenz_gpui::icon_font(cx))
    }

    /// The toolbar's Table | Chart toggle, Filter and Export buttons for the shown result, or nothing without columns.
    /// A `compact` toolbar shows their icons alone.
    pub(crate) fn view_controls(&self, s: &Statement, glyphs: Option<gpui::Font>, palette: &Palette, compact: bool, cx: &mut Context<Self>) -> Option<Div> {
        if s.rows.columns().is_empty() { return None; }
        let font_size = self.font_size;
        let charted = s.plot.is_some();
        let session = self.session(cx);
        let segment = |id: &'static str, glyph: char, label: &'static str, on: bool, command: Command, ready: bool, cx: &mut Context<Self>| {
            let hover = mix(palette.header_bg, palette.selected_bg, 0.55);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px(px(if compact { 5.0 } else { 8.0 }))
                .py(px(1.0))
                .whitespace_nowrap()
                .when(on, |d| d.bg(color(palette.selected_bg)).text_color(color(palette.fg)).font_weight(gpui::FontWeight::SEMIBOLD))
                .when(!on && ready, |d| d.text_color(color(palette.dim)).cursor_pointer().hover(move |d| d.bg(color(hover)).text_color(color(palette.fg))))
                .when(!ready && !on, |d| d.text_color(color(mix(palette.dim, palette.header_bg, 0.45))))
                .when_some(glyphs.clone(), |d, font| d.child(div().font(font).text_size(px(font_size * 1.1))
                    .text_color(color(if on { palette.accent } else if ready { palette.dim } else { mix(palette.dim, palette.header_bg, 0.45) })).child(glyph.to_string())))
                .when(!compact || glyphs.is_none(), |d| d.child(label))
                .tooltip(crate::tip_view(label.to_owned(), palette))
                .when(!on, |d| d.on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx))))
        };
        let chart_ready = self.sql.ready(&Command::ShowChart, session).is_ok();
        let toggle = div()
            .flex()
            .flex_row()
            .flex_none()
            .rounded_md()
            .overflow_hidden()
            .border_1()
            .border_color(color(palette.border))
            .shadow_sm()
            .bg(color(mix(palette.status_bg, palette.bg, 0.35)))
            .child(segment("view-table", TABLE, "Table", !charted, Command::ShowTable, true, cx))
            .child(div().w(px(1.0)).bg(color(palette.border)))
            .child(segment("view-chart", CHART, "Chart", charted, Command::ShowChart, chart_ready, cx));
        let filter = self.tool("filter", crate::glyphs::FILTER, palette.dim, Command::EditFilter, compact, palette, &glyphs, cx);
        let export = self.tool("export", SAVE, palette.accent, Command::ExportResult, compact, palette, &glyphs, cx);
        Some(div().flex().flex_row().flex_none().items_center().gap_1().child(toggle).child(filter).child(export))
    }

    /// The chart and its side bar: beside it at the core's width, resized from its edge (a double click: the default
    /// width), above it when the pane is narrow, or none when hidden.
    pub(crate) fn chart_view(&self, s: &Statement, plot: Arc<Plot>, glyphs: gpui::Font, palette: &Palette, pane_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let char_w = lenz_gpui::cell_w(self.font_size);
        let layout = *self.sql.layout();
        let side = layout.bar_cells(pane_w / char_w);
        let bar = self.chart_bar(s, &plot, glyphs, palette, side.is_some(), cx);
        // The axes' titles: the Y columns' names over the values, X's at the end of its axis; a histogram counts.
        let name = |i: usize| s.rows.columns().get(i).map_or(String::new(), |c| c.name.clone());
        let ys = s.chart.as_ref().map_or(String::new(), |c| c.ys.iter().map(|y| name(*y)).collect::<Vec<_>>().join(", "));
        let titles = match s.chart.as_ref().map(|c| (c.kind, c.x)) {
            Some((Kind::Histogram, _)) => ("count".to_owned(), ys),
            Some((_, x)) => (ys, name(x)),
            None => Default::default(),
        };
        let chart = self.chart(plot, titles, palette, cx);
        if let Some(cells) = side {
            let accent = color(palette.accent);
            let edge = div()
                .id("chart-bar-edge")
                .debug_selector(|| "chart-bar-edge".into())
                .w(px(crate::EDGE))
                .h_full()
                .flex_none()
                .cursor_col_resize()
                .bg(color(if self.bar_drag.is_some() { palette.accent } else { palette.border }))
                .hover(move |d| d.bg(accent))
                .on_mouse_down(gpui::MouseButton::Left, cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        this.bar_drag = None;
                        return this.command(Command::ChartBarWidth(sql_core::layout::DEFAULT_BAR), window, cx);
                    }
                    this.bar_drag = Some((f32::from(ev.position.x), cells.round() as u16));
                }));
            div().size_full().flex().flex_row()
                .child(div().flex_1().min_w(px(0.0)).h_full().child(chart))
                .child(edge)
                .child(bar.w(px(cells * char_w)).flex_none().h_full())
                .into_any_element()
        } else if !layout.bar_shown {
            div().size_full().child(chart).into_any_element()
        } else {
            div().size_full().flex().flex_col().child(bar.flex_none()).child(div().flex_1().min_h(px(0.0)).child(chart)).into_any_element()
        }
    }

    /// The chart's settings, each a control that changes it: the kinds as icons, X and series as pickers, the Y
    /// columns as chips in their series' colours, which are the legend too.
    fn chart_bar(&self, s: &Statement, plot: &Plot, glyphs: gpui::Font, palette: &Palette, wide: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let Some(c) = s.chart.clone() else { return div().id("chart-bar") };
        let columns: Vec<String> = s.rows.columns().iter().map(|c| c.name.clone()).collect();
        let width = columns.len().max(1);
        let session = self.session(cx);
        let x_ready = self.sql.ready(&Command::ChartX((c.x + 1) % width), session);
        let y_ready: Vec<Result<(), &'static str>> = (0..columns.len()).map(|i| self.sql.ready(&Command::ChartY(i), session)).collect();
        let font_size = self.font_size;
        let pal = *palette;
        let dim = color(pal.dim);
        let faint = color(mix(pal.dim, pal.sidebar_bg, 0.45));
        let hover = mix(pal.sidebar_bg, pal.selected_bg, 0.6);
        let caption = |text: &'static str| div().text_color(dim).text_size(px(font_size * 0.9)).child(text);
        // The kinds: icons, the chosen one filled; each names itself in its tooltip.
        let tip_palette = pal;
        let kinds = div().flex().flex_row().gap_1().children(KINDS.map(|(kind, glyph)| {
            let on = kind == c.kind;
            let id = format!("chart-kind-{}", kind.label().to_lowercase());
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .when(on, |d| d.bg(color(pal.selected_bg)).text_color(color(pal.accent)))
                .when(!on, |d| d.text_color(dim).hover(move |d| d.bg(color(hover)).text_color(color(pal.fg))))
                .child(div().font(glyphs.clone()).text_size(px(font_size * 1.2)).child(glyph.to_string()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(kind.label().into(), tip_palette)).into())
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ChartKind(kind), window, cx)))
        }));
        let kind = div().flex().flex_row().items_center().gap_2().child(caption("Kind")).child(kinds);
        // A picker: ‹ and › step through the columns (the series through none too), the name steps forward.
        let picker = |id: &'static str, label: &'static str, shown: String, back: Command, next: Command, ready: Result<(), &'static str>, cx: &mut Context<Self>| {
            let on = ready.is_ok();
            let step = |part: &'static str, text: String, command: Command, cx: &mut Context<Self>| {
                let id = format!("{id}-{part}");
                div()
                    .id(SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .px_1()
                    .rounded_sm()
                    .when(part == "name", |d| d.flex_1().min_w(px(0.0)).overflow_hidden().whitespace_nowrap().text_ellipsis())
                    .when(on, |d| d.cursor_pointer().hover(move |d| d.bg(color(hover))))
                    .child(text)
                    .on_click(cx.listener(move |this, _, window, cx| this.command(command.clone(), window, cx)))
            };
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .text_color(if on { color(pal.fg) } else { faint })
                .child(caption(label).w(px(font_size * 3.6)).flex_none())
                .child(step("back", "‹".into(), back, cx))
                .child(step("name", shown, next.clone(), cx))
                .child(step("next", "›".into(), next, cx))
        };
        let histogram = c.kind == Kind::Histogram;
        let x = picker("chart-x", "X", if histogram { "—".to_owned() } else { columns.get(c.x).cloned().unwrap_or_default() },
            Command::ChartX((c.x + width - 1) % width), Command::ChartX((c.x + 1) % width), x_ready, cx);
        // The series: none, then each column.
        let series_at = c.series.map_or(0, |i| i + 1);
        let series_of = |at: usize| if at == 0 { None } else { Some(at - 1) };
        let by = picker("chart-series", "Series", c.series.and_then(|i| columns.get(i).cloned()).unwrap_or_else(|| "none".to_owned()),
            Command::ChartSeries(series_of((series_at + width) % (width + 1))), Command::ChartSeries(series_of((series_at + 1) % (width + 1))), Ok(()), cx);
        // The Y columns: a ticked one shows its series' colour; one that cannot be plotted is dimmed and says why
        // under the pointer.
        let chips = columns.iter().enumerate().map(|(i, name)| {
            let ready = y_ready[i];
            let at = c.ys.iter().position(|y| *y == i);
            let swatch = div().size(px(10.0)).flex_none().rounded_sm();
            let swatch = match at {
                Some(n) => swatch.bg(color(chart::color(&pal, n))),
                None if ready.is_ok() => swatch.border_1().border_color(dim),
                None => swatch.border_1().border_color(faint),
            };
            let group = format!("chart-y-{i}");
            let why = ready.err().unwrap_or_default();
            div()
                .id(("chart-y", i))
                .debug_selector({ let group = group.clone(); move || group.clone() })
                .group(SharedString::from(group.clone()))
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_1()
                .rounded_sm()
                .whitespace_nowrap()
                .overflow_hidden()
                .when(ready.is_ok(), |d| d.cursor_pointer().hover(move |d| d.bg(color(hover))))
                .text_color(if ready.is_ok() { color(pal.fg) } else { faint })
                .child(swatch)
                .child(div().flex_none().child(name.clone()))
                .when(!why.is_empty(), |d| d.child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().text_size(px(font_size * 0.85))
                    .invisible().group_hover(SharedString::from(group), |s| s.visible()).child(why)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ChartY(i), window, cx)))
        }).collect::<Vec<_>>();
        // A series column's values each get a colour: listed under the Y columns.
        let legend = c.series.is_some().then(|| div().flex().flex_col().children(plot.series.iter().enumerate().map(|(i, series)| {
            div().flex().flex_row().items_center().gap_2().px_1().whitespace_nowrap().overflow_hidden()
                .child(div().size(px(10.0)).flex_none().rounded_sm().bg(color(chart::color(&pal, i))))
                .child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().child(series.name.clone()))
        })));
        let bar = div()
            .id("chart-bar")
            .debug_selector(|| "chart-bar".into())
            .bg(color(pal.sidebar_bg))
            .rounded_md()
            .p_2()
            .flex()
            .gap_1()
            .overflow_y_scroll();
        if wide {
            bar.flex_col()
                .child(kind)
                .child(x)
                .child(by)
                .child(caption("Y").mt_1())
                .children(chips)
                .when_some(legend, |d, legend| d.child(caption("Series").mt_1()).child(legend))
        } else {
            // Narrow: one wrapping strip, the kinds and pickers first, then the Y chips.
            bar.flex_row().flex_wrap().items_center().gap_x_3().max_h(px(self.line_h() * 3.2))
                .child(kind)
                .child(x.w(px(f32::from(sql_core::layout::DEFAULT_BAR) * 0.75 * lenz_gpui::cell_w(self.font_size))))
                .child(by.w(px(f32::from(sql_core::layout::DEFAULT_BAR) * 0.75 * lenz_gpui::cell_w(self.font_size))))
                .children(chips)
        }
    }

    /// The shown result's chart, painted: round ticks with faint gridlines, every category labelled when the labels
    /// fit, the Y and X columns' names, the series in the theme's colours as bars with rounded ends, lines or
    /// points, and under the pointer the nearest values in a small box.
    fn chart(&self, plot: Arc<Plot>, names: (String, String), palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (font, font_size, line_h, pal) = (self.font.clone(), self.font_size, self.line_h(), *palette);
        let frame = self.chart_frame.clone();
        let hover = self.chart_hover;
        let painted = plot.clone();
        let canvas = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            frame.set(paint(window, cx, &painted, &names, hover, bounds, lenz_gpui::Metrics { font: &font, font_size, line_h, num_w: 0.0 }, &pal));
        }).size_full();
        div()
            .id("chart")
            .debug_selector(|| "chart".into())
            .size_full()
            .child(canvas)
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                let Some(f) = this.chart_frame.get() else { return };
                let at = f32::from(ev.position.x);
                let x = f.x.0 + f64::from((at - f.left) / (f.right - f.left).max(1.0)) * (f.x.1 - f.x.0);
                let snapped = (at >= f.left && at <= f.right).then(|| plot.hover(x).map(|h| h.x)).flatten();
                if snapped != this.chart_hover {
                    this.chart_hover = snapped;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.chart_hover.is_some() {
                    this.chart_hover = None;
                    cx.notify();
                }
            }))
    }
}

/// Paints `plot` in `bounds`; returns where its X axis went, for the pointer.
#[allow(clippy::too_many_arguments)]
fn paint(window: &mut gpui::Window, cx: &mut gpui::App, plot: &Plot, (y_title, x_title): &(String, String), hover: Option<f64>,
    bounds: Bounds<gpui::Pixels>, m: lenz_gpui::Metrics, pal: &Palette) -> Option<Frame> {
    let char_w = lenz_gpui::cell_w(m.font_size);
    let line_h = m.line_h;
    let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let grid = mix(pal.bg, pal.dim, 0.18);
    let axis = mix(pal.bg, pal.dim, 0.55);
    if let Some(problem) = plot.problem {
        let width = problem.chars().count() as f32 * char_w;
        lenz_gpui::text(window, cx, m, x0 + ((w - width) / 2.0).max(0.0), y0 + ((h - line_h) / 2.0).max(0.0), problem, pal.dim);
        return None;
    }
    // Y ticks about two lines apart; their labels set the left margin.
    let n = ((h - 3.0 * line_h) / (line_h * 1.6)).clamp(2.0, 8.0) as usize;
    let ys = chart::ticks(plot.y, n);
    let label_w = ys.iter().map(|v| plot.y_label(*v).chars().count()).max().unwrap_or(1) as f32 * char_w;
    // The Y title's line, the plot, the X labels' line.
    let (left, top, right, bottom) = (x0 + label_w + char_w, y0 + line_h * 1.7, x0 + w - char_w, y0 + h - line_h * 1.6);
    if right - left < 24.0 || bottom - top < 16.0 { return None; }
    let sx = |x: f64| left + ((x - plot.x.0) / (plot.x.1 - plot.x.0)) as f32 * (right - left);
    let sy = |y: f64| bottom - ((y - plot.y.0) / (plot.y.1 - plot.y.0)) as f32 * (bottom - top);
    lenz_gpui::text(window, cx, m, x0, y0, y_title, pal.dim);
    for v in &ys {
        let y = sy(*v).round();
        lenz_gpui::fill(window, left, y, right - left, 1.0, if *v == 0.0 { axis } else { grid });
        let label = plot.y_label(*v);
        lenz_gpui::text(window, cx, m, left - char_w * 0.6 - label.chars().count() as f32 * char_w, y - line_h / 2.0, &label, pal.dim);
    }
    lenz_gpui::fill(window, left, bottom, right - left, 1.0, axis);
    // The category or bin under the pointer is shaded behind the series.
    let unit = match plot.kind {
        Kind::Histogram => (plot.x.1 - plot.x.0) / chart::BINS as f64,
        _ if matches!(plot.axis, chart::Axis::Labels(_)) => 1.0,
        _ => 0.0,
    };
    let shown = hover.and_then(|x| plot.hover(x));
    if let Some(at) = &shown {
        if unit > 0.0 {
            let band = sx(plot.x.0 + unit) - sx(plot.x.0);
            lenz_gpui::fill(window, sx(at.x) - band / 2.0, top, band, bottom - top, mix(pal.bg, pal.fg, 0.06));
        } else {
            lenz_gpui::fill(window, sx(at.x).round(), top, 1.0, bottom - top, axis);
        }
    }
    let dot = |window: &mut gpui::Window, x: f32, y: f32, r: f32, c: u32| {
        window.paint_quad(gpui::fill(Bounds { origin: point(px(x - r), px(y - r)), size: size(px(2.0 * r), px(2.0 * r)) }, color(c)).corner_radii(px(r)));
    };
    // shortcut: every point is painted, up to the result's 200,000 rows; thin them per pixel if that is slow.
    let count = plot.series.len().max(1) as f32;
    for (i, s) in plot.series.iter().enumerate() {
        let c = chart::color(pal, i);
        match plot.kind {
            Kind::Line => {
                let mut path = gpui::PathBuilder::stroke(px(2.0));
                for (n, &(x, y)) in s.points.iter().enumerate() {
                    let p = point(px(sx(x)), px(sy(y)));
                    if n == 0 { path.move_to(p) } else { path.line_to(p) }
                }
                if s.points.len() > 1 && let Ok(path) = path.build() { window.paint_path(path, color(c)); }
                // Few points are marked; many would only thicken the line.
                if (s.points.len() as f32) < (right - left) / 12.0 { for &(x, y) in &s.points { dot(window, sx(x), sy(y), 2.5, c); } }
            }
            Kind::Scatter => for &(x, y) in &s.points { dot(window, sx(x), sy(y), 2.5, c); },
            Kind::Bar | Kind::Histogram => {
                let band = (sx(plot.x.0 + unit) - sx(plot.x.0)) * if plot.kind == Kind::Histogram { 0.92 } else { 0.72 };
                let each = band / count;
                let gap = if each > 6.0 { 2.0 } else { 0.0 };
                let r = ((each - gap) / 3.0).clamp(0.0, 3.0);
                for &(x, y) in &s.points {
                    let (a, b) = (sy(y.max(0.0)), sy(y.min(0.0)));
                    let at = Bounds { origin: point(px(sx(x) - band / 2.0 + each * i as f32 + gap / 2.0), px(a)), size: size(px((each - gap).max(1.0)), px((b - a).max(1.0))) };
                    let ends = if y >= 0.0 { Corners { top_left: px(r), top_right: px(r), ..Default::default() } } else { Corners { bottom_left: px(r), bottom_right: px(r), ..Default::default() } };
                    window.paint_quad(gpui::fill(at, color(c)).corner_radii(ends));
                }
            }
        }
    }
    // X labels: every category when they fit, shortened to their band, else every few; round values otherwise.
    let label_y = bottom + line_h * 0.45;
    let title_w = x_title.chars().count() as f32 * char_w;
    let title_x = right - title_w;
    let mut end = f32::MIN;
    let mut put = |window: &mut gpui::Window, cx: &mut gpui::App, center: f32, text: &str, room: f32| {
        let chars = text.chars().count();
        let fits = ((room / char_w).floor() as usize).max(1);
        let text: String = if chars > fits { text.chars().take(fits.saturating_sub(1)).chain(std::iter::once('…')).collect() } else { text.to_owned() };
        let width = text.chars().count() as f32 * char_w;
        let at = (center - width / 2.0).clamp(left - char_w, x0 + w - width);
        if at < end + char_w || at + width > title_x - char_w { return; }
        lenz_gpui::text(window, cx, m, at, label_y, &text, pal.dim);
        end = at + width;
    };
    match &plot.axis {
        chart::Axis::Labels(labels) if plot.kind != Kind::Histogram => {
            let band = sx(1.0) - sx(0.0);
            let every = if band >= char_w * 4.0 { 1 } else { (char_w * 6.0 / band.max(0.1)).ceil() as usize };
            for (n, label) in labels.iter().enumerate().step_by(every.max(1)) {
                put(window, cx, sx(n as f64), label, band * every as f32 - char_w);
            }
        }
        _ => {
            let widest = [plot.x.0, plot.x.1].iter().map(|v| plot.x_label(*v).chars().count()).max().unwrap_or(4) as f32 + 3.0;
            let n = ((right - left) / (widest * char_w)).clamp(1.0, 10.0) as usize;
            let xs = if matches!(plot.axis, chart::Axis::Date) {
                (0..=n).map(|k| plot.x.0 + (plot.x.1 - plot.x.0) * k as f64 / n.max(1) as f64).collect::<Vec<_>>()
            } else {
                chart::ticks(plot.x, n)
            };
            for v in xs { put(window, cx, sx(v), &plot.x_label(v), f32::MAX); }
        }
    }
    lenz_gpui::text(window, cx, m, title_x, label_y, x_title, pal.dim);
    if let Some(at) = shown { tooltip(window, cx, m, pal, plot, &at, sx(at.x), (left, top, right, bottom)); }
    Some(Frame { left, right, x: plot.x })
}

/// The values under the pointer in a small box beside the crosshair, kept inside the plot.
#[allow(clippy::too_many_arguments)]
fn tooltip(window: &mut gpui::Window, cx: &mut gpui::App, m: lenz_gpui::Metrics, pal: &Palette, plot: &Plot, at: &chart::Hover, x: f32,
    (left, top, right, bottom): (f32, f32, f32, f32)) {
    let char_w = lenz_gpui::cell_w(m.font_size);
    let rows: Vec<(Option<u32>, String)> = std::iter::once((None, at.label.clone()))
        .chain(at.values.iter().map(|(i, v)| (Some(chart::color(pal, *i)), format!("{}  {}", plot.series[*i].name, chart::short(*v)))))
        .take(((bottom - top) / m.line_h).max(1.0) as usize)
        .collect();
    let width = rows.iter().map(|(swatch, text)| text.chars().count() as f32 * char_w + if swatch.is_some() { 16.0 } else { 0.0 }).fold(0.0, f32::max) + 16.0;
    let height = rows.len() as f32 * m.line_h + 8.0;
    let bx = if x + 12.0 + width <= right { x + 12.0 } else { (x - 12.0 - width).max(left) };
    let by = top + 4.0;
    window.paint_quad(gpui::quad(Bounds { origin: point(px(bx), px(by)), size: size(px(width), px(height)) }, px(6.0), color(pal.status_bg), px(1.0), color(pal.border), Default::default()));
    for (n, (swatch, text)) in rows.iter().enumerate() {
        let y = by + 4.0 + n as f32 * m.line_h;
        let mut tx = bx + 8.0;
        if let Some(c) = swatch {
            lenz_gpui::fill(window, tx, y + (m.line_h - 8.0) / 2.0, 8.0, 8.0, *c);
            tx += 16.0;
        }
        lenz_gpui::text(window, cx, m, tx, y, text, if n == 0 { pal.dim } else { pal.fg });
    }
}
