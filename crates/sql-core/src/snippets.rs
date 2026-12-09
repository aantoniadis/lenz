//! Saved snippets: named SQL kept across connections in `$XDG_CONFIG_HOME/lenz-sql/snippets.json`, newest first, to
//! insert at the caret.
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Snippet {
    pub name: String,
    pub sql: String,
}

/// The snippets and where they are kept (none: in memory only).
#[derive(Default)]
pub struct Snippets {
    path: Option<PathBuf>,
    list: Vec<Snippet>,
}

impl Snippets {
    /// The snippets at `path`; a missing or unreadable file is none.
    pub fn load(path: Option<PathBuf>) -> Self {
        let list = path.as_deref().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { path, list }
    }

    pub fn list(&self) -> &[Snippet] { &self.list }

    /// Keeps `sql` as `name`, first; one of the same name is replaced.
    pub fn add(&mut self, name: String, sql: String) -> Result<(), String> {
        self.list.retain(|s| s.name != name);
        self.list.insert(0, Snippet { name, sql });
        self.save()
    }

    pub fn remove(&mut self, i: usize) -> Result<(), String> {
        if i < self.list.len() { self.list.remove(i); }
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let text = serde_json::to_string_pretty(&self.list).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
        let temp = path.with_extension("json.tmp");
        std::fs::write(&temp, text).and_then(|()| std::fs::rename(&temp, path)).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_are_kept_newest_first_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippets.json");
        let mut s = Snippets::load(Some(path.clone()));
        s.add("a".into(), "select 1".into()).unwrap();
        s.add("b".into(), "select 2".into()).unwrap();
        s.add("a".into(), "select 3".into()).unwrap();
        let again = Snippets::load(Some(path));
        assert_eq!(again.list().iter().map(|s| (s.name.as_str(), s.sql.as_str())).collect::<Vec<_>>(), [("a", "select 3"), ("b", "select 2")]);
    }
}
