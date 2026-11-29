//! Durable personal files use the ordinary retained document, Save and recovery paths.
use super::*;

impl Session {
    pub fn scratch_directory(&self) -> &Path { &self.scratch_dir }

    fn prepare_scratch_directory(&self) -> Result<(), String> {
        match std::fs::symlink_metadata(&self.scratch_dir) {
            Ok(m) if !m.file_type().is_dir() => return Err("The personal scratch folder must be a real directory, not a symbolic link".into()),
            Ok(_) => {},
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
            Err(e) => return Err(e.to_string()),
        }
        lenz_content::write::private_dir_builder().recursive(true).create(&self.scratch_dir).map_err(|e| e.to_string())?;
        if !std::fs::symlink_metadata(&self.scratch_dir).map_err(|e| e.to_string())?.file_type().is_dir() {
            return Err("The personal scratch folder must be a real directory, not a symbolic link".into());
        }
        Ok(())
    }

    /// Create lazily, when the user opens a scratch picker; never during ordinary startup.
    pub fn scratch_files(&self) -> Result<Vec<PathBuf>, String> {
        self.prepare_scratch_directory()?;
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&self.scratch_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().map_err(|e| e.to_string())?.is_file() { files.push(entry.path()); }
        }
        files.sort();
        Ok(files)
    }

    pub(super) fn new_scratch(&mut self, name: String) -> Effect {
        let result = (|| {
            if let Some(why) = crate::create::name_refusal(&name) { return Err(why); }
            self.prepare_scratch_directory()?;
            let path = self.scratch_dir.join(name);
            lenz_content::write::private_file_options().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
            Ok(path)
        })();
        match result {
            Ok(path) => self.command(Command::OpenRetained(path)),
            Err(why) => self.command(Command::Notice(format!("New scratch file: {why}. Existing files were not changed."))),
        }
    }

    /// New Scratch File of a kind: the next free `scratch_N.<extension>` in the personal folder, opened (and given its
    /// SQL dialect). An existing file is never reused or changed.
    pub(super) fn new_scratch_file(&mut self, kind: usize) -> Effect {
        let Some(kind) = crate::scratch::KINDS.get(kind).copied() else { return Effect::default() };
        let result = (|| -> Result<PathBuf, String> {
            self.prepare_scratch_directory()?;
            let names: Vec<String> = std::fs::read_dir(&self.scratch_dir).map_err(|e| e.to_string())?
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok()).collect();
            let path = self.scratch_dir.join(crate::scratch::next_name(names.iter().map(String::as_str), kind.extension)?);
            lenz_content::write::private_file_options().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
            Ok(path)
        })();
        match result {
            Ok(path) => {
                let effect = self.command(Command::OpenRetained(path));
                if let Some(dialect) = kind.dialect { self.command(Command::SetSqlDialect(Some(dialect))); }
                Effect { repaint: true, ..effect }
            }
            Err(why) => self.command(Command::Notice(format!("New scratch file: {why}. Existing files were not changed."))),
        }
    }

    pub(super) fn open_scratch(&mut self, path: PathBuf) -> Effect {
        if let Err(why) = self.prepare_scratch_directory() { return self.command(Command::Notice(format!("Scratch files: {why}"))); }
        if path.parent() != Some(self.scratch_dir.as_path()) || !std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file()) {
            return self.command(Command::Notice("Choose an existing file in the personal scratch folder".into()));
        }
        self.command(Command::OpenRetained(path))
    }
}
