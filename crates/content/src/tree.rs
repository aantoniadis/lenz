//! A tree's rows and their behaviour, shared by every tree panel and both adapters: the row model, key moves, expand
//! and collapse, the enclosing row, scrolling with reveal, and speed search. Each adapter paints these rows with its
//! own tree component (`lenz_gpui::tree`, `lenz_terminal_ui::tree`); what activating a row means stays the app's.
use std::{ops::Range, sync::Arc};

use crate::{file_icons::Icon, find::{FindOptions, Matcher, Query}};

/// What the tree's behaviour reads of a row. Rows run depth-first: a folder's rows follow it, one level deeper.
pub trait Node {
    fn depth(&self) -> usize;
    fn label(&self) -> &str;
    /// The row's stable identity: it survives the rows being rebuilt, unlike the row's index.
    fn id(&self) -> &str;
    /// `Some(expanded)` for a row that holds others.
    fn expanded(&self) -> Option<bool>;
    /// A row that is shown and can be selected but not opened.
    fn disabled(&self) -> bool { false }
}

/// One painted row: what both adapters' tree components draw. `I` is its icon, as the adapter paints icons.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<'a, I = Icon> {
    pub id: &'a str,
    pub depth: usize,
    pub label: &'a str,
    pub icon: I,
    /// `Some(expanded)` for a row that holds others: its chevron.
    pub expanded: Option<bool>,
    /// The label's colour.
    pub tone: u32,
    /// Byte ranges of `label` that speed search matched.
    pub highlight: &'a [Range<usize>],
    pub selected: bool,
    /// Picked besides the selection (Compare Selected's marks): its own background.
    pub marked: bool,
    /// Decorations at the row's end, drawn right to left over a long label, each in its colour.
    pub ends: [Option<(&'a str, u32)>; 4],
    /// Why the row cannot be opened; its label is dimmed.
    pub disabled: Option<&'a str>,
}

impl<I> Node for Row<'_, I> {
    fn depth(&self) -> usize { self.depth }
    fn label(&self) -> &str { self.label }
    fn id(&self) -> &str { self.id }
    fn expanded(&self) -> Option<bool> { self.expanded }
    fn disabled(&self) -> bool { self.disabled.is_some() }
}

/// The keys a tree takes while it has focus, whatever the adapter calls them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Left,
    Right,
}

/// What a key does to the rows; the app carries it out with its own commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Highlight row `i`.
    Select(usize),
    /// Expand or collapse the folder at `i`.
    Toggle(usize),
    /// Open the row at `i`, which holds no others.
    Open(usize),
    /// Collapse and highlight `i`, the folder enclosing the highlighted row.
    Parent(usize),
    Nothing,
}

/// What `key` does at row `at`, with `page` rows in view: Up/Down/Page/Home/End move; Enter toggles a folder or opens
/// a row; Right expands a closed folder; Left collapses an open folder, else goes to the enclosing one. A disabled row
/// does not open.
pub fn action<'a, N: Node + 'a>(rows: impl Iterator<Item = &'a N> + Clone, at: usize, key: Key, page: usize) -> Action {
    let last = || rows.clone().count().saturating_sub(1);
    let row = || rows.clone().nth(at);
    match key {
        Key::Up => Action::Select(at.saturating_sub(1).min(last())),
        Key::Down => Action::Select(at.saturating_add(1).min(last())),
        Key::PageUp => Action::Select(at.saturating_sub(page).min(last())),
        Key::PageDown => Action::Select(at.saturating_add(page).min(last())),
        Key::Home => Action::Select(0),
        Key::End => Action::Select(last()),
        Key::Enter => match row() {
            Some(r) if r.expanded().is_some() => Action::Toggle(at),
            Some(r) if !r.disabled() => Action::Open(at),
            _ => Action::Nothing,
        },
        Key::Right => match row() {
            Some(r) if r.expanded() == Some(false) => Action::Toggle(at),
            _ => Action::Nothing,
        },
        Key::Left => match row() {
            Some(r) if r.expanded() == Some(true) => Action::Toggle(at),
            Some(_) => parent(rows, at).map_or(Action::Nothing, Action::Parent),
            None => Action::Nothing,
        },
    }
}

/// The row of the open folder enclosing row `at`; `None` at the top level.
pub fn parent<'a, N: Node + 'a>(rows: impl Iterator<Item = &'a N> + Clone, at: usize) -> Option<usize> {
    let depth = rows.clone().nth(at)?.depth().checked_sub(1)?;
    // rows run depth-first: the nearest earlier row one level up is the enclosing folder
    rows.take(at).enumerate().filter(|(_, r)| r.depth() == depth && r.expanded() == Some(true)).last().map(|(i, _)| i)
}

/// The first row in view for `len` rows with `height` in view, from `top`: within the rows, and with `reveal` scrolled
/// so row `at` shows. A view the wheel scrolled passes no `reveal` and keeps the highlight where it is, even off
/// screen.
pub fn scroll(top: usize, at: usize, len: usize, height: usize, reveal: bool) -> usize {
    let mut top = top;
    if reveal {
        if at < top {
            top = at;
        } else if height > 0 && at >= top + height {
            top = at + 1 - height;
        }
    }
    top.min(len.saturating_sub(height.max(1)))
}

/// Speed-search input, as the adapters map their keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SearchInput {
    Text(String),
    Backspace,
    Step { forward: bool },
    Clear,
    Activate,
}

/// Where speed search leaves the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// Select and reveal the row with this id.
    Show(Arc<str>),
    /// Open the row with this id: the search has ended on it.
    Activate(Arc<str>),
    Nothing,
}

/// Type-to-find over the rows in view (folded rows are not searched); it never opens a row while typing.
#[derive(Default)]
pub struct Search {
    query: String,
    matcher: Option<Matcher>,
    /// The row selected before the search, restored when it is cleared.
    original: Option<Arc<str>>,
    matched: usize,
}

impl Search {
    pub fn query(&self) -> &str { &self.query }
    pub fn matched(&self) -> usize { self.matched }
    pub fn label(&self) -> Option<String> {
        (!self.query.is_empty()).then(|| format!("Search: {} — {} matches", self.query, self.matched))
    }
    pub fn ranges<'a>(&'a self, label: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
        self.matcher.iter().flat_map(move |matcher| matcher.ranges(label))
    }
    fn matches(&self, row: &impl Node) -> bool { self.ranges(row.label()).next().is_some() }

    /// Apply `input` with `selected` the highlighted row's id: typing finds the highlighted row or the first match,
    /// Up/Down step through the matches (wrapping), Enter ends the search on the match, Esc restores the selection.
    pub fn input<'a, N: Node + 'a>(&mut self, input: SearchInput, rows: impl DoubleEndedIterator<Item = &'a N> + Clone, selected: Option<Arc<str>>) -> Found {
        let step = match &input { SearchInput::Step { forward } => Some(*forward), _ => None };
        match input {
            SearchInput::Clear => {
                let original = self.original.take();
                *self = Self::default();
                return original.filter(|id| rows.clone().any(|r| r.id() == &**id)).map_or(Found::Nothing, Found::Show);
            }
            SearchInput::Activate => {
                let candidate = selected.filter(|id| rows.clone().any(|r| r.id() == &**id && self.matches(r)));
                *self = Self::default();
                return candidate.map_or(Found::Nothing, Found::Activate);
            }
            SearchInput::Text(text) => {
                if self.query.is_empty() { self.original = selected.clone(); }
                // A speed-search prompt stays small even if an input method commits a large string.
                for c in text.chars().filter(|c| !c.is_control()) {
                    if self.query.len() + c.len_utf8() > 256 { break; }
                    self.query.push(c);
                }
            }
            SearchInput::Backspace => {
                self.query.pop();
                if self.query.is_empty() { return self.input(SearchInput::Clear, rows, selected); }
            }
            SearchInput::Step { .. } => {}
        }
        if self.query.is_empty() { return Found::Nothing; }
        if step.is_none() {
            self.matcher = Matcher::new(&Query { text: self.query.clone(), options: FindOptions::default() }).ok();
        }
        let len = rows.clone().count();
        let at = selected.as_ref().and_then(|id| rows.clone().position(|r| r.id() == &**id));
        self.matched = rows.clone().filter(|r| self.matches(*r)).count();
        let candidate = match step {
            Some(true) => {
                let start = at.map_or(0, |i| i + 1);
                rows.clone().skip(start).chain(rows.clone().take(start)).find(|r| self.matches(*r))
            }
            Some(false) => {
                let start = at.unwrap_or(len);
                rows.clone().rev().skip(len - start).chain(rows.clone().rev().take(len - start)).find(|r| self.matches(*r))
            }
            None => selected.as_ref().and_then(|id| rows.clone().find(|r| r.id() == &**id && self.matches(*r))).or_else(|| rows.clone().find(|r| self.matches(*r))),
        };
        candidate.map_or(Found::Nothing, |r| Found::Show(Arc::from(r.id())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file_icons;

    /// A synthetic tree: `src/` open holding `a.rs` and closed `deep/`, then `README`, then a disabled `locked`.
    fn rows() -> Vec<Row<'static>> {
        let row = |id, depth, label, expanded: Option<bool>, disabled| Row {
            id, depth, label, icon: expanded.map_or_else(|| file_icons::file(label), file_icons::folder), expanded, tone: 0, highlight: &[],
            selected: false, marked: false, ends: [None; 4], disabled,
        };
        vec![
            row("src", 0, "src", Some(true), None),
            row("src/a.rs", 1, "a.rs", None, None),
            row("src/deep", 1, "deep", Some(false), None),
            row("README", 0, "README", None, None),
            row("locked", 0, "locked", None, Some("Needs a driver")),
        ]
    }

    #[test]
    fn keys_move_fold_open_and_climb() {
        let rows = rows();
        let act = |at, key| action(rows.iter(), at, key, 2);
        assert_eq!(act(0, Key::Up), Action::Select(0));
        assert_eq!(act(4, Key::Down), Action::Select(4), "Down stops at the last row");
        assert_eq!((act(1, Key::PageDown), act(4, Key::PageUp)), (Action::Select(3), Action::Select(2)));
        assert_eq!((act(3, Key::Home), act(0, Key::End)), (Action::Select(0), Action::Select(4)));
        assert_eq!(act(0, Key::Enter), Action::Toggle(0), "Enter folds a folder");
        assert_eq!(act(1, Key::Enter), Action::Open(1));
        assert_eq!(act(4, Key::Enter), Action::Nothing, "a disabled row does not open");
        assert_eq!(act(2, Key::Right), Action::Toggle(2), "Right expands a closed folder");
        assert_eq!((act(0, Key::Right), act(1, Key::Right)), (Action::Nothing, Action::Nothing));
        assert_eq!(act(0, Key::Left), Action::Toggle(0), "Left collapses an open folder");
        assert_eq!(act(1, Key::Left), Action::Parent(0), "a file goes to its folder");
        assert_eq!(act(2, Key::Left), Action::Parent(0), "so does a closed folder");
        assert_eq!((act(3, Key::Left), act(9, Key::Left), act(9, Key::Enter)), (Action::Nothing, Action::Nothing, Action::Nothing));
        let none: Vec<Row> = Vec::new();
        assert_eq!((action(none.iter(), 0, Key::End, 2), action(none.iter(), 0, Key::Down, 2)), (Action::Select(0), Action::Select(0)));
        assert_eq!(parent(rows.iter(), 2), Some(0));
    }

    /// The shared scroll keeps both adapters' former clamps: the GUI explorer's for every height, the terminal
    /// explorer's on input (which passed at least one row) and on paint (which differed only in letting the view
    /// start at `len` with no rows in view).
    #[test]
    fn scroll_reveals_and_stays_within_the_rows() {
        let gui = |top: usize, at: usize, len: usize, height: usize, reveal: bool| {
            let mut top = top;
            if reveal {
                if at < top { top = at; } else if height > 0 && at >= top + height { top = at + 1 - height; }
            }
            top.min(len.saturating_sub(height.max(1)))
        };
        let tui_input = |top: usize, at: usize, len: usize, rows: usize, reveal: bool| {
            let at = at.min(len.saturating_sub(1));
            let mut top = top.min(len.saturating_sub(rows.max(1)));
            if reveal {
                if at < top { top = at; }
                if at >= top.saturating_add(rows.max(1)) { top = at.saturating_add(1).saturating_sub(rows.max(1)); }
            }
            top
        };
        let tui_paint = |top: usize, at: usize, len: usize, height: usize, moved: bool| {
            let at = at.min(len.saturating_sub(1));
            let mut top = top.min(len.saturating_sub(height));
            if moved {
                if at < top { top = at; }
                if height > 0 && at >= top.saturating_add(height) { top = at + 1 - height; }
            }
            top
        };
        for len in 0..7 {
            for at in 0..len.max(1) {
                for top in 0..9 {
                    for height in 0..9 {
                        for reveal in [false, true] {
                            let shared = scroll(top, at, len, height, reveal);
                            assert_eq!(shared, gui(top, at, len, height, reveal), "GUI {top} {at} {len} {height} {reveal}");
                            assert_eq!(scroll(top, at, len, height.max(1), reveal), tui_input(top, at, len, height, reveal), "input {top} {at} {len} {height} {reveal}");
                            if height > 0 || top < len {
                                assert_eq!(shared, tui_paint(top, at, len, height, reveal), "paint {top} {at} {len} {height} {reveal}");
                            }
                        }
                    }
                }
            }
        }
        assert_eq!(scroll(0, 9, 20, 5, true), 5, "the highlight comes into view at the bottom");
        assert_eq!(scroll(15, 9, 20, 5, false), 15, "a wheel-scrolled view stays");
    }

    #[test]
    fn speed_search_finds_steps_wraps_ends_and_restores() {
        let rows = rows();
        let mut search = Search::default();
        let selected = Some(Arc::<str>::from("README"));
        let found = search.input(SearchInput::Text("a".into()), rows.iter(), Some("locked".into()));
        assert_eq!(found, Found::Show("src/a.rs".into()), "the first match, the highlighted row not matching");
        assert_eq!((search.matched(), search.label().as_deref()), (2, Some("Search: a — 2 matches")), "a.rs and README");
        assert_eq!(search.input(SearchInput::Clear, rows.iter(), Some("src/a.rs".into())), Found::Show("locked".into()), "Esc restores the selection");
        search.input(SearchInput::Text("a".into()), rows.iter(), Some("src/a.rs".into()));
        assert_eq!(search.ranges("a.rs").collect::<Vec<_>>(), vec![0..1]);
        let found = search.input(SearchInput::Text("e".into()), rows.iter(), Some("src/a.rs".into()));
        assert_eq!(found, Found::Nothing, "no row holds \"ae\"");
        search.input(SearchInput::Backspace, rows.iter(), Some("src/a.rs".into()));
        search.input(SearchInput::Backspace, rows.iter(), Some("src/a.rs".into()));
        assert_eq!(search.query(), "", "clearing the query ends the search");
        assert_eq!(search.input(SearchInput::Text("e".into()), rows.iter(), selected.clone()), Found::Show("README".into()));
        assert_eq!(search.matched(), 3, "deep, README and locked");
        let step = |search: &mut Search, from: &str, forward| search.input(SearchInput::Step { forward }, rows.iter(), Some(from.into()));
        assert_eq!(step(&mut search, "README", true), Found::Show("locked".into()));
        assert_eq!(step(&mut search, "locked", true), Found::Show("src/deep".into()), "wrapping past the end");
        assert_eq!(step(&mut search, "src/deep", false), Found::Show("locked".into()), "and back past the start");
        assert_eq!(search.input(SearchInput::Clear, rows.iter(), Some("locked".into())), Found::Show("README".into()));
        search.input(SearchInput::Text("dee".into()), rows.iter(), None);
        assert_eq!(search.input(SearchInput::Activate, rows.iter(), Some("src/deep".into())), Found::Activate("src/deep".into()));
        assert_eq!(search.query(), "");
        search.input(SearchInput::Text("x".repeat(300)), rows.iter(), None);
        assert_eq!(search.query().len(), 256, "the prompt stays small");
    }
}
