//! The changes an Agent proposes to the project's code while it answers a chat question. Nothing is written here: each
//! file's text is kept as it was and as the Agent would have it, and what reads that file for the Agent shows the
//! latter. Lenz compares the two when the question ends and shows the user each difference, to apply or undo.
use std::collections::BTreeMap;
use std::sync::Arc;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::result::{Lines, Snapshot, project_relative};

/// The most text one question's changes may name, old and new together, in bytes.
pub const MAX_CHANGED: usize = 64 << 10;
/// The files one question may change.
pub const MAX_FILES: usize = 40;
/// The longest line a change may touch, in bytes: it is shown and kept whole.
pub const MAX_LINE: usize = 4_000;

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ChangeArgs {
    /// The file, relative to the project folder, with / separators. It must exist.
    pub file: String,
    /// The exact text to replace, as the file has it, without line numbers. It must be there once: add lines around it
    /// when it is there more often. Part of a line will do. To insert, give a line beside the place and repeat it in new.
    pub old: String,
    /// The text to put in its place. Empty to delete it.
    pub new: String,
}

/// A file the Agent changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changed {
    /// Its text when the Agent first changed it.
    pub before: Arc<str>,
    pub after: String,
}

/// What one question changed, by file.
#[derive(Clone, Debug, Default)]
pub struct Changes {
    files: BTreeMap<String, Changed>,
    bytes: usize,
}

impl Changes {
    /// The changed files, those set back to what they were left out.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Changed)> { self.files.iter().filter(|(_, c)| *c.before != c.after).map(|(file, c)| (&**file, c)) }

    /// The text of `file` as the Agent would have it; None when it did not change it.
    pub fn text(&self, file: &str) -> Option<&str> { self.files.get(file).map(|c| &*c.after) }

    /// Makes one replacement, and answers the lines it now takes. An error says what to send instead.
    pub fn propose(&mut self, args: &ChangeArgs, snapshot: &dyn Snapshot) -> Result<Lines, String> {
        let ChangeArgs { file, old, new } = args;
        if !project_relative(file) { return Err(format!("{file:?} is not a path inside the project; give it relative to the project folder, like src/cart.ts")); }
        if file.split('/').any(|part| part.eq_ignore_ascii_case(".git")) { return Err(format!("{file} belongs to Git; Lenz does not change it")); }
        let before = match self.files.get(file) {
            Some(changed) => changed.before.clone(),
            None if self.files.len() == MAX_FILES => return Err(format!("One answer changes at most {MAX_FILES} files; submit what you have and name the rest in the answer")),
            None => snapshot.text(file).ok_or_else(|| format!("{file} cannot be read as text. Lenz changes files that exist; show a new one in your answer"))?,
        };
        let text = self.files.get(file).map_or(&*before, |c| &*c.after);
        // The Agent sees lines without their endings.
        let ending = |part: &str| if text.contains("\r\n") { part.replace("\r\n", "\n").replace('\n', "\r\n") } else { part.to_owned() };
        let (old, new) = (ending(old), ending(new));
        if old == new { return Err("old and new are the same text".into()); }
        if old.is_empty() && !text.is_empty() { return Err("old: give the text to replace; to insert, give a line beside the place and repeat it in new".into()); }
        let mut found = text.match_indices(&*old).map(|(at, _)| at);
        let Some(at) = found.next() else { return Err(format!("old is not in {file} as you wrote it: read those lines again and copy them exactly, without their numbers")) };
        // An empty text is found in an empty file once.
        let more = found.count();
        if more > 0 { return Err(format!("old is in {file} {} times: add the lines around it until it names one place", more + 1)); }
        let bytes = self.bytes + old.len() + new.len();
        if bytes > MAX_CHANGED { return Err(format!("One answer changes at most {} KB of text; submit what you have and name the rest in the answer", MAX_CHANGED >> 10)); }
        let after = if old.is_empty() { new.clone() } else { text.replacen(&old, &new, 1) };
        let touched = |text: &str, from: usize, to: usize| {
            let start = text.get(..from).unwrap_or_default().rfind('\n').map_or(0, |n| n + 1);
            let end = text.get(to..).unwrap_or_default().find('\n').map_or(text.len(), |n| to + n);
            text.get(start..end).unwrap_or_default().lines().any(|line| line.len() > MAX_LINE)
        };
        if touched(text, at, at + old.len()) || touched(&after, at, at + new.len()) { return Err(format!("That changes a line longer than {MAX_LINE} bytes, which Lenz cannot show; leave it to the user")); }
        let start = after.get(..at).unwrap_or_default().matches('\n').count() as u32 + 1;
        let end = start + new.trim_end_matches(['\r', '\n']).matches('\n').count() as u32;
        self.bytes = bytes;
        self.files.insert(file.clone(), Changed { before, after });
        Ok(Lines { start, end })
    }
}

/// The project with an Agent's changes in it.
pub struct WithChanges<'a> {
    pub changes: &'a Changes,
    pub snapshot: &'a dyn Snapshot,
}

impl Snapshot for WithChanges<'_> {
    fn text(&self, file: &str) -> Option<Arc<str>> { self.changes.text(file).map(Arc::from).or_else(|| self.snapshot.text(file)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::Files;

    const CART: &str = "class Cart\n  def add(item, qty)\n    count = qty.to_i\n  end\nend\n";

    fn args(file: &str, old: &str, new: &str) -> ChangeArgs { ChangeArgs { file: file.into(), old: old.into(), new: new.into() } }

    #[test]
    fn changes_build_on_each_other_and_leave_the_project_as_it_is() {
        let files = Files::new(&[("cart.rb", CART), ("empty.rb", "")]);
        let mut changes = Changes::default();
        assert_eq!(changes.propose(&args("cart.rb", "qty.to_i", "Integer(qty)"), &files), Ok(Lines { start: 3, end: 3 }), "a part of a line will do");
        assert_eq!(changes.propose(&args("cart.rb", "    count = Integer(qty)\n", "    count = Integer(qty)\n    @items << item\n"), &files), Ok(Lines { start: 3, end: 4 }));
        assert_eq!(changes.propose(&args("empty.rb", "", "x = 1\n"), &files), Ok(Lines { start: 1, end: 1 }));
        assert_eq!(changes.text("cart.rb"), Some("class Cart\n  def add(item, qty)\n    count = Integer(qty)\n    @items << item\n  end\nend\n"));
        assert_eq!(files.text("cart.rb").as_deref(), Some(CART));
        assert_eq!(changes.files().map(|(file, c)| (file, &*c.before)).collect::<Vec<_>>(), [("cart.rb", CART), ("empty.rb", "")]);
        // Set back to what it was: no change.
        changes.propose(&args("empty.rb", "x = 1\n", ""), &files).unwrap();
        assert_eq!(changes.files().map(|(file, _)| file).collect::<Vec<_>>(), ["cart.rb"]);
    }

    #[test]
    fn a_change_that_names_no_one_place_or_reaches_too_far_is_refused_and_changes_nothing() {
        let long = format!("a\n{}\n", "x".repeat(MAX_LINE + 1));
        let files = Files::new(&[("cart.rb", CART), (".git/config", "a\n"), ("sub/.GIT/hooks/x", "a\n"), ("min.js", &long)]);
        let mut changes = Changes::default();
        for (file, old, new, why) in [
            ("cart.rb", "qty.to_f", "x", "is not in cart.rb as you wrote it"),
            ("cart.rb", "qty", "x", "is in cart.rb 2 times"),
            ("cart.rb", "", "x", "give the text to replace"),
            ("cart.rb", "qty.to_i", "qty.to_i", "the same text"),
            ("gone.rb", "a", "b", "cannot be read as text"),
            ("../cart.rb", "a", "b", "not a path inside the project"),
            ("/etc/passwd", "a", "b", "not a path inside the project"),
            (".git/config", "a", "b", "belongs to Git"),
            ("sub/.GIT/hooks/x", "a", "b", "belongs to Git"),
            ("min.js", "a\nx", "b\nx", "longer than"),
            ("cart.rb", "qty.to_i", &"y".repeat(MAX_CHANGED), "at most 64 KB"),
        ] {
            let refused = changes.propose(&args(file, old, new), &files).unwrap_err();
            assert!(refused.contains(why), "{why}: {refused}");
        }
        assert!(changes.files().next().is_none() && changes.text("cart.rb").is_none());
    }

    #[test]
    fn a_files_own_line_endings_are_kept() {
        let files = Files::new(&[("a.rb", "one\r\ntwo\r\nthree\r\n")]);
        let mut changes = Changes::default();
        assert_eq!(changes.propose(&args("a.rb", "one\ntwo\n", "one\n2\r\nmore\n"), &files), Ok(Lines { start: 1, end: 3 }));
        assert_eq!(changes.text("a.rb"), Some("one\r\n2\r\nmore\r\nthree\r\n"));
    }
}
