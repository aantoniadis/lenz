//! The project as the session shows it now, for what reads it to check a canvas.
use super::*;
use crate::agent::Workspace;

impl Session {
    /// The open project: its files and index as they are, and the open documents' text. `None` without a project folder.
    /// Cheap: shared snapshots, no file reads.
    pub(super) fn agent_workspace(&self) -> Option<Workspace> {
        let project = self.state.project.as_ref()?;
        let root = std::fs::canonicalize(project.root()).unwrap_or_else(|_| project.root().to_path_buf());
        let relative = |path: &Path| -> Option<Arc<str>> {
            let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            let rel = real.strip_prefix(&root).or_else(|_| path.strip_prefix(project.root())).ok()?;
            Some(rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/").into())
        };
        let mut open = std::collections::HashMap::new();
        for tab in &self.state.tabs {
            let Some(snapshot) = self.state.retained(tab) else { continue };
            let Some(rel) = relative(&tab.source) else { continue };
            open.entry(rel).or_insert_with(|| snapshot.clone());
        }
        Some(Workspace::new(root.clone(), self.state.index.snapshot(), open))
    }
}
