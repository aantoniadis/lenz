//! Line breakpoints: where they are, what they ask for, and how they follow the text.
//!
//! A breakpoint is a [`Mark`]: it moves with its line as the document is edited (the same transform bookmarks use)
//! and is found again by its line's text when the file changes on disk. They belong to the window's session, not to
//! a debug session: set before Debug they are sent at its start, and changed during it they are sent at once.

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{places::Mark, text::TextSnapshot};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub mark: Mark,
    /// Stop only when this Ruby expression is true.
    pub condition: Option<String>,
    /// A logpoint: print this (with `{expressions}`) instead of stopping.
    pub log_message: Option<String>,
    /// Stop only on some hits: `N` (the Nth only), `>= N`, `> N`, `== N`, `!= N`, `<= N`, `< N`, `% N` (every Nth); see
    /// [`hit_count_meaning`].
    pub hit_condition: Option<String>,
    /// A disabled breakpoint stays in place without being sent.
    pub enabled: bool,
}

impl Breakpoint {
    /// 0-based line.
    pub fn line(&self) -> usize {
        self.mark.line
    }

    /// What it asks the debugger for (1-based line).
    pub fn spec(&self) -> debug_core::Spec {
        debug_core::Spec { line: self.mark.line as u32 + 1, condition: self.condition.clone(), hit_condition: self.hit_condition.clone(), log_message: self.log_message.clone() }
    }
}

/// What a hit count asks, as Ruby's debug gem reads it (`N`, or one of `== != > >= < <= %` then `N`): `Err` when it
/// is not one.
pub fn hit_count_meaning(text: &str) -> Result<String, &'static str> {
    const WRONG: &str = "A hit count is a number, or one of ==, !=, >, >=, <, <=, % and a number (>= 5, % 10)";
    let t = text.trim();
    let op_len = ["==", "!=", ">=", "<=", ">", "<", "%"].iter().find(|op| t.starts_with(**op)).map_or(0, |op| op.len());
    let (op, number) = (t.get(..op_len).unwrap_or_default(), t.get(op_len..).unwrap_or_default().trim());
    let n: u64 = match number.parse() { Ok(n) if !number.starts_with('+') => n, _ => return Err(WRONG) };
    let nth = |n: u64| match (n % 100, n % 10) {
        (11..=13, _) => format!("{n}th"),
        (_, 1) => format!("{n}st"),
        (_, 2) => format!("{n}nd"),
        (_, 3) => format!("{n}rd"),
        _ => format!("{n}th"),
    };
    Ok(match op {
        "" | "==" => format!("Stop on the {} hit only", nth(n)),
        "!=" => format!("Stop on every hit but the {}", nth(n)),
        ">=" => format!("Stop from the {} hit on", nth(n)),
        ">" => format!("Stop after {n} hits"),
        "<=" => format!("Stop on the first {n} hits"),
        "<" => format!("Stop on hits before the {}", nth(n)),
        _ if n == 0 => return Err(WRONG),
        _ => format!("Stop on every {} hit", nth(n)),
    })
}

/// The project file's format version.
const VERSION: u32 = 1;
/// The largest project breakpoints file read.
const MAX_FILE: u64 = 1 << 20;

#[derive(serde::Serialize, serde::Deserialize)]
struct Saved {
    v: u32,
    #[serde(default)]
    breakpoints: Vec<SavedBreakpoint>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedBreakpoint {
    /// Relative to the project, `/`-separated as the platform writes it.
    path: String,
    line: usize,
    #[serde(default)]
    anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    log: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hits: Option<String>,
    #[serde(default = "enabled")]
    enabled: bool,
}

fn enabled() -> bool {
    true
}

/// Every breakpoint of a window's session, ordered by file then line, one per line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoints {
    list: Vec<Breakpoint>,
    revision: u64,
}

impl Breakpoints {
    /// Bumped on every change.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn all(&self) -> &[Breakpoint] {
        &self.list
    }

    fn changed(&mut self) {
        self.list.sort_by(|a, b| (&a.mark.source, a.mark.line).cmp(&(&b.mark.source, b.mark.line)));
        // Edits can bring two onto one line: the first kept.
        self.list.dedup_by(|later, kept| later.mark.source == kept.mark.source && later.mark.line == kept.mark.line);
        self.revision += 1;
    }

    pub fn has(&self, source: &Path) -> bool {
        self.list.iter().any(|b| *b.mark.source == *source)
    }

    pub fn at(&self, source: &Path, line: usize) -> Option<&Breakpoint> {
        self.list.iter().find(|b| *b.mark.source == *source && b.mark.line == line)
    }

    /// `source`'s breakpoints on lines `rows`, for the gutter.
    pub fn in_rows(&self, source: &Path, rows: Range<usize>) -> impl Iterator<Item = &Breakpoint> {
        self.list.iter().filter(move |b| *b.mark.source == *source && rows.contains(&b.mark.line))
    }

    /// The files with breakpoints.
    pub fn sources(&self) -> Vec<PathBuf> {
        let mut sources: Vec<PathBuf> = self.list.iter().map(|b| b.mark.source.to_path_buf()).collect();
        sources.dedup();
        sources
    }

    /// What `source`'s enabled breakpoints ask the debugger for.
    pub fn specs(&self, source: &Path) -> Vec<debug_core::Spec> {
        self.list.iter().filter(|b| b.enabled && *b.mark.source == *source).map(Breakpoint::spec).collect()
    }

    /// Add a breakpoint on `line` of `source` (reading as `doc`), or remove the one there. Whether one is there now.
    pub fn toggle(&mut self, source: &Path, doc: &TextSnapshot, line: usize) -> bool {
        let line = line.min(doc.line_count() - 1);
        if let Some(i) = self.list.iter().position(|b| *b.mark.source == *source && b.mark.line == line) {
            self.list.remove(i);
            self.changed();
            return false;
        }
        self.list.push(Breakpoint { mark: Mark::at(source, doc, line, 0), condition: None, log_message: None, hit_condition: None, enabled: true });
        self.changed();
        true
    }

    /// Change the breakpoint on `line` of `source`; whether there was one.
    pub fn update(&mut self, source: &Path, line: usize, change: impl FnOnce(&mut Breakpoint)) -> bool {
        let Some(b) = self.list.iter_mut().find(|b| *b.mark.source == *source && b.mark.line == line) else { return false };
        let before = b.clone();
        change(b);
        if *b != before { self.changed() }
        true
    }

    /// Remove every breakpoint; whether there were any.
    pub fn clear(&mut self) -> bool {
        if self.list.is_empty() { return false }
        self.list.clear();
        self.changed();
        true
    }

    /// The text of one of `paths` was edited from `previous` to `next`: its breakpoints move with their lines. The
    /// files whose breakpoints moved.
    pub(crate) fn edited(&mut self, paths: &std::collections::HashSet<PathBuf>, previous: &TextSnapshot, next: &TextSnapshot, edits: &[crate::text::TextEdit]) -> Vec<PathBuf> {
        let mut moved = Vec::new();
        for b in self.list.iter_mut().filter(|b| paths.contains(b.mark.source.as_ref())) {
            let m = &mut b.mark;
            if m.line >= previous.line_count() || !crate::tabs::anchor_matches(previous, m.line, &m.anchor) { continue }
            // The line's start, so typing on the line keeps it there and a line break before it moves it down.
            let start = previous.reader_line_range(m.line).start;
            let byte = crate::text::edited_byte(start, edits).min(next.len_bytes());
            let line = next.line_of(byte);
            let anchor: Arc<str> = crate::tabs::anchor(next, line).into();
            if m.line != line || m.anchor != anchor {
                if m.line != line { moved.push(m.source.to_path_buf()) }
                (m.line, m.anchor, m.moved) = (line, anchor, false);
            }
        }
        if !moved.is_empty() {
            moved.dedup();
            self.changed();
        }
        moved
    }

    /// Keep only the breakpoints in files under `root`.
    pub(crate) fn retain_under(&mut self, root: &Path) {
        let before = self.list.len();
        self.list.retain(|b| b.mark.source.starts_with(root));
        if self.list.len() != before { self.changed() }
    }

    /// Add `other`'s breakpoints on lines this has none.
    pub(crate) fn merge(&mut self, other: Breakpoints) {
        let before = self.list.len();
        for b in other.list {
            if self.at(&b.mark.source, b.mark.line).is_none() { self.list.push(b) }
        }
        if self.list.len() != before { self.changed() }
    }

    /// The project file holding `root`'s breakpoints, beside its places file `places`.
    pub(crate) fn file_beside(places: &Path) -> PathBuf {
        let stem = places.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        places.with_file_name(format!("{stem}.breakpoints.json"))
    }

    /// The breakpoints saved in `file` for the project at `root` (none without the file).
    pub(crate) fn read(file: &Path, root: &Path) -> Result<Breakpoints, String> {
        let bytes = match std::fs::metadata(file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Breakpoints::default()),
            Err(e) => return Err(e.to_string()),
            Ok(m) if m.len() > MAX_FILE => return Err(format!("{} is larger than {} KiB", file.display(), MAX_FILE >> 10)),
            Ok(_) => std::fs::read(file).map_err(|e| e.to_string())?,
        };
        let saved: Saved = serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", file.display()))?;
        if saved.v != VERSION { return Err(format!("{}: version {} is not one Lenz reads", file.display(), saved.v)) }
        let mut out = Breakpoints::default();
        for b in saved.breakpoints {
            // A path leaving the project is not one of its files.
            if Path::new(&b.path).components().any(|c| !matches!(c, std::path::Component::Normal(_))) { continue }
            let mark = Mark { source: root.join(&b.path).into(), line: b.line.min(crate::places::MAX_POSITION), anchor: b.anchor.into(), offset: 0, mnemonic: None, moved: false };
            // A hit count Lenz cannot read is dropped rather than sent: the breakpoint then stops every time.
            let hit_condition = b.hits.filter(|h| hit_count_meaning(h).is_ok());
            out.list.push(Breakpoint { mark, condition: b.condition, log_message: b.log, hit_condition, enabled: b.enabled });
        }
        out.changed();
        Ok(out)
    }

    /// The breakpoints inside `root` as the project file holds them.
    pub(crate) fn to_json(&self, root: &Path) -> Vec<u8> {
        let breakpoints = self.list.iter().filter_map(|b| Some(SavedBreakpoint {
            path: b.mark.source.strip_prefix(root).ok()?.to_string_lossy().into_owned(),
            line: b.mark.line,
            anchor: b.mark.anchor.to_string(),
            condition: b.condition.clone(),
            log: b.log_message.clone(),
            hits: b.hit_condition.clone(),
            enabled: b.enabled,
        })).collect();
        serde_json::to_vec_pretty(&Saved { v: VERSION, breakpoints }).unwrap_or_default()
    }

    /// `source` now reads as `doc` (changed on disk): its breakpoints go to the lines with their text. Whether any
    /// moved.
    pub(crate) fn relocate(&mut self, source: &Path, doc: &TextSnapshot) -> bool {
        let mut marks: Vec<Mark> = self.list.iter().filter(|b| *b.mark.source == *source).map(|b| b.mark.clone()).collect();
        if marks.is_empty() || !crate::places::relocate(&mut marks, source, doc) { return false }
        let mut marks = marks.into_iter();
        for b in self.list.iter_mut().filter(|b| *b.mark.source == *source) {
            if let Some(m) = marks.next() { b.mark = m }
        }
        self.changed();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> TextSnapshot {
        TextSnapshot::from_document(crate::text::BufferId(1), &crate::document::Document::decode(PathBuf::from("/x.rb"), 1, text.as_bytes()))
    }

    #[test]
    fn toggling_adds_and_removes_one_per_line_in_order() {
        let d = doc("a\nb\nc\n");
        let mut b = Breakpoints::default();
        let p = Path::new("/p/x.rb");
        assert!(b.toggle(p, &d, 2));
        assert!(b.toggle(p, &d, 0));
        assert!(b.toggle(Path::new("/p/a.rb"), &d, 1));
        assert_eq!(b.all().iter().map(|b| (b.mark.source.to_str().unwrap(), b.line())).collect::<Vec<_>>(), [("/p/a.rb", 1), ("/p/x.rb", 0), ("/p/x.rb", 2)]);
        assert_eq!(b.specs(p).iter().map(|s| s.line).collect::<Vec<_>>(), [1, 3]);
        assert!(!b.toggle(p, &d, 0));
        assert_eq!(b.in_rows(p, 0..3).count(), 1);
        assert_eq!(b.sources(), [PathBuf::from("/p/a.rb"), PathBuf::from("/p/x.rb")]);
        // Past the end: the last line.
        assert!(b.toggle(p, &d, 99));
        assert!(b.at(p, 3).is_some());
    }

    #[test]
    fn disabled_breakpoints_and_conditions_change_what_is_sent() {
        let d = doc("a\nb\n");
        let mut b = Breakpoints::default();
        let p = Path::new("/x.rb");
        b.toggle(p, &d, 1);
        let r = b.revision();
        assert!(b.update(p, 1, |b| b.condition = Some("x > 1".into())));
        assert!(b.revision() > r);
        assert_eq!(b.specs(p)[0].condition.as_deref(), Some("x > 1"));
        b.update(p, 1, |b| b.enabled = false);
        assert!(b.specs(p).is_empty());
        assert!(!b.update(p, 0, |b| b.enabled = true));
        assert!(b.clear());
        assert!(!b.clear());
    }

    #[test]
    fn edits_above_move_a_breakpoint_and_typing_on_its_line_keeps_it() {
        let before = doc("def a\n  x = 1\nend\n");
        let mut b = Breakpoints::default();
        let p = PathBuf::from("/x.rb");
        b.toggle(&p, &before, 1);
        let paths = std::collections::HashSet::from([p.clone()]);
        // Two lines inserted at the start.
        let edits = [crate::text::TextEdit { range: 0..0, text: "# a\n# b\n".into() }];
        let after = doc("# a\n# b\ndef a\n  x = 1\nend\n");
        assert_eq!(b.edited(&paths, &before, &after, &edits), std::slice::from_ref(&p));
        assert_eq!(b.all()[0].line(), 3);
        // Typing at the end of its own line keeps it there.
        let start = after.reader_line_range(3).end;
        let edits = [crate::text::TextEdit { range: start..start, text: " + 2".into() }];
        let typed = doc("# a\n# b\ndef a\n  x = 1 + 2\nend\n");
        assert!(b.edited(&paths, &after, &typed, &edits).is_empty());
        assert_eq!(b.all()[0].line(), 3);
        assert_eq!(&*b.all()[0].mark.anchor, "  x = 1 + 2");
        // Another file's edit leaves it alone.
        let other = std::collections::HashSet::from([PathBuf::from("/y.rb")]);
        assert!(b.edited(&other, &typed, &doc("\n"), &[crate::text::TextEdit { range: 0..0, text: "\n".into() }]).is_empty());
    }

    #[test]
    fn hit_counts_read_as_the_debug_gem_reads_them() {
        assert_eq!(hit_count_meaning("5").unwrap(), "Stop on the 5th hit only");
        assert_eq!(hit_count_meaning(" >= 3 ").unwrap(), "Stop from the 3rd hit on");
        assert_eq!(hit_count_meaning(">10").unwrap(), "Stop after 10 hits");
        assert_eq!(hit_count_meaning("% 2").unwrap(), "Stop on every 2nd hit");
        assert_eq!(hit_count_meaning("== 11").unwrap(), "Stop on the 11th hit only");
        assert_eq!(hit_count_meaning("!= 1").unwrap(), "Stop on every hit but the 1st");
        for wrong in ["", "x", "% 0", ">= -1", "5.5", "+5", "=> 2"] { assert!(hit_count_meaning(wrong).is_err(), "{wrong}") }
    }

    #[test]
    fn the_project_file_keeps_them_relative_and_refuses_paths_outside() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        let mut b = Breakpoints::default();
        b.toggle(&root.join("app/x.rb"), &doc("a\nb\n"), 1);
        b.update(&root.join("app/x.rb"), 1, |b| { b.condition = Some("x".into()); b.hit_condition = Some(">= 2".into()) });
        b.toggle(Path::new("/elsewhere/y.rb"), &doc("a\n"), 0);
        let file = Breakpoints::file_beside(&dir.path().join("0123.json"));
        assert_eq!(file.file_name().unwrap(), "0123.breakpoints.json");
        std::fs::write(&file, b.to_json(&root)).unwrap();
        let read = Breakpoints::read(&file, &root).unwrap();
        assert_eq!(read.all().len(), 1, "only the project's own");
        assert_eq!(read.all()[0].hit_condition.as_deref(), Some(">= 2"));
        assert_eq!((read.all()[0].mark.source.as_ref(), read.all()[0].line(), read.all()[0].condition.as_deref(), &*read.all()[0].mark.anchor), (root.join("app/x.rb").as_path(), 1, Some("x"), "b"));
        std::fs::write(&file, r#"{"v":1,"breakpoints":[{"path":"../out.rb","line":0},{"path":"/etc/x.rb","line":0},{"path":"ok.rb","line":2}]}"#).unwrap();
        let read = Breakpoints::read(&file, &root).unwrap();
        assert_eq!(read.all().iter().map(|b| b.mark.source.to_path_buf()).collect::<Vec<_>>(), [root.join("ok.rb")]);
        assert!(read.all()[0].enabled);
        std::fs::write(&file, r#"{"v":9}"#).unwrap();
        assert!(Breakpoints::read(&file, &root).is_err());
        assert!(Breakpoints::read(&dir.path().join("none.json"), &root).unwrap().is_empty());
        let mut mine = Breakpoints::default();
        mine.toggle(&root.join("ok.rb"), &doc("1\n2\n3\n"), 0);
        mine.merge(read.clone());
        assert_eq!(mine.all().len(), 2, "another line of the same file is added");
        mine.merge(read);
        assert_eq!(mine.all().len(), 2, "the same file and line is not added twice");
    }

    #[test]
    fn a_file_changed_on_disk_finds_each_breakpoint_by_its_line() {
        let mut b = Breakpoints::default();
        let p = Path::new("/x.rb");
        b.toggle(p, &doc("a\nfind me\nc\n"), 1);
        assert!(b.relocate(p, &doc("new\nlines\na\nfind me\nc\n")));
        assert_eq!(b.all()[0].line(), 3);
        assert!(!b.relocate(p, &doc("new\nlines\na\nfind me\nc\n")));
        assert!(!b.relocate(Path::new("/other.rb"), &doc("x\n")));
    }
}
