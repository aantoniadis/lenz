//! The Database panel on the left, in place of Lenz Code's explorer: one tree with a node per connection, its
//! **Consoles** (the `.sql` files of its consoles folder) and its **Schema** (tables and views with their columns, read
//! only once the node is expanded). Its rows, selection, expansion and speed search live here; the adapters paint the
//! rows with the shared tree components and keep their own scroll. Whether it shows, its width and what is expanded
//! are kept in `panel.json` in Lenz SQL's state folder.
use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use code_core::sql_metadata::Catalog;
use lenz_content::{file_icons::{Icon, Logo}, tree::{Found, Node, Search, SearchInput}};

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
    Schema,
    /// A server database's schema (namespace), by its name, holding its tables and views.
    Namespace(String),
    /// A table or view, by its name (qualified by its schema on a server).
    Relation(String),
    Column,
    /// No connections yet: activating it opens the connection form.
    AddConnection,
    /// A note in place of rows: loading, empty, or why they cannot be read.
    Note,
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
}

impl Node for Row {
    fn depth(&self) -> usize { self.depth }
    fn label(&self) -> &str { &self.label }
    fn id(&self) -> &str { &self.id }
    fn expanded(&self) -> Option<bool> { self.expanded }
    fn disabled(&self) -> bool { self.item == Item::Note }
}

impl Row {
    /// The icon both adapters paint before the label: a connection's kind as its logo (GUI), or its letter in the
    /// kind's colour (terminal); other rows keep the space blank.
    pub fn icon(&self) -> Icon {
        let (glyph, rgb, logo) = match self.item {
            Item::Connection(Kind::Sqlite) => ('S', 0x0f80cc, Some(Logo { name: "sqlite-icon", tint: None })),
            Item::Connection(Kind::Duckdb) => ('D', 0xe6c200, Some(Logo { name: "duckdb-icon", tint: None })),
            // The elephant's black outline would vanish on a dark theme: drawn in its blue.
            Item::Connection(Kind::Postgresql) => ('P', 0x336791, Some(Logo { name: "postgresql", tint: Some(0x336791) })),
            Item::Connection(Kind::Redshift) => ('R', 0x8c4fff, Some(Logo { name: "aws-redshift", tint: None })),
            _ => (' ', 0, None),
        };
        Icon { glyph, rgb, folder: false, logo }
    }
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
}

pub struct Panel {
    pub shown: bool,
    /// In character cells.
    pub width: u16,
    expanded: BTreeSet<String>,
    selected: Option<String>,
    /// Counts the times the selection was moved by something other than the wheel: the adapters scroll it into view
    /// when it changes.
    reveal: u64,
    search: Search,
    rows: Vec<Row>,
    /// Each connection's console file names, read when its Consoles node shows.
    consoles: HashMap<String, Vec<String>>,
    path: Option<PathBuf>,
}

impl Panel {
    /// The panel as `path` kept it; shown with nothing expanded without one.
    pub fn load(path: Option<PathBuf>) -> Self {
        let saved: Option<Saved> = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok());
        let (shown, width, expanded) = saved.map_or((true, WIDTH, BTreeSet::new()), |s| (s.shown, s.width.clamp(MIN_WIDTH, MAX_WIDTH), s.expanded));
        Self { shown, width, expanded, selected: None, reveal: 0, search: Search::default(), rows: Vec::new(), consoles: HashMap::new(), path }
    }

    pub fn rows(&self) -> &[Row] { &self.rows }
    /// The selected row's index in [`Panel::rows`].
    pub fn selected(&self) -> Option<usize> { self.selected.as_deref().and_then(|id| self.rows.iter().position(|r| r.id == id)) }
    pub fn selected_row(&self) -> Option<&Row> { self.selected().and_then(|i| self.rows.get(i)) }
    pub fn reveal(&self) -> u64 { self.reveal }
    pub fn search(&self) -> &Search { &self.search }
    /// Where speed search matched in `label`.
    pub fn highlight(&self, label: &str) -> Vec<Range<usize>> { self.search.ranges(label).collect() }
    pub fn is_expanded(&self, id: &str) -> bool { self.expanded.contains(id) }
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

    /// Expands or collapses the row at `i`; returns its id when it is now expanded.
    pub fn toggle(&mut self, i: usize) -> Option<String> {
        let row = self.rows.get(i).filter(|r| r.expanded.is_some())?;
        let id = row.id.clone();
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

    /// Speed search: returns the row to open when the search ends on one.
    pub fn search_input(&mut self, input: SearchInput) -> Option<usize> {
        let selected = self.selected.as_deref().map(Arc::from);
        match self.search.input(input, self.rows.iter(), selected) {
            Found::Show(id) => {
                self.selected = Some(id.to_string());
                self.reveal += 1;
                None
            }
            Found::Activate(id) => self.rows.iter().position(|r| r.id == *id),
            Found::Nothing => None,
        }
    }

    /// Reads the console files of the connections whose Consoles node shows, from `root`.
    pub fn read_consoles(&mut self, root: &Path) {
        let shown: Vec<String> = self.expanded.iter().filter_map(|id| id.strip_suffix("/consoles")).filter(|c| self.expanded.contains(*c)).map(str::to_owned).collect();
        self.consoles.retain(|c, _| shown.contains(c));
        for c in shown {
            let mut names: Vec<String> = std::fs::read_dir(root.join(&c)).into_iter().flatten().flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| n.to_ascii_lowercase().ends_with(".sql"))
                .collect();
            names.sort_by_key(|n| n.to_lowercase());
            self.consoles.insert(c, names);
        }
    }

    /// The rows again from `connections`, their consoles under `root` (as last read) and `schema`; the selection stays
    /// on its row, or on the nearest row above it that remains.
    pub fn build<'a>(&mut self, connections: &[Connection], problems: impl Fn(&Connection) -> Option<String>, root: &Path, schema: impl Fn(&str) -> Schema<'a>) {
        let old = std::mem::take(&mut self.rows);
        let open = |id: &str| self.expanded.contains(id);
        let mut rows = Vec::new();
        if connections.is_empty() {
            rows.push(Row { id: "+".into(), depth: 0, label: "Add Connection…".into(), item: Item::AddConnection, connection: String::new(), expanded: None, problem: None });
        }
        let note = |id: String, depth, label: String, connection: &str| Row { id, depth, label, item: Item::Note, connection: connection.to_owned(), expanded: None, problem: None };
        for c in connections {
            let id = c.id.clone();
            let problem = problems(c);
            rows.push(Row { id: id.clone(), depth: 0, label: c.name.clone(), item: Item::Connection(c.kind), connection: id.clone(), expanded: Some(open(&id)), problem });
            if !open(&id) { continue; }
            let consoles = format!("{id}/consoles");
            rows.push(Row { id: consoles.clone(), depth: 1, label: "Consoles".into(), item: Item::Consoles, connection: id.clone(), expanded: Some(open(&consoles)), problem: None });
            if open(&consoles) {
                let names = self.consoles.get(&id).map_or(&[][..], Vec::as_slice);
                if names.is_empty() { rows.push(note(format!("{consoles}/"), 2, "No consoles".into(), &id)); }
                for name in names {
                    rows.push(Row { id: format!("{consoles}/{name}"), depth: 2, label: name.clone(), item: Item::Console(root.join(&id).join(name)), connection: id.clone(), expanded: None, problem: None });
                }
            }
            let tables = format!("{id}/schema");
            rows.push(Row { id: tables.clone(), depth: 1, label: "Schema".into(), item: Item::Schema, connection: id.clone(), expanded: Some(open(&tables)), problem: None });
            if !open(&tables) { continue; }
            let catalog = match schema(&id) {
                Schema::Closed | Schema::Loading => { rows.push(note(format!("{tables}/"), 2, "Loading…".into(), &id)); continue; }
                Schema::Failed(e) => { rows.push(note(format!("{tables}/"), 2, e.to_owned(), &id)); continue; }
                Schema::Ready(catalog) => catalog,
            };
            if catalog.relations.is_empty() { rows.push(note(format!("{tables}/"), 2, "No tables or views".into(), &id)); }
            // A server's relations come qualified by their schema, which gets a node of its own.
            let mut namespace: Option<&str> = None;
            for r in &catalog.relations {
                let (parent, depth, label) = match split_schema(&r.name).filter(|_| !c.kind.file()) {
                    Some((schema, name)) => {
                        let node = format!("{tables}/{schema}");
                        if namespace != Some(schema) {
                            namespace = Some(schema);
                            rows.push(Row { id: node.clone(), depth: 2, label: schema.to_owned(), item: Item::Namespace(schema.to_owned()), connection: id.clone(), expanded: Some(open(&node)), problem: None });
                        }
                        if !open(&node) { continue; }
                        (node, 3, name.to_owned())
                    }
                    None => (tables.clone(), 2, r.name.clone()),
                };
                let table = format!("{parent}/{label}");
                rows.push(Row { id: table.clone(), depth, label, item: Item::Relation(r.name.clone()), connection: id.clone(), expanded: Some(open(&table)), problem: None });
                if !open(&table) { continue; }
                for column in &r.columns {
                    let label = if column.data_type.is_empty() { column.name.clone() } else { format!("{} {}", column.name, column.data_type) };
                    rows.push(Row { id: format!("{table}/{}", column.name), depth: depth + 1, label, item: Item::Column, connection: id.clone(), expanded: None, problem: None });
                }
            }
        }
        // A selection whose row went (its node collapsed or removed) moves to the nearest earlier row that remains.
        if let Some(id) = &self.selected && !rows.iter().any(|r| &r.id == id) {
            let before = old.iter().position(|r| &r.id == id).unwrap_or(0);
            self.selected = old[..before].iter().rev().find(|r| rows.iter().any(|n| n.id == r.id)).map(|r| r.id.clone()).or_else(|| rows.first().map(|r| r.id.clone()));
        }
        self.rows = rows;
    }

    fn save(&self) {
        let Some(path) = &self.path else { return };
        let saved = Saved { shown: self.shown, width: self.width, expanded: self.expanded.clone() };
        let Ok(text) = serde_json::to_string_pretty(&saved) else { return };
        // shortcut: a failed write keeps the panel as it is until Lenz SQL quits; the next change writes it again.
        if let Some(dir) = path.parent() { let _ = std::fs::create_dir_all(dir); }
        let temp = path.with_extension("json.tmp");
        let _ = std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path));
    }
}

/// A qualified name's schema and the rest, split at the first dot outside double quotes.
fn split_schema(name: &str) -> Option<(&str, &str)> {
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
        let server = Server { host: "h".into(), port: 5432, database: "d".into(), user: "u".into(), tls: Tls::Disable, ca_file: None, secret: Secret::None, statement_timeout: None };
        let connections = [Connection { id: "w".into(), name: "W".into(), kind: Kind::Postgresql, path: PathBuf::new(), server: Some(server), production: false }];
        let relation = |name: &str| Relation { name: name.into(), columns: vec![Column { name: "id".into(), data_type: "integer".into() }] };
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
        assert_eq!(rows, [(1, "Schema"), (2, "\"a.b\""), (2, "public"), (3, "t"), (3, "u"), (4, "id integer")]);
        assert_eq!(panel.rows().iter().find(|r| r.label == "u").unwrap().item, Item::Relation("public.u".into()));
    }
}
