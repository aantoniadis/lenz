//! The consoles folder, `$XDG_DATA_HOME/lenz-sql/consoles/`: one folder per connection, named by its id, holding
//! plain `.sql` files. A file's connection is its folder; any other `.sql` file runs against the connection the user
//! picked for it, remembered per path in Lenz SQL's state.
use std::{collections::BTreeMap, path::{Path, PathBuf}};

use crate::Connection;

/// The file a new connection's folder starts with.
pub const CONSOLE: &str = "console.sql";

/// Creates the consoles folder and a folder with an empty [`CONSOLE`] for each connection that has none; an existing
/// folder and its files are never written. Returns why any could not be created.
pub fn ensure(root: &Path, connections: &[Connection]) -> Vec<String> {
    let mut problems = Vec::new();
    if let Err(e) = std::fs::create_dir_all(root) { return vec![format!("{}: {e}", root.display())]; }
    for c in connections {
        let folder = root.join(&c.id);
        if folder.exists() { continue; }
        let made = std::fs::create_dir(&folder).and_then(|()| std::fs::OpenOptions::new().write(true).create_new(true).open(folder.join(CONSOLE)).map(drop));
        if let Err(e) = made { problems.push(format!("{}: {e}", folder.display())); }
    }
    problems
}

/// The id of the consoles folder holding `path`, if it is inside `root`. Both are compared as Lenz Code reports
/// them and, failing that, with links resolved, so a linked data folder still matches.
pub fn folder_of(root: &Path, path: &Path) -> Option<String> {
    let inside = |root: &Path, path: &Path| path.strip_prefix(root).ok().and_then(|rest| rest.components().next()).and_then(|c| match c {
        std::path::Component::Normal(name) if rest_is_deeper(path, root) => name.to_str().map(str::to_owned),
        _ => None,
    });
    inside(root, path).or_else(|| inside(&std::fs::canonicalize(root).ok()?, &std::fs::canonicalize(path).ok()?))
}

/// A file directly in the consoles folder belongs to no connection; only one inside a connection's folder does.
fn rest_is_deeper(path: &Path, root: &Path) -> bool {
    path.strip_prefix(root).is_ok_and(|rest| rest.components().count() > 1)
}

/// The connections picked for `.sql` files outside the consoles folder, kept in `files.json` in Lenz SQL's state.
#[derive(Default)]
pub struct Files {
    path: Option<PathBuf>,
    picked: BTreeMap<PathBuf, String>,
}

impl Files {
    /// The list at `path`; a missing or unreadable one is empty. One that does not parse is kept aside as
    /// `files.json.unreadable` for the user, rather than written over at the next pick.
    pub fn load(path: Option<PathBuf>) -> Self {
        let text = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok());
        let picked = text.map(|t| serde_json::from_str(&t).unwrap_or_else(|_| {
            if let Some(p) = &path { let _ = std::fs::rename(p, p.with_extension("json.unreadable")); }
            BTreeMap::new()
        })).unwrap_or_default();
        Self { path, picked }
    }

    pub fn get(&self, file: &Path) -> Option<&str> { self.picked.get(file).map(String::as_str) }

    /// Remembers `id` for `file` and writes the list; returns why it could not be kept after a restart.
    pub fn set(&mut self, file: PathBuf, id: String) -> Result<(), String> {
        self.picked.insert(file, id);
        let Some(path) = &self.path else { return Ok(()) };
        let text = serde_json::to_string_pretty(&self.picked).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let entry = lenz_content::write::Entry::File { bytes: text.into_bytes(), mode: None };
        lenz_content::write::put(path, &entry).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::Kind;

    fn connection(id: &str) -> Connection { Connection { id: id.into(), name: id.into(), kind: Kind::Sqlite, path: "x.db".into(), server: None, production: false, color: None, autocommit: false, agents: Default::default() } }

    #[test]
    fn each_connection_gets_a_folder_with_an_empty_console_once_and_existing_files_stay() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("consoles");
        assert!(ensure(&root, &[connection("a")]).is_empty());
        assert_eq!(std::fs::read_to_string(root.join("a").join(CONSOLE)).unwrap(), "");
        std::fs::write(root.join("a").join(CONSOLE), "select 1").unwrap();
        std::fs::remove_file(root.join("a").join(CONSOLE)).unwrap();
        std::fs::write(root.join("a/kept.sql"), "select 2").unwrap();
        assert!(ensure(&root, &[connection("a"), connection("b")]).is_empty());
        assert!(!root.join("a").join(CONSOLE).exists(), "an existing folder is never written");
        assert!(root.join("b").join(CONSOLE).exists());
    }

    #[test]
    fn a_files_connection_is_its_folder_also_through_a_linked_data_folder() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("consoles");
        ensure(&root, &[connection("a")]);
        assert_eq!(folder_of(&root, &root.join("a/console.sql")).as_deref(), Some("a"));
        assert_eq!(folder_of(&root, &root.join("a/deeper/x.sql")).as_deref(), Some("a"));
        assert_eq!(folder_of(&root, &root.join("loose.sql")), None);
        assert_eq!(folder_of(&root, &d.path().join("elsewhere.sql")), None);
        #[cfg(unix)]
        {
            let link = d.path().join("link");
            std::os::unix::fs::symlink(&root, &link).unwrap();
            assert_eq!(folder_of(&link, &root.join("a/console.sql")).as_deref(), Some("a"));
            assert_eq!(folder_of(&root, &link.join("a/console.sql")).as_deref(), Some("a"));
        }
    }

    #[test]
    fn a_picked_connection_is_remembered_after_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let list = d.path().join("state/files.json");
        let mut files = Files::load(Some(list.clone()));
        files.set("/w/report.sql".into(), "a".into()).unwrap();
        assert_eq!(Files::load(Some(list.clone())).get(Path::new("/w/report.sql")), Some("a"));
        // A list that does not parse is kept aside, not written over.
        std::fs::write(&list, "{ broken").unwrap();
        let mut files = Files::load(Some(list.clone()));
        assert_eq!(files.get(Path::new("/w/report.sql")), None);
        files.set("/w/other.sql".into(), "b".into()).unwrap();
        assert_eq!(std::fs::read_to_string(list.with_extension("json.unreadable")).unwrap(), "{ broken");
        assert_eq!(Files::load(Some(list)).get(Path::new("/w/other.sql")), Some("b"));
    }
}
