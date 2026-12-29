//! A dashboard's file: TOML that lists its charts in reading order, how each is placed, and its parameters. Edits keep
//! the file's comments, order and what Lenz does not know.
//!
//! ```toml
//! [lenz-dashboard]
//! title = "Shop sales"
//!
//! [[chart]]
//! file = "../consoles/shop/charts/Revenue by country.sql"
//! width = 7     # of 12
//! height = 14   # in lines of text
//!
//! [[chart]]
//! file = "../consoles/shop/charts/Orders.sql"
//! place = "below"
//! ```
use std::collections::BTreeMap;

use serde::Deserialize;
use toml_edit::{DocumentMut, Item, Table, value};

use crate::colors::{Colors, Hue, Named};

/// The table that makes a TOML file a dashboard.
pub const HEAD: &str = "lenz-dashboard";
/// The page's columns, and the fewest a chart takes.
pub const COLUMNS: u8 = 12;
pub const MIN_WIDTH: u8 = 2;
const WIDTH: u8 = 6;
/// A chart's height in lines of text under its title.
pub const HEIGHTS: (u16, u16) = (2, 60);
const HEIGHT: u16 = 12;
const TEXT_HEIGHT: u16 = 3;
/// How often it can be read again by itself, in minutes.
pub const EVERY: [u16; 4] = [1, 5, 15, 60];

/// What a place on the page shows of its file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Show {
    #[default]
    Chart,
    Table,
    /// Each measure at the period pointed at, or the last whole one, and its change from the one before.
    Figures,
}

impl Show {
    pub const ALL: [Show; 3] = [Show::Chart, Show::Table, Show::Figures];
    pub fn word(self) -> &'static str { match self { Show::Chart => "chart", Show::Table => "table", Show::Figures => "figures" } }
    pub fn label(self) -> &'static str { match self { Show::Chart => "Chart", Show::Table => "Table", Show::Figures => "Figures" } }
}

/// Where a chart stands against the one before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// At its right, where there is room; else it starts a row.
    #[default]
    Beside,
    /// Under it, in its column.
    Below,
    /// At the start of a row.
    Row,
}

impl Place {
    pub(crate) const ALL: [Place; 3] = [Place::Beside, Place::Below, Place::Row];
    pub fn word(self) -> &'static str { match self { Place::Beside => "beside", Place::Below => "below", Place::Row => "row" } }
    pub fn label(self) -> &'static str { match self { Place::Beside => "Beside", Place::Below => "Below", Place::Row => "New Row" } }
    pub fn next(self) -> Self { Self::ALL[(self as usize + 1) % 3] }
}

/// One place on the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The saved chart's file, from the dashboard's folder; `None`: `text` alone.
    pub file: Option<String>,
    pub text: Option<String>,
    pub title: Option<String>,
    /// The connection's name, for a chart outside Lenz SQL's own folders.
    pub connection: Option<String>,
    pub width: u8,
    pub height: u16,
    pub place: Place,
    pub show: Show,
    /// Its own colours here; `None`: the chart's, else the dashboard's.
    pub colors: Option<Colors>,
    pub inks: Named,
}

impl Tile {
    /// `file`, or a text, as a file that says no more has it.
    pub fn of(file: Option<String>) -> Self {
        let height = if file.is_none() { TEXT_HEIGHT } else { HEIGHT };
        Self { file, text: None, title: None, connection: None, width: WIDTH, height, place: Place::default(), show: Show::default(), colors: None, inks: Named::new() }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Takes {
    #[default]
    Text,
    Number,
    Date,
    List,
    /// Gives `:from` and `:to`.
    Period,
}

impl Takes {
    pub const ALL: [Takes; 5] = [Takes::Text, Takes::Number, Takes::Date, Takes::List, Takes::Period];
    pub fn word(self) -> &'static str { match self { Takes::Text => "text", Takes::Number => "number", Takes::Date => "date", Takes::List => "list", Takes::Period => "period" } }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: String,
    pub takes: Takes,
    /// A list's choices.
    pub values: Vec<String>,
    /// Empty: none, `NULL` in the SQL.
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub title: String,
    /// Minutes between readings while it is in front.
    pub refresh: Option<u16>,
    /// The colours of the charts with none of their own.
    pub colors: Colors,
    /// The same in every chart, but one that says otherwise.
    pub inks: Named,
    pub parameters: Vec<Parameter>,
    pub tiles: Vec<Tile>,
}

#[derive(Deserialize)]
struct RawFile {
    #[serde(rename = "lenz-dashboard")]
    head: RawHead,
    #[serde(default)]
    parameter: Vec<RawParameter>,
    #[serde(default)]
    chart: Vec<RawTile>,
}

#[derive(Deserialize)]
struct RawHead { title: Option<String>, refresh: Option<i64>, #[serde(default)] colors: Colors, #[serde(default)] color: BTreeMap<String, Hue> }

#[derive(Deserialize)]
struct RawParameter { name: String, #[serde(default)] kind: Takes, #[serde(default)] values: Vec<toml::Value>, value: Option<toml::Value> }

#[derive(Deserialize)]
struct RawTile { file: Option<String>, text: Option<String>, title: Option<String>, connection: Option<String>, width: Option<i64>, height: Option<i64>, #[serde(default)] place: Place, #[serde(default)] show: Show, colors: Option<Colors>, #[serde(default)] color: BTreeMap<String, Hue> }

/// Whether `text` says it is a dashboard, before it is read as one.
pub fn is_dashboard(text: &str) -> bool { text.lines().any(|l| l.trim_start().strip_prefix('[').and_then(|l| l.trim_start().strip_prefix(HEAD)).is_some_and(|l| l.trim_start().starts_with(']'))) }

/// The dashboard in `text`, or why it is none, with the line.
pub fn parse(text: &str) -> Result<Sheet, String> {
    let raw: RawFile = toml::from_str(text).map_err(|e| {
        let line = e.span().map(|s| text.get(..s.start).unwrap_or_default().matches('\n').count() + 1);
        let why = e.message().lines().next().unwrap_or_default().to_owned();
        line.map_or(why.clone(), |n| format!("Line {n}: {why}"))
    })?;
    let plain = |v: toml::Value| match v { toml::Value::String(s) => s, other => other.to_string() };
    let within = |n: Option<i64>, or: i64, lo: i64, hi: i64| n.unwrap_or(or).clamp(lo, hi);
    Ok(Sheet {
        title: raw.head.title.unwrap_or_default(),
        refresh: raw.head.refresh.and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0),
        colors: raw.head.colors,
        inks: raw.head.color.into_iter().collect(),
        parameters: raw.parameter.into_iter().map(|p| Parameter { name: p.name, takes: p.kind, values: p.values.into_iter().map(plain).collect(), value: p.value.map(plain).unwrap_or_default() }).collect(),
        tiles: raw.chart.into_iter().map(|t| {
            let height = if t.file.is_none() { TEXT_HEIGHT } else { HEIGHT };
            Tile { width: within(t.width, WIDTH.into(), MIN_WIDTH.into(), COLUMNS.into()) as u8, height: within(t.height, height.into(), HEIGHTS.0.into(), HEIGHTS.1.into()) as u16,
                file: t.file, text: t.text, title: t.title, connection: t.connection, place: t.place, show: t.show, colors: t.colors, inks: t.color.into_iter().collect() }
        }).collect(),
    })
}

/// Where a chart goes: its place along the page's columns, and down it in lines, its title's line included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot { pub tile: usize, pub x: u8, pub width: u8, pub y: u16, pub height: u16 }

/// The charts on the page, `gap` lines between them; `narrow`: one under another. None overlap, and all are in the
/// page's columns.
pub fn slots(tiles: &[Tile], narrow: bool, gap: u16) -> Vec<Slot> {
    let (mut out, mut x, mut top, mut bottom) = (Vec::<Slot>::with_capacity(tiles.len()), 0, 0, 0);
    // The column of the one before: its place, width, and where its next chart starts.
    let mut column: Option<(u8, u8, u16)> = None;
    for (tile, t) in tiles.iter().enumerate() {
        let height = t.height.saturating_add(1);
        let (at, width, y) = match column {
            Some((at, width, next)) if t.place == Place::Below || narrow => (at, width, next),
            _ => {
                let width = if narrow { COLUMNS } else { t.width };
                if column.is_none() || t.place == Place::Row || x + width > COLUMNS {
                    if column.is_some() { top = bottom + gap; }
                    x = 0;
                }
                let at = x;
                x += width;
                (at, width, top)
            }
        };
        out.push(Slot { tile, x: at, width, y, height });
        bottom = bottom.max(y.saturating_add(height));
        column = Some((at, width, y.saturating_add(height).saturating_add(gap)));
    }
    out
}

/// A change of the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// The charts at two places change places; each place keeps its size.
    Swap(usize, usize),
    /// The chart goes before place `to` of the others, standing there as `place` says.
    Move { from: usize, to: usize, place: Place },
    Remove(usize),
    Width(usize, u8),
    Height(usize, u16),
    Place(usize, Place),
    Show(usize, Show),
    /// A chart file at the end.
    Add { file: String, connection: Option<String> },
    Text(usize, String),
    Refresh(Option<u16>),
    /// The palette of the chart at a place, or of the whole dashboard.
    Colors(Option<usize>, Option<Colors>),
    /// The colour of a part named so, there or in the whole dashboard.
    Ink(Option<usize>, String, Option<Hue>),
    Values(Vec<Parameter>),
}

/// What belongs to a place rather than the chart in it.
const PLACES: [&str; 3] = ["width", "height", "place"];

/// `text` with `change` made in it, or `None` when it has no such chart.
pub fn changed(text: &str, change: &Change) -> Option<String> {
    let mut doc: DocumentMut = text.parse().ok()?;
    let charts = |doc: &mut DocumentMut| -> Option<Vec<Table>> { Some(doc.get("chart")?.as_array_of_tables()?.iter().cloned().collect()) };
    let set = |doc: &mut DocumentMut, i: usize, key: &str, item: Option<Item>| -> Option<()> {
        let table = doc.get_mut("chart")?.as_array_of_tables_mut()?.get_mut(i)?;
        match item { Some(item) => put(table, key, item), None => { table.remove(key); } }
        Some(())
    };
    match change {
        Change::Swap(a, b) => {
            let mut list = charts(&mut doc)?;
            if a == b || list.len() <= *a.max(b) { return None; }
            let places = |t: &Table| PLACES.map(|k| t.get(k).cloned());
            let (at, to) = (places(&list[*a]), places(&list[*b]));
            list.swap(*a, *b);
            for (i, was) in [(*a, at), (*b, to)] {
                for (key, item) in PLACES.iter().zip(was) { match item { Some(item) => put(&mut list[i], key, item), None => { list[i].remove(key); } } }
            }
            // Each keeps the comments above it, but the first line after the head's gap is the place's.
            rewrite(&mut doc, list)?;
        }
        Change::Move { from, to, place } => {
            let mut list = charts(&mut doc)?;
            if *from >= list.len() || *to > list.len() { return None; }
            // The one that stood under it, or started its row after it, stays where it was.
            let gone = list.remove(*from);
            if let Some(next) = list.get_mut(*from) && word(next, "place") == Some("below") && word(&gone, "place") != Some("below") {
                match gone.get("place").cloned() { Some(p) => put(next, "place", p), None => { next.remove("place"); } }
                if let Some(width) = gone.get("width").cloned() { put(next, "width", width); }
            }
            let to = if to > from { to - 1 } else { *to };
            let mut one = gone;
            match place { Place::Beside => { one.remove("place"); } p => put(&mut one, "place", value(p.word())) }
            list.insert(to.min(list.len()), one);
            rewrite(&mut doc, list)?;
        }
        Change::Remove(i) => {
            let mut list = charts(&mut doc)?;
            if *i >= list.len() { return None; }
            let gone = list.remove(*i);
            if let Some(next) = list.get_mut(*i) && word(next, "place") == Some("below") && word(&gone, "place") != Some("below") {
                match gone.get("place").cloned() { Some(p) => put(next, "place", p), None => { next.remove("place"); } }
                if let Some(width) = gone.get("width").cloned() { put(next, "width", width); }
            }
            if list.is_empty() { doc.remove("chart"); } else { rewrite(&mut doc, list)?; }
        }
        Change::Width(i, w) => set(&mut doc, *i, "width", Some(value(i64::from(*w))))?,
        Change::Height(i, h) => set(&mut doc, *i, "height", Some(value(i64::from(*h))))?,
        Change::Place(i, p) => set(&mut doc, *i, "place", (*p != Place::Beside).then(|| value(p.word())))?,
        Change::Show(i, s) => set(&mut doc, *i, "show", (*s != Show::Chart).then(|| value(s.word())))?,
        Change::Text(i, t) => set(&mut doc, *i, "text", Some(value(t.as_str())))?,
        Change::Add { file, connection } => {
            let mut table = Table::new();
            if file.is_empty() { table.insert("text", value("What these charts are about.")); table.insert("width", value(i64::from(COLUMNS))); }
            else { table.insert("file", value(file.as_str())); }
            if let Some(name) = connection { table.insert("connection", value(name.as_str())); }
            table.decor_mut().set_prefix("\n");
            match doc.get_mut("chart") {
                Some(item) => item.as_array_of_tables_mut()?.push(table),
                None => { let mut list = toml_edit::ArrayOfTables::new(); list.push(table); doc.insert("chart", Item::ArrayOfTables(list)); }
            }
        }
        Change::Refresh(minutes) => {
            let head = doc.get_mut(HEAD)?.as_table_mut()?;
            match minutes { Some(n) => put(head, "refresh", value(i64::from(*n))), None => { head.remove("refresh"); } }
        }
        Change::Colors(tile, colors) => {
            let table = held(&mut doc, *tile)?;
            // The theme's are a dashboard's without a word.
            match colors.filter(|c| tile.is_some() || *c != Colors::Theme) { Some(c) => put(table, "colors", value(c.word())), None => { table.remove("colors"); } }
        }
        Change::Ink(tile, part, hue) => {
            let table = held(&mut doc, *tile)?;
            if table.get("color").is_none() { if hue.is_none() { return Some(text.to_owned()); } table.insert("color", value(toml_edit::InlineTable::new())); }
            let inks = table.get_mut("color")?.as_table_like_mut()?;
            match hue { Some(hue) => { inks.insert(part, value(hue.word())); } None => { inks.remove(part); } }
            if inks.is_empty() { table.remove("color"); }
        }
        Change::Values(parameters) => {
            for p in parameters {
                let list = doc.entry("parameter").or_insert_with(|| Item::ArrayOfTables(toml_edit::ArrayOfTables::new())).as_array_of_tables_mut()?;
                let known = list.iter().position(|t| word(t, "name") == Some(p.name.as_str()));
                if let Some(table) = known.and_then(|i| list.get_mut(i)) {
                    if table.get("value").and_then(|v| v.as_str()) != Some(p.value.as_str()) { put(table, "value", value(p.value.as_str())); }
                    continue;
                }
                let mut table = Table::new();
                table.insert("name", value(p.name.as_str()));
                if p.takes == Takes::Period { table.insert("kind", value("period")); }
                table.insert("value", value(p.value.as_str()));
                table.decor_mut().set_prefix("\n");
                list.push(table);
            }
        }
    }
    Some(doc.to_string())
}

/// The table of the chart at `tile`, or the dashboard's own.
fn held(doc: &mut DocumentMut, tile: Option<usize>) -> Option<&mut Table> {
    match tile { Some(i) => doc.get_mut("chart")?.as_array_of_tables_mut()?.get_mut(i), None => doc.get_mut(HEAD)?.as_table_mut() }
}

fn word<'a>(table: &'a Table, key: &str) -> Option<&'a str> { table.get(key)?.as_str() }

/// Sets `key`, keeping the comment after the value it had.
fn put(table: &mut Table, key: &str, mut item: Item) {
    if let (Some(old), Some(new)) = (table.get(key).and_then(Item::as_value), item.as_value_mut()) { *new.decor_mut() = old.decor().clone(); }
    match table.get_mut(key) { Some(place) => *place = item, None => { table.insert(key, item); } }
}

/// Puts `list` where the charts are, in its order: a table is written at its position, so the first takes the first's.
fn rewrite(doc: &mut DocumentMut, list: Vec<Table>) -> Option<()> {
    let old = doc.get_mut("chart")?.as_array_of_tables_mut()?;
    let mut positions: Vec<Option<isize>> = old.iter().map(Table::position).collect();
    positions.sort();
    old.clear();
    for (i, mut table) in list.into_iter().enumerate() {
        table.set_position(positions.get(i).copied().flatten());
        old.push(table);
    }
    Some(())
}

/// The text of a file that holds `sheet`.
pub fn written(sheet: &Sheet) -> String {
    let inked = |table: &mut Table, inks: &Named| if !inks.is_empty() {
        table.insert("color", value(inks.iter().map(|(n, h)| (n.as_str(), h.word())).collect::<toml_edit::InlineTable>()));
    };
    let mut doc = DocumentMut::new();
    let mut head = Table::new();
    head.insert("title", value(sheet.title.as_str()));
    if let Some(n) = sheet.refresh { head.insert("refresh", value(i64::from(n))); }
    if sheet.colors != Colors::Theme { head.insert("colors", value(sheet.colors.word())); }
    inked(&mut head, &sheet.inks);
    doc.insert(HEAD, Item::Table(head));
    let mut charts = toml_edit::ArrayOfTables::new();
    for t in &sheet.tiles {
        let (mut table, plain) = (Table::new(), Tile::of(t.file.clone()));
        for (key, said) in [("file", &t.file), ("text", &t.text), ("title", &t.title), ("connection", &t.connection)] { if let Some(said) = said { table.insert(key, value(said.as_str())); } }
        if t.show != Show::Chart { table.insert("show", value(t.show.word())); }
        if t.width != plain.width { table.insert("width", value(i64::from(t.width))); }
        if t.height != plain.height { table.insert("height", value(i64::from(t.height))); }
        if t.place != Place::Beside { table.insert("place", value(t.place.word())); }
        if let Some(c) = t.colors { table.insert("colors", value(c.word())); }
        inked(&mut table, &t.inks);
        table.decor_mut().set_prefix("\n");
        charts.push(table);
    }
    if !charts.is_empty() { doc.insert("chart", Item::ArrayOfTables(charts)); }
    let mut parameters = toml_edit::ArrayOfTables::new();
    for p in &sheet.parameters {
        let mut table = Table::new();
        table.insert("name", value(p.name.as_str()));
        if p.takes != Takes::Text { table.insert("kind", value(p.takes.word())); }
        if !p.values.is_empty() { table.insert("values", value(p.values.iter().map(String::as_str).collect::<toml_edit::Array>())); }
        table.insert("value", value(p.value.as_str()));
        table.decor_mut().set_prefix("\n");
        parameters.push(table);
    }
    if !parameters.is_empty() { doc.insert("parameter", Item::ArrayOfTables(parameters)); }
    doc.to_string()
}

/// A new dashboard's text.
pub fn fresh(title: &str) -> String { format!("[{HEAD}]\ntitle = {}\n", value(title).to_string().trim()) }

#[cfg(test)]
mod tests {
    use super::*;

    const SHOP: &str = "# Kept.\n[lenz-dashboard]\ntitle = \"Shop sales\" # name\nmore = 1\n\n# the big one\n[[chart]]\nfile = \"a.sql\"\nwidth = 7 # wide\nheight = 14\n\n[[chart]]\nfile = \"b.sql\"\nplace = \"below\"\n\n\
        [[chart]]\nfile = \"c.sql\"\nwidth = 5\nshow = \"figures\"\n\n[[chart]]\ntext = \"Done\"\n\n[[parameter]]\nname = \"country\"\nkind = \"list\"\nvalues = [\"Spain\", 3]\nvalue = \"Spain\"\n";

    fn files(text: &str) -> Vec<String> { parse(text).unwrap().tiles.iter().map(|t| t.file.clone().or(t.text.clone()).unwrap()).collect() }

    #[test]
    fn a_file_is_read_with_its_defaults_and_says_which_line_is_wrong() {
        let sheet = parse(SHOP).unwrap();
        assert!(is_dashboard(SHOP) && !is_dashboard("[other]\nlenz-dashboard = 1") && !is_dashboard("# [lenz-dashboard"));
        assert_eq!((sheet.title.as_str(), sheet.tiles.len(), sheet.refresh), ("Shop sales", 4, None));
        assert_eq!((sheet.tiles[1].width, sheet.tiles[1].height, sheet.tiles[1].place), (6, 12, Place::Below));
        assert_eq!((sheet.tiles[2].show, sheet.tiles[3].height), (Show::Figures, 3));
        assert_eq!(sheet.parameters, [Parameter { name: "country".into(), takes: Takes::List, values: vec!["Spain".into(), "3".into()], value: "Spain".into() }]);
        assert!(parse("[lenz-dashboard]\ntitle = \"x\"\n[[chart]]\nfile = 1\n").unwrap_err().starts_with("Line 4: "));
        assert!(parse("[lenz-dashboard]\n[[chart]]\nplace = \"left\"\n").unwrap_err().starts_with("Line 3: "));
        // Sizes out of the page are brought into it.
        let odd = parse("[lenz-dashboard]\nrefresh = -4\n[[chart]]\nwidth = 99\nheight = -1\n[[chart]]\nwidth = 0\nheight = 9999").unwrap();
        assert_eq!(odd.tiles.iter().map(|t| (t.width, t.height)).collect::<Vec<_>>(), [(12, 2), (2, 60)]);
        assert_eq!(odd.refresh, None);
        assert_eq!(parse(&fresh("A \"b\"\\ c")).unwrap().title, "A \"b\"\\ c");
    }

    #[test]
    fn charts_never_overlap_and_stay_on_the_page() {
        let tile = |width, height, place| Tile { file: None, text: None, title: None, connection: None, width, height, place, show: Show::Chart, colors: None, inks: Vec::new() };
        let sheet = parse(SHOP).unwrap();
        let at = |narrow| slots(&sheet.tiles, narrow, 1).into_iter().map(|s| (s.x, s.width, s.y, s.height)).collect::<Vec<_>>();
        assert_eq!(at(false), [(0, 7, 0, 15), (0, 7, 16, 13), (7, 5, 0, 13), (0, 6, 30, 4)]);
        assert_eq!(at(true), [(0, 12, 0, 15), (0, 12, 16, 13), (0, 12, 30, 13), (0, 12, 44, 4)]);
        // Every arrangement of five of these.
        let some = [tile(2, 3, Place::Beside), tile(7, 9, Place::Below), tile(12, 2, Place::Row), tile(5, 20, Place::Beside), tile(6, 4, Place::Row), tile(8, 6, Place::Below)];
        for n in 0..6usize.pow(5) {
            let tiles: Vec<Tile> = (0..5).map(|d| some[n / 6usize.pow(d) % 6].clone()).collect();
            let all = slots(&tiles, false, 1);
            for (i, a) in all.iter().enumerate() {
                assert!(a.x + a.width <= COLUMNS && a.tile == i);
                for b in &all[i + 1..] {
                    assert!(a.x + a.width <= b.x || b.x + b.width <= a.x || a.y + a.height < b.y || b.y + b.height < a.y, "{n}: {a:?} {b:?}");
                }
            }
        }
    }

    #[test]
    fn colours_are_kept_for_the_page_and_for_a_place() {
        let mut t = SHOP.to_owned();
        let mut to = |change| { t = changed(&t, &change).unwrap(); t.clone() };
        to(Change::Colors(None, Some(Colors::Warm)));
        to(Change::Ink(None, "Greece".into(), Some(Hue::Red)));
        to(Change::Colors(Some(1), Some(Colors::Theme)));
        to(Change::Ink(Some(1), "New \"York\"".into(), Some(Hue::Own(0x0a66c2))));
        let set = to(Change::Ink(Some(1), "Greece".into(), Some(Hue::Gray)));
        assert!(set.contains("more = 1\ncolors = \"warm\"\ncolor = { Greece = \"red\" }\n"), "{set}");
        let sheet = parse(&set).unwrap();
        assert_eq!((sheet.colors, sheet.inks, sheet.tiles[0].colors), (Colors::Warm, vec![("Greece".to_owned(), Hue::Red)], None));
        assert_eq!((sheet.tiles[1].colors, &sheet.tiles[1].inks), (Some(Colors::Theme), &vec![("Greece".to_owned(), Hue::Gray), ("New \"York\"".to_owned(), Hue::Own(0x0a66c2))]));
        for c in [Change::Colors(None, Some(Colors::Theme)), Change::Ink(None, "Greece".into(), None), Change::Ink(None, "Nowhere".into(), None), Change::Colors(Some(1), None), Change::Ink(Some(1), "Greece".into(), None), Change::Ink(Some(1), "New \"York\"".into(), None)] { to(c); }
        assert_eq!(t, SHOP);
        for (wrong, says) in [("colors = \"warmish\"", "warmish"), ("color = { a = \"bluish\" }", "“bluish” is no color")] {
            let said = parse(&SHOP.replace("more = 1", wrong)).unwrap_err();
            assert!(said.starts_with("Line ") && said.contains(says), "{said}");
        }
    }

    #[test]
    fn what_is_written_is_read_as_the_same() {
        for text in [SHOP, "[lenz-dashboard]\ntitle = \"\"\n", "[lenz-dashboard]\ntitle = \"A \\\"b\\\"\"\nrefresh = 5\ncolors = \"warm\"\ncolor = { \"New York\" = \"red\" }\n\n[[chart]]\nfile = \"a.sql\"\nconnection = \"C\"\ntitle = \"T\"\nshow = \"table\"\nplace = \"row\"\nheight = 3\ncolors = \"theme\"\ncolor = { a = \"#0a66c2\" }\n\n[[parameter]]\nname = \"p\"\nkind = \"period\"\nvalue = \"This Year\"\n"] {
            let sheet = parse(text).unwrap();
            assert_eq!(parse(&written(&sheet)).as_ref(), Ok(&sheet), "{}", written(&sheet));
        }
    }

    #[test]
    fn a_change_leaves_the_rest_of_the_file_as_it_was() {
        let to = |change| changed(SHOP, &change).unwrap();
        assert_eq!(to(Change::Width(0, 8)), SHOP.replace("width = 7 #", "width = 8 #"));
        assert_eq!(to(Change::Height(1, 9)), SHOP.replace("place = \"below\"\n", "place = \"below\"\nheight = 9\n"));
        assert_eq!(to(Change::Place(1, Place::Beside)), SHOP.replace("place = \"below\"\n", ""));
        assert_eq!(to(Change::Show(2, Show::Table)), SHOP.replace("figures", "table"));
        assert_eq!(to(Change::Refresh(Some(5))), SHOP.replace("more = 1\n", "more = 1\nrefresh = 5\n"));
        // A swap changes what is there, not the places.
        let swapped = to(Change::Swap(0, 2));
        assert_eq!(files(&swapped), ["c.sql", "b.sql", "a.sql", "Done"]);
        assert_eq!(slots(&parse(&swapped).unwrap().tiles, false, 1), slots(&parse(SHOP).unwrap().tiles, false, 1).into_iter().map(|s| if s.tile == 2 { Slot { height: 13, ..s } } else { s }).collect::<Vec<_>>());
        assert!(swapped.starts_with("# Kept.\n[lenz-dashboard]") && swapped.contains("# the big one\n[[chart]]\nfile = \"a.sql\"") && swapped.ends_with("value = \"Spain\"\n"), "{swapped}");
        assert_eq!(changed(&swapped, &Change::Swap(0, 2)).map(|t| files(&t)), Some(files(SHOP)));
        assert_eq!(files(&to(Change::Move { from: 0, to: 4, place: Place::Row })), ["b.sql", "c.sql", "Done", "a.sql"]);
        assert_eq!(files(&to(Change::Move { from: 3, to: 0, place: Place::Beside })), ["Done", "a.sql", "b.sql", "c.sql"]);
        // The one under a chart that goes takes its place.
        let gone = to(Change::Remove(0));
        assert_eq!((files(&gone), parse(&gone).unwrap().tiles[0].width, parse(&gone).unwrap().tiles[0].place), (vec!["b.sql".into(), "c.sql".into(), "Done".into()], 7, Place::Beside));
        let added = to(Change::Add { file: "d \"x\".sql".into(), connection: Some("Shop".into()) });
        assert_eq!(files(&added).last().unwrap(), "d \"x\".sql");
        assert!(added.starts_with(SHOP.split("[[parameter]]").next().unwrap()));
        for (change, n) in [(Change::Swap(0, 9), 0), (Change::Remove(4), 0), (Change::Width(4, 3), 0), (Change::Move { from: 0, to: 9, place: Place::Row }, 0)] { assert_eq!(changed(SHOP, &change), None, "{n}"); }
        let mut one = changed(&fresh("x"), &Change::Add { file: "a.sql".into(), connection: None }).unwrap();
        assert_eq!(one, "[lenz-dashboard]\ntitle = \"x\"\n\n[[chart]]\nfile = \"a.sql\"\n");
        one = changed(&one, &Change::Remove(0)).unwrap();
        assert_eq!(one, "[lenz-dashboard]\ntitle = \"x\"\n");
        let values = changed(SHOP, &Change::Values(vec![Parameter { name: "country".into(), takes: Takes::List, values: Vec::new(), value: "O'Brien \"x\"\n".into() }, Parameter { name: "period".into(), takes: Takes::Period, values: Vec::new(), value: "this year".into() }])).unwrap();
        let sheet = parse(&values).unwrap();
        assert_eq!((sheet.parameters.len(), sheet.parameters[0].value.as_str(), sheet.parameters[1].takes), (2, "O'Brien \"x\"\n", Takes::Period));
    }
}
