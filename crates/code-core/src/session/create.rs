//! Creating a file or folder from the explorer. Name, collision and folder rules are checked before anything
//! exists, a created file opens as that file with its own buffer, and the explorer selects what was made.
use super::*;
use crate::create::{self, Kind};
use crate::{run_config::{self, Here, Made}, test_scaffold::NewTest};
use lenz_content::write::WriteOutcome;

impl Session {
    /// The folder New File / New Folder create in, project-relative (`""` is the root): the explorer's highlighted
    /// folder, the folder holding its highlighted file, or the root. `None` when no folder is open.
    pub fn create_target(&self) -> Option<String> {
        let project = self.state.project.as_ref()?;
        let selected = self.state.explorer.selected.as_deref().filter(|s| !s.is_empty() && create::is_relative(s));
        Some(match selected {
            Some(row) if project.has_file(row) => row.rsplit_once('/').map_or_else(String::new, |(dir, _)| dir.to_string()),
            Some(row) if project.has_dir(row) => row.to_string(),
            _ => String::new(),
        })
    }

    /// Why `kind` named `name` cannot be created in folder `dir` (project-relative, `""` the root): what both
    /// adapters' prompts show, and what the session itself checks before anything is created. A name other entries
    /// take, a missing folder and a folder whose own mode refuses new entries are refused here; a folder that only
    /// looks writable still fails at the create, which reports it then.
    pub fn create_refusal(&self, dir: &str, name: &str) -> Option<String> {
        let Some(project) = self.state.project.as_ref() else { return Some("No folder is open".into()) };
        if let Some(why) = create::dir_refusal(dir).or_else(|| create::name_refusal(name)) {
            return Some(why);
        }
        let folder = if dir.is_empty() { project.root().to_path_buf() } else { project.root().join(dir) };
        let path = folder.join(name);
        match std::fs::symlink_metadata(&path) {
            Ok(_) => return Some(format!("{} already exists", create::relative(dir, name))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Some(format!("{} cannot be checked: {e}", path.display())),
        }
        match std::fs::metadata(&folder) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Some("That is not a folder".into()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some("The folder no longer exists".into()),
            Err(e) => return Some(format!("The folder cannot be read: {e}")),
        }
        // Windows ignores a folder's read-only attribute for writing into it; the creation itself reports a refusal.
        #[cfg(unix)]
        if std::fs::metadata(&folder).is_ok_and(|m| lenz_content::write::file_mode(&m) & 0o222 == 0) {
            return Some("The folder is read-only".into());
        }
        None
    }

    /// Create `kind` named `name` in folder `dir`, then show and select it; a file also opens as that file.
    pub(super) fn create_entry(&mut self, kind: Kind, dir: String, name: String) -> Effect {
        let repaint = Effect { repaint: true, copy: None, ..Effect::default() };
        if let Some(why) = self.create_refusal(&dir, &name) {
            self.state.messages.push(format!("{}: {why}. Nothing was created.", kind.label()));
            return repaint;
        }
        let Some(folder) = self.state.project.as_ref().map(|p| if dir.is_empty() { p.root().to_path_buf() } else { p.root().join(&dir) }) else {
            return Effect::default();
        };
        let path = folder.join(&name);
        let rel: Arc<str> = create::relative(&dir, &name).into();
        match kind {
            Kind::Folder => {
                if let Err(e) = std::fs::create_dir(&path) {
                    self.state.messages.push(format!("New folder: {e}. Nothing was created."));
                    return repaint;
                }
                if let Some(p) = &mut self.state.project { p.add_folder(rel.clone()); }
                self.state.tree_revision += 1;
                self.show_created(rel.clone());
                self.state.messages.push(format!("Created folder {rel}"));
                repaint
            }
            Kind::File => {
                // The exact writer creates a new file and never replaces an entry that appeared meanwhile.
                match lenz_content::write::create_exact(&path, "UTF-8", false, "") {
                    WriteOutcome::Saved { .. } => {}
                    WriteOutcome::Rejected(why) => {
                        self.state.messages.push(format!("New file: {why}. Nothing was created."));
                        return repaint;
                    }
                    WriteOutcome::Uncertain(why) => {
                        self.state.messages.push(format!("New file: the outcome is uncertain: {why}. Inspect {} before using it.", path.display()));
                        return repaint;
                    }
                }
                if let Some(p) = &mut self.state.project { p.add_file(rel.clone()); }
                self.state.tree_revision += 1;
                self.show_created(rel.clone());
                self.state.messages.push(format!("Created file {rel}"));
                // Kept, like a file opened from the explorer by double-click: later navigation cannot replace it.
                self.navigate(path, true, None, true)
            }
        }
    }

    /// Create Test: write the active file's missing test where its language's tools would put it, with their boilerplate
    /// ([`run_config::NewTests`]), then show and open it. Never replaces an existing file.
    pub(super) fn create_test(&mut self) -> Effect {
        if self.disabled(CommandId::CreateTest).is_none()
            && let Some(Made::Here(here)) = self.state.active().and_then(|t| run_config::made(&self.project_relative(&t.source)))
        {
            return self.create_test_here(here).unwrap_or_else(|why| {
                self.state.messages.push(format!("Create Test: {why}"));
                repaint_effect()
            });
        }
        match self.create_test_proposal() {
            Ok((target, _)) => self.create_test_at(&target),
            Err(why) => {
                self.state.messages.push(format!("Create Test: {why}"));
                repaint_effect()
            }
        }
    }

    /// Create Test where tests stand beside what they test: `here`'s text after the open file's last line, as one edit that is
    /// not saved. A file that has such tests shows them.
    fn create_test_here(&mut self, here: &Here) -> Result<Effect, &'static str> {
        let (tab, root) = self.state.active().zip(self.state.project.as_ref().map(|p| p.root())).ok_or("Open the file's project folder first")?;
        if let Some(why) = (here.refusal)(&tab.source, root) { return Err(why) }
        let rel = self.project_relative(&tab.source);
        let view = self.state.view(tab.id).ok_or("No loaded file is open")?;
        let doc = view.snapshot().clone();
        let module = tab.tests.as_ref().and_then(|t| t.module(doc.key().version)).ok_or("Lenz cannot see yet whether this file has tests")?;
        if let Some(line) = module {
            let effect = self.go_to_line(lenz_content::goto::LineColumn { line: line as u32 + 1, column: None });
            self.state.messages.push(format!("{rel} has a test module already"));
            return Ok(effect);
        }
        if let Some(why) = self.text_action_disabled(CommandId::Paste) { return Err(why) }
        let end = doc.len_bytes();
        // One blank line stands before it.
        let blank = match doc.line_count() {
            last if !doc.reader_line_range(last - 1).is_empty() => 2,
            1 => 0,
            last => usize::from(!doc.reader_line_range(last - 2).is_empty()),
        };
        let newline = view.input_newline();
        let written = |text: &str| text.replace('\n', newline);
        let before = newline.repeat(blank);
        let caret = end + before.len() + written(here.text.get(..here.caret).unwrap_or_default()).len();
        let edit = crate::text::TextEdit { range: end..end, text: (before + &written(here.text)).into() };
        let id = tab.id;
        let effect = self.apply_planned(id, doc.key(), vec![edit], crate::text::EditKind::Replace, Some((vec![Selection { anchor: caret, head: caret }], 0)));
        if !effect.repaint { return Err("The file changed meanwhile") }
        if let Some(line) = self.state.source(id).map(|doc| doc.line_of(caret)) { self.bring_into_view(id, line, 0) }
        self.state.messages.push(format!("Added {} to {rel}. Undo takes it back", here.name));
        Ok(effect)
    }

    /// The test Create Test proposes for the active file: its project-relative path and its text. `Err` says why
    /// there is none (the file already has a test, or no test is made for its kind).
    pub fn create_test_proposal(&self) -> Result<(String, String), String> {
        self.proposed_test().map(|new| (new.path, new.text))
    }

    fn proposed_test(&self) -> Result<NewTest, String> {
        if let Some(why) = self.disabled(CommandId::CreateTest) { return Err(why.to_owned()); }
        let (rel, paths) = self.state.active().and_then(|t| {
            let project = self.state.project.as_ref()?;
            Some((project.relative(&t.source)?, project.paths()))
        }).ok_or("Open the file's project folder first")?;
        if let Ok(found) = crate::relevant::counterparts(&rel, paths.iter().map(|p| &**p)) && !found.test
            && let Some(existing) = found.candidates.first()
        {
            return Err(format!("this file already has a test, {existing} (Go to Test or Subject opens it). Nothing was created."));
        }
        let tests = run_config::new_tests(&rel).ok_or("no test can be proposed for this file")?;
        let text = self.state.active().map(|t| self.state.head(t)).unwrap_or_default();
        let source = run_config::Source { root: self.state.project.as_ref().map_or(Path::new(""), |p| p.root()), rel: &rel, text: &text, files: &paths, settings: self.state.semantics.settings() };
        (tests.propose)(&source).ok_or_else(|| "no test can be proposed for this file".into())
    }

    /// Why Create Test would not write at `target` (project-relative), for the prompt to say before it closes.
    pub fn create_test_refusal(&self, target: &str) -> Option<String> {
        let target = target.trim().trim_start_matches("./");
        if target.is_empty() { return Some("Enter the test's path".into()); }
        if !crate::create::is_relative(target) { return Some(format!("{target} is not a path inside the project")); }
        if let Some(why) = target.split('/').find_map(crate::create::name_refusal) { return Some(why); }
        let made = self.state.active().and_then(|t| run_config::new_tests(&self.project_relative(&t.source)));
        if let Some(tests) = made.filter(|t| !(t.named)(target)) { return Some(tests.refusal.into()); }
        let root = self.state.project.as_ref()?.root();
        if std::fs::symlink_metadata(root.join(target)).is_ok() { return Some(format!("{target} already exists")); }
        None
    }

    /// Create Test at `target` (project-relative, as proposed or edited): the proposed text, at that path. It must be
    /// a new test file inside the project.
    pub(super) fn create_test_at(&mut self, target: &str) -> Effect {
        let refuse = |s: &mut Self, why: String| { s.state.messages.push(format!("Create Test: {why}")); repaint_effect() };
        let mut new = match self.proposed_test() {
            Ok(new) => new,
            Err(why) => return refuse(self, why),
        };
        if let Some(why) = self.create_test_refusal(target) { return refuse(self, format!("{why}. Nothing was created.")); }
        let target = target.trim().trim_start_matches("./");
        if new.path != target {
            let was = std::mem::replace(&mut new.path, target.to_owned());
            if let Some(placed) = run_config::new_tests(target).and_then(|t| t.placed) { new = placed(new, &was) }
        }
        let NewTest { text, caret, .. } = new;
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_owned()) else { return Effect::default() };
        let target: Arc<str> = target.into();
        let path = root.join(&*target);
        if let Some(folder) = path.parent() && let Err(e) = std::fs::create_dir_all(folder) {
            return refuse(self, format!("{e}. Nothing was created."));
        }
        match lenz_content::write::create_exact(&path, "UTF-8", false, &text) {
            WriteOutcome::Saved { .. } => {}
            WriteOutcome::Rejected(why) => return refuse(self, format!("{why}. Nothing was created.")),
            WriteOutcome::Uncertain(why) => {
                self.state.messages.push(format!("Create Test: the outcome is uncertain: {why}. Inspect {} before using it.", path.display()));
                return repaint_effect();
            }
        }
        if let Some(p) = &mut self.state.project { p.add_file(target.clone()); }
        self.state.tree_revision += 1;
        self.show_created(target.clone());
        let before = text.get(..caret).unwrap_or_default();
        let line = before.bytes().filter(|&b| b == b'\n').count() as u32 + 1;
        let column = before.rsplit('\n').next().unwrap_or_default().chars().count() as u32 + 1;
        let effect = self.command(Command::OpenAt { path, at: lenz_content::goto::LineColumn { line, column: Some(column) } });
        // After opening: showing another file clears the messages.
        self.state.messages.push(format!("Created test {target}"));
        effect
    }

    /// Ask both adapters to show and select `rel`, which is what the user just created.
    pub(super) fn show_created(&mut self, rel: Arc<str>) {
        self.state.explorer.selected = Some(rel.to_string());
        let ticket = self.state.tree_reveal.as_ref().map_or(1, |(_, t)| t + 1);
        self.state.tree_reveal = Some((rel, ticket));
    }
}

fn repaint_effect() -> Effect {
    Effect { repaint: true, copy: None, ..Effect::default() }
}
