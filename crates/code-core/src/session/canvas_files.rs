//! A canvas as a file, `<name>.canvas.json`: Save As writes one, opening one shows its canvas, and the canvas follows the file
//! on disk. Such a file may come from anyone: it is data, and what it leads to is inside the project.
use super::save_as_work::{replace_existing, FileIdentity};
use super::*;
use crate::agent::canvas::Drawn;
use crate::tabs::CanvasId;
use lenz_agent::canvas::{self, Drawing, MAX_BYTES};
use lenz_content::write::{create_exact, WriteOutcome};

const SUFFIX: &str = ".canvas.json";

/// The file name Save As suggests for a canvas with that title.
pub(super) fn name_for(title: &str) -> String {
    let words: Vec<String> = title.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect();
    let name: String = words.join("-").chars().take(60).collect();
    let name = name.trim_end_matches('-');
    format!("{}{SUFFIX}", if name.is_empty() { "canvas" } else { name })
}

/// Whether Lenz opens the file at `path` as a canvas.
pub(super) fn is_canvas_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|name| name.to_ascii_lowercase().ends_with(SUFFIX))
}

/// `path` with the ending by which Lenz knows a canvas.
pub(super) fn with_suffix(path: &Path) -> PathBuf {
    let Some(name) = path.file_name().filter(|_| !is_canvas_file(path)).map(|n| n.to_string_lossy()) else { return path.to_owned() };
    path.with_file_name(format!("{}{SUFFIX}", name.strip_suffix(".json").unwrap_or(&name)))
}

/// A canvas file a worker is reading; there is one worker for a file at a time.
pub(super) struct Reading {
    id: CanvasId,
    /// The user opened it, when [`Session::open_seq`] was this: it comes to the front unless they went on. None: it changed.
    open: Option<u64>,
    /// It changed, or was opened, since the worker began.
    again: bool,
}

fn text_of(path: &Path) -> Result<String, String> {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_BYTES as u64) { return Err(format!("it is over {} KiB", MAX_BYTES / 1024)); }
    let (_, read) = read(path).map_err(|e| match e { ReadError::Failed(why) => why, ReadError::Unstable => "it goes on changing".into() })?;
    String::from_utf8(read.bytes().to_vec()).map_err(|_| "it is not UTF-8 text".into())
}

impl State {
    /// The file of the active tab, when it is the source of a canvas.
    pub(crate) fn canvas_source(&self) -> Option<&Path> {
        let tab = self.active().filter(|t| t.is_file() && self.ai_on() && self.project.is_some())?;
        Some(tab.source.as_path()).filter(|path| !is_virtual(path) && is_canvas_file(path))
    }
}

impl Session {
    /// Opens `path` as a canvas. None: it opens as any other file, since it is no canvas's, a place in its text is asked for, or
    /// AI Features are off.
    pub(super) fn open_canvas_file(&mut self, path: &Path) -> Option<Effect> {
        if !self.state.ai_on() || is_virtual(path) || !is_canvas_file(path) { return None; }
        let path = normalized(path);
        if self.pending_goto.as_ref().is_some_and(|(to, _)| *to == path) { return None; }
        let id = CanvasId(path.to_str()?.to_owned());
        if self.state.project.is_none() {
            let effect = self.navigate(path, false, None, true);
            self.state.messages.push("Open the project's folder to see this canvas".into());
            return Some(effect);
        }
        self.close_saved_comparison();
        self.open_seq += 1;
        self.read_canvas(id, Some(self.open_seq));
        Some(Effect { repaint: true, ..Effect::default() })
    }

    /// Has a worker read the file of `id`, and then what became of the code it leads to.
    pub(super) fn read_canvas(&mut self, id: CanvasId, open: Option<u64>) {
        if let Some(reading) = self.canvas_reading.iter_mut().find(|r| r.id == id) {
            (reading.open, reading.again) = (open.or(reading.open), true);
            return;
        }
        let Some((path, project, code)) = id.file().map(Path::to_path_buf).zip(self.state.project.as_ref().map(Project::generation)).zip(self.agent_workspace()).map(|((a, b), c)| (a, b, c)) else { return };
        self.canvas_reading.push(Reading { id: id.clone(), open, again: false });
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Visible, move || {
            let read = text_of(&path)
                .and_then(|text| canvas::read(&text).map_err(|refusal| match refusal.problems.as_slice() { [first, _, ..] => format!("{first}, and {} more", refusal.count - 1), all => all.concat() }))
                .and_then(|canvas| Drawn::take(Drawing { id: id.0.clone(), canvas }, &code, &code)).map(Box::new);
            let _ = tx.send_blocking(Completion::CanvasRead { id, project, read });
        });
    }

    pub(super) fn canvas_read(&mut self, id: CanvasId, project: u64, read: Result<Box<Drawn>, String>) -> Effect {
        let Some(at) = self.canvas_reading.iter().position(|r| r.id == id).filter(|_| self.state.project.as_ref().map(Project::generation) == Some(project)) else { return Effect::default() };
        let Reading { open, again, .. } = self.canvas_reading.swap_remove(at);
        if again { self.read_canvas(id, open); return Effect::default(); }
        let Some(path) = id.file().map(Path::to_path_buf) else { return Effect::default() };
        let front = open == Some(self.open_seq);
        match read {
            Ok(drawn) => {
                if open.is_none() && self.state.canvas_view(&id).is_none() { return Effect::default(); }
                self.drop_value();
                self.state.keep_drawn(*drawn);
                if open.is_some() || self.state.canvas_tab(&id).is_some() { self.open_canvas(id, front); }
                if front && self.state.tabs.iter().any(|t| t.source == path && self.state.tab_dirty(t.id)) { self.state.messages.push("The canvas shows the saved file, without your unsaved edits".into()); }
                Effect { repaint: true, ..Effect::default() }
            }
            Err(why) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let effect = if front { self.navigate(path, false, None, true) } else { Effect::default() };
                // The name and the reason quote the file, which may come from anyone.
                self.state.messages.push(crate::agent::canvas::one_row(&match open {
                    Some(_) => format!("{name} is not a canvas Lenz can show: {why}"),
                    None => format!("{name} cannot be shown as it is now, so its canvas stays as it was: {why}"),
                }));
                Effect { repaint: true, ..effect }
            }
        }
    }

    /// Where Save As starts for the canvas in front, and the name it suggests.
    pub(super) fn canvas_start(&self) -> Option<(PathBuf, Option<String>)> {
        let id = self.state.active()?.canvas_id()?;
        if let Some(file) = id.file() { return Some((file.parent()?.to_owned(), file.file_name().map(|n| n.to_string_lossy().into_owned()))); }
        Some((self.state.project.as_ref()?.root().to_owned(), Some(name_for(&self.state.canvas_view(id)?.canvas().title))))
    }

    /// Writes a canvas on a worker: to a new file, or over the one the user agreed to replace.
    pub(super) fn write_canvas(&mut self, path: PathBuf, (text, without): (String, usize), replace: Option<FileIdentity>) {
        self.canvas_saving = Some(path.clone());
        let tx = self.tx.clone();
        self.jobs.submit(Priority::Visible, move || {
            let outcome = match replace {
                None => create_exact(&path, "UTF-8", false, &text),
                Some(file) => replace_existing(&path, file, "UTF-8", false, &text),
            };
            let _ = tx.send_blocking(Completion::CanvasSaved { path, without, outcome });
        });
    }

    pub(super) fn canvas_saved(&mut self, path: &Path, without: usize, outcome: WriteOutcome) -> Effect {
        self.canvas_saving = None;
        let path = self.state.project.as_ref().and_then(|p| canvas_work::project_file(p.root(), path)).unwrap_or_else(|| path.display().to_string());
        self.state.messages.push(match outcome {
            WriteOutcome::Saved { .. } if without == 0 => format!("Saved the canvas as {path}"),
            WriteOutcome::Saved { .. } => format!("Saved the canvas as {path}, without {without} value{} from a run", if without == 1 { "" } else { "s" }),
            WriteOutcome::Rejected(why) => format!("Save As rejected: {why}. Nothing was written."),
            WriteOutcome::Uncertain(why) => format!("Save As outcome uncertain: {why}. Inspect {path} before choosing it again."),
        });
        Effect { repaint: true, ..Effect::default() }
    }
}
