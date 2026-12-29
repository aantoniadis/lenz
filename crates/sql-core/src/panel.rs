//! The Database panel on the right, in place of Lenz Code's explorer: one tree with a node per connection, its
//! **Consoles** (the `.sql` files of its consoles folder) and its **Schema** (tables and views with their columns, read
//! only once the node is expanded). Its rows, selection, expansion and filter live here; the adapters paint the rows
//! with the shared tree components and keep their own scroll. Whether it shows, its width and what is expanded
//! are kept in `panel.json` in Lenz SQL's state folder.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    ops::Range,
    path::{Path, PathBuf},
};

use code_core::sql_metadata::Catalog;
use lenz_content::{file_icons::{Icon, Logo}, find::{FindOptions, Matcher, Query}, theme::Palette, tree::Node};

use crate::connections::{Connection, Kind};

/// The panel's width in character cells before it was dragged, and its bounds.
pub const WIDTH: u16 = 30;
pub const MIN_WIDTH: u16 = 12;
pub const MAX_WIDTH: u16 = 120;

/// What a row stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Connection(Kind),
    Consoles,
    /// A console file.
    Console(PathBuf),
    Charts,
    /// A saved chart's file.
    Chart(PathBuf),
    /// The user's dashboards, of every connection.
    Dashboards,
    Dashboard(PathBuf),
    Schema,
    /// A server database's schema (namespace), by its name, holding its tables and views.
    Namespace(String),
    /// A table, by its name (qualified by its schema on a server).
    Relation(String),
    /// A view, by its name as a table's.
    View(String),
    /// A column, by the family of its type (the type itself is the row's [`Row::detail`]).
    Column(Family),
    /// No connections yet: activating it opens the connection form.
    AddConnection,
    /// A note in place of rows: loading, empty, or why they cannot be read.
    Note,
    /// Why the connection above did not open: its first line; activating it shows the whole.
    Problem,
}

/// The family of a column's type, for its icon and colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Number,
    Text,
    Time,
    Boolean,
    /// JSON, arrays, structs, maps, XML.
    Structured,
    Binary,
    Other,
}

impl Family {
    /// The family of `data_type` as the databases name their types (SQLite's declared types included).
    pub fn of(data_type: &str) -> Family {
        let t = data_type.trim().to_ascii_lowercase();
        let base = t.split(['(', '[']).next().unwrap_or_default().trim();
        let starts = |words: &[&str]| words.iter().any(|w| base.starts_with(w));
        // PostgreSQL names an array `int4[]` or `_int4`; DuckDB `INTEGER[]` or `INTEGER[3]`.
        if t.ends_with(']') || (t.starts_with('_') && t.len() > 1)
            || starts(&["json", "struct", "map", "list", "union", "array", "xml", "variant", "super", "hstore"]) { Family::Structured }
        else if starts(&["bool"]) { Family::Boolean }
        else if starts(&["date", "time", "interval", "year"]) { Family::Time }
        else if starts(&["blob", "bytea", "binary", "varbinary", "bit", "raw", "varbyte"]) { Family::Binary }
        else if starts(&["int", "bigint", "smallint", "tinyint", "hugeint", "mediumint", "ubigint", "uinteger", "usmallint", "utinyint",
            "uhugeint", "serial", "bigserial", "smallserial", "numeric", "decimal", "dec", "real", "float", "double", "money", "number", "oid"]) { Family::Number }
        else if starts(&["char", "varchar", "text", "string", "clob", "citext", "name", "bpchar", "uuid", "nvarchar", "nchar", "enum", "tinytext",
            "mediumtext", "longtext"]) { Family::Text }
        else { Family::Other }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Stable across rebuilds: the connection's id, then the path of names below it.
    pub id: String,
    pub depth: usize,
    pub label: String,
    pub item: Item,
    /// The id of the connection it belongs to; empty for [`Item::AddConnection`].
    pub connection: String,
    pub expanded: Option<bool>,
    /// A connection's problem, shown on its node.
    pub problem: Option<String>,
    /// Shown dimmed after the label, apart from it (the filter leaves it out): a column's type.
    pub detail: String,
}

impl Node for Row {
    fn depth(&self) -> usize { self.depth }
    fn label(&self) -> &str { &self.label }
    fn id(&self) -> &str { &self.id }
    fn expanded(&self) -> Option<bool> { self.expanded }
    fn disabled(&self) -> bool { self.item == Item::Note }
}

/// A connection kind's icon: its logo (GUI), else its letter in its colour (terminal).
pub fn kind_icon(kind: Kind) -> Icon {
    let (glyph, rgb, logo) = match kind {
        Kind::Sqlite => ('S', 0x0f80cc, Logo { name: "sqlite-icon", tint: None }),
        Kind::Duckdb => ('D', 0xe6c200, Logo { name: "duckdb-icon", tint: None }),
        // The elephant's black outline would vanish on a dark theme: drawn in its blue.
        Kind::Postgresql => ('P', 0x336791, Logo { name: "postgresql", tint: Some(0x336791) }),
        Kind::Redshift => ('R', 0x8c4fff, Logo { name: "aws-redshift", tint: None }),
    };
    Icon { glyph, rgb, folder: false, logo: Some(logo) }
}

impl Row {
    /// The icon both adapters paint before the label: a connection's kind as its logo (GUI), or its letter in the
    /// kind's colour (terminal); every other row a Nerd Font glyph (codicons) in a colour of the theme's `palette`, a
    /// column's by its type's family in the syntax colour of that kind of literal.
    pub fn icon(&self, palette: &Palette) -> Icon {
        let s = &palette.syntax;
        let (glyph, rgb, logo) = match &self.item {
            Item::Connection(kind) => return kind_icon(*kind),
            Item::Consoles => (if self.expanded == Some(true) { '\u{eaf7}' } else { '\u{ea83}' }, palette.accent, None),
            Item::Console(_) => ('\u{eae9}', s.keyword, None),
            Item::Charts => ('\u{eb03}', palette.accent, None),
            Item::Chart(_) => ('\u{ebe2}', s.number, None),
            Item::Dashboards => ('\u{eacd}', palette.accent, None),
            Item::Dashboard(_) => ('\u{eb23}', palette.accent, None),
            Item::Schema => ('\u{eace}', palette.dim, None),
            Item::Namespace(_) => ('\u{ea8b}', palette.dim, None),
            Item::Relation(_) => ('\u{ebb7}', palette.accent, None),
            Item::View(_) => ('\u{ea70}', s.type_, None),
            Item::Column(Family::Number) => ('\u{ea90}', s.number, None),
            Item::Column(Family::Text) => ('\u{eb8d}', s.string, None),
            Item::Column(Family::Time) => ('\u{eab0}', s.constant, None),
            Item::Column(Family::Boolean) => ('\u{ea8f}', s.keyword, None),
            Item::Column(Family::Structured) => ('\u{ea91}', s.type_, None),
            Item::Column(Family::Binary) => ('\u{eae8}', s.macro_, None),
            Item::Column(Family::Other) => ('\u{eb5f}', palette.dim, None),
            Item::AddConnection => ('\u{ea60}', palette.accent, None),
            Item::Note | Item::Problem => (' ', 0, None),
        };
        Icon { glyph, rgb, folder: false, logo }
    }

    /// Its icon's colour on `background`: a connection's brand colour as [`Icon::color_on`] adapts it to the theme;
    /// every other row's colour already comes from the theme's palette, kept as it is unless it is unreadable there.
    pub fn icon_color(&self, palette: &Palette, background: u32) -> u32 {
        let icon = self.icon(palette);
        if self.is_connection() { icon.color_on(palette, background) } else { palette.readable_on(icon.rgb, background) }
    }

    /// Whether the row stands for its connection itself (its Edit mark and menu).
    pub fn is_connection(&self) -> bool { matches!(self.item, Item::Connection(_)) }
}

/// What a connection's schema is at the moment.
pub enum Schema<'a> {
    /// Not opened yet.
    Closed,
    Loading,
    Ready(&'a Catalog),
    Failed(&'a str),
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    shown: bool,
    width: u16,
    expanded: BTreeSet<String>,
    /// Each connection's schemas left out of the tree.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    hidden: BTreeMap<String, BTreeSet<String>>,
}

/// The panel's filter while it is open.
struct Filter {
    query: String,
    matcher: Option<Matcher>,
    /// The row selected when it opened, selected again when it is cleared.
    before: Option<String>,
    /// Folders opened or closed by hand while filtering: they show the other way from what the query gives them.
    flipped: BTreeSet<String>,
    /// The query changed: the selection moves to the first match unless it is on one.
    refocus: bool,
}

/// The text shown for a filter that matches no row.
pub const NO_MATCHES: &str = "No matches";
/// The filter field's text while it is empty.
pub const FILTER_PLACEHOLDER: &str = "Filter (schemas read)";
/// What the filter searches, for its button's and field's tooltip: a schema is searched once it has been read.
pub const FILTER_HINT: &str = "Filter by name: connections, consoles, and the tables, views and columns of the schemas read so far \
    (type in the panel, or Ctrl+F; Esc clears)";

pub struct Panel {
    pub shown: bool,
    /// In character cells.
    pub width: u16,
    expanded: BTreeSet<String>,
    /// Each connection's schemas left out of the tree (Choose Schemas…), by connection id.
    hidden: BTreeMap<String, BTreeSet<String>>,
    selected: Option<String>,
    /// Counts the times the selection was moved by something other than the wheel: the adapters scroll it into view
    /// when it changes.
    reveal: u64,
    filter: Option<Filter>,
    rows: Vec<Row>,
    /// Each connection's console file names, read when its Consoles node shows.
    consoles: HashMap<String, Vec<String>>,
    /// The saved charts of each expanded connection, by its id.
    charts: HashMap<String, Vec<String>>,
    dashboards: Vec<PathBuf>,
    path: Option<PathBuf>,
}

impl Panel {
    /// The panel as `path` kept it; shown with nothing expanded without one.
    pub fn load(path: Option<PathBuf>) -> Self {
        let saved: Option<Saved> = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok());
        let (shown, width, expanded, hidden) = saved.map_or((true, WIDTH, BTreeSet::new(), BTreeMap::new()),
            |s| (s.shown, s.width.clamp(MIN_WIDTH, MAX_WIDTH), s.expanded, s.hidden));
        Self { shown, width, expanded, hidden, selected: None, reveal: 0, filter: None, rows: Vec::new(), consoles: HashMap::new(), charts: HashMap::new(), dashboards: Vec::new(), path }
    }

    pub fn rows(&self) -> &[Row] { &self.rows }
    /// The selected row's index in [`Panel::rows`].
    pub fn selected(&self) -> Option<usize> { self.selected.as_deref().and_then(|id| self.rows.iter().position(|r| r.id == id)) }
    pub fn selected_row(&self) -> Option<&Row> { self.selected().and_then(|i| self.rows.get(i)) }
    pub fn reveal(&self) -> u64 { self.reveal }
    /// The filter's text while it is open.
    pub fn filter(&self) -> Option<&str> { self.filter.as_ref().map(|f| f.query.as_str()) }
    /// Where the filter matched in `label`.
    pub fn highlight(&self, label: &str) -> Vec<Range<usize>> {
        self.filter.as_ref().and_then(|f| f.matcher.as_ref()).map_or_else(Vec::new, |m| m.ranges(label).collect())
    }
    /// The ids of the nodes holding row `i`, outermost first.
    pub fn ancestors(&self, i: usize) -> Vec<String> {
        let mut out = Vec::new();
        let mut at = i;
        while let Some(parent) = lenz_content::tree::parent(self.rows.iter(), at) {
            out.push(self.rows[parent].id.clone());
            at = parent;
        }
        out.reverse();
        out
    }

    /// Opens the filter, empty; the selection is kept to come back to.
    pub fn open_filter(&mut self) {
        if self.filter.is_none() {
            self.filter = Some(Filter { query: String::new(), matcher: None, before: self.selected.clone(), flipped: BTreeSet::new(), refocus: false });
        }
    }

    /// The filter's text is now `query`: folders show as the query gives them again, and the selection moves to the
    /// first match at the next [`Panel::build`].
    pub fn set_filter(&mut self, query: String) {
        let Some(f) = &mut self.filter else { return };
        f.matcher = (!query.is_empty()).then(|| Matcher::new(&Query { text: query.clone(), options: FindOptions::default() }).ok()).flatten();
        (f.query, f.refocus) = (query, true);
        f.flipped.clear();
    }

    /// Closes the filter; with `restore`, the row selected when it opened is selected again.
    pub fn close_filter(&mut self, restore: bool) {
        let Some(f) = self.filter.take() else { return };
        if restore {
            self.selected = f.before;
            self.reveal += 1;
        }
    }
    pub fn is_expanded(&self, id: &str) -> bool { self.expanded.contains(id) }
    /// Whether `connection`'s schema `schema` is left out of the tree.
    pub fn is_hidden(&self, connection: &str, schema: &str) -> bool { self.hidden.get(connection).is_some_and(|h| h.contains(schema)) }

    /// Shows `connection`'s schema `schema` in the tree, or leaves it out.
    pub fn set_hidden(&mut self, connection: &str, schema: &str, hidden: bool) {
        let set = self.hidden.entry(connection.to_owned()).or_default();
        if hidden { set.insert(schema.to_owned()); } else { set.remove(schema); }
        if set.is_empty() { self.hidden.remove(connection); }
        self.save();
    }

    /// Shows every one of `schemas` of `connection`, or leaves every one out.
    pub fn set_all_hidden(&mut self, connection: &str, schemas: &[String], hidden: bool) {
        if hidden { self.hidden.insert(connection.to_owned(), schemas.iter().cloned().collect()); } else { self.hidden.remove(connection); }
        self.save();
    }
    /// The connections whose schema node is expanded: their schema is read.
    pub fn schemas_shown(&self) -> impl Iterator<Item = &str> + '_ {
        self.expanded.iter().filter_map(|id| id.strip_suffix("/schema")).filter(|c| self.expanded.contains(*c))
    }

    pub fn select(&mut self, i: usize) {
        if let Some(r) = self.rows.get(i) {
            self.selected = Some(r.id.clone());
            self.reveal += 1;
        }
    }

    /// Selects the row `id`, expanding the nodes above it, once [`Panel::build`] has shown it.
    pub fn select_id(&mut self, id: String, ancestors: &[String]) {
        self.expanded.extend(ancestors.iter().cloned());
        self.selected = Some(id);
        self.reveal += 1;
        self.save();
    }

    /// Expands or collapses the row at `i`; returns its id when it is now expanded. While filtering, only the
    /// filtered view changes.
    pub fn toggle(&mut self, i: usize) -> Option<String> {
        let row = self.rows.get(i).filter(|r| r.expanded.is_some())?;
        let id = row.id.clone();
        if let Some(f) = self.filter.as_mut().filter(|f| f.matcher.is_some()) {
            if !f.flipped.remove(&id) { f.flipped.insert(id.clone()); }
            return (row.expanded == Some(false)).then_some(id);
        }
        let open = !self.expanded.remove(&id);
        if open { self.expanded.insert(id.clone()); }
        self.save();
        open.then_some(id)
    }

    pub fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
        self.save();
    }

    pub fn set_width(&mut self, width: u16) {
        self.width = width.clamp(MIN_WIDTH, MAX_WIDTH);
        self.save();
    }

    /// The rows, to note what was learnt about them since they were built (a column's key).
    pub(crate) fn rows_mut(&mut self) -> &mut [Row] { &mut self.rows }

    /// Collapses every node: only the connections show; the selection moves to its connection's row.
    pub fn collapse_all(&mut self) {
        self.expanded.clear();
        if let Some(id) = &self.selected { self.selected = Some(id.split('/').next().unwrap_or(id).to_owned()); }
        self.reveal += 1;
        self.save();
    }

    /// Reads the console files of the connections whose Consoles node shows, from `root`; while filtering, every
    /// connection's.
    pub fn read_consoles(&mut self, root: &Path) {
        let shown: Vec<String> = if self.filter.is_some() {
            std::fs::read_dir(root).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).filter_map(|e| e.file_name().into_string().ok()).collect()
        } else {
            self.expanded.iter().filter_map(|id| id.strip_suffix("/consoles")).filter(|c| self.expanded.contains(*c)).map(str::to_owned).collect()
        };
        let files = |folder: PathBuf| {
            let mut names: Vec<String> = std::fs::read_dir(folder).into_iter().flatten().flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.to_ascii_lowercase().ends_with(".sql"))
                .collect();
            names.sort_by_key(|n| n.to_lowercase());
            names
        };
        self.dashboards = crate::dash::files(&root.with_file_name(crate::dash::FOLDER), "toml");
        // Whether a connection has charts at all shows as soon as it is expanded.
        let charted: Vec<String> = if self.filter.is_some() { shown.clone() } else { self.expanded.iter().filter(|id| !id.contains('/')).cloned().collect() };
        self.charts = charted.into_iter().map(|c| { let names = files(root.join(&c).join(crate::saved::CHARTS)); (c, names) }).filter(|(_, names)| !names.is_empty()).collect();
        self.consoles = shown.into_iter().map(|c| { let names = files(root.join(&c)); (c, names) }).collect();
    }

    /// The rows again from `connections`, their consoles under `root` (as last read) and `schema`; the selection stays
    /// on its row, or on the nearest row above it that remains. While filtering, the rows are every row read so far
    /// that matches, with the nodes holding it.
    pub fn build<'a>(&mut self, connections: &[Connection], problems: impl Fn(&Connection) -> Option<String>, root: &Path, schema: impl Fn(&str) -> Schema<'a>) {
        let old = std::mem::take(&mut self.rows);
        // An empty filter shows the tree as it is.
        let filtering = self.filter.as_ref().is_some_and(|f| f.matcher.is_some());
        let open = |id: &str| filtering || self.expanded.contains(id);
        // While filtering, a column shows only when it matches or its table was opened by hand: the others are skipped
        // here rather than built and dropped.
        let column_shows = |table: &str, name: &str| self.filter.as_ref()
            .and_then(|f| f.matcher.as_ref().map(|m| f.flipped.contains(table) || m.ranges(name).next().is_some())).unwrap_or(true);
        let mut rows = Vec::new();
        if connections.is_empty() {
            rows.push(Row { id: "+".into(), depth: 0, label: "Add Connection…".into(), item: Item::AddConnection, connection: String::new(), expanded: None, problem: None, detail: String::new() });
        }
        if !self.dashboards.is_empty() {
            let id = crate::dash::FOLDER;
            rows.push(Row { id: id.into(), depth: 0, label: "Dashboards".into(), item: Item::Dashboards, connection: String::new(), expanded: Some(open(id)), problem: None, detail: String::new() });
            for path in self.dashboards.iter().filter(|_| open(id)) {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                rows.push(Row { id: format!("{id}/{name}"), depth: 1, label: name, item: Item::Dashboard(path.clone()), connection: String::new(), expanded: None, problem: None, detail: String::new() });
            }
        }
        let note = |id: String, depth, label: String, connection: &str| Row { id, depth, label, item: Item::Note, connection: connection.to_owned(), expanded: None, problem: None, detail: String::new() };
        for c in connections {
            let id = c.id.clone();
            let problem = problems(c);
            rows.push(Row { id: id.clone(), depth: 0, label: c.name.clone(), item: Item::Connection(c.kind), connection: id.clone(), expanded: Some(open(&id)), problem: problem.clone(), detail: String::new() });
            // Under its connection even when that is collapsed: the reason needs no looking for.
            if let Some(why) = problem.filter(|_| !filtering) {
                let label = why.lines().find(|l| !l.trim().is_empty()).unwrap_or("It could not be opened").to_owned();
                rows.push(Row { id: format!("{id}/!"), depth: 1, label, item: Item::Problem, connection: id.clone(), expanded: None, problem: None, detail: String::new() });
            }
            if !open(&id) { continue; }
            let consoles = format!("{id}/consoles");
            rows.push(Row { id: consoles.clone(), depth: 1, label: "Consoles".into(), item: Item::Consoles, connection: id.clone(), expanded: Some(open(&consoles)), problem: None, detail: String::new() });
            if open(&consoles) {
                let names = self.consoles.get(&id).map_or(&[][..], Vec::as_slice);
                if names.is_empty() { rows.push(note(format!("{consoles}/"), 2, "No consoles".into(), &id)); }
                for name in names {
                    rows.push(Row { id: format!("{consoles}/{name}"), depth: 2, label: name.clone(), item: Item::Console(root.join(&id).join(name)), connection: id.clone(), expanded: None, problem: None, detail: String::new() });
                }
            }
            if let Some(names) = self.charts.get(&id) {
                let charts = format!("{id}/{}", crate::saved::CHARTS);
                rows.push(Row { id: charts.clone(), depth: 1, label: "Charts".into(), item: Item::Charts, connection: id.clone(), expanded: Some(open(&charts)), problem: None, detail: String::new() });
                for name in names.iter().filter(|_| open(&charts)) {
                    rows.push(Row { id: format!("{charts}/{name}"), depth: 2, label: name.strip_suffix(".sql").unwrap_or(name).to_owned(), item: Item::Chart(root.join(&id).join(crate::saved::CHARTS).join(name)), connection: id.clone(), expanded: None, problem: None, detail: String::new() });
                }
            }
            let tables = format!("{id}/schema");
            rows.push(Row { id: tables.clone(), depth: 1, label: "Schema".into(), item: Item::Schema, connection: id.clone(), expanded: Some(open(&tables)), problem: None, detail: String::new() });
            if !open(&tables) { continue; }
            let catalog = match schema(&id) {
                // Searching does not read a schema: one not read shows a note when opened by hand.
                Schema::Closed if filtering => { rows.push(note(format!("{tables}/"), 2, "Not read yet".into(), &id)); continue; }
                Schema::Closed | Schema::Loading => { rows.push(note(format!("{tables}/"), 2, "Loading…".into(), &id)); continue; }
                Schema::Failed(e) => { rows.push(note(format!("{tables}/"), 2, e.to_owned(), &id)); continue; }
                Schema::Ready(catalog) => catalog,
            };
            if catalog.relations.is_empty() { rows.push(note(format!("{tables}/"), 2, "No tables or views".into(), &id)); }
            // Schemas left out are named on the Schema row: "2 of 5 schemas".
            let hidden = self.hidden.get(&id).filter(|_| !c.kind.file());
            if let Some(hidden) = hidden {
                let all = schemas(catalog);
                let shown = all.iter().filter(|s| !hidden.contains(*s)).count();
                if let Some(row) = rows.iter_mut().rev().find(|r| r.id == tables) { row.detail = format!("{shown} of {} schemas", all.len()); }
                if shown == 0 && !all.is_empty() { rows.push(note(format!("{tables}/"), 2, "Every schema is hidden: Choose Schemas…".into(), &id)); }
            }
            // A server's relations come qualified by their schema, which gets a node of its own.
            let mut namespace: Option<&str> = None;
            for r in &catalog.relations {
                let (parent, depth, label) = match split_schema(&r.name).filter(|_| !c.kind.file()) {
                    Some((schema, _)) if hidden.is_some_and(|h| h.contains(schema)) => continue,
                    Some((schema, name)) => {
                        let node = format!("{tables}/{schema}");
                        if namespace != Some(schema) {
                            namespace = Some(schema);
                            rows.push(Row { id: node.clone(), depth: 2, label: schema.to_owned(), item: Item::Namespace(schema.to_owned()), connection: id.clone(), expanded: Some(open(&node)), problem: None, detail: String::new() });
                        }
                        if !open(&node) { continue; }
                        (node, 3, name.to_owned())
                    }
                    None => (tables.clone(), 2, r.name.clone()),
                };
                let table = format!("{parent}/{label}");
                let item = if r.view { Item::View(r.name.clone()) } else { Item::Relation(r.name.clone()) };
                rows.push(Row { id: table.clone(), depth, label, item, connection: id.clone(), expanded: Some(open(&table)), problem: None, detail: String::new() });
                if !open(&table) { continue; }
                for column in r.columns.iter().filter(|c| column_shows(&table, &c.name)) {
                    rows.push(Row { id: format!("{table}/{}", column.name), depth: depth + 1, label: column.name.clone(), item: Item::Column(Family::of(&column.data_type)),
                        connection: id.clone(), expanded: None, problem: None, detail: column.data_type.clone() });
                }
            }
        }
        let mut none = false;
        if let Some(f) = &mut self.filter && let Some(m) = &f.matcher {
            rows = filtered(rows, m, &f.flipped);
            if rows.is_empty() {
                none = true;
                rows.push(Row { id: "?".into(), depth: 0, label: NO_MATCHES.into(), item: Item::Note, connection: String::new(), expanded: None, problem: None, detail: String::new() });
            }
            // A new query selects its first match unless the selection is on one.
            if std::mem::take(&mut f.refocus) {
                let hit = |r: &Row| r.item != Item::Note && m.ranges(&r.label).next().is_some();
                if !rows.iter().any(|r| Some(&r.id) == self.selected.as_ref() && hit(r)) {
                    if let Some(r) = rows.iter().find(|r| hit(r)) { self.selected = Some(r.id.clone()); }
                    self.reveal += 1;
                }
            }
        }
        // A selection whose row went (its node collapsed or removed) moves to the nearest earlier row that remains; with
        // no match, none is selected until one shows.
        if !none && let Some(id) = &self.selected && !rows.iter().any(|r| &r.id == id) {
            let before = old.iter().position(|r| &r.id == id).unwrap_or(0);
            self.selected = old[..before].iter().rev().find(|r| rows.iter().any(|n| n.id == r.id)).map(|r| r.id.clone()).or_else(|| rows.first().map(|r| r.id.clone()));
        }
        self.rows = rows;
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved = Saved { shown: self.shown, width: self.width, expanded: self.expanded.clone(), hidden: self.hidden.clone() };
        let Ok(text) = serde_json::to_string_pretty(&saved) else { return };
        // shortcut: a failed write keeps the panel as it is until Lenz SQL quits; the next change writes it again.
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let temp = path.with_extension("json.tmp");
        let _ = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    }
}

/// The schemas of a server's catalog, in its order, each once.
pub fn schemas(catalog: &Catalog) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for r in &catalog.relations {
        if let Some((schema, _)) = split_schema(&r.name) && !out.iter().any(|s| s == schema) { out.push(schema.to_owned()); }
    }
    out
}

/// The rows of `all` (every row read, every node open) the filter shows: a row that matches and the nodes holding it.
/// A node with a match below it shows open with only the rows leading to matches; one without shows closed, and opened
/// by hand (`flipped`, which also closes the first kind) it shows all its rows.
fn filtered(all: Vec<Row>, matcher: &Matcher, flipped: &BTreeSet<String>) -> Vec<Row> {
    let hit: Vec<bool> = all.iter().map(|r| r.item != Item::Note && matcher.ranges(&r.label).next().is_some()).collect();
    // Whether a match lies below each row: its rows follow it, one level deeper, until a row at its depth or above.
    // From the end: `seen[d]` holds whether a row at depth `d` since the last row above that depth matched or holds a
    // match, so a row's children's entry answers for it.
    let mut below = vec![false; all.len()];
    let mut seen: Vec<bool> = Vec::new();
    for (i, r) in all.iter().enumerate().rev() {
        seen.resize(seen.len().max(r.depth + 2), false);
        below[i] = seen[r.depth + 1];
        seen.truncate(r.depth + 1);
        seen[r.depth] |= hit[i] || below[i];
    }
    #[derive(Clone, Copy, PartialEq)]
    enum Show { Closed, Matches, All }
    // The way each open level shows its rows, outermost first; the top level shows the matches.
    let mut levels: Vec<Show> = vec![Show::Matches];
    let mut out = Vec::new();
    for (i, mut r) in all.into_iter().enumerate() {
        levels.truncate(r.depth + 1);
        let shown = match levels.get(r.depth) {
            Some(Show::All) => true,
            Some(Show::Matches) => hit[i] || below[i],
            _ => false,
        };
        if !shown { levels.truncate(r.depth + 1); levels.resize(r.depth + 2, Show::Closed); continue; }
        if r.expanded.is_some() {
            let flip = flipped.contains(&r.id);
            let show = match (below[i], flip) { (true, false) => Show::Matches, (false, true) => Show::All, _ => Show::Closed };
            r.expanded = Some(show != Show::Closed);
            levels.resize(r.depth + 1, Show::Closed);
            levels.push(show);
        } else {
            levels.resize(r.depth + 2, Show::Closed);
        }
        out.push(r);
    }
    out
}

/// A qualified name's schema and the rest, split at the first dot outside double quotes.
pub(crate) fn split_schema(name: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    let mut parts = name.splitn(2, |c| { if c == '"' { quoted = !quoted; } c == '.' && !quoted });
    Some((parts.next()?, parts.next()?))
}

/// A console name not yet in `folder`: `console.sql`, then `console 2.sql`, `console 3.sql`, …
pub fn new_console_name(folder: &Path) -> String {
    (1..).map(|n| if n == 1 { crate::consoles::CONSOLE.to_owned() } else { format!("console {n}.sql") }).find(|n| !folder.join(n).exists()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{Secret, Server, Tls};
    use code_core::sql_metadata::{Column, Relation};

    #[test]
    fn a_servers_tables_sit_under_their_schemas() {
        let server = Server { host: "h".into(), port: 5432, database: "d".into(), user: "u".into(), tls: Tls::Disable, ca_file: None, secret: Secret::None, statement_timeout: None, ssh: None };
        let connections = [Connection { id: "w".into(), name: "W".into(), kind: Kind::Postgresql, path: PathBuf::new(), server: Some(server), production: false, color: None, autocommit: false, agents: Default::default() }];
        let relation = |name: &str| Relation { name: name.into(), columns: vec![Column { name: "id".into(), data_type: "integer".into() }], view: name.ends_with('u') };
        let catalog = Catalog { relations: vec![relation("\"a.b\".t"), relation("public.t"), relation("public.u")], functions: Vec::new(), file: None };
        let mut panel = Panel::load(None);
        let build = |panel: &mut Panel| panel.build(&connections, |_| None, Path::new("/c"), |_| Schema::Ready(&catalog));
        build(&mut panel);
        for id in ["w", "w/schema", "w/schema/public", "w/schema/public/u"] {
            let i = panel.rows().iter().position(|r| r.id == id).unwrap();
            panel.toggle(i);
            build(&mut panel);
        }
        let rows: Vec<(usize, &str)> = panel.rows().iter().skip(2).map(|r| (r.depth, r.label.as_str())).collect();
        assert_eq!(rows, [(1, "Schema"), (2, "\"a.b\""), (2, "public"), (3, "t"), (3, "u"), (4, "id")]);
        assert_eq!(panel.rows().iter().find(|r| r.label == "t" && r.depth == 3).unwrap().item, Item::Relation("public.t".into()));
        assert_eq!(panel.rows().iter().find(|r| r.label == "u").unwrap().item, Item::View("public.u".into()));
        let column = panel.rows().last().unwrap();
        assert_eq!((&column.item, column.detail.as_str()), (&Item::Column(Family::Number), "integer"), "the type apart from the name");
    }

    #[test]
    fn hidden_schemas_leave_the_tree_and_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panel.json");
        let server = Server { host: "h".into(), port: 5432, database: "d".into(), user: "u".into(), tls: Tls::Disable, ca_file: None, secret: Secret::None, statement_timeout: None, ssh: None };
        let connections = [Connection { id: "w".into(), name: "W".into(), kind: Kind::Postgresql, path: PathBuf::new(), server: Some(server), production: false, color: None, autocommit: false, agents: Default::default() }];
        let relation = |name: &str| Relation { name: name.into(), columns: Vec::new(), view: false };
        let catalog = Catalog { relations: vec![relation("audit.log"), relation("public.t"), relation("public.u"), relation("stage.x")], functions: Vec::new(), file: None };
        assert_eq!(schemas(&catalog), ["audit", "public", "stage"]);
        let mut panel = Panel::load(Some(path.clone()));
        let build = |panel: &mut Panel| panel.build(&connections, |_| None, Path::new("/c"), |_| Schema::Ready(&catalog));
        build(&mut panel);
        for id in ["w", "w/schema"] {
            let i = panel.rows().iter().position(|r| r.id == id).unwrap();
            panel.toggle(i);
            build(&mut panel);
        }
        panel.set_hidden("w", "audit", true);
        panel.set_hidden("w", "stage", true);
        build(&mut panel);
        let labels: Vec<&str> = panel.rows().iter().filter(|r| r.depth == 2).map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["public"]);
        assert_eq!(panel.rows().iter().find(|r| r.id == "w/schema").unwrap().detail, "1 of 3 schemas");
        // Kept in panel.json, and shown again one by one or all at once.
        let mut again = Panel::load(Some(path));
        assert!(again.is_hidden("w", "audit") && again.is_hidden("w", "stage") && !again.is_hidden("w", "public"));
        again.set_all_hidden("w", &schemas(&catalog), true);
        build(&mut again);
        assert!(again.rows().iter().any(|r| r.label.starts_with("Every schema is hidden")));
        again.set_all_hidden("w", &[], false);
        build(&mut again);
        assert_eq!(again.rows().iter().filter(|r| r.depth == 2).count(), 3);
        assert_eq!(again.rows().iter().find(|r| r.id == "w/schema").unwrap().detail, "");
    }

    #[test]
    fn column_types_fall_into_families_as_each_database_names_them() {
        for (types, family) in [
            (&["INTEGER", "bigint", "numeric(10,2)", "double precision", "REAL", "HUGEINT", "int4", "money"][..], Family::Number),
            (&["TEXT", "character varying(256)", "VARCHAR(20)", "uuid", "bpchar", "name"][..], Family::Text),
            (&["timestamp with time zone", "DATE", "interval", "TIME"][..], Family::Time),
            (&["boolean", "BOOL"][..], Family::Boolean),
            (&["jsonb", "JSON", "integer[]", "_int4", "STRUCT(a INTEGER)", "MAP(VARCHAR, INTEGER)", "INTEGER[3]", "xml"][..], Family::Structured),
            (&["BLOB", "bytea", "bit varying(8)"][..], Family::Binary),
            (&["", "point", "geometry", "inet"][..], Family::Other),
        ] {
            for t in types { assert_eq!(Family::of(t), family, "{t}"); }
        }
    }

    #[test]
    fn every_kind_of_row_has_its_icon_in_the_themes_colours() {
        let row = |item: Item, expanded| Row { id: String::new(), depth: 0, label: String::new(), item, connection: String::new(), expanded, problem: None, detail: String::new() };
        for palette in [lenz_content::theme::DARCULA, lenz_content::theme::LIGHT] {
            let icon = |item, expanded| row(item, expanded).icon(&palette);
            assert_eq!((icon(Item::Relation("t".into()), Some(false)).rgb, icon(Item::Namespace("s".into()), Some(false)).rgb), (palette.accent, palette.dim));
            assert_eq!(icon(Item::Column(Family::Number), None).rgb, palette.syntax.number);
            assert_eq!(icon(Item::Column(Family::Text), None).rgb, palette.syntax.string);
            assert_ne!(icon(Item::Consoles, Some(true)).glyph, icon(Item::Consoles, Some(false)).glyph, "an open folder");
            let glyphs: BTreeSet<char> = [Item::Consoles, Item::Console(PathBuf::new()), Item::Charts, Item::Chart(PathBuf::new()), Item::Schema, Item::Namespace(String::new()), Item::Relation(String::new()),
                Item::View(String::new()), Item::Column(Family::Number), Item::Column(Family::Text), Item::Column(Family::Time), Item::Column(Family::Boolean),
                Item::Column(Family::Structured), Item::Column(Family::Binary), Item::Column(Family::Other), Item::AddConnection]
                .into_iter().map(|item| icon(item, None).glyph).collect();
            assert_eq!(glyphs.len(), 16, "a glyph of its own for each");
            assert!(glyphs.iter().all(|g| ('\u{ea60}'..='\u{ec1e}').contains(g)), "codicons, one weight");
            assert!(icon(Item::Connection(Kind::Sqlite), None).logo.is_some());
            // A theme colour stays itself on a light theme too: no brand darkening.
            let column = row(Item::Column(Family::Number), None);
            assert_eq!(column.icon_color(&palette, palette.sidebar_bg), palette.readable_on(palette.syntax.number, palette.sidebar_bg));
        }
    }

    /// Typing in the filter over a large read schema: each query's rebuild, release build. Run with
    /// `cargo test --release -p sql-core filter_latency -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn filter_latency() {
        let connections = [Connection { id: "w".into(), name: "W".into(), kind: Kind::Sqlite, path: PathBuf::new(), server: None, production: false, color: None, autocommit: false, agents: Default::default() }];
        let relations = (0..500).map(|t| Relation { name: format!("table_{t:03}"), view: false,
            columns: (0..100).map(|c| Column { name: format!("column_{t:03}_{c:02}"), data_type: "integer".into() }).collect() }).collect();
        let catalog = Catalog { relations, functions: Vec::new(), file: None };
        let mut panel = Panel::load(None);
        let build = |panel: &mut Panel| panel.build(&connections, |_| None, Path::new("/c"), |_| Schema::Ready(&catalog));
        build(&mut panel);
        panel.open_filter();
        for query in ["c", "co", "col", "column_4", "column_499_9", "column_499_99", "zz", ""] {
            let mut times: Vec<f64> = (0..15).map(|_| {
                let at = std::time::Instant::now();
                panel.set_filter(query.into());
                build(&mut panel);
                at.elapsed().as_secs_f64() * 1e3
            }).collect();
            times.sort_by(f64::total_cmp);
            println!("filter {query:>14}: rows {:>6}, median {:7.2} ms, max {:7.2} ms", panel.rows().len(), times[7], times[14]);
        }
    }
}