//! The results pane's chart view: the Table | Chart toggle and the Export button in the pane's toolbar, the chart painted
//! from the core's plot, and the side bar beside it that changes the chart (its kind, X, series and Y columns), each
//! change drawn at once. The settings and their availability are the core's; this module presents them.
use std::{cell::Cell, rc::Rc, sync::Arc};

use gpui::{AnyElement, Bounds, Context, Corners, Div, MouseMoveEvent, ScrollEvent, SharedString, Stateful, div, point, prelude::*, px, size};
use lenz_content::{display::field_width, theme::{Palette, mix}};
use lenz_gpui::color;
use sql_core::{
    Command, Statement, mark::{Corner, Marked}, pivot::{Part, Table},
    chart::{self, Grid, Kind, Number, Plot, Shape, Slices, Spot},
};

use crate::SqlWindow;

/// Codicons of the embedded Lenz Icons ([`lenz_gpui::icon_font`]): the toggle's and the kinds'; those from U+E000 are
/// Lenz Icons' own.
pub(crate) const TABLE: char = '\u{ebb7}';
pub(crate) const CHART: char = '\u{eb03}';

pub(crate) fn kind_glyph(kind: Kind) -> char {
    match kind {
        Kind::Bar => '\u{eb03}',
        Kind::HorizontalBar => '\u{e005}',
        Kind::Line => '\u{ebe2}',
        Kind::Area => '\u{e001}',
        Kind::BarLine => '\u{e002}',
        Kind::Pie => '\u{ebe4}',
        Kind::Donut => '\u{e003}',
        Kind::Heatmap => '\u{e004}',
        Kind::Number => '\u{ea90}',
        Kind::Scatter => '\u{ebe3}',
        Kind::Histogram => '\u{e000}',
        Kind::Pivot => '\u{e006}',
    }
}

/// Where the last paint put what the pointer can be over, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hit {
    /// The X range between the plot's left and right ends.
    Across { left: f32, right: f32, x: (f64, f64) },
    /// Categories down the plot from `first`, `band` high each.
    Down { top: f32, bottom: f32, band: f32, first: usize },
    /// A pie's centre, radius and hole, the last as a part of the radius; and the list of its slices, a line each.
    Slices { centre: (f32, f32), radius: f32, hole: f64, list: (f32, f32), line: f32 },
    /// A heatmap's cells from line `first`.
    Cells { left: f32, top: f32, right: f32, bottom: f32, cell: (f32, f32), first: usize },
    /// A pivot table: its names from `names`, a level of them `indent` wide, its headings from `head`, and its cells.
    Table { names: f32, indent: f32, head: f32, left: f32, top: f32, right: f32, bottom: f32, cell: (f32, f32), first: Corner },
}

/// How a chart is painted beside others on a dashboard: in the interface's font, its series named at their ends.
#[derive(Default)]
pub(crate) struct Dress<'a> {
    pub ui: Option<&'a lenz_gpui::ui::Ui>,
    /// The values pointed at stand beside the chart: no box over it.
    pub quiet: bool,
    /// Where charts of many points are kept as pictures.
    pub dots: Option<&'a crate::dots::Dots>,
    /// A series, its name and its ink.
    pub names: Vec<(usize, String, u32)>,
}

/// The last paint's places, and the first line of a chart that scrolls, which a paint keeps within it.
#[derive(Clone, Default)]
pub(crate) struct Shared {
    pub hit: Rc<Cell<Option<Hit>>>,
    pub first: Rc<Cell<f32>>,
    /// A pivot table's first column.
    pub side: Rc<Cell<f32>>,
}

/// How many lines and columns of a chart that scrolls are shown.
pub(crate) fn shown(hit: Hit) -> Option<(usize, usize)> {
    let whole = |room: f32, each: f32| (room / each + 0.01).max(1.0) as usize;
    match hit {
        Hit::Down { top, bottom, band, .. } => Some((whole(bottom - top, band), 1)),
        Hit::Cells { top, bottom, cell, .. } => Some((whole(bottom - top, cell.1), 1)),
        Hit::Table { left, top, right, bottom, cell, .. } => Some((whole(bottom - top, cell.1), whole(right - left, cell.0))),
        Hit::Across { .. } | Hit::Slices { .. } => None,
    }
}

/// What of a pivot table beside its cells is at a point.
pub(crate) fn part(plot: &Plot, hit: Hit, x: f32, y: f32) -> Option<(&Table, Part)> {
    let (Shape::Table(t), Hit::Table { names, indent, head, left, top, right, bottom, cell, first }) = (&plot.shape, hit) else { return None };
    if x >= left && x < right && y >= head && y < top { return Some((t, Part::Head(first.column + ((x - left) / cell.0) as usize))).filter(|p| matches!(p.1, Part::Head(c) if c < t.heads.len())); }
    if x < names || x >= left || y < top || y >= bottom { return None; }
    let at = first.line + ((y - top) / cell.1) as usize;
    let line = t.lines.get(at)?;
    let sign = line.open.is_some() && x < names + t.indent(line) as f32 * indent;
    Some((t, if sign { Part::Fold(at) } else { Part::Name(at) }))
}

/// What `plot`, painted at `hit`, has at a point.
pub(crate) fn hovered(plot: &Plot, hit: Hit, x: f32, y: f32) -> Option<Spot> {
    let spot = match hit {
        Hit::Across { left, right, x: range } if x >= left && x <= right => Spot::X(range.0 + f64::from((x - left) / (right - left).max(1.0)) * (range.1 - range.0)),
        Hit::Down { top, bottom, band, first } if y >= top && y < bottom => {
            let n = first + ((y - top) / band) as usize;
            if n >= plot.lines()?.len() { return None; }
            Spot::X(n as f64)
        }
        Hit::Cells { left, top, right, bottom, cell, first } if x >= left && x < right && y >= top && y < bottom =>
            Spot::Cell(((x - left) / cell.0) as usize, first + ((y - top) / cell.1) as usize),
        Hit::Table { left, top, right, bottom, cell, first, .. } if x >= left && x < right && y >= top && y < bottom =>
            Spot::Cell(first.column + ((x - left) / cell.0) as usize, first.line + ((y - top) / cell.1) as usize),
        Hit::Slices { centre, radius, hole, list, line } => {
            let Shape::Slices(s) = &plot.shape else { return None };
            Spot::Slice(if x >= list.0 && y >= list.1 { ((y - list.1) / line) as usize }
                else { s.at(f64::from((x - centre.0) / radius), f64::from((y - centre.1) / radius), hole)? })
        }
        _ => return None,
    };
    plot.hover(spot).map(|h| h.at)
}

impl SqlWindow {
    /// The toolbar's Table | Chart toggle, Filter and Export buttons for the shown result, or nothing without columns.
    /// A `compact` toolbar shows their icons alone.
    pub(crate) fn view_controls(&self, s: &Statement, palette: &Palette, words: bool, cx: &mut Context<Self>) -> Option<Div> {
        if s.rows.columns().is_empty() { return None; }
        let (charted, k, chrome) = (s.plot.is_some(), self.k(1.0), self.chrome(palette));
        let label = |s: &'static str| if words { s } else { "" };
        let look = |on| lenz_gpui::ui::Look { on, small: true, ..Default::default() };
        let table = self.tool("view-table", TABLE, label("Table"), Command::ShowTable, look(!charted), palette, cx);
        let chart = self.tool("view-chart", CHART, label("Chart"), Command::ShowChart, look(charted), palette, cx);
        Some(div().flex().flex_none().items_center().gap(px(2.0 * k))
            .child(div().flex().flex_none().p(px(1.0)).mr(px(6.0 * k)).rounded(px(6.0)).border_1().border_color(color(chrome.line)).child(table).child(chart))
            .child(self.tool("filter", crate::glyphs::FILTER, label("Filter"), Command::EditFilter, look(false), palette, cx))
            .when(charted, |d| d.child(self.tool("save-chart", crate::glyphs::SAVE, label("Save"), Command::SaveChart, look(false), palette, cx)))
            .child(self.tool("export", crate::glyphs::EXPORT, label("Export"), Command::ExportResult, look(false), palette, cx)))
    }

    /// The chart and its side bar: beside it at the core's width, resized from its edge (a double click: the default
    /// width), above it when the pane is narrow, or none when hidden.
    pub(crate) fn chart_view(&self, s: &Statement, plot: Arc<Plot>, glyphs: gpui::Font, palette: &Palette, pane_w: f32, cx: &mut Context<Self>) -> AnyElement {
        let char_w = lenz_gpui::cell_w(self.font_size);
        let layout = *self.sql.layout();
        let side = layout.bar_cells(pane_w / char_w);
        let bar = self.chart_bar(s, &plot, glyphs, palette, side.is_some(), cx);
        let chart = self.chart(plot, palette, cx);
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
        let session = self.session(cx);
        let pickers: Vec<(chart::Setting, chart::Picker, bool)> = c.settings(plot).into_iter().filter(|s| *s != chart::Setting::Kind).map(|setting| {
            let picker = c.picker(setting, s.rows.columns(), plot);
            let ready = self.sql.ready(&picker.next, session).is_ok();
            (setting, picker, ready)
        }).collect();
        let y_ready: Vec<Result<(), &'static str>> = (0..columns.len()).map(|i| self.sql.ready(&Command::ChartY(i), session)).collect();
        let font_size = self.font_size;
        let pal = *palette;
        let dim = color(pal.dim);
        let faint = color(mix(pal.dim, pal.sidebar_bg, 0.45));
        let hover = mix(pal.sidebar_bg, pal.selected_bg, 0.6);
        let caption = |text: std::borrow::Cow<'static, str>| div().text_color(dim).text_size(self.small()).child(SharedString::from(text));
        // The kinds: icons, the chosen one filled; each names itself in its tooltip.
        let tip_palette = pal;
        let kinds = div().flex().flex_row().flex_wrap().min_w(px(0.0)).gap_1().children(Kind::ALL.map(|kind| {
            let on = kind == c.kind;
            let id = format!("chart-kind-{}", kind.label().to_lowercase().replace(' ', "-"));
            div()
                .id(SharedString::from(id.clone()))
                .debug_selector(move || id.clone())
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .when(on, |d| d.bg(color(pal.selected_bg)).text_color(color(pal.accent)))
                .when(!on, |d| d.text_color(dim).hover(move |d| d.bg(color(hover)).text_color(color(pal.fg))))
                .child(div().font(glyphs.clone()).text_size(px(font_size * 1.2)).child(kind_glyph(kind).to_string()))
                .tooltip(move |_, cx| cx.new(|_| crate::Tip(kind.label().into(), tip_palette)).into())
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ChartKind(kind), window, cx)))
        }));
        let kind = div().flex_none().flex().flex_row().items_start().gap_2().child(caption("Kind".into()).flex_none()).child(kinds);
        // A picker: ‹ and › step through the choices, the name steps forward.
        let picker = |setting: chart::Setting, chart::Picker { label, shown, back, next }: chart::Picker, on: bool, cx: &mut Context<Self>| {
            let id = picker_id(setting);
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
                .child(caption(label).w(px(font_size * if c.kind == Kind::Pivot { 4.4 } else { 3.6 })).flex_none().whitespace_nowrap().overflow_hidden().text_ellipsis())
                .child(step("back", "‹".into(), back, cx))
                .child(step("name", shown, setting.list().unwrap_or_else(|| next.clone()), cx))
                .child(step("next", "›".into(), next, cx))
        };
        let mut pickers: Vec<Div> = pickers.into_iter().map(|(setting, p, on)| picker(setting, p, on, cx)).collect();
        // The Y columns: a ticked one shows its series' colour; one that cannot be plotted is dimmed and says why
        // under the pointer.
        let chips = columns.iter().enumerate().map(|(i, name)| {
            let ready = y_ready[i];
            let at = c.plotted().iter().position(|y| *y == i);
            let swatch = div().size(px(10.0)).flex_none().rounded_sm();
            let swatch = match at {
                Some(n) => swatch.bg(color(plot.y_color(&pal, n))),
                None if ready.is_ok() => swatch.border_1().border_color(dim),
                None => swatch.border_1().border_color(faint),
            };
            let group = format!("chart-y-{i}");
            let why = ready.err().unwrap_or_default();
            div()
                .id(("chart-y", i))
                .debug_selector({ let group = group.clone(); move || group.clone() })
                .group(SharedString::from(group.clone()))
                // A bar with more rows than room scrolls; its rows keep their height.
                .flex_none()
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
                .when(!why.is_empty(), |d| d.child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().text_size(self.small())
                    .invisible().group_hover(SharedString::from(group), |s| s.visible()).child(why)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ChartY(i), window, cx)))
        }).collect::<Vec<_>>();
        // A series column's values each get a colour: listed under the Y columns. A pie lists its slices beside it.
        let names = if plot.shape == Shape::Axes { plot.legend(&c) } else { Vec::new() };
        let legend = (!names.is_empty()).then(|| div().flex_none().flex().flex_col().children(names.into_iter().map(|(i, name)| {
            div().id(("chart-part", i)).debug_selector(move || format!("chart-part-{i}")).rounded_sm().cursor_pointer().hover(move |d| d.bg(color(hover)))
                .on_click(cx.listener(move |this, _, window, cx| this.command(Command::ChooseInk(i), window, cx)))
                .flex().flex_row().items_center().gap_2().px_1().whitespace_nowrap().overflow_hidden()
                .child(div().size(px(10.0)).flex_none().rounded_sm().bg(color(plot.color(&pal, i))))
                .child(div().min_w(px(0.0)).overflow_hidden().text_ellipsis().child(name))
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
            // What is plotted first, in view however short the bar; how it is grouped below, a scroll away at most.
            let grouping = pickers.split_off(pickers.len().min(2));
            bar.flex_col()
                .child(kind)
                .children(pickers)
                .child(caption("Y".into()).mt_1())
                .children(chips)
                .when_some(legend, |d, legend| d.child(caption("Series".into()).mt_1()).child(legend))
                .when(!grouping.is_empty(), |d| d.child(div().flex_none().mt_1().flex().flex_col().gap_1().children(grouping)))
        } else {
            // Narrow: one wrapping strip, the kinds and pickers first, then the Y chips.
            bar.flex_row().flex_wrap().items_center().gap_x_3().max_h(px(self.line_h() * 3.2))
                .child(kind)
                .children(pickers.into_iter().map(|p| p.w(px(f32::from(sql_core::layout::DEFAULT_BAR) * 0.75 * lenz_gpui::cell_w(self.font_size)))))
                .children(chips)
        }
    }

    /// The shown result's chart, painted from the core's plot in the theme's colours, and under the pointer the nearest
    /// values in a small box. The wheel scrolls one that is read down.
    fn chart(&self, plot: Arc<Plot>, palette: &Palette, cx: &mut Context<Self>) -> Stateful<Div> {
        let (font, font_size, line_h, pal) = (self.font.clone(), self.font_size, self.line_h(), *palette);
        let (shared, dots) = (self.chart_frame.clone(), self.dots.clone());
        let hover = self.chart_hover;
        let mark = self.shown_mark(cx);
        let painted = plot.clone();
        let canvas = gpui::canvas(|_, _, _| (), move |bounds, _, window, cx| {
            let mut first = Corner { line: shared.first.get().max(0.0) as usize, column: shared.side.get().max(0.0) as usize };
            let before = first;
            let m = lenz_gpui::Metrics { font: &font, font_size, line_h, num_w: 0.0 };
            shared.hit.set(paint(window, cx, &painted, (hover, mark.as_slice()), &mut first, bounds, m, &pal, Dress { dots: Some(&dots), ..Default::default() }).0);
            if first.line != before.line { shared.first.set(first.line as f32); }
            if first.column != before.column { shared.side.set(first.column as f32); }
        }).size_full();
        div()
            .id("chart")
            .debug_selector(|| "chart".into())
            .size_full()
            .overflow_hidden()
            .child(canvas)
            .on_mouse_move(cx.listener({
                let plot = plot.clone();
                move |this, ev: &MouseMoveEvent, window, cx| {
                    let Some(hit) = this.chart_frame.hit.get() else { return };
                    let at = hovered(&plot, hit, f32::from(ev.position.x), f32::from(ev.position.y));
                    if at != this.chart_hover {
                        this.chart_hover = at;
                        cx.notify();
                    }
                    if !this.marking { return; }
                    if ev.pressed_button != Some(gpui::MouseButton::Left) { this.marking = false; cx.notify(); return; }
                    if let (Some(to), Some(m)) = (at, this.shown_mark(cx)) && m.to != to { this.command(Command::MarkChart(Some(Marked { to, ..m })), window, cx); }
                }
            }))
            // A click marks a place, or none; Shift+click and a drag mark up to there.
            .on_mouse_down(gpui::MouseButton::Left, cx.listener({
                let plot = plot.clone();
                move |this, ev: &gpui::MouseDownEvent, window, cx| {
                    let Some(hit) = this.chart_frame.hit.get() else { return };
                    if this.sql.area() == sql_core::Area::Editor { this.command(Command::SwitchArea, window, cx); }
                    let spot = hovered(&plot, hit, f32::from(ev.position.x), f32::from(ev.position.y));
                    match (spot, this.shown_mark(cx)) {
                        (Some(to), Some(m)) if ev.modifiers.shift => this.command(Command::MarkChart(Some(Marked { to, ..m })), window, cx),
                        (Some(at), _) => this.command(Command::MarkChart(Some(Marked::at(at))), window, cx),
                        (None, _) if let Some((t, part)) = part(&plot, hit, f32::from(ev.position.x), f32::from(ev.position.y)) => this.command(t.press(part), window, cx),
                        (None, Some(_)) => this.command(Command::MarkChart(None), window, cx),
                        (None, None) => {}
                    }
                    this.marking = spot.is_some();
                }
            }))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(|this, _, _, cx| if std::mem::take(&mut this.marking) { cx.notify(); }))
            .on_scroll(cx.listener(move |this, ev: &ScrollEvent, _, cx| {
                if plot.down().is_none() { return; }
                let by = ev.delta.pixel_delta(px(line_h));
                let (mut across, mut lines) = (f32::from(by.x), f32::from(by.y) / line_h);
                if ev.modifiers.shift && across == 0.0 { (across, lines) = (lines * line_h, 0.0); }
                if let Some(Hit::Table { cell, .. }) = this.chart_frame.hit.get() { this.chart_frame.side.set((this.chart_frame.side.get() - across / cell.0).max(0.0)); }
                this.scroll_chart(this.chart_frame.first.get().max(0.0) - lines, cx);
                cx.stop_propagation();
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered && this.chart_hover.is_some() {
                    this.chart_hover = None;
                    cx.notify();
                }
            }))
    }

    /// The places marked on the shown chart.
    pub(crate) fn shown_mark(&self, cx: &gpui::App) -> Option<Marked> {
        let s = self.sql.results(self.session(cx))?.shown()?;
        s.plot.as_ref().and(s.mark.as_ref()).map(|m| m.0)
    }

    /// Scrolls a chart that is read down as far as its mark's moved end needs.
    pub(crate) fn follow_mark(&mut self, cx: &mut Context<Self>) {
        self.chart_hover = None;
        let Some(shown) = self.chart_frame.hit.get().and_then(shown) else { return };
        let first = Corner { line: self.chart_frame.first.get().max(0.0) as usize, column: self.chart_frame.side.get().max(0.0) as usize };
        let plot = self.sql.results(self.session(cx)).and_then(|r| r.shown()?.plot.clone());
        let Some((plot, mark)) = plot.zip(self.shown_mark(cx)) else { return };
        let to = first.follow(&plot, shown, mark.to);
        self.chart_frame.side.set(to.column as f32);
        self.scroll_chart(to.line as f32, cx);
    }

    /// The lines of the shown chart, if it is one that scrolls.
    pub(crate) fn chart_lines(&self, cx: &gpui::App) -> Option<usize> {
        self.sql.results(self.session(cx))?.shown()?.plot.as_ref()?.down()
    }

    /// Scrolls the chart to line `first`; its next paint keeps that where lines are left.
    pub(crate) fn scroll_chart(&mut self, first: f32, cx: &mut Context<Self>) {
        self.chart_frame.first.set(first.max(0.0));
        self.chart_hover = None;
        cx.notify();
    }
}

/// The debug selector and element name of a setting's picker.
fn picker_id(setting: chart::Setting) -> &'static str {
    match setting {
        chart::Setting::Kind => "chart-kind",
        chart::Setting::X => "chart-x",
        chart::Setting::Series => "chart-series",
        chart::Setting::Stack => "chart-stack",
        chart::Setting::Value => "chart-value",
        chart::Setting::By => "chart-by",
        chart::Setting::Sort => "chart-sort",
        chart::Setting::Top => "chart-top",
        chart::Setting::Colors => "chart-colors",
        chart::Setting::Within(0) => "chart-inside",
        chart::Setting::Within(_) => "chart-inside-2",
        chart::Setting::Of(0) => "chart-value-1",
        chart::Setting::Of(1) => "chart-value-2",
        chart::Setting::Of(2) => "chart-value-3",
        chart::Setting::Of(_) => "chart-value-4",
        chart::Setting::Share => "chart-show",
        chart::Setting::Totals => "chart-totals",
        chart::Setting::Shade => "chart-shade",
    }
}

/// How much is left of the colours of what a mark leaves out.
const FADED: f32 = 0.35;

/// What paints a chart: the window, the app, the text's measure and the theme.
struct Brush<'a, 'w> {
    window: &'w mut gpui::Window,
    cx: &'w mut gpui::App,
    m: lenz_gpui::Metrics<'a>,
    pal: &'a Palette,
    marks: &'a [Marked],
    dress: Dress<'a>,
    plot: &'a Plot,
    /// Where the series' names went.
    named: Vec<(usize, Area)>,
}

/// A part of the chart's canvas, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Area {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl Area {
    pub(crate) fn width(&self) -> f32 { self.right - self.left }
    pub(crate) fn height(&self) -> f32 { self.bottom - self.top }
    pub(crate) fn has(&self, x: f32, y: f32) -> bool { x >= self.left && x < self.right && y >= self.top && y < self.bottom }
    pub(crate) fn bounds(&self) -> Bounds<gpui::Pixels> { Bounds { origin: point(px(self.left), px(self.top)), size: size(px(self.width().max(0.0)), px(self.height().max(0.0))) } }
}

impl Brush<'_, '_> {
    fn char_w(&self) -> f32 { lenz_gpui::cell_w(self.m.font_size) }
    fn width(&self, text: &str) -> f32 { self.dress.ui.map_or_else(|| field_width(text) as f32 * self.char_w(), |ui| ui.width(text, self.m.font_size, false)) }
    fn text(&mut self, x: f32, y: f32, text: &str, c: u32) {
        match self.dress.ui {
            Some(ui) => ui.text(self.window, self.cx, x, y, self.m.line_h, text, self.m.font_size, false, c),
            None => lenz_gpui::text(self.window, self.cx, self.m, x, y, text, c),
        }
    }

    /// The series' names in a line from `x`, as many as `right` leaves room for.
    fn legend(&mut self, x: f32, y: f32, right: f32) {
        let mut at = x;
        for (i, name, ink) in std::mem::take(&mut self.dress.names) {
            let w = 14.0 + self.width(&name);
            if at + w > right { return self.text(at, y, "…", self.pal.dim); }
            let c = self.series_color(i);
            self.swatch(at, y, c);
            self.text(at + 14.0, y, &name, ink);
            self.named.push((i, Area { left: at, top: y, right: at + w, bottom: y + self.m.line_h }));
            at += w + 14.0;
        }
    }
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) { lenz_gpui::fill(self.window, x, y, w, h, c); }

    /// `text` ending at `x`.
    fn text_to(&mut self, x: f32, y: f32, text: &str, c: u32) { self.text(x - self.width(text), y, text, c); }

    /// `text` cut to `room` pixels.
    fn cut(&self, text: &str, room: f32) -> String {
        if self.width(text) <= room { return text.to_owned(); }
        if let Some(ui) = self.dress.ui { return ui.fit(text, self.m.font_size, false, room).into_owned(); }
        let fits = ((room / self.char_w()) as usize).max(1) - 1;
        let mut cut = String::new();
        for c in text.chars() {
            cut.push(c);
            if field_width(&cut) > fits { cut.pop(); break; }
        }
        cut + "…"
    }

    /// `text` in the middle of `x` and `x + w`.
    fn centred(&mut self, x: f32, w: f32, y: f32, text: &str, c: u32) { self.text(x + (w - self.width(text)) / 2.0, y, text, c); }

    /// Series `i`'s colour, faded while another one is marked.
    fn series(&self, plot: &Plot, i: usize) -> u32 {
        let c = plot.color(self.pal, i);
        if !self.marks.is_empty() && self.marks.iter().all(|m| m.series.is_some_and(|one| one != i)) { mix(self.pal.bg, c, FADED) } else { c }
    }
    /// Whether the marks, if there are any, leave `spot` out.
    fn left_out(&self, spot: Spot) -> bool { !self.marks.is_empty() && !self.marks.iter().any(|m| m.holds(spot)) }
    /// Fades what is painted there.
    fn veil(&mut self, area: Area) {
        let bounds = Bounds { origin: point(px(area.left), px(area.top)), size: gpui::size(px(area.width().max(0.0)), px(area.height().max(0.0))) };
        self.window.paint_quad(gpui::fill(bounds, lenz_gpui::color(self.pal.bg).opacity(1.0 - FADED)));
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: u32) {
        self.window.paint_quad(gpui::fill(Bounds { origin: point(px(x - r), px(y - r)), size: size(px(2.0 * r), px(2.0 * r)) }, color(c)).corner_radii(px(r)));
    }

    fn series_color(&self, i: usize) -> u32 { self.plot.color(self.pal, i) }
    fn swatch(&mut self, x: f32, y: f32, c: u32) { self.fill(x, y + (self.m.line_h - 8.0) / 2.0, 8.0, 8.0, c); }

    /// A bar in `area`, `ends` rounded.
    fn bar(&mut self, area: Area, ends: Corners<gpui::Pixels>, c: u32) {
        let at = Bounds { origin: point(px(area.left), px(area.top)), size: size(px(area.width().max(1.0)), px(area.height().max(1.0))) };
        self.window.paint_quad(gpui::fill(at, color(c)).corner_radii(ends));
    }

    fn polygon(&mut self, points: &[(f32, f32)], c: u32) {
        let mut path = gpui::PathBuilder::fill();
        path.add_polygon(&points.iter().map(|p| point(px(p.0), px(p.1))).collect::<Vec<_>>(), true);
        if let Ok(path) = path.build() { self.window.paint_path(path, color(c)); }
    }

    fn stroke(&mut self, points: impl Iterator<Item = (f32, f32)>, width: f32, c: u32) {
        let points = thinned(points, self.window.scale_factor());
        let mut path = gpui::PathBuilder::stroke(px(width));
        for (n, (x, y)) in points.into_iter().enumerate() { if n == 0 { path.move_to(point(px(x), px(y))) } else { path.line_to(point(px(x), px(y))) } }
        if let Ok(path) = path.build() { self.window.paint_path(path, color(c)); }
    }
}

/// A line without the points that change no pixel of it: of those in one column of the screen's pixels, the first, the
/// lowest, the highest and the last stay.
fn thinned(points: impl Iterator<Item = (f32, f32)>, scale: f32) -> Vec<(f32, f32)> {
    let mut kept: Vec<(f32, f32)> = Vec::new();
    // The column, and in it: how many were kept, the lowest and the highest and which came first, the last.
    let mut column = f32::NAN;
    let (mut low, mut high, mut last) = ((0, (0.0, 0.0)), (0, (0.0, 0.0)), (0, (0.0, 0.0)));
    let close = |kept: &mut Vec<_>, low: (usize, _), high: (usize, _), last: (usize, _)| {
        let (a, b) = if low.0 <= high.0 { (low, high) } else { (high, low) };
        if a.0 > 0 { kept.push(a.1); }
        if b.0 > a.0 { kept.push(b.1); }
        if last.0 > b.0 { kept.push(last.1); }
    };
    for p in points {
        let at = (p.0 * scale).floor();
        if at == column {
            last = (last.0 + 1, p);
            if p.1 < low.1.1 { low = last; }
            if p.1 > high.1.1 { high = last; }
        } else {
            close(&mut kept, low, high, last);
            kept.push(p);
            (column, low, high, last) = (at, (0, p), (0, p), (0, p));
        }
    }
    close(&mut kept, low, high, last);
    kept
}

/// Paints `plot` in `bounds`, each shape in its own way. `first` is the first line of one that scrolls, kept within it.
/// Returns where it went, for the pointer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint(window: &mut gpui::Window, cx: &mut gpui::App, plot: &Arc<Plot>, (hover, marks): (Option<Spot>, &[Marked]), first: &mut Corner,
    bounds: Bounds<gpui::Pixels>, m: lenz_gpui::Metrics, pal: &Palette, dress: Dress) -> (Option<Hit>, Vec<(usize, Area)>) {
    let (left, top) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
    let area = Area { left, top, right: left + f32::from(bounds.size.width), bottom: top + f32::from(bounds.size.height) };
    let mut b = Brush { window, cx, m, pal, marks, dress, named: Vec::new(), plot };
    if let Some(problem) = plot.problem {
        let text = b.cut(problem, area.width());
        b.centred(area.left, area.width(), area.top + ((area.height() - m.line_h) / 2.0).max(0.0), &text, pal.dim);
        return (None, Vec::new());
    }
    let shown = hover.and_then(|at| plot.hover(at));
    let hit = match &plot.shape {
        Shape::Axes if plot.kind == Kind::HorizontalBar => paint_lines(&mut b, plot, shown, first, area),
        Shape::Axes => paint_axes(&mut b, plot, shown, area),
        Shape::Slices(s) => paint_slices(&mut b, plot, s, shown, area),
        Shape::Grid(g) => paint_grid(&mut b, plot, g, shown, first, area),
        Shape::Number(n) => { paint_number(&mut b, plot, n, area); None }
        Shape::Table(t) => paint_pivot(&mut b, plot, t, shown, first, area),
    };
    (hit, b.named)
}

/// Round Y ticks with faint gridlines, every category labelled when the labels fit, the Y and X columns' names, and the
/// series as bars with rounded ends, areas, lines or points.
fn paint_axes(b: &mut Brush, plot: &Arc<Plot>, shown: Option<chart::Hover>, area: Area) -> Option<Hit> {
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let y_title = plot.drawn_titles().0;
    let grid = mix(pal.bg, pal.dim, 0.18);
    let axis = mix(pal.bg, pal.dim, 0.55);
    // Y ticks about two lines apart; their labels set the left margin, a second axis's the right.
    let n = ((area.height() - 3.0 * line_h) / (line_h * 1.6)).clamp(2.0, 8.0) as usize;
    let ys = chart::ticks(plot.y, n);
    let label_w = ys.iter().map(|v| b.width(&plot.y_label(*v))).fold(char_w, f32::max);
    let second: Option<(&chart::Second, Vec<(f64, String)>)> = plot.second.as_ref().map(|s| (s, chart::ticks(s.range, n).into_iter().map(|v| (v, chart::short(v))).collect()));
    let second_w = second.as_ref().map_or(0.0, |(_, ticks)| ticks.iter().map(|(_, l)| b.width(l)).fold(char_w, f32::max));
    // Lines are named at their ends, where the names have room under each other; other series over the plot.
    let ends = matches!(plot.kind, Kind::Line | Kind::Area) && !b.dress.names.is_empty() && b.dress.names.len() as f32 * line_h <= area.height() - line_h * 2.6;
    let names_w = if ends { b.dress.names.iter().map(|n| b.width(&n.1) + 18.0).fold(0.0, f32::max).min(area.width() * 0.3) } else { 0.0 };
    // The Y title's line, the plot, the X labels' line.
    let head = if plot.bare && plot.second.is_none() && (ends || b.dress.names.is_empty()) { 0.7 } else { 1.7 };
    let (left, top, right, bottom) = (area.left + label_w + char_w, area.top + line_h * head, area.right - char_w - second_w - names_w, area.bottom - line_h * 1.6);
    if right - left < 24.0 || bottom - top < 16.0 { return None; }
    let sx = |x: f64| left + ((x - plot.x.0) / (plot.x.1 - plot.x.0)) as f32 * (right - left);
    let on = |y: f64, range: (f64, f64)| bottom - ((y - range.0) / (range.1 - range.0)) as f32 * (bottom - top);
    let sy = |y: f64| on(y, plot.y);
    match &second {
        None if !b.dress.names.is_empty() && !ends => b.legend(area.left, area.top, area.right),
        None => b.text(area.left, area.top, y_title, pal.dim),
        // With two axes, each title has the colour of what it measures beside it.
        Some((s, ticks)) => {
            let half = area.width() / 2.0 - 24.0;
            b.swatch(area.left, area.top, plot.color(pal, 0));
            let title = b.cut(y_title, half);
            b.text(area.left + 14.0, area.top, &title, pal.dim);
            let title = b.cut(&s.title, half);
            let x = area.right - b.width(&title) - char_w;
            b.text(x, area.top, &title, pal.dim);
            b.fill(x - 18.0, area.top + line_h / 2.0 - 1.0, 12.0, 2.0, plot.color(pal, plot.series.len().saturating_sub(1)));
            for (v, label) in ticks { b.text(right + char_w * 0.6, on(*v, s.range).round() - line_h / 2.0, label, pal.dim); }
        }
    }
    for v in &ys {
        let y = sy(*v).round();
        b.fill(left, y, right - left, 1.0, if *v == 0.0 { axis } else { grid });
        b.text_to(left - char_w * 0.6, y - line_h / 2.0, &plot.y_label(*v), pal.dim);
    }
    b.fill(left, bottom, right - left, 1.0, axis);
    // The category or bin under the pointer is shaded behind the series.
    let unit = match plot.kind {
        Kind::Histogram => (plot.x.1 - plot.x.0) / chart::BINS as f64,
        _ if matches!(plot.axis, chart::Axis::Labels(_)) => 1.0,
        _ => 0.0,
    };
    let pointed = shown.as_ref().and_then(|h| if let Spot::X(x) = h.at { Some(sx(x)) } else { None });
    if let Some(x) = pointed {
        if unit > 0.0 && plot.kind != Kind::Area {
            let band = sx(plot.x.0 + unit) - sx(plot.x.0);
            b.fill(x - band / 2.0, top, band, bottom - top, mix(pal.bg, pal.fg, 0.06));
        } else {
            b.fill(x.round(), top, 1.0, bottom - top, axis);
        }
    }
    let picture = match b.dress.dots {
        Some(dots) if plot.kind == Kind::Scatter && plot.series.iter().map(|s| s.points.len()).sum::<usize>() >= crate::dots::MANY => {
            let colors = (0..plot.series.len()).map(|i| b.series(plot, i)).collect();
            dots.paint(b.window, plot, ((left, top), (right - left, bottom - top)), |&(x, y)| (sx(x) - left, sy(y) - top), 2.5, colors);
            true
        }
        _ => false,
    };
    let stacked = plot.series.iter().any(|s| !s.from.is_empty());
    let count = if stacked { 1.0 } else { plot.series.iter().filter(|s| !s.line).count().max(1) as f32 };
    for (i, s) in plot.series.iter().enumerate() {
        let c = b.series(plot, i);
        match plot.kind {
            Kind::Line | Kind::BarLine if s.line || plot.kind == Kind::Line => {
                let range = plot.second.as_ref().map_or(plot.y, |s| s.range);
                // Few points are marked; many would only thicken the line. One alone between gaps is always.
                let few = (s.points.len() as f32) < (right - left) / 12.0;
                for run in plot.runs(i) {
                    if run.len() > 1 { b.stroke(run.iter().map(|&(x, y)| (sx(x), on(y, range))), 2.0, c); }
                    if few || run.len() == 1 { for &(x, y) in run { b.dot(sx(x), on(y, range), 2.5, c); } }
                }
            }
            Kind::Scatter if picture => {}
            Kind::Scatter => for &(x, y) in &s.points { b.dot(sx(x), sy(y), 2.5, c); },
            Kind::Area => for run in plot.bands(i) {
                let edge = |y: fn(&(f64, f64, f64)) -> f64| run.iter().map(move |p| (sx(p.0), sy(y(p))));
                if let [(x, from, to)] = run[..] {
                    // A period alone between gaps.
                    b.fill(sx(x) - 1.5, sy(to), 3.0, sy(from) - sy(to), c);
                    continue;
                }
                let scale = b.window.scale_factor();
                let mut outline = thinned(edge(|p| p.2), scale);
                outline.extend(thinned(edge(|p| p.1).rev(), scale));
                b.polygon(&outline, mix(pal.bg, c, 0.5));
                // Its edge, but not where it is nothing on top of the one under it.
                for part in run.windows(2).collect::<Vec<_>>().split(|w| w.iter().all(|p| p.1 == p.2)) {
                    let points = part.first().map(|w| w[0]).into_iter().chain(part.iter().map(|w| w[1]));
                    if !part.is_empty() { b.stroke(points.map(|p| (sx(p.0), sy(p.2))), 2.0, c); }
                }
            },
            Kind::Bar | Kind::Histogram | Kind::BarLine => {
                let band = (sx(plot.x.0 + unit) - sx(plot.x.0)) * if plot.kind == Kind::Histogram { 0.92 } else { 0.72 };
                let each = band / count;
                let gap = if each > 6.0 { 2.0 } else { 0.0 };
                let r = if stacked { px(0.0) } else { px(((each - gap) / 3.0).clamp(0.0, 3.0)) };
                let at = if stacked { 0.0 } else { i as f32 };
                for (n, &(x, y)) in s.points.iter().enumerate() {
                    let from = s.from.get(n).copied().unwrap_or(0.0);
                    let x = sx(x) - band / 2.0 + each * at + gap / 2.0;
                    let mut area = Area { left: x, right: x + (each - gap).max(1.0), top: sy(y.max(from)), bottom: sy(y.min(from)) };
                    // A line of the background between parts that stand on each other.
                    if stacked && from != 0.0 && area.height() > 3.0 { if y >= from { area.bottom -= 1.0 } else { area.top += 1.0 } }
                    let ends = if y >= 0.0 { Corners { top_left: r, top_right: r, ..Default::default() } } else { Corners { bottom_left: r, bottom_right: r, ..Default::default() } };
                    b.bar(area, ends, c);
                }
            }
            // The first is drawn above; the others by their shape, not here.
            Kind::Line | Kind::HorizontalBar | Kind::Pie | Kind::Donut | Kind::Heatmap | Kind::Number | Kind::Pivot => {}
        }
    }
    let mut spans: Vec<(f32, f32)> = b.marks.iter().filter_map(|m| plot.mark_span(m)).map(|(from, to)| {
        // One moment on a line is as wide as the pointer's line.
        let (from, to) = (sx(from).max(left), sx(to).min(right));
        if to - from < 3.0 { (from - 1.5, to + 1.5) } else { (from, to) }
    }).collect();
    if !spans.is_empty() {
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A line's end reaches past the plot by its width.
        let mut end = left - 3.0;
        for (from, to) in &spans { b.veil(Area { left: end, right: *from, top, bottom }); end = end.max(*to); }
        b.veil(Area { left: end, right: right + 3.0, top, bottom });
        for x in spans.into_iter().flat_map(|(from, to)| [from, to]) { b.fill(x.round(), top, 1.0, bottom - top, mix(pal.bg, pal.accent, 0.6)); }
    }
    if ends {
        // Each beside its series' last value, pushed apart where they would cover each other.
        let mut at: Vec<(f32, (usize, String, u32))> = std::mem::take(&mut b.dress.names).into_iter().filter_map(|n| {
            let s = plot.series.get(n.0)?;
            let last = s.points.len().checked_sub(1)?;
            Some((sy(s.from.get(last).map_or(s.points[last].1, |from| (from + s.points[last].1) / 2.0)) - line_h / 2.0, n))
        }).collect();
        at.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut least = top - line_h / 2.0;
        for n in &mut at { n.0 = n.0.max(least); least = n.0 + line_h; }
        let mut most = bottom - line_h / 2.0;
        for n in at.iter_mut().rev() { n.0 = n.0.min(most); most = n.0 - line_h; }
        let x = right + second_w + char_w;
        for (y, (i, name, ink)) in at {
            b.swatch(x, y, plot.color(pal, i));
            let name = b.cut(&name, names_w - 16.0);
            b.text(x + 14.0, y, &name, ink);
            b.named.push((i, Area { left: x, top: y, right: x + names_w, bottom: y + line_h }));
        }
    }
    x_labels(b, plot, &sx, (left, right), bottom + line_h * 0.45, plot.second.is_none().then(|| area.left + b.width(y_title)), area);
    if let (Some(h), Some(x)) = (shown, pointed) { tooltip(b, plot, &h, (x, top + 4.0), Area { left, top, right, bottom }); }
    Some(Hit::Across { left, right, x: plot.x })
}

/// The X labels at `y`: every category when they fit, shortened to their band, else every few; round values otherwise.
/// The title follows them at the right, or ends the top line at `over` when they leave it no room.
fn x_labels(b: &mut Brush, plot: &Plot, sx: &dyn Fn(f64) -> f32, (left, right): (f32, f32), y: f32, over: Option<f32>, area: Area) {
    let (char_w, pal) = (b.char_w(), b.pal);
    let title = b.cut(plot.drawn_titles().1, right - left);
    let title_x = right - b.width(&title);
    let mut end = f32::MIN;
    // Round values can do without the last; each category is wanted.
    let room_for_title = !matches!(plot.axis, chart::Axis::Labels(_)) && !title.is_empty();
    let mut put = |b: &mut Brush, center: f32, text: &str, room: f32| {
        let text = b.cut(text, room.max(char_w));
        let width = b.width(&text);
        let at = (center - width / 2.0).clamp(area.left, (area.right - width).max(area.left));
        if at < end + char_w || room_for_title && at + width > title_x - char_w { return; }
        b.text(at, y, &text, pal.dim);
        end = at + width;
    };
    match &plot.axis {
        chart::Axis::Labels(labels) if plot.kind != Kind::Histogram => {
            let band = sx(1.0) - sx(0.0);
            let every = plot.label_every(f64::from(band / char_w));
            for (n, label) in labels.iter().enumerate().step_by(every) { put(b, sx(n as f64), label, band * every as f32 - char_w); }
        }
        _ => {
            let widest = [plot.x.0, plot.x.1].iter().map(|v| field_width(&plot.x_label(*v))).max().unwrap_or(4) as f32 + 3.0;
            let n = ((right - left) / (widest * char_w)).clamp(1.0, 10.0) as usize;
            let xs = if matches!(plot.axis, chart::Axis::Date) {
                (0..=n).map(|k| plot.x.0 + (plot.x.1 - plot.x.0) * k as f64 / n.max(1) as f64).collect::<Vec<_>>()
            } else {
                chart::ticks(plot.x, n)
            };
            for v in xs { put(b, sx(v), &plot.x_label(v), f32::MAX); }
        }
    }
    if title_x > end + char_w { b.text(title_x, y, &title, pal.dim); }
    else if over.is_some_and(|from| title_x > from + char_w) { b.text(title_x, area.top, &title, pal.dim); }
}

/// `first` within the lines that `shown` at a time leave to scroll, and how many are above and below, in words.
fn scrolled(first: &mut usize, lines: usize, shown: usize) -> Option<String> {
    *first = (*first).min(lines.saturating_sub(shown));
    (lines > shown).then(|| format!("↑{} ↓{}", *first, lines - shown - *first))
}

/// Horizontal bars: a band for each category, its name before its bars, and the values under them.
fn paint_lines(b: &mut Brush, plot: &Plot, shown: Option<chart::Hover>, first: &mut Corner, area: Area) -> Option<Hit> {
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let names = plot.lines()?;
    let (value_title, name_title) = plot.drawn_titles();
    // Without a title, the line over the bars is for the series' names, or for what is scrolled away.
    let head = if plot.bare && b.dress.names.is_empty() && names.len() as f32 * line_h * 1.15 <= area.height() - line_h * 1.9 { 0.3 } else { 1.5 };
    let label_w = names.iter().map(|n| b.width(n)).fold(char_w, f32::max).min(area.width() * 0.35);
    let (left, top, right, bottom) = (area.left + label_w + char_w, area.top + line_h * head, area.right - char_w, area.bottom - line_h * 1.6);
    if right - left < 24.0 || bottom - top < line_h { return None; }
    let stacked = plot.series.iter().any(|s| !s.from.is_empty());
    let bars = if stacked { 1 } else { plot.series.len().max(1) };
    let least = (line_h * 1.15).max(bars as f32 * 7.0 + 4.0);
    let band = ((bottom - top) / names.len().max(1) as f32).clamp(least, least.max(line_h * 2.4)).min(bottom - top);
    let fits = (((bottom - top) / band + 0.01) as usize).max(1);
    let more = scrolled(&mut first.line, names.len(), fits);
    if b.dress.names.is_empty() { b.text(area.left, area.top, name_title, pal.dim); } else { b.legend(area.left, area.top, right - char_w * 10.0); }
    if let Some(more) = &more { b.text_to(right, area.top, more, pal.dim); }
    let end = top + band * fits.min(names.len()) as f32;
    let sx = |v: f64| left + ((v - plot.y.0) / (plot.y.1 - plot.y.0)) as f32 * (right - left);
    let n = ((right - left) / (char_w * 9.0)).clamp(1.0, 8.0) as usize;
    let ticks = chart::ticks(plot.y, n);
    for v in &ticks { b.fill(sx(*v).round(), top, 1.0, end - top, mix(pal.bg, pal.dim, if *v == 0.0 { 0.55 } else { 0.18 })); }
    let pointed = shown.as_ref().and_then(|h| if let Spot::X(x) = h.at { (x as usize).checked_sub(first.line).filter(|l| *l < fits) } else { None });
    if let Some(line) = pointed { b.fill(area.left, top + line as f32 * band, right - area.left, band, mix(pal.bg, pal.fg, 0.06)); }
    let thick = band * 0.76 / bars as f32;
    let gap = if thick > 6.0 { 1.0 } else { 0.0 };
    let r = if stacked { px(0.0) } else { px((thick / 3.0).clamp(0.0, 3.0)) };
    for (i, s) in plot.series.iter().enumerate() {
        for (n, &(x, y)) in s.points.iter().enumerate() {
            let Some(line) = (x as usize).checked_sub(first.line).filter(|l| *l < fits) else { continue };
            let from = s.from.get(n).copied().unwrap_or(0.0);
            let y0 = top + line as f32 * band + band * 0.12 + if stacked { 0.0 } else { i as f32 * thick };
            let mut area = Area { left: sx(y.min(from)), right: sx(y.max(from)), top: y0, bottom: y0 + thick - gap };
            if stacked && from != 0.0 && area.width() > 3.0 { if y >= from { area.left += 1.0 } else { area.right -= 1.0 } }
            let ends = if y >= 0.0 { Corners { top_right: r, bottom_right: r, ..Default::default() } } else { Corners { top_left: r, bottom_left: r, ..Default::default() } };
            let c = b.series(plot, i);
            b.bar(area, ends, c);
        }
    }
    for line in 0..fits.min(names.len() - first.line) {
        let top = top + line as f32 * band;
        if b.left_out(Spot::X((first.line + line) as f64)) { b.veil(Area { left, right, top, bottom: top + band }); }
    }
    for (line, name) in names.iter().skip(first.line).take(fits).enumerate() {
        let name = b.cut(name, label_w);
        b.text_to(left - char_w * 0.6, top + (line as f32 + 0.5) * band - line_h / 2.0, &name, if pointed == Some(line) { pal.fg } else { pal.dim });
    }
    // The values under the bars, then what they are.
    let y = end + line_h * 0.45;
    let title = b.cut(value_title, right - left);
    let title_x = right - b.width(&title);
    b.text(title_x, y, &title, pal.dim);
    let mut last = f32::MIN;
    for v in &ticks {
        let label = plot.y_label(*v);
        let w = b.width(&label);
        let x = (sx(*v) - w / 2.0).max(area.left);
        if x < last + char_w || x + w > title_x - char_w { continue; }
        b.text(x, y, &label, pal.dim);
        last = x + w;
    }
    if let (Some(h), Some(line)) = (shown, pointed) {
        let x = h.values.first().and_then(|(i, _)| plot.series.get(*i)).and_then(|s| s.points.iter().find(|p| h.at == Spot::X(p.0))).map_or(left, |p| sx(p.1));
        tooltip(b, plot, &h, (x, top + line as f32 * band), Area { left: area.left, top, right, bottom });
    }
    Some(Hit::Down { top, bottom: end, band, first: first.line })
}

/// A pie, its larger slices with their percents on them, and beside or under it a list of each slice's name, value and
/// percent.
fn paint_slices(b: &mut Brush, plot: &Plot, s: &Slices, shown: Option<chart::Hover>, area: Area) -> Option<Hit> {
    use std::f64::consts::TAU;
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let donut = plot.kind == Kind::Donut;
    let over = match shown.as_ref().map(|h| h.at) { Some(Spot::Slice(i)) => Some(i), _ => None };
    let shade = |b: &Brush, i: usize, c: u32| if b.left_out(Spot::Slice(i)) { mix(pal.bg, c, FADED) } else if over.is_some_and(|o| o != i) { mix(pal.bg, c, 0.55) } else { c };
    if !plot.bare { b.text(area.left, area.top, &format!("{} by {}", plot.titles.0, plot.titles.1), pal.dim); }
    let body = Area { top: area.top + line_h * if plot.bare { 0.3 } else { 1.5 }, ..area };
    let row = line_h * 1.25;
    let list_h = row * s.slices.len() as f32;
    let name_w = s.slices.iter().map(|s| b.width(&s.name)).fold(0.0, f32::max).min(char_w * 28.0);
    let value_w = s.slices.iter().map(|s| b.width(&s.value)).fold(0.0, f32::max);
    let percent_w = char_w * 4.0;
    // Beside the pie with the value, or without it, or under the pie.
    let wide = 16.0 + name_w + value_w + percent_w + char_w * 5.0;
    let narrow = wide - value_w - char_w * 2.0;
    let (pie, list, values) = if area.width() >= wide + 120.0 { (Area { right: body.right - wide, ..body }, (body.right - wide, body.top + ((body.height() - list_h) / 2.0).max(0.0)), true) }
        else if area.width() >= narrow + 72.0 { (Area { right: body.right - narrow, ..body }, (body.right - narrow, body.top + ((body.height() - list_h) / 2.0).max(0.0)), false) }
        else { (Area { bottom: body.bottom - list_h, ..body }, (body.left, body.bottom - list_h), false) };
    let radius = (pie.width().min(pie.height()) / 2.0 - 6.0).min(line_h * 12.0);
    let centre = ((pie.left + pie.right) / 2.0, (pie.top + pie.bottom) / 2.0);
    let hole = if donut { chart::HOLE } else { 0.0 };
    if radius >= 8.0 {
        let place = |turn: f64, r: f64| (centre.0 + radius * (r * (turn * TAU).sin()) as f32, centre.1 - radius * (r * (turn * TAU).cos()) as f32);
        for (i, slice) in s.slices.iter().enumerate() {
            // A straight line every two degrees is round to the eye.
            let steps = ((slice.to - slice.from) * 180.0).ceil().max(1.0) as usize;
            let at = |n: usize| slice.from + (slice.to - slice.from) * n as f64 / steps as f64;
            let mut outline: Vec<(f32, f32)> = (0..=steps).map(|n| place(at(n), 1.0)).collect();
            if donut { outline.extend((0..=steps).rev().map(|n| place(at(n), hole))) } else if s.slices.len() > 1 { outline.push(centre); }
            let c = plot.color(pal, i);
            let c = shade(b, i, c);
            b.polygon(&outline, c);
        }
        // A line of the background between neighbours.
        if s.slices.len() > 1 { for slice in &s.slices { b.stroke([place(slice.from, hole), place(slice.from, 1.0)].into_iter(), 2.0, pal.bg); } }
        for (i, slice) in s.slices.iter().enumerate() {
            let middle = (1.0 + if donut { hole } else { 0.35 }) / 2.0;
            let room = radius * ((slice.to - slice.from) * TAU * middle) as f32;
            let w = b.width(&slice.percent);
            if room < w + 8.0 || room < line_h + 4.0 || radius * (1.0 - hole) as f32 <= w + 6.0 { continue; }
            let (x, y) = place((slice.from + slice.to) / 2.0, middle);
            let c = plot.color(pal, i);
            let shade = shade(b, i, c);
            b.text(x - w / 2.0, y - line_h / 2.0, &slice.percent, chart::ink(pal, shade));
        }
        if donut {
            // The whole in the middle; while a slice is pointed at, that slice.
            let (value, name) = over.and_then(|i| s.slices.get(i)).map_or((s.total.as_str(), "total"), |o| (o.value.as_str(), o.name.as_str()));
            let room = radius * hole as f32 * 1.7;
            let (value, name) = (b.cut(value, room), b.cut(name, room));
            b.centred(centre.0, 0.0, centre.1 - line_h, &value, pal.fg);
            b.centred(centre.0, 0.0, centre.1, &name, pal.dim);
        }
    }
    let right = if values { list.0 + wide } else { list.0 + narrow };
    for (i, slice) in s.slices.iter().enumerate() {
        let y = list.1 + i as f32 * row;
        if y + row > area.bottom + 1.0 { break; }
        if over == Some(i) { b.fill(list.0, y, right - list.0 - char_w, row, mix(pal.bg, pal.fg, 0.06)); }
        let y = y + (row - line_h) / 2.0;
        b.swatch(list.0 + 4.0, y, plot.color(pal, i));
        let name = b.cut(&slice.name, name_w);
        b.text(list.0 + 18.0, y, &name, pal.fg);
        b.text_to(right - char_w * 1.5, y, &slice.percent, pal.fg);
        if values { b.text_to(right - char_w * 3.0 - percent_w, y, &slice.value, pal.dim); }
    }
    Some(Hit::Slices { centre, radius: radius.max(1.0), hole, list, line: row })
}

/// A heatmap: a line for each value of the series column, a cell for each X place, with its value where there is room.
/// The shades' ends stand over it.
fn paint_grid(b: &mut Brush, plot: &Plot, g: &Grid, shown: Option<chart::Hover>, first: &mut Corner, area: Area) -> Option<Hit> {
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let all = g.cells.first().map_or(0, Vec::len).max(1);
    let label_w = g.lines.iter().map(|n| b.width(n)).fold(char_w, f32::max).min(area.width() * 0.35);
    let (left, top, bottom) = (area.left + label_w + char_w, area.top + line_h * 1.5, area.bottom - line_h * 1.6);
    let room = area.right - char_w - left;
    if room < 24.0 || bottom - top < line_h { return None; }
    let width = (room / all as f32).clamp(4.0, char_w * 14.0);
    let columns = all.min((room / width + 0.01) as usize).max(1);
    let band = ((bottom - top) / g.lines.len().max(1) as f32).clamp(line_h * 1.15, line_h * 2.2).min(bottom - top);
    let fits = (((bottom - top) / band + 0.01) as usize).max(1);
    let mut title = plot.drawn_titles().0.to_owned();
    if let Some(more) = scrolled(&mut first.line, g.lines.len(), fits) { title += &format!("  {more}"); }
    if all > columns { title += &format!(" · {} more at the right", all - columns); }
    // What is shown, then the scale at the right.
    let to = paint_scale(b, plot, g.range, "", area);
    let title = b.cut(&title, to - char_w * 2.0 - area.left);
    b.text(area.left, area.top, &title, pal.dim);
    let gap = if width > 10.0 { 2.0 } else { 0.0 };
    let over = match shown.as_ref().map(|h| h.at) { Some(Spot::Cell(x, line)) => Some((x, line)), _ => None };
    for (line, (name, cells)) in g.lines.iter().zip(&g.cells).skip(first.line).take(fits).enumerate() {
        let y = top + line as f32 * band;
        let name = b.cut(name, label_w);
        b.text_to(left - char_w * 0.6, y + (band - line_h) / 2.0, &name, if over.is_some_and(|o| o.1 == first.line + line) { pal.fg } else { pal.dim });
        for (n, cell) in cells.iter().take(columns).enumerate() {
            let Some(cell) = cell else { continue };
            let shade = plot.shade(pal, cell.value);
            let shade = if b.left_out(Spot::Cell(n, first.line + line)) { mix(pal.bg, shade, FADED) } else { shade };
            let x = left + n as f32 * width;
            if over == Some((n, first.line + line)) { b.fill(x - 1.0, y - 1.0, width - gap + 2.0, band, pal.fg); }
            b.fill(x, y, width - gap, band - 2.0, shade);
            let value = chart::short(cell.value);
            if b.width(&value) + 6.0 <= width - gap { b.centred(x, width - gap, y + (band - 2.0 - line_h) / 2.0, &value, chart::ink(pal, shade)); }
        }
    }
    let right = left + columns as f32 * width;
    let end = top + band * fits.min(g.lines.len().saturating_sub(first.line)) as f32;
    x_labels(b, plot, &|x| left + (x as f32 + 0.5) * width - gap / 2.0, (left, area.right - char_w), end + line_h * 0.3, None, area);
    if let (Some(h), Some((x, line))) = (&shown, over) {
        tooltip(b, plot, h, (left + (x as f32 + 1.0) * width, top + (line.saturating_sub(first.line)) as f32 * band), Area { left: area.left, top, right: area.right, bottom });
    }
    Some(Hit::Cells { left, top, right, bottom: end, cell: (width, band), first: first.line })
}

/// The shades from the least to the greatest at the right of the top line; returns where it starts.
fn paint_scale(b: &mut Brush, plot: &Plot, range: (f64, f64), unit: &str, area: Area) -> f32 {
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let (lo, hi) = (chart::short(range.0) + unit, chart::short(range.1) + unit);
    let scale = 96.0;
    let x = area.right - char_w - b.width(&hi) - char_w * 0.6 - scale;
    b.text_to(x - char_w * 0.6, area.top, &lo, pal.dim);
    b.text(x + scale + char_w * 0.6, area.top, &hi, pal.dim);
    for n in 0..24 {
        let shade = plot.shade(pal, range.0 + (range.1 - range.0) * f64::from(n) / 23.0);
        b.fill(x + n as f32 * scale / 24.0, area.top + line_h * 0.25, scale / 24.0 + 0.5, line_h * 0.5, shade);
    }
    x - b.width(&lo)
}

/// A pivot table: its headings and the names of its lines stay while its cells scroll.
fn paint_pivot(b: &mut Brush, plot: &Plot, t: &Table, over: Option<chart::Hover>, first: &mut Corner, area: Area) -> Option<Hit> {
    let (pal, line_h, char_w) = (b.pal, b.m.line_h, b.char_w());
    let (cell_w, band) = ((t.width + 2) as f32 * char_w, line_h * 1.3);
    let full = t.names() as f32 * char_w;
    let names_w = full.min(area.width() * 0.42).max(char_w * 4.0).min((area.width() - cell_w - char_w).max(char_w * 4.0));
    let columns = (((area.width() - names_w - char_w) / cell_w + 0.01).max(0.0) as usize).clamp(1, t.heads.len().max(1));
    // What the columns leave over goes to names that were cut.
    let names_w = names_w.max(full.min(area.width() - columns as f32 * cell_w - char_w));
    let left = area.left + names_w + char_w;
    if area.right - left < char_w * 3.0 { return None; }
    let two = t.two_heads();
    let head_h = band * if two { 2.0 } else { 1.0 };
    let room = |head: f32| (((area.bottom - head - head_h) / band + 0.01).max(0.0)) as usize;
    // The line over the headings: what the cells are, what is scrolled away, and the shades.
    let title = if t.heads.iter().any(|h| h.group.is_some()) && !two { plot.drawn_titles().0 } else { "" };
    // With no room for two lines under it, the lines come first.
    let bare = title.is_empty() && !t.shaded && room(area.top) >= t.lines.len() && columns == t.heads.len() || room(area.top + line_h * 1.4) < 2.min(t.lines.len());
    let head = if bare { area.top } else { area.top + line_h * 1.4 };
    let fits = room(head);
    if fits == 0 { return None; }
    *first = first.kept((t.lines.len(), t.heads.len()), (fits, columns));
    if !bare {
        let mut said = vec![title.to_owned()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>();
        said.extend(scrolled(&mut first.line, t.lines.len(), fits));
        if columns < t.heads.len() { said.push(format!("columns {}–{} of {}", first.column + 1, first.column + columns, t.heads.len())); }
        let to = if t.shaded { paint_scale(b, plot, t.range, if t.percent { "%" } else { "" }, area) } else { area.right };
        let said = b.cut(&said.join(" · "), to - char_w * 2.0 - area.left);
        b.text(area.left, area.top, &said, pal.dim);
    }
    let top = head + head_h;
    let right = (left + columns as f32 * cell_w).min(area.right);
    let shown = first.column..(first.column + columns).min(t.heads.len());
    let x_of = |c: usize| left + (c - first.column) as f32 * cell_w;
    let text_y = |y: f32| y + (band - line_h) / 2.0;
    let rule = mix(pal.bg, pal.dim, 0.35);
    let room = cell_w - char_w * 1.5;
    let of = b.cut(&t.corner(), names_w);
    b.text(area.left, text_y(top - band), &of, pal.dim);
    if two {
        // Each value across stands over its measures.
        let mut at = first.column;
        for same in t.heads[shown.clone()].chunk_by(|a, b| a.group == b.group && a.total == b.total) {
            let (from, w) = (x_of(at), same.len() as f32 * cell_w);
            at += same.len();
            let name = b.cut(same[0].group.as_deref().unwrap_or_default(), w - char_w * 1.5);
            b.centred(from, w, text_y(head), &name, pal.fg);
            b.fill(from + char_w, top - band, w - char_w * 1.5, 1.0, rule);
        }
    }
    for c in shown.clone() {
        let (over, under) = t.head(c);
        let sign = match t.order { Some((o, up)) if o == c => if up { " ↑" } else { " ↓" }, _ => "" };
        let name = b.cut(under.unwrap_or(over), room - b.width(sign)) + sign;
        b.text_to(x_of(c) + cell_w - char_w * 0.5, text_y(top - band), &name, if sign.is_empty() { pal.dim } else { pal.fg });
    }
    b.fill(area.left, top - 1.0, right - area.left, 1.0, rule);
    let pointed = match over.as_ref().map(|h| h.at) { Some(Spot::Cell(c, l)) => Some((c, l)), _ => None };
    let inner = t.levels.len() - 1;
    let mut cut = None;
    for (n, line) in t.lines.iter().enumerate().skip(first.line).take(fits) {
        let y = top + (n - first.line) as f32 * band;
        let sums = line.total || line.open.is_some();
        let tint = if pointed.is_some_and(|p| p.1 == n) { 0.08 } else if sums { 0.04 } else { 0.0 };
        if tint > 0.0 { b.fill(area.left, y, right - area.left, band, mix(pal.bg, pal.fg, tint)); }
        if line.total { b.fill(area.left, y, right - area.left, 1.0, rule); }
        let x = area.left + t.indent(line) as f32 * char_w;
        // On a dashboard its lines stay as they were saved.
        if let Some(open) = line.open.filter(|_| !plot.bare) { b.text(x - 2.0 * char_w, text_y(y), if open { "▾" } else { "▸" }, pal.dim); }
        let name = b.cut(&line.name, (left - char_w - x).max(char_w));
        if name != line.name && pointed.is_some_and(|p| p.1 == n) { cut = Some(y); }
        b.text(x, text_y(y), &name, if line.null { pal.dim } else { pal.fg });
        for c in shown.clone() {
            let x = x_of(c);
            let mut under = mix(pal.bg, pal.fg, tint);
            let cell = line.cell(c);
            if t.shaded && line.depth == inner && !line.total && !t.heads[c].total && let Some(cell) = cell {
                under = plot.shade(pal, cell.at);
                b.fill(x + 1.0, y + 1.0, cell_w - 2.0, band - 2.0, under);
            }
            if b.marks.iter().any(|m| m.holds(Spot::Cell(c, n))) {
                under = mix(under, pal.accent, 0.3);
                b.fill(x, y, cell_w, band, under);
            }
            let Some(cell) = cell else { continue };
            // In the grid's font wherever it is: the digits of a column stand under each other.
            let text = t.text(cell);
            let text = lenz_content::display::field_clip(&text, ((room / char_w).round() as usize).max(1));
            let at = x + cell_w - char_w * (0.5 + field_width(&text) as f32);
            lenz_gpui::text(b.window, b.cx, b.m, at, text_y(y), &text, if under == pal.bg { pal.fg } else { chart::ink(pal, under) });
        }
    }
    let end = top + band * fits.min(t.lines.len() - first.line) as f32;
    // A name with no room for all of it is read here.
    if let (Some(h), Some(y)) = (&over, cut) { tooltip(b, plot, h, (left, y), Area { left: area.left, top, right: area.right, bottom: area.bottom }); }
    Some(Hit::Table { names: area.left, indent: char_w, head: if two { top - band } else { head }, left, top, right, bottom: end, cell: (cell_w, band), first: *first })
}

/// One large value, with its period over it and its change under it.
fn paint_number(b: &mut Brush, plot: &Plot, n: &Number, area: Area) {
    let (pal, line_h) = (b.pal, b.m.line_h);
    b.text(area.left, area.top, plot.drawn_titles().0, pal.dim);
    let body = area.height() - line_h * 1.5;
    let chars = field_width(&n.value).max(1) as f32;
    let large = (area.width() * 0.8 / (chars * 0.6)).min((body - 2.0 * line_h) * 0.6).clamp(b.m.font_size, 96.0);
    let height = large * 1.3;
    let mut y = area.top + line_h * 1.5 + ((body - height - 2.0 * line_h) / 2.0).max(0.0);
    if let Some(label) = &n.label { b.centred(area.left, area.width(), y, label, pal.dim); y += line_h; }
    let m = b.m;
    b.m = lenz_gpui::Metrics { font_size: large, line_h: height, ..m };
    b.centred(area.left, area.width(), y, &n.value, pal.fg);
    b.m = m;
    y += height;
    if let Some(change) = &n.change && y + line_h <= area.bottom + 1.0 { b.centred(area.left, area.width(), y, change, pal.fg); }
}

/// The values under the pointer in a small box beside `at`, kept inside `room`.
fn tooltip(b: &mut Brush, plot: &Plot, h: &chart::Hover, at: (f32, f32), room: Area) {
    if b.dress.quiet { return; }
    let pal = b.pal;
    let line_h = b.m.line_h;
    let rows: Vec<(Option<u32>, String)> = std::iter::once((None, h.label.clone()))
        .chain(h.values.iter().map(|(i, v)| (Some(plot.color(pal, *i)), format!("{}  {v}", plot.name(*i)))))
        .take((room.height() / line_h).max(1.0) as usize)
        .collect();
    let width = rows.iter().map(|(swatch, text)| b.width(text) + if swatch.is_some() { 16.0 } else { 0.0 }).fold(0.0, f32::max) + 16.0;
    let height = rows.len() as f32 * line_h + 8.0;
    let x = if at.0 + 12.0 + width <= room.right { at.0 + 12.0 } else { (at.0 - 12.0 - width).max(room.left) };
    let y = at.1.min(room.bottom - height).max(room.top);
    b.window.paint_quad(gpui::quad(Bounds { origin: point(px(x), px(y)), size: size(px(width), px(height)) }, px(6.0), color(pal.status_bg), px(1.0), color(pal.border), Default::default()));
    for (n, (swatch, text)) in rows.iter().enumerate() {
        let y = y + 4.0 + n as f32 * line_h;
        let mut tx = x + 8.0;
        if let Some(c) = swatch {
            b.swatch(tx, y, *c);
            tx += 16.0;
        }
        b.text(tx, y, text, if n == 0 { pal.dim } else { pal.fg });
    }
}

#[cfg(test)]
mod tests {
    use super::thinned;

    #[test]
    fn a_line_keeps_every_point_that_can_be_seen_and_its_order() {
        assert!(thinned(std::iter::empty(), 1.0).is_empty());
        let few = [(0.0, 5.0), (3.0, 1.0), (9.0, 4.0)];
        assert_eq!(thinned(few.into_iter(), 1.0), few);
        // In one column: the first, the highest, the lowest and the last, as they came.
        let column = [(4.0, 5.0), (4.1, 6.0), (4.2, 9.0), (4.3, 2.0), (4.4, 1.0), (4.5, 3.0), (4.6, 4.0), (5.2, 7.0)];
        assert_eq!(thinned(column.into_iter(), 1.0), [(4.0, 5.0), (4.2, 9.0), (4.4, 1.0), (4.6, 4.0), (5.2, 7.0)]);
        // A denser screen has more columns.
        assert_eq!(thinned(column.into_iter(), 2.0).len(), 6);
        // Many points become at most four for each column, and the extremes stay.
        let many: Vec<(f32, f32)> = (0..50_000).map(|i| (i as f32 / 100.0, (i * 7919 % 1000) as f32)).collect();
        let kept = thinned(many.iter().copied(), 1.0);
        assert!(kept.len() <= 2000, "{}", kept.len());
        assert!(kept.contains(&many[0]) && kept.contains(&many[49_999]) && kept.windows(2).all(|w| w[0].0 <= w[1].0));
        for column in 0..500 {
            let of = |points: &[(f32, f32)]| points.iter().filter(|p| p.0.floor() == column as f32).fold((f32::MAX, f32::MIN), |r, p| (r.0.min(p.1), r.1.max(p.1)));
            assert_eq!(of(&kept), of(&many));
        }
    }
}
