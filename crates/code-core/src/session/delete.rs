//! Deleting a file or folder from the explorer: into the trash by default, from where this session (or the desktop)
//! can restore it, or permanently once confirmed. Unsaved work is never deleted with its file: a document with a
//! draft must be saved or discarded first, and deleted work is not offered back by recovery.
use super::*;
use crate::relocate::Entries;
use crate::trash::{self, Removal, Trashed};

impl Session {
    /// What deleting `from` (project-relative) does, for the confirmation dialog: never the entries' contents.
    pub fn delete_prompt(&self, removal: Removal, from: impl Into<Entries>) -> String {
        let from = from.into();
        let root = self.state.project.as_ref().map(|p| p.root());
        let sources: Vec<PathBuf> = root.map_or_else(Vec::new, |root| from.iter().map(|from| root.join(from)).collect());
        let folder = sources.iter().any(|source| source.is_dir());
        let scopes: Vec<_> = sources.iter().map(|source| super::relocate_work::EntryScope::new(source)).collect();
        let open = self.state.tabs.iter().filter(|t| t.retrieved.is_none() && !t.untitled() && scopes.iter().any(|scope| scope.contains(t))).count();
        let what = match (from.len(), folder) {
            (1, true) => format!("the folder {from} and everything in it"),
            (_, true) => format!("{from}, with everything in the folders"),
            _ => from.to_string(),
        };
        let one = from.len() == 1;
        let how = match removal {
            Removal::Trash if one => "It moves to the trash; Restore Last Deleted Entry (or the desktop's trash) puts it back.",
            Removal::Trash => "They move to the trash; Restore Last Deleted Entry (or the desktop's trash) puts them back.",
            Removal::Permanent if one => "It is removed at once and cannot be restored.",
            Removal::Permanent => "They are removed at once and cannot be restored.",
        };
        let tabs = match open { 0 => String::new(), 1 if one => " Its open tab closes.".into(), 1 => " One open tab closes.".into(), n => format!(" {n} open tabs close.") };
        format!("{} {what}? {how}{tabs}", removal.label())
    }

    /// Why `from` cannot be deleted now: what both dialogs show, and what the session checks again before deleting.
    pub fn delete_refusal(&self, _removal: Removal, from: impl Into<Entries>) -> Option<String> {
        let from = from.into();
        if from.is_empty() { return Some("Choose a file or folder of the open project".into()); }
        from.iter().find_map(|from| self.delete_one_refusal(from))
    }

    fn delete_one_refusal(&self, from: &str) -> Option<String> {
        let Some(project) = self.state.project.as_ref() else { return Some("No folder is open".into()) };
        if from.is_empty() || !crate::create::is_relative(from) { return Some("Choose a file or folder of the open project".into()); }
        let source = project.root().join(from);
        if std::fs::symlink_metadata(&source).is_err() { return Some(format!("{from} is no longer there")); }
        let scope = super::relocate_work::EntryScope::new(&source);
        if let Some(tab) = self.state.tabs.iter().find(|t| t.is_file() && scope.contains(t) && self.state.tab_dirty(t.id)) {
            return Some(format!("{} has unsaved changes: save or discard them first", tab.title()));
        }
        self.relocate_blocked(&source)
    }

    /// Several entries are all checked before the first one goes; one that fails after that stays, the others still go.
    pub(super) fn delete_entry(&mut self, removal: Removal, from: Entries) -> Effect {
        let repaint = Effect { repaint: true, copy: None, ..Effect::default() };
        if let Some(why) = self.delete_refusal(removal, &from) {
            self.state.messages.push(format!("{}: {why}. Nothing was deleted.", removal.label()));
            return repaint;
        }
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let mut trashed = Vec::new();
        let results: Vec<(&String, bool, Result<(), String>)> = from.iter().map(|from| {
            let (gone, outcome) = self.delete_one(removal, &root, from, &mut trashed);
            (from, gone, outcome)
        }).collect();
        if !trashed.is_empty() { self.trashed.push(trashed); }
        self.state.tree_revision += 1;
        let parent = from.first().map_or("", |from| crate::relocate::split(from).0);
        self.state.explorer.selected = (!parent.is_empty()).then(|| parent.to_string());
        self.state.tree_marks.clear();
        self.state.tree_range = None;
        self.synced = 0;
        self.rewatch();
        let message = match (removal, results.as_slice()) {
            (Removal::Trash, [(from, _, Ok(()))]) => format!("Moved {from} to the trash. Restore Last Deleted Entry puts it back."),
            (Removal::Permanent, [(from, _, Ok(()))]) => format!("Deleted {from} permanently."),
            (Removal::Trash, [(_, _, Err(why))]) => format!("Delete: {why}. Nothing was deleted; Delete Permanently removes it without the trash."),
            (Removal::Permanent, [(_, true, Err(why))]) => format!("Delete Permanently: {why}."),
            (Removal::Permanent, [(from, false, Err(why))]) => format!("Delete Permanently: {why}. Some of {from} may remain; what remains is still listed."),
            (_, several) => {
                let done = several.iter().filter(|(_, _, r)| r.is_ok()).count();
                let failed = several.iter().find_map(|(from, _, r)| r.as_ref().err().map(|why| format!(" {from}: {why}."))).unwrap_or_default();
                match removal {
                    Removal::Trash => format!("Moved {done} of {} entries to the trash.{failed} Restore Last Deleted Entry puts them back.", several.len()),
                    Removal::Permanent => format!("Deleted {done} of {} entries permanently.{failed}", several.len()),
                }
            }
        };
        self.state.messages.push(message);
        repaint
    }

    /// Whether the entry is gone, and how its removal went.
    fn delete_one(&mut self, removal: Removal, root: &Path, from: &str, trashed: &mut Vec<Trashed>) -> (bool, Result<(), String>) {
        let source = root.join(from);
        let scope = super::relocate_work::EntryScope::new(&source);
        let outcome = match removal {
            Removal::Trash => trash::trash(&source, self.trash_home.as_deref()).map(|entry| trashed.push(entry)),
            Removal::Permanent => match std::fs::symlink_metadata(&source) {
                Ok(m) if m.is_dir() => std::fs::remove_dir_all(&source),
                _ => std::fs::remove_file(&source),
            }.map_err(|e| e.to_string()),
        };
        // What is gone is reconciled even after a partial failure; what remains stays open and listed.
        let gone = std::fs::symlink_metadata(&source).is_err();
        self.forget_deleted(&scope);
        if gone { if let Some(p) = &mut self.state.project { p.remove(from); } } else { self.rescan(); }
        (gone, outcome)
    }

    /// Open documents whose files are gone close (they are clean: a draft refuses the delete), their cached text
    /// goes, and recovery cannot offer them back.
    fn forget_deleted(&mut self, scope: &super::relocate_work::EntryScope) {
        if self.state.tabs.iter().any(|t| t.comparison_side.is_some() && scope.contains(t)) { self.close_saved_comparison(); }
        let closing: Vec<(TabId, PathBuf, Option<crate::text::BufferId>)> = self.state.tabs.iter()
            .filter(|t| t.retrieved.is_none() && !t.untitled() && scope.contains(t) && Stamp::of(&t.source).is_none())
            .map(|t| (t.id, t.source.clone(), t.buffer)).collect();
        for (id, path, buffer) in closing {
            self.release(id);
            self.remove_tab(id, true);
            self.cache.take_any(&path);
            self.recovery.discard(crate::recovery::Key::File { path: normalized(&path) });
            if let Some(buffer) = buffer.filter(|b| !self.state.tabs.iter().any(|t| t.buffer == Some(*b))) {
                self.state.sources.buffers.remove(&buffer);
                self.state.sources.aliases.retain(|_, b| *b != buffer);
            }
        }
    }

    /// Puts what this session last moved to the trash back where it was: all of it, when it went together.
    pub(super) fn restore_deleted(&mut self) -> Effect {
        let repaint = Effect { repaint: true, copy: None, ..Effect::default() };
        let Some(group) = self.trashed.pop() else {
            self.state.messages.push("Nothing was moved to the trash in this session".into());
            return repaint;
        };
        let count = group.len();
        let (mut names, mut failed, mut kept) = (Vec::new(), None, Vec::new());
        for entry in group {
            match trash::restore(&entry) {
                Ok(()) => names.push(self.state.project.as_ref().and_then(|p| p.relative(&entry.original)).map_or_else(|| entry.original.display().to_string(), |r| r.to_string())),
                Err(why) => {
                    failed.get_or_insert(why);
                    // Still in the trash but blocked: it stays offered. Gone from the trash: nothing left to offer.
                    if std::fs::symlink_metadata(&entry.item).is_ok() { kept.push(entry); }
                }
            }
        }
        if !kept.is_empty() { self.trashed.push(kept); }
        if !names.is_empty() { self.rescan(); }
        self.state.messages.push(match (names.as_slice(), failed) {
            ([name], None) => format!("Restored {name} from the trash."),
            (_, None) => format!("Restored {count} entries from the trash."),
            ([], Some(why)) => format!("Restore: {why}."),
            (some, Some(why)) => format!("Restored {} of {count} entries from the trash. {why}.", some.len()),
        });
        repaint
    }

    /// The home trash tests use instead of the user's own.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_trash_home_for_test(&mut self, home: PathBuf) { self.trash_home = Some(home); }
}
