//! A dashboard open in a tab: its charts as they were read, what is pointed at and picked, and where each stands.
use std::{collections::{HashMap, HashSet}, path::PathBuf, sync::Arc, time::{Instant, SystemTime}};

use code_core::text::SnapshotKey;

use super::{Dash, cross::{self, Days, Figure, Figures, Pick}, file::{self, Sheet, Show, Slot, Tile}};
use crate::{GridMove, colors::Colors, chart::{Chart, Hover, Kind, Plot, Shape, Spot, Stack}, mark::Marked, result::{Column, Rows}, saved::Wish, statement::{State, Statement}};

/// What a chart of the dashboard is read from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Source {
    pub(crate) path: PathBuf,
    /// The connection's id.
    pub(crate) connection: String,
    /// The statement with the parameters' values in it.
    pub(crate) sql: String,
    pub(crate) title: String,
    /// The lines above the statement; without any, the chart Lenz would open with.
    pub(crate) wish: Option<Result<Wish, String>>,
}

impl Source {
    pub(crate) fn key(&self) -> (&str, &str) { (&self.connection, &self.sql) }
}

/// One chart, table, list of figures or text of the page.
#[derive(Debug, Default)]
pub struct Cell {
    pub title: String,
    pub show: Show,
    /// Text of its own, under the title.
    pub text: Option<String>,
    pub(crate) source: Option<Source>,
    /// Why it cannot be read, or its last reading's failure: the old picture stays under it.
    pub problem: Option<String>,
    pub(crate) failed: Option<String>,
    /// Its rows and chart, as last read; its plot is of the rows the picks leave.
    pub shown: Option<Statement>,
    /// What `shown` was read with.
    pub(crate) from: Option<(String, String)>,
    /// Its rows are on their way.
    pub reading: bool,
    /// Why the picks do not count for it.
    pub unfiltered: Option<String>,
    pub read: Option<SystemTime>,
    /// Drawn from all its rows.
    whole: Option<Arc<Plot>>,
    /// The rows a list over the whole page shows, as indices.
    pub listed: Vec<usize>,
}

/// How much of the page the adapter shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    /// Lines of text under the heading.
    pub lines: u16,
    /// One chart under another.
    pub narrow: bool,
    /// Lines between charts.
    pub gap: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side { Left, Right, Up, Down }

/// A dashboard open in a tab.
#[derive(Debug)]
pub struct Board {
    pub(crate) key: SnapshotKey,
    /// Its file's text at `key`.
    pub(crate) text: String,
    pub sheet: Sheet,
    /// Why the file as it is now is no dashboard; the page stays as it last was.
    pub problem: Option<String>,
    pub cells: Vec<Cell>,
    pub slots: Vec<Slot>,
    /// The file's text shows above the page.
    pub text_shown: bool,
    /// The pane it stands in: it stays there while the other pane of a split shows the file's text.
    pub(crate) pane: u8,
    pub editing: bool,
    /// The chart that has the keys.
    pub selected: usize,
    /// That chart alone over the page: `Some(true)`, its rows.
    pub full: Option<bool>,
    pub picks: Vec<Pick>,
    /// What is pointed at.
    pub at: Option<(usize, Spot)>,
    days: Option<Days>,
    pub scroll: u16,
    /// The first row a list over the whole page shows.
    pub top: usize,
    pub view: View,
    /// A size being dragged.
    pub(crate) sizing: Option<(usize, u8, u16)>,
    /// The connections the user agreed to read.
    pub(crate) allowed: HashSet<String>,
    /// What the user is asked before the first reading.
    pub asks: Option<String>,
    /// When it is read again by itself.
    pub(crate) due: Option<Instant>,
    /// Which colour a value of a column has, over the whole page.
    tints: HashMap<(String, String), usize>,
    /// The parameters its charts name, those its file does not have yet included.
    pub(crate) wanted: Vec<String>,
}

/// The least lines and columns the page is drawn in; below, a list of its charts.
pub const LEAST: (u16, u16) = (40, 12);

impl Board {
    /// The connection of the selected chart, or of the first that has one.
    #[cfg(all(feature = "ai", unix))]
    pub(crate) fn connection(&self) -> Option<&str> { self.cells.get(self.selected).into_iter().chain(&self.cells).find_map(|c| c.source.as_ref()).map(|s| s.connection.as_str()) }

    pub(crate) fn new(key: SnapshotKey) -> Self {
        Self { key, text: String::new(), sheet: Sheet::default(), problem: None, cells: Vec::new(), slots: Vec::new(), text_shown: false, pane: 0, editing: false, selected: 0, full: None, picks: Vec::new(), at: None, days: None,
            scroll: 0, top: 0, view: View { lines: 0, narrow: false, gap: 1 }, sizing: None, allowed: HashSet::new(), asks: None, due: None, tints: HashMap::new(), wanted: Vec::new() }
    }

    /// Lines the whole page takes.
    pub fn lines(&self) -> u16 { self.slots.iter().map(|s| s.y.saturating_add(s.height)).max().unwrap_or(0) }

    /// The page again after its charts, their sizes or the room changed.
    pub(crate) fn place(&mut self) {
        let mut tiles = std::borrow::Cow::Borrowed(self.sheet.tiles.as_slice());
        if let Some((i, width, height)) = self.sizing && let Some(t) = tiles.to_mut().get_mut(i) { (t.width, t.height) = (width, height); }
        self.slots = file::slots(&tiles, self.view.narrow, self.view.gap);
        self.scroll = self.scroll.min(self.lines().saturating_sub(self.view.lines));
        self.selected = self.selected.min(self.cells.len().saturating_sub(1));
    }

    /// Scrolls no further than it takes to show the selected chart.
    pub(crate) fn reveal(&mut self) {
        let Some(s) = self.slots.get(self.selected) else { return };
        let end = s.y.saturating_add(s.height);
        if s.y < self.scroll || s.height >= self.view.lines { self.scroll = s.y; } else if end > self.scroll.saturating_add(self.view.lines) { self.scroll = end - self.view.lines; }
        self.scroll = self.scroll.min(self.lines().saturating_sub(self.view.lines));
    }

    /// The chart next to `i` on `side`.
    pub fn beside(&self, i: usize, side: Side) -> Option<usize> {
        let me = self.slots.get(i)?;
        let across = |s: &Slot| u16::from((s.x + s.width).min(me.x + me.width)).saturating_sub(s.x.max(me.x).into());
        let along = |s: &Slot| (s.y + s.height).min(me.y + me.height).saturating_sub(s.y.max(me.y));
        self.slots.iter().filter(|s| s.tile != i).filter_map(|s| {
            // How far it is, and how much of this one's side it does not cover.
            let far = match side {
                Side::Left if s.x + s.width <= me.x && along(s) > 0 => (u16::from(me.x - s.x - s.width), me.height - along(s)),
                Side::Right if s.x >= me.x + me.width && along(s) > 0 => (u16::from(s.x - me.x - me.width), me.height - along(s)),
                Side::Up if s.y + s.height <= me.y && across(s) > 0 => (me.y - s.y - s.height, u16::from(me.width) - across(s)),
                Side::Down if s.y >= me.y + me.height && across(s) > 0 => (s.y - me.y - me.height, u16::from(me.width) - across(s)),
                _ => return None,
            };
            Some((far, s.tile))
        }).min().map(|(_, tile)| tile)
    }

    /// The change that drops chart `from` on chart `on`, at `across` and `down` of it (0 to 1): on its right or lower part
    /// beside or below it, else in its place. `None`: after the last, on a row of its own.
    pub fn dropped(&self, from: usize, on: Option<(usize, f32, f32)>) -> Option<file::Change> {
        let Some((to, across, down)) = on else { return (from + 1 < self.cells.len()).then_some(file::Change::Move { from, to: self.cells.len(), place: file::Place::Row }) };
        if from == to || to >= self.cells.len() { return None; }
        let after = |place| file::Change::Move { from, to: to + 1, place };
        Some(if across > 0.75 { after(file::Place::Beside) } else if down > 0.7 { after(file::Place::Below) } else { file::Change::Swap(from, to) })
    }

    /// Takes the page of `sheet`: what is read already stays with its chart.
    pub(crate) fn take(&mut self, sheet: Sheet, sources: Vec<Result<Source, String>>) {
        let mut old = std::mem::take(&mut self.cells);
        // A chart is known by its file and how it is shown; one shown twice, by its order.
        for (tile, source) in sheet.tiles.iter().zip(sources) {
            let fits = |c: &Cell| source.as_ref().ok().zip(c.source.as_ref()).is_some_and(|(a, b)| a.path == b.path && a.connection == b.connection) && c.show == tile.show;
            let at = old.iter().position(|c| fits(c) && source.as_ref().is_ok_and(|s| c.source.as_ref().is_some_and(|o| o.sql == s.sql))).or_else(|| old.iter().position(fits));
            let mut cell = at.map(|i| old.remove(i)).unwrap_or_default();
            let was = cell.source.take();
            cell.show = tile.show;
            cell.text = tile.text.clone();
            let given = |tile: &Tile| tile.title.clone().filter(|t| !t.is_empty());
            match source {
                Ok(source) => {
                    cell.title = given(tile).unwrap_or_else(|| source.title.clone());
                    cell.problem = None;
                    let redraw = was.as_ref().is_some_and(|w| w.wish != source.wish);
                    cell.source = Some(source);
                    if redraw { cell.chart(); }
                }
                Err(_) if tile.file.is_none() => (cell.title, cell.problem) = (given(tile).unwrap_or_default(), None),
                Err(why) => {
                    cell.title = given(tile).unwrap_or_else(|| tile.file.as_deref().map_or(String::new(), |f| PathBuf::from(f).file_stem().unwrap_or_default().to_string_lossy().into_owned()));
                    cell.problem = Some(why);
                }
            }
            self.cells.push(cell);
        }
        self.sheet = sheet;
        self.place();
        // Picks and the pointer are by the charts' places, which may have changed.
        self.at = None;
        self.days = None;
        self.full = self.full.filter(|_| !self.cells.is_empty());
        self.picks.retain(|p| self.cells.get(p.tile).is_some_and(|c| c.shown.is_some()));
        self.draw();
    }

    /// Gives every chart read with `key` its rows, or why there are none.
    pub(crate) fn arrived(&mut self, key: (&str, &str), read: Result<&Arc<Rows>, &str>, id: u64, at: Instant) {
        for cell in self.cells.iter_mut().filter(|c| c.source.as_ref().is_some_and(|s| s.key() == key)) {
            cell.reading = false;
            match read {
                Ok(rows) => {
                    let mut s = Statement::new(id, 0..0, key.1.to_owned(), at);
                    (s.state, s.rows) = (State::Done, rows.clone());
                    s.reorder();
                    cell.shown = Some(s);
                    (cell.from, cell.failed, cell.read) = (Some((key.0.to_owned(), key.1.to_owned())), None, Some(SystemTime::now()));
                    cell.chart();
                }
                Err(why) => cell.failed = Some(why.to_owned()),
            }
        }
        self.draw();
    }

    /// Draws every chart again: from the rows the picks leave, those of the same dates in one column over the same ones,
    /// and each value in its own colour.
    pub(crate) fn draw(&mut self) {
        // Charts whose place is the same column share its dates.
        let mut columns: HashMap<(u8, u8), Vec<usize>> = HashMap::new();
        for s in &self.slots { columns.entry((s.x, s.width)).or_default().push(s.tile); }
        for tiles in columns.values() {
            let drawn: Vec<usize> = tiles.iter().copied().filter(|t| self.cells.get(*t).is_some_and(|c| c.show == Show::Chart && c.whole.is_some())).collect();
            let plots: Vec<Arc<Plot>> = drawn.iter().filter_map(|t| self.cells[*t].whole.clone()).collect();
            let spans = cross::shared(&plots.iter().map(Arc::as_ref).collect::<Vec<_>>());
            for (t, span) in drawn.into_iter().zip(spans) { if let Some(chart) = self.cells[t].shown.as_mut().and_then(|s| s.chart.as_mut()) { chart.span = span; } }
        }
        for i in 0..self.cells.len() {
            let picks: Vec<&Pick> = self.picks.iter().filter(|p| p.tile != i).collect();
            let cell = &mut self.cells[i];
            let Some(s) = &mut cell.shown else { continue };
            let all: Vec<usize> = (0..s.rows.len()).collect();
            cell.unfiltered = None;
            s.order = if picks.is_empty() { all }
                else if s.rows.truncated || s.rows.more || s.rows.cut { cell.unfiltered = Some("only part of its rows are here, so not filtered".into()); all }
                else {
                    let (order, missing) = cross::left(&s.rows, &all, picks.into_iter());
                    cell.unfiltered = missing.map(|name| format!("no {name} column, so not filtered"));
                    order
                };
            s.plot = s.chart.as_ref().map(|c| {
                let mut plot = c.plot(&s.rows, &s.order);
                let of = c.split().and_then(|at| s.rows.columns().get(at)).or_else(|| s.rows.columns().get(c.x).filter(|_| matches!(plot.shape, Shape::Slices(_)))).map_or(String::new(), |c| c.name.to_lowercase());
                plot.bare = true;
                let tile = self.sheet.tiles.get(i);
                let colors = tile.and_then(|t| t.colors).or(Some(c.colors).filter(|c| *c != Colors::Theme)).unwrap_or(self.sheet.colors);
                plot.paint(colors, &[&self.sheet.inks, &c.inks, tile.map_or(&Vec::new(), |t| &t.inks)]);
                if let Some(whole) = &cell.whole { plot.tint = tint(&mut self.tints, &of, whole, &plot); }
                Arc::new(plot)
            });
            cell.listed = Vec::new();
        }
        if self.full == Some(true) { self.list(); }
    }

    /// The rows Show These Rows lists: those behind what is picked in the chart, else those it draws.
    pub(crate) fn list(&mut self) {
        let i = self.selected;
        let Some(cell) = self.cells.get_mut(i) else { return };
        let Some(s) = &cell.shown else { return };
        let mut rows: Vec<usize> = match (&s.chart, &s.plot) {
            (Some(chart), Some(plot)) => self.picks.iter().filter(|p| p.tile == i).flat_map(|p| crate::mark::rows_behind(chart, plot, &p.mark, &s.rows, &s.order)).map(|r| r as usize).collect(),
            _ => Vec::new(),
        };
        rows.sort_unstable();
        rows.dedup();
        cell.listed = if rows.is_empty() { s.order.clone() } else { rows };
        self.top = 0;
    }

    /// Points at `at`, or at nothing.
    pub(crate) fn point(&mut self, at: Option<(usize, Spot)>) {
        self.at = at.filter(|(i, spot)| self.plot(*i).is_some_and(|p| p.hover(*spot).is_some()));
        self.days = self.at.and_then(|(i, spot)| { let p = self.plot(i)?; p.days_at(p.hover(spot)?.at) });
    }

    pub fn plot(&self, i: usize) -> Option<&Arc<Plot>> { self.cells.get(i)?.shown.as_ref()?.plot.as_ref() }

    /// What is pointed at in chart `i`: there, or the same dates as elsewhere.
    pub fn hover(&self, i: usize) -> Option<Hover> {
        let plot = self.plot(i)?;
        match self.at {
            Some((tile, spot)) if tile == i => plot.hover(spot),
            _ => plot.hover(plot.on_days(self.days?)?.to),
        }
    }

    /// The places picked in chart `i`: the rest of it is dimmed.
    pub fn marks(&self, i: usize) -> Vec<Marked> { self.picks.iter().filter(|p| p.tile == i).map(|p| p.mark).collect() }

    /// Chart `i`'s figures: at what is pointed at anywhere, else at the last whole period.
    pub fn figures(&self, i: usize) -> Option<Figures> {
        let s = self.cells.get(i)?.shown.as_ref()?;
        if let Some(plot) = &s.plot {
            let now = SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() / 86_400.0);
            return Some(plot.figures(self.days, now));
        }
        let row = s.rows.rows().get(*s.order.first()?)?;
        let columns = s.rows.columns();
        let list: Vec<Figure> = columns.iter().zip(row).map(|(c, v)| Figure { name: c.name.clone(), value: cross::grouped(&v.display()), change: None }).collect();
        Some(Figures { of: None, against: None, more: list.len().saturating_sub(cross::FIGURES), list: list.into_iter().take(cross::FIGURES).collect() })
    }

    /// Beside chart `i`'s title: what is pointed at, else what it shows and what it leaves out.
    pub fn line(&self, i: usize) -> String {
        let Some(cell) = self.cells.get(i) else { return String::new() };
        let mut parts = Vec::new();
        if cell.show == Show::Chart && let Some(h) = self.hover(i) && let Some(plot) = self.plot(i) {
            let named = !matches!(plot.shape, Shape::Axes) || h.values.len() < 2;
            parts.push(h.label);
            parts.extend(h.values.into_iter().map(|(n, v)| { let v = cross::grouped(&v); if named { v } else { format!("{} {v}", plot.name(n)) } }));
            return parts.join(" · ");
        }
        let Some(s) = &cell.shown else { return if cell.reading { "Reading…".into() } else { String::new() } };
        match (cell.show, &s.plot) {
            (Show::Chart, Some(plot)) if plot.problem.is_none() => parts.extend([&plot.titles.0, &plot.titles.1].into_iter().filter(|t| !t.is_empty()).cloned()),
            (Show::Figures, _) => if let Some(f) = self.figures(i) && let Some(of) = f.of { parts.push(f.against.map_or(of.clone(), |a| format!("{of}, change from {a}"))); },
            (Show::Table, _) => parts.push(format!("{} {}", cross::grouped(&s.order.len().to_string()), if s.order.len() == 1 { "row" } else { "rows" })),
            _ => {}
        }
        if s.rows.truncated || s.rows.cut { parts.push(format!("first {} rows only", cross::grouped(&s.rows.len().to_string()))); }
        parts.extend(cell.unfiltered.clone());
        parts.join(" · ")
    }

    /// Why chart `i` draws nothing, or its picture is an old one; whether there is a picture under it.
    pub fn trouble(&self, i: usize) -> Option<(String, bool)> {
        let cell = self.cells.get(i)?;
        let old = cell.shown.is_some();
        if let Some(why) = cell.problem.as_ref().or(cell.failed.as_ref()) { return Some((why.clone(), old)); }
        let s = cell.shown.as_ref()?;
        if let Some(why) = s.saved.as_ref().and_then(|s| s.problem.clone()) { return Some((why, false)); }
        if s.order.is_empty() { return Some((if s.rows.is_empty() { "No rows" } else { "No rows of what is picked" }.into(), false)); }
        if cell.show == Show::Chart { return s.plot.as_ref()?.problem.map(|why| (why.to_owned(), false)); }
        None
    }

    /// When its rows were read, the oldest of them: "Read 14:02"; or how many are on their way.
    pub fn status(&self) -> String {
        let (reading, all) = (self.cells.iter().filter(|c| c.reading).count(), self.cells.iter().filter(|c| c.source.is_some()).count());
        if reading > 0 { return if all == 1 { "Reading…".into() } else { format!("Reading {} of {all}…", all - reading + 1) }; }
        let every = self.sheet.refresh.map_or(String::new(), |n| format!(", every {}", minutes(n)));
        self.cells.iter().filter_map(|c| c.read).min().map_or(String::new(), |t| format!("Read {}{every}", clock(t)))
    }

    /// The heading's controls for the values its charts take: a name and its value, `None` while it has none.
    pub fn values(&self) -> Vec<(&str, Option<&str>)> {
        let given = &self.sheet.parameters;
        let mut all: Vec<_> = given.iter().map(|p| (p.name.as_str(), Some(if p.value.is_empty() { "All" } else { p.value.as_str() }))).collect();
        let period = given.iter().any(|p| p.takes == file::Takes::Period);
        all.extend(self.wanted.iter().filter(|w| !given.iter().any(|p| p.name == **w) && !(period && matches!(w.as_str(), "from" | "to"))).map(|w| (w.as_str(), None)));
        all
    }

    /// The commands at the heading's end, the last the most wanted.
    pub fn commands(&self) -> &'static [Dash] {
        match (self.full.is_some(), self.editing) {
            (true, _) => &[Dash::TileColors, Dash::Rows, Dash::Query, Dash::Back],
            (_, true) => &[Dash::AddText, Dash::AddChart, Dash::EditLayout],
            _ if self.cells.is_empty() => &[Dash::Text, Dash::AddText, Dash::AddChart],
            _ => &[Dash::Text, Dash::Refresh, Dash::EditLayout],
        }
    }

    /// The commands on chart `i`'s own line.
    pub fn tile_commands(&self, i: usize) -> Vec<Dash> {
        let query = self.cells.get(i).is_some_and(|c| c.source.is_some());
        let all = if self.editing { super::TILE_LAYOUT } else { super::TILE };
        all.iter().filter(|d| query || !matches!(d, Dash::Full | Dash::Rows | Dash::Query | Dash::Show | Dash::TileColors)).cloned().collect()
    }

    /// The word on `d`'s control as the dashboard is now.
    pub fn word(&self, d: &Dash) -> &'static str {
        match d { Dash::EditLayout if self.editing => "Done", Dash::Text if self.text_shown => "Hide Code", Dash::Rows if self.full == Some(true) => "Chart", other => other.word() }
    }

    /// The keys the page has now, for the status line.
    pub fn keys(&self) -> &'static [(&'static str, &'static str)] {
        match (self.full, self.editing) {
            (Some(true), _) => &[("↑↓", "rows"), ("r", "chart"), ("o", "query"), ("Esc", "dashboard")],
            (Some(false), _) => &[("←→", "places"), ("Space", "filter"), ("r", "rows"), ("o", "query"), ("Esc", "dashboard")],
            (_, true) => &[("Shift+arrows", "move"), ("+ -", "width"), ("> <", "height"), ("b", "place"), ("s", "show as"), ("Del", "remove"), ("e", "done")],
            _ if self.cells.is_empty() => &[("t", "code")],
            _ if self.picks.is_empty() => &[("arrows", "charts"), ("Enter", "whole page"), ("r", "rows"), ("o", "query"), ("F5", "refresh"), ("e", "edit layout"), ("t", "text")],
            _ => &[("arrows", "charts"), ("Enter", "whole page"), ("r", "rows"), ("o", "query"), ("F5", "refresh"), ("e", "edit layout"), ("x", "all rows")],
        }
    }

    /// The names of chart `i`'s series, to be drawn over it with their colours.
    pub fn legend(&self, i: usize) -> Vec<(usize, &str)> {
        let Some(plot) = self.plot(i).filter(|p| p.shape == Shape::Axes && p.series.len() > 1 && p.second.is_none() && p.problem.is_none()) else { return Vec::new() };
        plot.series.iter().enumerate().map(|(i, s)| (i, s.name.as_str())).collect()
    }

    /// Whether a series named over chart `i` is among what is picked in it, when something is.
    pub fn series_on(&self, i: usize, series: usize) -> bool { let mut marks = self.picks.iter().filter(|p| p.tile == i).map(|p| p.mark).peekable(); marks.peek().is_none() || marks.any(|m| m.series.is_none_or(|s| s == series)) }

    /// What an empty dashboard says.
    pub const EMPTY: [&str; 2] = ["This dashboard has no charts yet.", "Add Chart… lists the saved ones. To save one, run a query, show its chart and choose Save Chart…"];

    pub fn title(&self) -> &str { if self.sheet.title.is_empty() { "Dashboard" } else { &self.sheet.title } }

    /// Moves the selection, or the place pointed at in a chart over the whole page; whether anything moved.
    pub(crate) fn go(&mut self, to: GridMove) {
        match (self.full, to) {
            (Some(true), _) => {
                let (n, page) = (self.cells.get(self.selected).map_or(0, |c| c.listed.len()), usize::from(self.view.lines.saturating_sub(1)));
                let last = n.saturating_sub(page);
                self.top = match to { GridMove::Up => self.top.saturating_sub(1), GridMove::Down => self.top + 1, GridMove::PageUp(_) => self.top.saturating_sub(page), GridMove::PageDown(_) => self.top + page, GridMove::First => 0, GridMove::Last => last, _ => self.top }.min(last);
            }
            (Some(false), _) => {
                let i = self.selected;
                let from = self.at.filter(|(t, _)| *t == i).map(|(_, s)| Marked::at(s));
                let next = self.plot(i).and_then(|p| p.step(from, to, false));
                if let Some(m) = next { self.point(Some((i, m.to))); }
            }
            (None, _) => {
                let side = match to { GridMove::Up => Side::Up, GridMove::Down => Side::Down, GridMove::Left => Side::Left, GridMove::Right => Side::Right,
                    GridMove::PageUp(_) => { self.scroll = self.scroll.saturating_sub(self.view.lines.max(1)); return }
                    GridMove::PageDown(_) => { self.scroll = self.scroll.saturating_add(self.view.lines.max(1)).min(self.lines().saturating_sub(self.view.lines)); return }
                    GridMove::First => { self.selected = 0; self.reveal(); return }
                    GridMove::Last => { self.selected = self.cells.len().saturating_sub(1); self.reveal(); return } };
                // In one column, left and right are the one before and after.
                let next = self.beside(self.selected, side).or(match side { Side::Left => self.selected.checked_sub(1), Side::Right => Some(self.selected + 1).filter(|i| *i < self.cells.len()), _ => None });
                if let Some(i) = next { self.selected = i; }
                self.reveal();
            }
        }
    }
}

impl Cell {
    /// The chart of its lines for the rows read, or the figures' and table's own.
    fn chart(&mut self) {
        let Some(s) = &mut self.shown else { return };
        (s.chart, s.plot, s.saved, self.whole) = (None, None, None, None);
        s.order = (0..s.rows.len()).collect();
        let wish = self.source.as_ref().and_then(|s| s.wish.clone()).unwrap_or(Ok(Wish::default()));
        if self.show == Show::Table || s.rows.is_empty() { return; }
        match wish.and_then(|w| w.on(s)) {
            Ok(chart) if self.show == Show::Figures => s.chart = dated(chart, s),
            Ok(chart) => s.chart = Some(chart),
            // Figures of one row need no chart.
            Err(_) if self.show == Show::Figures => {}
            Err(why) => s.saved = Some(Box::new(crate::saved::Saved { title: String::new(), wish: Err(why.clone()), head: String::new(), problem: Some(why) })),
        }
        self.whole = s.chart.as_ref().map(|c| Arc::new(c.plot(&s.rows, &s.order)));
    }

    pub fn columns(&self) -> &[Column] { self.shown.as_ref().map_or(&[], |s| s.rows.columns()) }
}

/// Every measure over the dates of `chart`, for figures; `None` without dates, where the first row is the figures.
fn dated(chart: Chart, s: &Statement) -> Option<Chart> {
    let all = s.first_chart();
    let mut ys = chart.ys.clone();
    ys.extend(all.ys.into_iter().filter(|y| !chart.ys.contains(y)).collect::<Vec<_>>());
    ys.extend((0..s.rows.columns().len()).filter(|y| s.rows.only_numbers(*y) && *y != chart.x && !ys.contains(y) && !s.is_key(*y)).collect::<Vec<_>>());
    let chart = Chart { kind: Kind::Line, ys, series: None, stack: Stack::Beside, value: crate::chart::Measure::Auto, span: None, ..chart };
    let plot = chart.plot(&s.rows, &s.order);
    ((plot.dates || plot.period.is_some()) && s.rows.len() > 1).then_some(chart)
}

/// The colour of each part of `plot`: the one its value has over the page, the first free one for a new value.
fn tint(known: &mut HashMap<(String, String), usize>, of: &str, whole: &Plot, plot: &Plot) -> Vec<usize> {
    let parts = |p: &Plot| -> Vec<(String, bool)> { match &p.shape { Shape::Slices(s) => s.slices.iter().map(|s| (s.name.clone(), s.other)).collect(), _ => p.series.iter().map(|s| (s.name.clone(), s.other)).collect() } };
    let all = parts(whole);
    // One series alone is the accent, whatever it is.
    if all.len() < 2 { return Vec::new(); }
    let taken = |known: &HashMap<(String, String), usize>, among: &[(String, bool)]| among.iter().filter_map(|(n, _)| known.get(&(of.to_owned(), n.clone())).copied()).collect::<HashSet<_>>();
    for (name, other) in &all {
        let key = (of.to_owned(), name.clone());
        if *other || known.contains_key(&key) { continue; }
        // One no value of the column has, else one no value beside it here has.
        let (everywhere, here) = (known.iter().filter(|(k, _)| k.0 == of).map(|(_, c)| *c).collect::<HashSet<_>>(), taken(known, &all));
        let free = (0..crate::chart::COLORS).find(|c| !everywhere.contains(c)).or_else(|| (0..crate::chart::COLORS).find(|c| !here.contains(c))).unwrap_or(0);
        known.insert(key, free);
    }
    parts(plot).iter().enumerate().map(|(i, (n, _))| known.get(&(of.to_owned(), n.clone())).copied().unwrap_or(i)).collect()
}

pub(crate) fn minutes(n: u16) -> String { match n { 1 => "minute".into(), 60 => "hour".into(), n => format!("{n} minutes") } }

/// The time of day here.
fn clock(t: SystemTime) -> String { jiff::Zoned::try_from(t).map_or(String::new(), |z| format!("{:02}:{:02}", z.hour(), z.minute())) }

/// Today here, in days since 1970-01-01.
pub(crate) fn today() -> i64 {
    let day = jiff::Zoned::now().date();
    crate::dates::date(&format!("{:04}-{:02}-{:02}", day.year(), day.month(), day.day())).map_or(0, |d| d as i64)
}
