//! The connection list, `connections.toml` in Lenz SQL's settings folder. It never holds a password.
//!
//! ```toml
//! [[connection]]
//! id = "orders"              # names its consoles folder; the name when left out
//! name = "Orders"
//! kind = "sqlite"
//! path = "/data/orders.db"   # relative paths are read from the list's folder
//! ```
use std::path::{Path, PathBuf};

/// A kind of database. Only SQLite connects so far; the Add Connection form lists the rest with their fields
/// disabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sqlite,
    Duckdb,
    Postgresql,
    Redshift,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Sqlite, Kind::Duckdb, Kind::Postgresql, Kind::Redshift];

    pub fn label(self) -> &'static str {
        match self { Kind::Sqlite => "SQLite", Kind::Duckdb => "DuckDB", Kind::Postgresql => "PostgreSQL", Kind::Redshift => "Redshift" }
    }

    /// Its `kind` value in the list.
    pub fn key(self) -> &'static str {
        match self { Kind::Sqlite => "sqlite", Kind::Duckdb => "duckdb", Kind::Postgresql => "postgresql", Kind::Redshift => "redshift" }
    }

    /// Why Lenz SQL cannot connect to it yet.
    pub fn missing(self) -> Option<&'static str> {
        match self {
            Kind::Sqlite => None,
            Kind::Duckdb => Some("DuckDB arrives with ticket 05"),
            Kind::Postgresql => Some("PostgreSQL arrives with ticket 04"),
            Kind::Redshift => Some("Redshift arrives with ticket 09"),
        }
    }

    /// A kind whose database is one file.
    pub fn file(self) -> bool { matches!(self, Kind::Sqlite | Kind::Duckdb) }
}

/// A saved connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// Stable while the connection is renamed: its consoles folder's name.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// The database file of a file-based kind.
    pub path: PathBuf,
}

#[derive(serde::Deserialize)]
struct File {
    #[serde(default)]
    connection: Vec<Entry>,
}

#[derive(serde::Deserialize)]
struct Entry {
    id: Option<String>,
    name: String,
    kind: String,
    path: Option<PathBuf>,
}

/// The list at `path`, and why any entry was skipped. A missing file is an empty list.
pub fn load(path: Option<&Path>) -> (Vec<Connection>, Vec<String>) {
    let Some(path) = path else { return (Vec::new(), Vec::new()) };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), Vec::new()),
        Err(e) => return (Vec::new(), vec![format!("{}: {e}", path.display())]),
    };
    match entries(&text, path.parent().unwrap_or(Path::new(""))) {
        Ok((found, problems)) => (found.into_iter().map(|f| f.connection).collect(), problems),
        Err(e) => (Vec::new(), vec![format!("{}: {e}", path.display())]),
    }
}

/// An entry of the list that loads: its place among the `[[connection]]` tables, and its path as written.
pub(crate) struct Found {
    pub at: usize,
    pub connection: Connection,
    pub path: String,
}

/// The entries of the list `text` that load, with paths read from `folder`, and why the others were skipped; or why
/// the list cannot be read. [`load`] and the wizard's writes share these rules.
pub(crate) fn entries(text: &str, folder: &Path) -> Result<(Vec<Found>, Vec<String>), String> {
    let file: File = toml::from_str(text).map_err(|e| e.message().to_owned())?;
    let (mut found, mut problems) = (Vec::<Found>::new(), Vec::new());
    for (at, entry) in file.connection.into_iter().enumerate() {
        let name = entry.name.trim().to_owned();
        let id = folder_name(entry.id.as_deref().unwrap_or(&name));
        let problem = if name.is_empty() {
            Some("a connection has no name".to_owned())
        } else if found.iter().any(|f| f.connection.name == name) {
            Some(format!("{name}: the name is used twice"))
        } else if id.is_empty() {
            Some(format!("{name}: its id names no folder"))
        } else if found.iter().any(|f| f.connection.id.eq_ignore_ascii_case(&id)) {
            Some(format!("{name}: its folder {id:?} belongs to another connection; give it its own id"))
        } else if entry.kind != "sqlite" {
            Some(format!("{name}: kind {:?} is not supported yet (sqlite is)", entry.kind))
        } else if entry.path.is_none() {
            Some(format!("{name}: a SQLite connection needs a path"))
        } else {
            None
        };
        match (problem, entry.path) {
            (Some(problem), _) => problems.push(problem),
            (None, Some(file)) => found.push(Found { at, path: file.to_string_lossy().into_owned(), connection: Connection { id, name, kind: Kind::Sqlite, path: folder.join(file) } }),
            (None, None) => {}
        }
    }
    Ok((found, problems))
}

/// Connection `id`'s path as the list at `list` writes it.
pub(crate) fn written_path(list: &Path, id: &str) -> Option<String> {
    let text = std::fs::read_to_string(list).ok()?;
    let (found, _) = entries(&text, list.parent().unwrap_or(Path::new(""))).ok()?;
    found.into_iter().find(|f| f.connection.id == id).map(|f| f.path)
}

/// What the wizard writes for a connection: the list's own words, its path as typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub name: String,
    pub kind: Kind,
    pub path: String,
    /// Written only when it differs from the name's folder.
    pub id: Option<String>,
}

/// Adds `entry` at the end of the list at `list`, creating the list when there is none.
pub fn add(list: &Path, entry: &Written) -> Result<(), String> {
    change(list, |doc, _| {
        let tables = tables(doc, true)?;
        let mut table = toml_edit::Table::new();
        if let Some(id) = &entry.id { table.insert("id", toml_edit::value(id.as_str())); }
        table.insert("name", toml_edit::value(entry.name.as_str()));
        table.insert("kind", toml_edit::value(entry.kind.key()));
        table.insert("path", toml_edit::value(entry.path.as_str()));
        tables.push(table);
        Ok(Some(tables.len() - 1))
    })
}

/// Changes connection `id`'s name and path to `entry`'s, writing only what changed: its comments, other keys and
/// place stay. A new name keeps the consoles folder by writing the id.
pub fn edit(list: &Path, id: &str, entry: &Written) -> Result<(), String> {
    change(list, |doc, found| {
        let at = found.iter().find(|f| f.connection.id == id).ok_or(GONE)?;
        let (name, path) = (at.connection.name.clone(), at.path.clone());
        let table = tables(doc, false)?.get_mut(at.at).ok_or(GONE)?;
        if entry.name != name {
            set(table, "name", &entry.name);
            if !table.contains_key("id") && folder_name(&entry.name) != id { set(table, "id", id); }
        }
        if entry.path != path { set(table, "path", &entry.path); }
        Ok(Some(at.at))
    })
}

/// Removes connection `id` from the list.
pub fn remove(list: &Path, id: &str) -> Result<(), String> {
    change(list, |doc, found| {
        let at = found.iter().find(|f| f.connection.id == id).ok_or(GONE)?.at;
        let tables = tables(doc, false)?;
        // The comment block right above the header goes with it; text before a blank line above that stays.
        let prefix = tables.get(at).and_then(|t| t.decor().prefix()).and_then(|p| p.as_str()).unwrap_or("").to_owned();
        let kept = prefix.rfind("\n\n").and_then(|end| prefix.get(..end + 2)).unwrap_or("").to_owned();
        tables.remove(at);
        if kept.is_empty() { return Ok(None); }
        match tables.get_mut(at) {
            Some(next) => {
                let rest = next.decor().prefix().and_then(|p| p.as_str()).unwrap_or("").trim_start_matches('\n').to_owned();
                next.decor_mut().set_prefix(kept + &rest);
            }
            None => {
                let rest = doc.trailing().as_str().unwrap_or("").to_owned();
                doc.set_trailing(kept + &rest);
            }
        }
        Ok(None)
    })
}

const GONE: &str = "It is no longer in connections.toml: Reload Connections";

/// Reads the list at `list`, applies `edit` and writes it back, unless nothing changed. `edit` returns the table that
/// must load afterwards: a change the list would skip is refused, and the file keeps its bytes.
fn change(list: &Path, edit: impl FnOnce(&mut toml_edit::DocumentMut, &[Found]) -> Result<Option<usize>, String>) -> Result<(), String> {
    let text = match std::fs::read_to_string(list) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("connections.toml cannot be read: {e}")),
    };
    let folder = list.parent().unwrap_or(Path::new(""));
    let unreadable = |e: String| format!("connections.toml has an error; fix it by hand first: {e}");
    let (found, _) = entries(&text, folder).map_err(unreadable)?;
    let mut doc: toml_edit::DocumentMut = text.parse().map_err(|e: toml_edit::TomlError| unreadable(e.message().to_owned()))?;
    let expect = edit(&mut doc, &found)?;
    let new = doc.to_string();
    if new == text { return Ok(()); }
    let (after, problems) = entries(&new, folder).map_err(unreadable)?;
    if let Some(at) = expect && !after.iter().any(|f| f.at == at) {
        let problem = problems.into_iter().last().unwrap_or_else(|| "the list would skip it".to_owned());
        return Err(format!("Not saved: {problem}"));
    }
    // A linked list is written where it leads, so the link stays.
    let target = std::fs::canonicalize(list).unwrap_or_else(|_| list.to_owned());
    if let Some(parent) = target.parent() { std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?; }
    lenz_content::write::put(&target, &lenz_content::write::Entry::File { bytes: new.into_bytes(), mode: None }).map_err(|e| e.to_string())
}

/// The list's `[[connection]]` tables; made when `create` and there are none.
fn tables(doc: &mut toml_edit::DocumentMut, create: bool) -> Result<&mut toml_edit::ArrayOfTables, String> {
    if create && !doc.contains_key("connection") {
        doc.insert("connection", toml_edit::Item::ArrayOfTables(toml_edit::ArrayOfTables::new()));
    }
    doc.get_mut("connection").ok_or(GONE)?.as_array_of_tables_mut()
        .ok_or_else(|| "connections.toml lists its connections in a form Lenz SQL does not edit: change it by hand".to_owned())
}

/// Sets `key` to `text`, keeping the comment beside the old value.
fn set(table: &mut toml_edit::Table, key: &str, text: &str) {
    match table.get_mut(key).and_then(toml_edit::Item::as_value_mut) {
        Some(value) => {
            let decor = value.decor().clone();
            *value = text.into();
            *value.decor_mut() = decor;
        }
        None => { table.insert(key, toml_edit::value(text)); }
    }
}

/// `text` as one folder name: no separators, control characters or leading dots, so it never leaves the consoles
/// folder.
pub(crate) fn folder_name(text: &str) -> String {
    let name: String = text.trim().chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    name.trim_start_matches('.').trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_entries_load_with_paths_from_the_lists_folder_and_bad_entries_say_why() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        assert_eq!(load(Some(&list)), (vec![], vec![]), "no list yet");
        std::fs::write(&list, "[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"orders.db\"\n\n[[connection]]\nname = \"Abs\"\nkind = \"sqlite\"\npath = \"/data/a.db\"\n\n[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"x.db\"\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n").unwrap();
        let (found, problems) = load(Some(&list));
        assert_eq!(found, [
            Connection { id: "Orders".into(), name: "Orders".into(), kind: Kind::Sqlite, path: dir.path().join("orders.db") },
            Connection { id: "Abs".into(), name: "Abs".into(), kind: Kind::Sqlite, path: "/data/a.db".into() },
        ]);
        assert_eq!(problems, ["Orders: the name is used twice", "Pg: kind \"postgresql\" is not supported yet (sqlite is)"]);
        std::fs::write(&list, "[[connection]]\nid = \"../up\"\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n\n[[connection]]\nname = \"up\"\nkind = \"sqlite\"\npath = \"b.db\"\n\n[[connection]]\nid = \"..\"\nname = \"C\"\nkind = \"sqlite\"\npath = \"c.db\"\n").unwrap();
        let (found, problems) = load(Some(&list));
        assert_eq!(found.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["_up", "up"], "an id never leaves the consoles folder");
        assert_eq!(problems, ["C: its id names no folder"]);
        std::fs::write(&list, "[[connection]]\nname = \"Orders\"\nkind = \"sqlite\"\npath = \"a.db\"\n\n[[connection]]\nid = \"orders\"\nname = \"Other\"\nkind = \"sqlite\"\npath = \"b.db\"\n").unwrap();
        let (found, problems) = load(Some(&list));
        assert_eq!(found.len(), 1);
        assert!(problems[0].contains("belongs to another connection"), "{problems:?}");
        std::fs::write(&list, "[[connection]\n").unwrap();
        let (found, problems) = load(Some(&list));
        assert!(found.is_empty() && problems.len() == 1, "{problems:?}");
    }

    const COMMENTED: &str = "# My databases.\n\n# The shop.\n[[connection]]\nname = \"Orders\"  # the live copy\nkind = \"sqlite\"\npath = \"orders.db\"\ncolour = \"red\"  # not Lenz SQL's\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n# The end.\n";

    fn entry(name: &str, path: &str) -> Written { Written { name: name.into(), kind: Kind::Sqlite, path: path.into(), id: None } }

    #[test]
    fn writes_keep_comments_order_and_unknown_keys() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        std::fs::write(&list, COMMENTED).unwrap();
        add(&list, &entry("Sales", "sales.db")).unwrap();
        let added = std::fs::read_to_string(&list).unwrap();
        // The file's last comment stays last.
        assert_eq!(added, COMMENTED.replace("# The end.\n", "\n[[connection]]\nname = \"Sales\"\nkind = \"sqlite\"\npath = \"sales.db\"\n# The end.\n"));
        edit(&list, "Orders", &entry("Shop", "orders.db")).unwrap();
        let renamed = std::fs::read_to_string(&list).unwrap();
        assert_eq!(renamed, added.replace("name = \"Orders\"  # the live copy\n", "name = \"Shop\"  # the live copy\n")
            .replace("colour = \"red\"  # not Lenz SQL's\n", "colour = \"red\"  # not Lenz SQL's\nid = \"Orders\"\n"), "a rename keeps the folder by its id");
        assert_eq!(load(Some(&list)).0.iter().map(|c| (c.id.as_str(), c.name.as_str())).collect::<Vec<_>>(), [("Orders", "Shop"), ("Sales", "Sales")]);
        edit(&list, "Orders", &entry("Shop", "orders.db")).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), renamed, "nothing changed: the same bytes");
        remove(&list, "Sales").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), renamed.replace("\n[[connection]]\nname = \"Sales\"\nkind = \"sqlite\"\npath = \"sales.db\"\n", ""));
        // The first entry goes with the comment above its header; the file's own first comment stays.
        remove(&list, "Orders").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "# My databases.\n\n[[connection]]\nname = \"Pg\"\nkind = \"postgresql\"\n# The end.\n");
    }

    #[test]
    fn a_write_the_list_would_skip_or_cannot_read_is_refused_and_the_bytes_stay() {
        let dir = tempfile::tempdir().unwrap();
        let list = dir.path().join("connections.toml");
        add(&list, &entry("A", "a.db")).unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "[[connection]]\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n", "a new list");
        std::fs::write(&list, "# Top.\n\n# A.\n[[connection]]\nname = \"A\"\nkind = \"sqlite\"\npath = \"a.db\"\n").unwrap();
        remove(&list, "A").unwrap();
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "# Top.\n\n", "the last entry: the file's comment stays");
        add(&list, &entry("A", "a.db")).unwrap();
        let before = std::fs::read(&list).unwrap();
        assert!(add(&list, &entry("A", "b.db")).unwrap_err().contains("used twice"));
        assert!(edit(&list, "gone", &entry("B", "b.db")).unwrap_err().contains("no longer"));
        assert_eq!(std::fs::read(&list).unwrap(), before);
        std::fs::write(&list, "[[connection]\n").unwrap();
        assert!(add(&list, &entry("B", "b.db")).unwrap_err().contains("fix it by hand"));
        std::fs::write(&list, "connection = [{ name = \"A\", kind = \"sqlite\", path = \"a.db\" }]\n").unwrap();
        assert!(add(&list, &entry("B", "b.db")).unwrap_err().contains("by hand"));
        assert_eq!(std::fs::read_to_string(&list).unwrap(), "connection = [{ name = \"A\", kind = \"sqlite\", path = \"a.db\" }]\n");
    }
}