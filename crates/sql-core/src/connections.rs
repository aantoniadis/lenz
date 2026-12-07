//! The connection list, `connections.toml` in Lenz SQL's settings folder. It never holds a password.
//!
//! ```toml
//! [[connection]]
//! name = "Orders"
//! kind = "sqlite"
//! path = "/data/orders.db"   # relative paths are read from the list's folder
//! ```
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sqlite,
}

/// A saved connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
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
    let file: File = match toml::from_str(&text) {
        Ok(file) => file,
        Err(e) => return (Vec::new(), vec![format!("{}: {}", path.display(), e.message())]),
    };
    let folder = path.parent().unwrap_or(Path::new(""));
    let (mut found, mut problems) = (Vec::<Connection>::new(), Vec::new());
    for entry in file.connection {
        let name = entry.name.trim().to_owned();
        let problem = if name.is_empty() {
            Some("a connection has no name".to_owned())
        } else if found.iter().any(|c| c.name == name) {
            Some(format!("{name}: the name is used twice"))
        } else if entry.kind != "sqlite" {
            Some(format!("{name}: kind {:?} is not supported yet (sqlite is)", entry.kind))
        } else if entry.path.is_none() {
            Some(format!("{name}: a SQLite connection needs a path"))
        } else {
            None
        };
        match (problem, entry.path) {
            (Some(problem), _) => problems.push(problem),
            (None, Some(file)) => found.push(Connection { name, kind: Kind::Sqlite, path: folder.join(file) }),
            (None, None) => {}
        }
    }
    (found, problems)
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
            Connection { name: "Orders".into(), kind: Kind::Sqlite, path: dir.path().join("orders.db") },
            Connection { name: "Abs".into(), kind: Kind::Sqlite, path: "/data/a.db".into() },
        ]);
        assert_eq!(problems, ["Orders: the name is used twice", "Pg: kind \"postgresql\" is not supported yet (sqlite is)"]);
        std::fs::write(&list, "[[connection]\n").unwrap();
        let (found, problems) = load(Some(&list));
        assert!(found.is_empty() && problems.len() == 1, "{problems:?}");
    }
}
