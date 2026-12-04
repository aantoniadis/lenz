//! Editing a single-line field. Adapters translate keys and transport clipboard text; selection and edits live here.
use crate::line_edit::{self, Edit};
use std::ops::Range;
mod native;
pub use native::Native;
#[cfg(test)]
mod native_tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Edit {
        edit: Edit,
        extend: bool,
    },
    SelectAll,
    Copy,
    Cut,
    Paste,
    Insert(String),
    Clear,
    Select {
        anchor: usize,
        caret: usize,
    },
    Replace {
        range: Range<usize>,
        text: String,
        selection: Option<Range<usize>>,
    },
}

impl Command {
    /// Path/name prompts retain the first pasted line; query fields can keep line breaks as spaces.
    pub fn first_line(mut self) -> Self {
        if let Self::Insert(text) | Self::Replace { text, .. } = &mut self
            && let Some(end) = text.find(['\r', '\n'])
        {
            text.truncate(end);
        }
        self
    }
}

/// Toolkit-independent keyboard input. `command` is macOS Cmd; `control` and `alt` retain their actual meanings.
#[derive(Default)]
pub struct Key<'a> {
    pub name: &'a str,
    pub text: Option<&'a str>,
    pub control: bool,
    pub command: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Key<'_> {
    pub fn command(&self) -> Option<Command> {
        let primary = self.control || self.command;
        if primary && !self.alt {
            match self.name {
                "a" if !self.shift => return Some(Command::SelectAll),
                "c" => return Some(Command::Copy),
                "x" => return Some(Command::Cut),
                "v" => return Some(Command::Paste),
                "u" if !self.shift => return Some(Command::Clear),
                _ => {}
            }
        }
        if self.name == "space" && !primary && !self.alt {
            return Some(Command::Insert(" ".into()));
        }
        let word = self.control || self.alt;
        let edit = match self.name {
            "enter" | "escape" | "tab" | "up" | "down" | "pageup" | "pagedown" => return None,
            "left" if self.command && !word => Edit::Start,
            "right" if self.command && !word => Edit::End,
            "left" if word => Edit::WordLeft,
            "right" if word => Edit::WordRight,
            "left" => Edit::Left,
            "right" => Edit::Right,
            "home" if !self.alt => Edit::Start,
            "end" if !self.alt => Edit::End,
            "backspace" if word || self.command => Edit::BackspaceWord,
            "backspace" => Edit::Backspace,
            "delete" if word || self.command => Edit::DeleteWord,
            "delete" => Edit::Delete,
            "w" | "h" if self.control && !self.alt && !self.shift => Edit::BackspaceWord,
            _ => {
                return self
                    .text
                    .or_else(|| (self.name.chars().count() == 1).then_some(self.name))
                    .filter(|s| {
                        !primary
                            && (!self.alt || self.text.is_some_and(|text| text != self.name))
                            && !s.chars().any(char::is_control)
                    })
                    .map(|s| Command::Insert(s.into()));
            }
        };
        Some(Command::Edit {
            edit,
            extend: self.shift,
        })
    }
}

/// A field's byte caret and selection anchor. `None` starts at the end of a newly opened field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub caret: Option<usize>,
    pub anchor: Option<usize>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub changed: bool,
    pub copy: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub text: String,
    pub cursor: Cursor,
}

impl Cursor {
    pub fn at(caret: Option<usize>, selected: bool, text: &str) -> Self {
        if selected {
            Self {
                caret: Some(text.len()),
                anchor: Some(0),
            }
        } else {
            Self {
                caret,
                anchor: None,
            }
        }
    }
    pub fn caret(&self, text: &str) -> usize {
        line_edit::clamp(text, self.caret.unwrap_or(text.len()))
    }
    pub fn selection(&self, text: &str) -> Option<Range<usize>> {
        let caret = self.caret(text);
        let anchor = line_edit::clamp(text, self.anchor?);
        (anchor != caret).then_some(anchor.min(caret)..anchor.max(caret))
    }
    pub fn selected<'a>(&self, text: &'a str) -> Option<&'a str> {
        text.get(self.selection(text)?)
    }
    /// What a pointer press at byte `at` selects, as a text editor does: one click places the caret (Shift extends
    /// from the anchor), two select the word there, three the whole field.
    pub fn click(&self, text: &str, at: usize, clicks: usize, shift: bool) -> Command {
        let at = line_edit::clamp(text, at);
        match clicks {
            0 | 1 => Command::Select { anchor: if shift { self.anchor.unwrap_or_else(|| self.caret(text)) } else { at }, caret: at },
            2 => { let word = crate::select::word_at(text, at); Command::Select { anchor: word.start, caret: word.end } }
            _ => Command::Select { anchor: 0, caret: text.len() },
        }
    }
    pub fn all_selected(&self, text: &str) -> bool {
        !text.is_empty() && self.selection(text) == Some(0..text.len())
    }
    pub fn visible<'a>(&self, text: &'a str, columns: usize) -> line_edit::Visible<'a> {
        line_edit::visible(text, self.caret(text), columns)
    }
    /// An owned paint snapshot, bounded by the viewport rather than the full query.
    pub fn snapshot(&self, text: &str, columns: usize) -> Snapshot {
        let shown = self.visible(text, columns);
        let start = self.caret(text).saturating_sub(shown.prefix.len());
        Snapshot {
            text: shown.text.into(),
            cursor: Cursor {
                caret: Some(shown.prefix.len()),
                anchor: self.anchor.map(|a| {
                    line_edit::clamp(text, a)
                        .saturating_sub(start)
                        .min(shown.text.len())
                }),
            },
        }
    }
    /// Apply one field command. Paste transport is resolved by the adapter into Insert, without reading host clipboard here.
    pub fn execute(&mut self, text: &mut String, command: Command) -> Outcome {
        self.execute_prepared(text, command, false)
    }
    fn execute_prepared(&mut self, text: &mut String, command: Command, normalized: bool) -> Outcome {
        let before = self.caret(text);
        let selection = self.selection(text);
        let mut outcome = Outcome::default();
        match command {
            Command::SelectAll => {
                self.anchor = Some(0);
                self.caret = Some(text.len());
            }
            Command::Copy => outcome.copy = self.selected(text).map(str::to_owned),
            Command::Cut => {
                outcome.copy = self.selected(text).map(str::to_owned);
                if let Some(range) = selection {
                    self.replace(text, range, "");
                    outcome.changed = true;
                }
            }
            Command::Insert(value) => {
                let value = if normalized { value } else { crate::display::one_line(&value) };
                if !value.is_empty() {
                    let range = selection.unwrap_or(before..before);
                    outcome.changed = text.get(range.clone()) != Some(value.as_str());
                    self.replace(text, range, &value);
                }
            }
            Command::Clear => {
                outcome.changed = !text.is_empty();
                text.clear();
                self.caret = Some(0);
                self.anchor = None;
            }
            Command::Edit { edit, extend } => {
                let motion = matches!(
                    edit,
                    Edit::Left
                        | Edit::Right
                        | Edit::WordLeft
                        | Edit::WordRight
                        | Edit::Start
                        | Edit::End
                );
                if motion {
                    let mut at = before;
                    if !extend && let Some(range) = selection {
                        at = match edit {
                            Edit::Left | Edit::WordLeft => range.start,
                            Edit::Right | Edit::WordRight => range.end,
                            _ => {
                                line_edit::apply(text, &mut at, edit);
                                at
                            }
                        };
                    } else {
                        line_edit::apply(text, &mut at, edit);
                    }
                    self.anchor = if extend {
                        Some(self.anchor.unwrap_or(before))
                    } else {
                        None
                    };
                    self.caret = Some(at);
                } else if let Some(range) = selection {
                    self.replace(text, range, "");
                    outcome.changed = true;
                } else {
                    let mut at = before;
                    outcome.changed = line_edit::apply(text, &mut at, edit);
                    self.caret = Some(at);
                    self.anchor = None;
                }
            }
            Command::Select { anchor, caret } => {
                self.caret = Some(line_edit::clamp(text, caret));
                self.anchor = Some(line_edit::clamp(text, anchor));
            }
            Command::Replace {
                range,
                text: value,
                selection,
            } => {
                if range.start <= range.end && text.get(range.clone()).is_some() {
                    let value = if normalized { value } else { crate::display::one_line(&value) };
                    outcome.changed = text.get(range.clone()) != Some(value.as_str());
                    self.replace(text, range, &value);
                    if let Some(range) = selection {
                        self.caret = Some(line_edit::clamp(text, range.end));
                        self.anchor = Some(line_edit::clamp(text, range.start));
                    }
                }
            }
            Command::Paste => {}
        }
        outcome
    }
    pub fn execute_limited(
        &mut self,
        text: &mut String,
        mut command: Command,
        maximum: usize,
    ) -> Outcome {
        let replaced = match &command {
            Command::Replace { range, .. } => text.get(range.clone()).map_or(0, |s| s.len()),
            _ => self.selection(text).map_or(0, |r| r.len()),
        };
        if let Command::Insert(value) | Command::Replace { text: value, .. } = &mut command {
            let retained = text.len().saturating_sub(replaced);
            let prepared = one_line_prefix(value, maximum.saturating_sub(retained));
            // A rejected insertion must not turn into deletion of the old selection. Explicit empty
            // replacements remain deletions; a nonempty native commit has the same limit as paste.
            if !value.is_empty() && prepared.is_empty() {
                return Outcome::default();
            }
            *value = prepared;
        }
        if let Command::Replace {
            range,
            text: value,
            selection: Some(selection),
        } = &mut command
        {
            let end = range.start.saturating_add(value.len());
            selection.start = selection.start.min(end);
            selection.end = selection.end.min(end);
        }
        self.execute_prepared(text, command, true)
    }
    fn replace(&mut self, text: &mut String, range: Range<usize>, value: &str) {
        let at = range.start;
        text.replace_range(range, value);
        self.caret = Some(at + value.len());
        self.anchor = None;
    }
}

/// The same one-line normalization as display::one_line, allocating only the accepted byte budget.
/// Budgeting the normalized prefix avoids treating discarded controls as an explicit empty deletion.
fn one_line_prefix(value: &str, maximum: usize) -> String {
    let value = value.trim_end_matches(['\n', '\r']);
    let mut output = String::with_capacity(maximum.min(value.len()));
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        let ch = match ch {
            '\r' => {
                if chars.peek() == Some(&'\n') { chars.next(); }
                ' '
            }
            '\n' | '\t' => ' ',
            ch if ch.is_control() => continue,
            ch => ch,
        };
        if ch.len_utf8() > maximum.saturating_sub(output.len()) { break; }
        output.push(ch);
    }
    output
}

/// Two fields of the active popup. Switching fields retains both carets; changing popup resets them.
#[derive(Default)]
pub struct Fields {
    key: Option<u64>,
    cursors: [Option<Cursor>; 2],
}
impl Fields {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn cursor(&self, key: u64, field: usize) -> Option<Cursor> {
        (self.key == Some(key))
            .then(|| self.cursors.get(field).copied().flatten())
            .flatten()
    }
    pub fn edit(
        &mut self,
        key: u64,
        field: usize,
        initial: Cursor,
        text: &mut String,
        command: Command,
    ) -> Outcome {
        if self.key != Some(key) {
            self.clear();
            self.key = Some(key);
        }
        let Some(slot) = self.cursors.get_mut(field) else {
            return Outcome::default();
        };
        slot.get_or_insert(initial).execute(text, command)
    }
    pub fn edit_limited(
        &mut self,
        key: u64,
        field: usize,
        initial: Cursor,
        text: &mut String,
        command: Command,
        maximum: usize,
    ) -> Outcome {
        if self.key != Some(key) {
            self.clear();
            self.key = Some(key);
        }
        let Some(slot) = self.cursors.get_mut(field) else {
            return Outcome::default();
        };
        slot.get_or_insert(initial)
            .execute_limited(text, command, maximum)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_place_the_caret_select_a_word_or_the_field() {
        let text = "find  héllo_wörld; x";
        let at = text.find("llo").unwrap();
        let start = Cursor { caret: Some(2), anchor: None };
        assert_eq!(start.click(text, at, 1, false), Command::Select { anchor: at, caret: at });
        assert_eq!(start.click(text, at, 1, true), Command::Select { anchor: 2, caret: at }, "Shift extends from the caret");
        let selecting = Cursor { caret: Some(4), anchor: Some(1) };
        assert_eq!(selecting.click(text, at, 1, true), Command::Select { anchor: 1, caret: at }, "Shift keeps the anchor");
        let word = text.find('h').unwrap()..text.find(';').unwrap();
        assert_eq!(start.click(text, at, 2, false), Command::Select { anchor: word.start, caret: word.end });
        assert_eq!(start.click(text, 4, 2, false), Command::Select { anchor: 4, caret: 6 }, "the space run");
        assert_eq!(start.click(text, text.len(), 2, false), Command::Select { anchor: text.len() - 1, caret: text.len() }, "the last word at the end");
        assert_eq!(start.click(text, at, 3, false), Command::Select { anchor: 0, caret: text.len() });
        assert_eq!(start.click("", 0, 2, false), Command::Select { anchor: 0, caret: 0 });
        assert_eq!(start.click(text, text.find('é').unwrap() + 1, 1, false), Command::Select { anchor: text.find('é').unwrap(), caret: text.find('é').unwrap() }, "inside a character");
    }
    #[test]
    fn option_produced_printable_text_is_distinct_from_alt_shortcuts() {
        let text = Key {
            name: "2",
            text: Some("™"),
            alt: true,
            ..Default::default()
        };
        assert_eq!(text.command(), Some(Command::Insert("™".into())));
        assert_eq!(
            Key {
                name: "c",
                text: Some("c"),
                alt: true,
                ..Default::default()
            }
            .command(),
            None
        );
        assert_eq!(
            Key {
                name: "v",
                text: Some("√"),
                control: true,
                alt: true,
                ..Default::default()
            }
            .command(),
            None
        );
    }
    fn motion(edit: Edit, extend: bool) -> Command {
        Command::Edit { edit, extend }
    }
    #[test]
    fn selections_copy_cut_paste_and_motions_preserve_unicode_and_untouched_text() {
        let mut text = "first é👩🏽‍💻 last".to_string();
        let mut cursor = Cursor::default();
        cursor.execute(&mut text, motion(Edit::WordLeft, false));
        cursor.execute(&mut text, motion(Edit::WordLeft, true));
        assert_eq!(
            cursor.execute(&mut text, Command::Copy).copy.as_deref(),
            Some("👩🏽‍💻 ")
        );
        assert_eq!(
            cursor.execute(&mut text, Command::Cut).copy.as_deref(),
            Some("👩🏽‍💻 ")
        );
        assert_eq!(text, "first élast");
        cursor.execute(
            &mut text,
            Command::Insert("other\nignored".into()).first_line(),
        );
        assert_eq!(text, "first éotherlast");
        cursor.execute(&mut text, Command::SelectAll);
        cursor.execute(&mut text, motion(Edit::Left, false));
        assert_eq!(cursor.caret(&text), 0);
        assert!(cursor.selection(&text).is_none());
        cursor.execute(&mut text, motion(Edit::End, true));
        cursor.execute(&mut text, motion(Edit::BackspaceWord, false));
        assert!(text.is_empty());
        assert_eq!(cursor.caret(&text), 0);
    }
    #[test]
    fn range_selection_extends_by_whole_graphemes_and_survives_field_switches() {
        let (mut text, mut fields) = ("aé👩🏽‍💻b".into(), Fields::default());
        fields.edit(
            1,
            0,
            Cursor::default(),
            &mut text,
            motion(Edit::Left, false),
        );
        fields.edit(1, 0, Cursor::default(), &mut text, motion(Edit::Left, true));
        assert_eq!(fields.cursor(1, 0).unwrap().selected(&text), Some("👩🏽‍💻"));
        fields.edit(
            1,
            1,
            Cursor::default(),
            &mut "second".into(),
            Command::SelectAll,
        );
        assert_eq!(fields.cursor(1, 0).unwrap().selected(&text), Some("👩🏽‍💻"));
        fields.edit(2, 0, Cursor::default(), &mut text, Command::Copy);
        assert!(fields.cursor(2, 0).unwrap().selection(&text).is_none());
    }
    #[test]
    fn normalized_keys_cover_editor_motions_and_leave_popup_actions_to_adapters() {
        let cmd = Key {
            name: "left",
            command: true,
            shift: true,
            ..Default::default()
        }
        .command();
        assert_eq!(cmd, Some(motion(Edit::Start, true)));
        assert_eq!(
            Key {
                name: "right",
                control: true,
                shift: true,
                ..Default::default()
            }
            .command(),
            Some(motion(Edit::WordRight, true))
        );
        assert_eq!(
            Key {
                name: "a",
                control: true,
                ..Default::default()
            }
            .command(),
            Some(Command::SelectAll)
        );
        assert!(
            Key {
                name: "a",
                control: true,
                shift: true,
                ..Default::default()
            }
            .command()
            .is_none()
        );
        assert_eq!(
            Key {
                name: "space",
                ..Default::default()
            }
            .command(),
            Some(Command::Insert(" ".into()))
        );
        assert_eq!(
            Key {
                name: "λ",
                ..Default::default()
            }
            .command(),
            Some(Command::Insert("λ".into()))
        );
        for name in ["up", "down", "pageup", "pagedown", "enter", "escape", "tab"] {
            assert!(
                Key {
                    name,
                    ..Default::default()
                }
                .command()
                .is_none()
            );
        }
    }
    #[test]
    fn bounded_paste_replaces_selection_and_stale_cursors_and_views_are_utf8_safe() {
        let mut text = "é one".to_string();
        let mut cursor = Cursor::default();
        cursor.execute(&mut text, Command::SelectAll);
        cursor.execute_limited(&mut text, Command::Insert("👩🏽‍💻 tail".into()), 15);
        assert_eq!(text, "👩🏽‍💻");
        cursor.execute(&mut text, Command::SelectAll);
        cursor.execute(&mut text, Command::Paste);
        assert_eq!(cursor.selected(&text), Some("👩🏽‍💻"));
        text = "é".into();
        for columns in [0, 1, 2, 80] {
            let snapshot = cursor.snapshot(&text, columns);
            assert!(snapshot.cursor.caret(&snapshot.text) <= snapshot.text.len());
        }
        cursor.execute(&mut text, Command::SelectAll);
        cursor.execute(&mut text, Command::Insert("x\nnever inserted".into()));
        assert_eq!(text, "x never inserted");
    }

    #[test]
    fn native_and_paste_limit_rejection_preserves_selection_but_explicit_deletion_still_works() {
        for maximum in [0, 3] {
            let mut paste = "abc".to_string();
            let mut native = paste.clone();
            let original = Cursor { caret: Some(2), anchor: Some(1) };
            let (mut a, mut b) = (original, original);
            assert!(!a.execute_limited(&mut paste, Command::Insert("😀".into()), maximum).changed);
            assert!(!b.execute_limited(&mut native, Command::Replace {
                range: 1..2, text: "😀".into(), selection: Some(5..5),
            }, maximum).changed);
            assert_eq!(paste, "abc");
            assert_eq!(native, paste);
            assert_eq!(a, original);
            assert_eq!(b, original);
            assert!(b.execute_limited(&mut native, Command::Replace {
                range: 1..2, text: String::new(), selection: None,
            }, maximum).changed);
            assert_eq!(native, "ac");
        }
    }

    #[test]
    fn bounded_insert_and_native_replace_budget_the_normalized_prefix() {
        for (incoming, expected) in [
            ("\0😀", "abc"), ("\0", "abc"), ("\u{85}😀", "abc"),
            ("\0A", "aAc"), ("\u{85}A", "aAc"), ("\r\nA", "a c"),
        ] {
            let original = Cursor { caret: Some(2), anchor: Some(1) };
            for native in [false, true] {
                let mut text = "abc".to_string();
                let mut cursor = original;
                let command = if native {
                    Command::Replace { range: 1..2, text: incoming.into(), selection: None }
                } else { Command::Insert(incoming.into()) };
                cursor.execute_limited(&mut text, command, 3);
                assert_eq!(text, expected, "{incoming:?}, native {native}");
                if expected == "abc" { assert_eq!(cursor, original); }
            }
        }
        for raw in ["", "\0", "\r\n", "a\r\nb\nc\rd\t😀\n", "\u{85}é\0😀\r\n"] {
            let normalized = crate::display::one_line(raw);
            for maximum in 0..=normalized.len() + 1 {
                assert_eq!(one_line_prefix(raw, maximum), normalized[..normalized.floor_char_boundary(maximum.min(normalized.len()))]);
            }
        }
    }
}
