//! New untitled documents and Save As. Identity moves to the destination only after its write is confirmed.
use super::*;
use crate::save::{self, Outcome, ReplaceChoice, ReplacePrompt, Status};
use lenz_content::write::{WriteError, WriteOutcome};

pub(super) type FileIdentity = (u64, u64, u64, Option<std::time::SystemTime>);

impl Session {
    pub(super) fn new_document(&mut self) -> Effect {
        self.close_saved_comparison();
        self.untitled_seq += 1;
        let n = self.untitled_seq;
        let source = PathBuf::from(format!("{}{n}", crate::tabs::UNTITLED));
        let version = self.versions.fetch_add(1, Ordering::Relaxed) + 1;
        let doc = Arc::new(Document::retrieved(source.clone(), Path::new(""), version, ""));
        self.next_tab += 1;
        let id = TabId(self.next_tab);
        let mut tab = Tab::new(id, source, true);
        tab.pane = self.state.focused;
        tab.display = PathBuf::from(format!("Untitled-{n}"));
        tab.language = Some(None);
        tab.loaded = true;
        let at = self.state.active.and_then(|a| self.state.tabs.iter().position(|t| t.id == a)).map_or(self.state.tabs.len(), |i| i + 1);
        self.state.tabs.insert(at, tab);
        let from = self.here();
        self.admit_current(id, &doc, None);
        if let Some(entry) = self.state.tabs.iter().find(|t| t.id == id).and_then(|t| t.buffer).and_then(|b| self.state.sources.buffers.get_mut(&b)) {
            entry.untitled = true;
            entry.recovery = Some(format!("{}-{n}", self.recovery_token));
        }
        self.activate(id);
        if let Some(to) = self.here() { self.visit(from, to); }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    /// Replaces the host's SQL dialect and catalog for the file at `path`; replies computed for the old ones are
    /// dropped. `None` for both forgets the file.
    pub(super) fn set_host_sql(&mut self, path: PathBuf, dialect: Option<crate::sql_dialect::Dialect>, catalog: Option<Arc<crate::sql_metadata::Catalog>>) -> Effect {
        let new = (dialect.is_some() || catalog.is_some()).then_some(HostSql { dialect, catalog });
        if self.state.host_sql.get(&path) == new.as_ref() { return Effect::default(); }
        match new {
            Some(new) => { self.state.host_sql.insert(path.clone(), new); }
            None => { self.state.host_sql.remove(&path); }
        }
        if self.state.active().is_some_and(|t| t.source == path) {
            self.sql_generation += 1;
            self.sql_context_changed();
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    pub(super) fn save_as_disabled(&self, tab: TabId) -> Option<&'static str> {
        #[cfg(feature = "ai")]
        let canvas = self.state.canvas_of(tab).map(|_| self.canvas_saving.is_some());
        #[cfg(not(feature = "ai"))]
        let canvas = None;
        let busy = match canvas {
            Some(busy) => busy,
            None => {
                let Some(view) = self.state.view(tab) else { return Some("No loaded file is open") };
                if let Some(why) = view.intrinsic_export_disabled() { return Some(why); }
                view.save.status.busy()
            }
        };
        if busy { return Some("A save operation is running"); }
        if self.save_as_prompt().is_some() { return Some("Choose whether to replace the existing file first"); }
        None
    }

    pub(super) fn save_as(&mut self, tab: TabId, path: PathBuf) -> Effect {
        let effect = Effect { repaint: true, copy: None, ..Effect::default() };
        if let Some(why) = self.save_as_disabled(tab) { self.state.messages.push(why.into()); return effect; }
        #[cfg(feature = "ai")]
        let canvas = self.state.canvas_of(tab).map(|view| view.canvas().to_save()).map(|(canvas, without)| (canvas.text(), without));
        #[cfg(feature = "ai")]
        let path = if canvas.is_some() { canvas_files::with_suffix(&path) } else { path };
        match self.save_as_target(tab, &path) {
            Err(why) => self.state.messages.push(format!("Save As: {why}. Nothing was written.")),
            #[cfg(feature = "ai")]
            Ok((path, file)) if let Some(text) = canvas => match file {
                None => self.write_canvas(path, text, None),
                Some(file) => self.ask_to_replace(tab, save::Content::Canvas(text), path, file),
            },
            Ok((path, None)) => { self.close_saved_comparison(); self.submit_save_as(tab, path, None) }
            Ok((path, Some(file))) => {
                let Some(source) = self.state.source(tab).map(|s| SemanticSource::new(s)) else { return effect };
                self.ask_to_replace(tab, save::Content::Document(source), path, file);
            }
        }
        effect
    }

    fn ask_to_replace(&mut self, tab: TabId, content: save::Content, path: PathBuf, file: FileIdentity) {
        self.save_seq += 1;
        self.replacing = Some(save::Replacing { ticket: self.save_seq, tab, content, path, file });
    }

    /// Whether what a pending Replace would write is still what the user was asked about.
    fn replace_stands(&self, pending: &save::Replacing) -> bool {
        match &pending.content {
            save::Content::Document(of) => self.state.source(pending.tab).is_some_and(|source| of.matches(source)),
            #[cfg(feature = "ai")]
            save::Content::Canvas(_) => self.state.canvas_of(pending.tab).is_some(),
        }
    }

    /// Validated before any write: an absolute path in an existing folder that no other open view holds.
    fn save_as_target(&self, tab: TabId, path: &Path) -> Result<(PathBuf, Option<FileIdentity>), String> {
        if !path.is_absolute() || is_virtual(path) { return Err("choose an absolute file path".into()); }
        let path = normalized(path);
        if self.save_as_destination_reserved(&path) { return Err("this destination is already reserved by Save As; wait for that operation to finish".into()); }
        let Some(t) = self.state.tabs.iter().find(|t| t.id == tab) else { return Err("the document is closed".into()) };
        let identity = destination_identity(&path);
        let names = |o: &Tab| names_destination(o, &path, &identity);
        if names(t) { return Err("this is the document's current file; use Save".into()); }
        if t.canvas_id().and_then(|of| of.file()).is_some_and(|own| own == path || destination_identity(own) == identity) { return Err("this is the canvas's own file; choose another name".into()); }
        // A canvas has no buffer, as a tab that is not loaded yet.
        if let Some(other) = self.state.tabs.iter().find(|o| (o.buffer != t.buffer || t.is_canvas()) && o.read_only_side().is_none() && names(o)) {
            return Err(format!("{} is open in another tab; close it first", other.display.display()));
        }
        if !path.parent().is_some_and(Path::is_dir) { return Err("its folder does not exist".into()); }
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((path, None)),
            Err(e) => Err(e.to_string()),
            Ok(_) => match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => {
                    // Unix: from this same stat. Windows: metadata has no file index, so the file is opened for it.
                    #[cfg(unix)]
                    let (device, inode) = { use std::os::unix::fs::MetadataExt; (m.dev(), m.ino()) };
                    #[cfg(windows)]
                    let (device, inode) = lenz_content::write::file_key(&path).map_err(|e| e.to_string())?;
                    Ok((path, Some((device, inode, m.len(), m.modified().ok()))))
                }
                Ok(m) if m.is_dir() => Err("it is a folder".into()),
                Ok(_) => Err("it is not a regular file".into()),
                Err(_) => Err("it is a broken symbolic link".into()),
            },
        }
    }

    /// Reserve the destination throughout the decision and asynchronous write, including alternate
    /// spellings through symlinks. Navigation must not admit a second independent buffer there.
    pub(super) fn save_as_destination_reserved(&self, path: &Path) -> bool {
        let mut pending = self.replacing.as_ref()
            .filter(|pending| self.replace_stands(pending))
            .map(|pending| pending.path.as_path()).into_iter().chain(self.canvas_saving.as_deref()).chain(
            self.state.sources.buffers.values().filter_map(|entry| entry.save.captured.as_ref()
                .and_then(|captured| captured.save_as.as_ref()).map(|save_as| save_as.path.as_path()))).peekable();
        if pending.peek().is_none() { return false; }
        let identity = destination_identity(path);
        pending.any(|candidate| candidate == path || destination_identity(candidate) == identity)
    }

    /// The pending Replace decision, while its document is unchanged.
    pub fn save_as_prompt(&self) -> Option<ReplacePrompt> {
        let pending = self.replacing.as_ref().filter(|pending| self.replace_stands(pending))?;
        Some(ReplacePrompt { ticket: pending.ticket, path: pending.path.clone() })
    }

    pub(super) fn choose_replace(&mut self, ticket: u64, choice: ReplaceChoice) -> Effect {
        if self.replacing.as_ref().is_none_or(|p| p.ticket != ticket) { return Effect::default(); }
        let current = self.save_as_prompt().is_some();
        let Some(pending) = self.replacing.take() else { return Effect::default() };
        match choice {
            ReplaceChoice::Cancel => {}
            ReplaceChoice::Replace if !current => self.state.messages.push("Save As cancelled: the document changed. Nothing was written.".into()),
            ReplaceChoice::Replace => match self.save_as_disabled(pending.tab) {
                Some(why) => self.state.messages.push(why.into()),
                None => match self.save_as_target(pending.tab, &pending.path) {
                    Ok(_) => match pending.content {
                        save::Content::Document(_) => { self.close_saved_comparison(); self.submit_save_as(pending.tab, pending.path, Some(pending.file)) }
                        #[cfg(feature = "ai")]
                        save::Content::Canvas(text) => self.write_canvas(pending.path, text, Some(pending.file)),
                    },
                    Err(why) => self.state.messages.push(format!("Save As: {why}. Nothing was written.")),
                }
            },
        }
        Effect { repaint: true, copy: None, ..Effect::default() }
    }

    fn submit_save_as(&mut self, tab: TabId, target: PathBuf, replace: Option<FileIdentity>) {
        let Some(buffer) = self.state.tabs.iter().find(|t| t.id == tab).and_then(|t| t.buffer) else { return };
        let project = self.project_generation.load(Ordering::Acquire);
        self.save_seq += 1;
        let request = self.save_seq;
        let Some(entry) = self.state.sources.buffers.get_mut(&buffer) else { return };
        let Some(snapshot) = entry.snapshot.clone() else { return };
        // The document's own encoding choice; an untitled document is UTF-8 without a BOM.
        let (encoding, bom) = entry.save.read.as_ref().map_or_else(
            || entry.save.archive.as_ref().map_or((snapshot.source_meta().original_encoding(), snapshot.source_meta().had_bom()), |read| (read.encoding, read.bom)),
            |read| (read.snapshot.encoding.name(), read.snapshot.bom));
        let path = target.clone();
        let document = entry.document.clone();
        if !self.analysis.request_write(buffer, request, project, || {
            (Some(crate::analysis::Input::new(snapshot.clone(), document, project, false)), move |doc: Option<Arc<Document>>| {
                let Some(doc) = doc else { return Outcome::Rejected("Save As source is unavailable".into()) };
                Outcome::Written(match replace {
                    None => lenz_content::write::create_exact(&path, encoding, bom, doc.text()),
                    Some(file) => replace_existing(&path, file, encoding, bom, doc.text()),
                })
            })
        }) {
            self.state.messages.push("Save As admission is full; nothing was written. Try again later.".into());
            return;
        }
        if let Some(draft) = &mut entry.draft { draft.end_group(); }
        let prior = std::mem::replace(&mut entry.save.status, Status::Saving);
        entry.save.captured = Some(save::Captured { request, text: snapshot, compacting: false, save_as: Some(save::SaveAs { path: target, prior }) });
    }

    /// A Save As outcome. Only a confirmed write moves the document; otherwise it keeps its original identity and state.
    pub(super) fn saved_as(&mut self, buffer: crate::text::BufferId, request: u64, captured: Arc<crate::text::TextSnapshot>, save_as: save::SaveAs, outcome: Outcome) {
        let occupied = match &outcome {
            Outcome::Written(WriteOutcome::Saved { snapshot, target }) => self.state.tabs.iter().any(|tab|
                tab.buffer != Some(buffer) && tab.read_only_side().is_none()
                    && names_destination(tab, &snapshot.path, &target.canonical)),
            _ => false,
        };
        let Some(entry) = self.state.sources.buffers.get_mut(&buffer) else { return };
        let path = save_as.path.display().to_string();
        let message = match outcome {
            Outcome::Written(WriteOutcome::Saved { snapshot, target }) => {
                if !entry.snapshot.as_ref().is_some_and(|current| Arc::ptr_eq(current.source_meta(), captured.source_meta())) {
                    entry.save.status = save_as.prior;
                    self.state.messages.push(format!("Saved a copy as {path}, but the document changed identity meanwhile; it stays at its original location."));
                    return;
                }
                if occupied {
                    entry.save.status = save_as.prior;
                    self.state.messages.push(format!("Saved a copy as {path}, but another document now holds that destination; both documents stay at their original locations with their drafts."));
                    return;
                }
                let canonical = target.canonical.clone();
                // The New File document's record is superseded by the file it now is.
                let untitled = self.recovery_key(buffer);
                self.retarget(buffer, &snapshot.path, &canonical);
                if let Some(key) = untitled { self.recovery.discard(key); }
                let Some(entry) = self.state.sources.buffers.get_mut(&buffer) else { return };
                let Some(meta) = entry.snapshot.as_ref().map(|s| s.source_meta().clone()) else { return };
                let captured = Arc::new(captured.with_source_meta(meta));
                entry.save.written = Some((request, SemanticSource::new(&captured)));
                self.saved_baseline(buffer, captured, save::Baseline { snapshot, target });
                return;
            }
            Outcome::Written(WriteOutcome::Rejected(why)) => format!("Save As rejected: {why}. Nothing was written; the document is unchanged."),
            Outcome::Rejected(why) => format!("Save As rejected: {why}. Nothing was written; the document is unchanged."),
            Outcome::Written(WriteOutcome::Uncertain(why)) => format!("Save As outcome uncertain: {why}. The document stays at its original location with its draft; inspect {path} before choosing it again."),
            Outcome::Uncertain(why) => format!("Save As outcome uncertain: {why}. The document stays at its original location with its draft; inspect {path} before choosing it again."),
            Outcome::Rechecked(_) | Outcome::Compacted { .. } => String::new(),
        };
        entry.save.status = save_as.prior;
        if !message.is_empty() { self.state.messages.push(message); }
    }

    /// Move every view of `buffer` to its confirmed new file. The original file and its places are left alone.
    fn retarget(&mut self, buffer: crate::text::BufferId, to: &Path, canonical: &Path) {
        let to = normalized(to);
        let language = self.state.sources.buffers.get(&buffer).and_then(|e| e.snapshot.as_ref()).and_then(|s| {
            let first = s.reader_line_range(0);
            highlight::detect(&to, &s.copy_range(first.start..first.end.min(first.start + 4096)).unwrap_or_default())
        });
        let mut from = Vec::new();
        for t in self.state.tabs.iter_mut().filter(|t| t.buffer == Some(buffer)) {
            from.push(std::mem::replace(&mut t.source, to.clone()));
            t.display = to.clone();
            t.canonical = Some(canonical.to_path_buf());
            t.language = Some(language);
            t.unavailable = None;
            t.new_content();
        }
        for path in &from {
            self.cache.take_any(path);
            if path.to_str().is_some_and(|p| p.starts_with(crate::tabs::UNTITLED)) { self.state.history.rename(path, &to); }
        }
        self.state.sources.aliases.retain(|_, b| *b != buffer);
        self.state.sources.aliases.insert(canonical.to_path_buf(), buffer);
        let Some(entry) = self.state.sources.buffers.get_mut(&buffer) else { return };
        entry.untitled = false;
        entry.recovery = None;
        entry.document = Default::default();
        if let Some(snapshot) = &entry.snapshot {
            let meta = snapshot.source_meta().renamed(to.clone()).with_canonical(Some(canonical.to_path_buf())).with_language(language);
            entry.snapshot = Some(Arc::new(snapshot.with_source_meta(Arc::new(meta))));
        }
        if let Some(snapshot) = entry.snapshot.clone() { self.analysis.invalidate(&snapshot, self.project_generation.load(Ordering::Relaxed)); }
        self.rewatch();
    }
}

fn destination_identity(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).ok().or_else(|| Some(std::fs::canonicalize(path.parent()?).ok()?.join(path.file_name()?)))
        .unwrap_or_else(|| path.to_path_buf())
}

fn names_destination(tab: &Tab, path: &Path, identity: &Path) -> bool {
    tab.source == path || tab.canonical.as_deref() == Some(path)
        || tab.source == identity || tab.canonical.as_deref() == Some(identity)
        || std::iter::once(tab.source.as_path()).chain(tab.canonical.as_deref()).any(|source|
            crate::archive::Location::from_uri(source).is_some_and(|location| location.container == path || location.container == identity))
}

/// Replace only the file that was offered for replacement, through the exact identity-checked writer.
pub(super) fn replace_existing(path: &Path, file: FileIdentity, encoding: &'static str, bom: bool, text: &str) -> WriteOutcome {
    let raw = match lenz_content::write::read_exact_bytes(path) { Ok(raw) => raw, Err(e) => return WriteOutcome::Rejected(e) };
    let meta = raw.metadata();
    if (raw.target.device, raw.target.inode, meta.len(), meta.modified().ok()) != file { return WriteOutcome::Rejected(WriteError::ChangedOnDisk); }
    let snapshot = raw.snapshot(text, encoding, bom, false);
    lenz_content::write::write_exact(&snapshot, &raw.target, text)
}

impl Session {
    /// Where Save As starts and the name it suggests: the active file's folder and name, else the project root,
    /// else the working directory.
    pub fn save_as_start(&self) -> (PathBuf, Option<String>) {
        let file = self.state.active().filter(|t| t.is_file());
        if let Some(location) = file.and_then(|tab| crate::archive::Location::from_uri(&tab.source)) {
            let dir = location.container.parent().unwrap_or(Path::new("/")).to_path_buf();
            let name = location.member_name().and_then(|name| Path::new(name).file_name()).map(|name| name.to_string_lossy().into_owned());
            return (dir, name);
        }
        #[cfg(feature = "ai")]
        if let Some(start) = self.canvas_start() { return start; }
        let dir = file.and_then(|t| t.source.parent().map(Path::to_path_buf))
            .or_else(|| self.state.project.as_ref().map(|p| p.root().to_owned()))
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
        (dir, file.and_then(|t| t.source.file_name()).map(|n| n.to_string_lossy().into_owned()))
    }
}
