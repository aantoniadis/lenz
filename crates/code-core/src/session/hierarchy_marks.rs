//! Hierarchy markers: ↑ beside a type or method that extends or overrides something in the project, ↓ beside one
//! that is extended or overridden, from the symbol index. A tab keeps its markers and moves them through edits; they
//! are read again only when the index holds the tab's saved text (its file's record has the tab's disk stamp), so
//! an unsaved draft never shows markers on the wrong lines and the column never comes and goes while typing.
use std::sync::Arc;

use super::{Effect, Session, State, TabId};
use crate::index::Mark;
use lenz_content::highlight;

/// A tab's markers, on the lines of document version `version`.
#[derive(Debug, Clone)]
pub struct TabMarks {
    pub(crate) marks: Arc<[Mark]>,
    pub(crate) version: u64,
    /// Read from the index for this version (not moved by edits since).
    exact: bool,
}

impl TabMarks {
    /// The same markers after an edit from `previous` to `next` (`moved` maps a byte of `previous` to `next`); markers
    /// whose lines were deleted collapse onto the edit's line and merge.
    pub(crate) fn edited(&self, previous: &crate::text::TextSnapshot, next: &crate::text::TextSnapshot, moved: impl Fn(usize) -> usize) -> TabMarks {
        let mut marks: Vec<Mark> = self.marks.iter().map(|m| {
            let byte = previous.reader_line_range(m.line as usize).start;
            Mark { line: next.line_of(moved(byte)) as u32, ..*m }
        }).collect();
        marks.dedup_by(|b, a| a.line == b.line && { a.up |= b.up; a.down |= b.down; true });
        TabMarks { marks: marks.into(), version: next.key().version, exact: false }
    }
}

/// A caret line's marker text as last read: its tab, line and marker list identity, and the text.
pub(crate) type KeptTip = ((TabId, usize, usize), Option<String>);

/// At most this many names in a marker's tooltip.
const TIP_NAMES: usize = 5;

impl State {
    /// Whether the hierarchy markers are on (the setting).
    pub fn hierarchy_markers(&self) -> bool {
        self.settings.hierarchy_markers
    }

    /// The markers a tab shows on lines `rows` (a viewport), by line.
    pub fn hierarchy_marks(&self, tab: TabId, rows: std::ops::Range<usize>) -> &[Mark] {
        let Some(h) = self.marks_of(tab) else { return &[] };
        let from = h.marks.partition_point(|m| (m.line as usize) < rows.start);
        let to = h.marks.partition_point(|m| (m.line as usize) < rows.end);
        &h.marks[from..to.max(from)]
    }

    /// Whether a tab shows any marker: a view reserves the markers' columns only then, so other files' text never
    /// moves. Cheap enough to ask on every layout.
    pub fn has_hierarchy_marks(&self, tab: TabId) -> bool {
        self.marks_of(tab).is_some()
    }

    fn marks_of(&self, tab: TabId) -> Option<&TabMarks> {
        // A host hiding Go to Super hides the markers that go there.
        if !self.settings.hierarchy_markers || self.hidden(super::CommandId::GoToSuper) { return None; }
        let t = self.tabs.iter().find(|t| t.id == tab)?;
        t.hierarchy.as_ref().filter(|h| !h.marks.is_empty() && self.source(tab).is_some_and(|s| s.key().version == h.version))
    }

    /// What the ↑ (`up`) or ↓ marker on 0-based `line` of a tab says when pointed at: "Overrides `speak` in Animal",
    /// "Is subclassed by Dog, Puppy". Generic while unsaved edits have moved the markers.
    pub fn hierarchy_tooltip(&self, tab: TabId, line: usize, up: bool) -> Option<String> {
        let h = self.marks_of(tab)?;
        let mark = h.marks.iter().find(|m| m.line as usize == line && if up { m.up } else { m.down })?;
        let generic = if up { "Go to Super" } else { "Show subclasses or overriding methods" };
        let rel = self.tabs.iter().find(|t| t.id == tab).and_then(|t| self.relative(&t.source));
        let (Some(rel), true) = (rel, h.exact) else { return Some(format!("{generic} (the symbol index reads the file when it is saved)")) };
        let items = self.index.named_on(&rel, mark.line);
        let names = |found: Vec<crate::index::Found>, method: bool| -> String {
            let mut names: Vec<String> = found.iter().map(|(p, i)| if method {
                self.index.owner(p, i).map_or_else(|| i.decl.name.to_string(), |o| o.decl.name.to_string())
            } else { i.decl.name.to_string() }).collect();
            names.dedup();
            let more = names.len().saturating_sub(TIP_NAMES);
            names.truncate(TIP_NAMES);
            if more > 0 { format!("{} and {more} more", names.join(", ")) } else { names.join(", ") }
        };
        items.iter().find_map(|item| {
            let method = matches!(item.decl.kind, highlight::DeclKind::Method | highlight::DeclKind::Function);
            let found = match (up, method) {
                (true, true) => self.index.super_methods(&rel, item),
                (true, false) => self.index.supertypes(&rel, item),
                (false, true) => self.index.overriding_methods(&rel, item),
                (false, false) => self.index.descendants(&rel, item),
            };
            (!found.is_empty()).then(|| match (up, method) {
                (true, true) => format!("Overrides `{}` in {}", item.decl.name, names(found, true)),
                (true, false) => format!("Extends {}", names(found, false)),
                (false, true) => format!("Is overridden in {}", names(found, true)),
                (false, false) => format!("Is subclassed by {}", names(found, false)),
            })
        }).or(Some(generic.into()))
    }

    /// `path` relative to the open folder, as the symbol index names it.
    fn relative(&self, path: &std::path::Path) -> Option<Arc<str>> {
        let root = self.project.as_ref()?.root();
        Some(Arc::from(path.strip_prefix(root).ok()?.to_str()?))
    }
}

impl Session {
    /// Read the markers again for tab `only` (else every tab) whose saved text the index holds; drop them for a file
    /// the settled index no longer holds; keep the others (moved through edits) until the index reads them.
    pub(super) fn refresh_hierarchy(&mut self, only: Option<TabId>) {
        if !self.state.settings.hierarchy_markers { return; }
        let settled = self.state.index.coverage().pending == 0;
        let ids: Vec<TabId> = self.state.tabs.iter().filter(|t| only.is_none_or(|id| t.id == id) && t.loaded && t.read_only_side().is_none()).map(|t| t.id).collect();
        for id in ids {
            let Some(t) = self.state.tabs.iter().find(|t| t.id == id) else { continue };
            let relations = highlight::detect(&t.source, "").is_some_and(highlight::has_relations);
            let rel = self.state.relative(&t.source).filter(|_| relations);
            let snapshot = t.buffer.and_then(|b| self.state.sources.buffers.get(&b)).and_then(|e| Some((e, e.snapshot.as_ref()?)));
            let marks = match (rel, snapshot) {
                (Some(rel), Some((entry, snapshot))) => {
                    let saved = entry.saved.as_ref().is_some_and(|saved| saved.matches(snapshot));
                    let read = self.state.index.source(&rel).is_some_and(|source| Some(source.stamp) == t.stamp);
                    if saved && read {
                        Some(Some(TabMarks { marks: self.state.index.hierarchy(&rel).into(), version: snapshot.key().version, exact: true }))
                    } else if settled && !self.state.index.holds(&rel) { Some(None) } else { None }
                }
                (None, _) => Some(None),
                _ => None,
            };
            if let Some(marks) = marks && let Some(t) = self.tab_mut(id) { t.hierarchy = marks; }
        }
    }

    /// [`Self::refresh_hierarchy`] for the tabs showing the project files `paths`.
    pub(super) fn refresh_hierarchy_of(&mut self, paths: &[Arc<str>]) {
        if paths.is_empty() || !self.state.settings.hierarchy_markers { return; }
        let ids: Vec<TabId> = self.state.tabs.iter()
            .filter(|t| self.state.relative(&t.source).is_some_and(|rel| paths.contains(&rel))).map(|t| t.id).collect();
        for id in ids { self.refresh_hierarchy(Some(id)); }
    }

    /// What the markers on the active tab's caret line say, ↑ then ↓ (`None`: no marker there): the terminal's status
    /// line shows it, as the desktop shows a marker's tooltip.
    pub fn caret_hierarchy_tooltip(&self) -> Option<String> {
        let tab = self.state.active()?;
        let line = self.caret_line(tab)?;
        // Read once per tab, line and marker list (a refresh or an edit makes a new list), not on every draw.
        let marks = self.state.marks_of(tab.id).filter(|h| h.marks.iter().any(|m| m.line as usize == line))?;
        let key = (tab.id, line, Arc::as_ptr(&marks.marks) as *const Mark as usize);
        if let Some((seen, tip)) = self.hierarchy_tip.borrow().as_ref() && *seen == key { return tip.clone(); }
        let tips: Vec<String> = [true, false].into_iter().filter_map(|up| self.state.hierarchy_tooltip(tab.id, line, up)).collect();
        let tip = (!tips.is_empty()).then(|| tips.join(" · "));
        *self.hierarchy_tip.borrow_mut() = Some((key, tip.clone()));
        tip
    }

    /// A click on the active tab's ↑ or ↓ marker on `line`.
    pub(super) fn hierarchy_mark(&mut self, line: usize, up: bool) -> Effect {
        let Some(tab) = self.state.active else { return Effect::default() };
        let has = self.state.hierarchy_marks(tab, line..line + 1).first().is_some_and(|m| if up { m.up } else { m.down });
        let Some(start) = self.state.source(tab).filter(|_| has).and_then(|s| s.line_range(line)).map(|r| r.start) else { return Effect::default() };
        self.related_at(tab, start, if up { super::Ask::Super } else { super::Ask::Subclasses })
    }
}
