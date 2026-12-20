//! Places in the project, as lines of a file. Claude names them, Lenz resolves each against the project's current text
//! ([`Snapshot`]) and keeps a hash of the lines, so [`Check`] later says whether an edit moved them or made them stale.
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The project's current text, as the editor has it (unsaved edits included).
pub trait Snapshot {
    /// `file`'s text; `file` is relative to the project folder with `/` separators. None: not in the project.
    fn text(&self, file: &str) -> Option<Arc<str>>;
}

/// Lines `start..=end` of a file, counted from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// The file, relative to the project folder, with / separators: `src/cart.ts`.
    pub file: String,
    /// The first line, counted from 1.
    pub start: u32,
    /// The last line, inclusive: `start` for one line.
    pub end: u32,
    /// The name of the variable, parameter, field, method or class this is about, as written on these lines.
    pub symbol: Option<String>,
}

/// Lines `start..=end` of a file the context names, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    /// The first line, counted from 1.
    pub start: u32,
    /// The last line, inclusive: `start` for one line.
    pub end: u32,
}

/// An anchor Lenz resolved, with a hash of the text it pointed at then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pinned {
    pub anchor: Anchor,
    /// FNV-1a of the anchored lines joined by `\n`, as 16 hex digits, after a [`TWICE`] where the file had them twice.
    pub hash: String,
    /// FNV-1a of the first of them: finds where they moved to without hashing them at every line of the file.
    pub first: Option<u64>,
}

/// Whether a pinned anchor still points at the text it was checked against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Fresh {
    Current,
    /// The same text, found once, at other lines: edits above it moved it.
    Moved { start: u32, end: u32 },
    /// The text changed, or the file is gone.
    Stale,
}

/// Checks pinned anchors against a snapshot, reading and splitting each file once however many point into it: a shown
/// result is checked again on every edit.
pub(crate) struct Check<'s> {
    snapshot: &'s dyn Snapshot,
    files: HashMap<String, Option<Split>>,
}

/// A file's text with where its lines are and, once an anchor moved, each line's hash.
struct Split {
    text: Arc<str>,
    lines: Vec<Range<usize>>,
    hashes: Option<Vec<u64>>,
}

impl Split {
    /// Split as [`str::lines`] does.
    fn new(text: Arc<str>) -> Split {
        let mut at = 0;
        let lines = text.split_inclusive('\n').map(|raw| {
            let start = at;
            at += raw.len();
            let line = raw.strip_suffix('\n').map_or(raw, |l| l.strip_suffix('\r').unwrap_or(l));
            start..start + line.len()
        }).collect();
        Split { text, lines, hashes: None }
    }

    /// The hash of the `len` lines from `start` (from 0).
    fn hash(&self, start: usize, len: usize) -> Option<u64> {
        let lines = self.lines.get(start..start.checked_add(len)?)?;
        Some(fnv1a(lines.iter().map(|l| self.text.get(l.clone()).unwrap_or_default())))
    }
}

impl Check<'_> {
    pub fn new(snapshot: &dyn Snapshot) -> Check<'_> { Check { snapshot, files: HashMap::new() } }

    fn split(&mut self, file: &str) -> Option<&mut Split> {
        if !self.files.contains_key(file) { self.files.insert(file.to_owned(), self.snapshot.text(file).map(Split::new)); }
        self.files.get_mut(file)?.as_mut()
    }

    /// `anchor` pinned for later checks, with how it stands now: against `hash`, or the lines as they are when nothing
    /// was kept of them. None when neither can be told.
    pub fn adopt(&mut self, anchor: &Anchor, hash: Option<&str>) -> Option<(Pinned, Fresh)> {
        let (start, len) = ((anchor.start as usize).checked_sub(1)?, anchor.end.checked_sub(anchor.start)? as usize + 1);
        let hash = match hash { Some(hash) => hash.to_owned(), None => {
            let Split { text, lines, .. } = self.split(&anchor.file)?;
            let lines: Vec<&str> = lines.iter().map(|l| text.get(l.clone()).unwrap_or_default()).collect();
            kept_hash(&lines, lines.get(start..start.checked_add(len)?)?)
        } };
        let mut pinned = Pinned { anchor: anchor.clone(), hash, first: None };
        let fresh = self.of(&pinned);
        let at = match fresh { Fresh::Current => Some(start), Fresh::Moved { start, .. } => (start as usize).checked_sub(1), Fresh::Stale => None };
        if let Some(at) = at { pinned.first = self.split(&anchor.file).and_then(|s| s.hash(at, 1)); }
        Some((pinned, fresh))
    }

    /// Whether the anchored text is unchanged, moved, or stale.
    pub fn of(&mut self, pinned: &Pinned) -> Fresh {
        let at = &pinned.anchor;
        let Some(split) = self.split(&at.file) else { return Fresh::Stale };
        let (twice, hash) = pinned.hash.strip_prefix(TWICE).map_or((false, pinned.hash.as_str()), |hash| (true, hash));
        let (Ok(hash), Some(start), Some(more)) = (u64::from_str_radix(hash, 16), (at.start as usize).checked_sub(1), at.end.checked_sub(at.start)) else { return Fresh::Stale };
        let len = more as usize + 1;
        if split.hash(start, len) == Some(hash) { return Fresh::Current; }
        if twice { return Fresh::Stale; }
        if split.hashes.is_none() { split.hashes = Some((0..split.lines.len()).filter_map(|i| split.hash(i, 1)).collect()); }
        let mut found = split.hashes.iter().flatten().enumerate()
            .filter(|&(i, line)| pinned.first.is_none_or(|first| first == *line) && split.hash(i, len) == Some(hash)).map(|(i, _)| i);
        match (found.next(), found.next()) {
            (Some(i), None) => {
                let start = u32::try_from(i + 1).unwrap_or(u32::MAX);
                Fresh::Moved { start, end: start.saturating_add(more) }
            }
            _ => Fresh::Stale,
        }
    }
}

/// Where else `file` writes `name`, for a refusal.
pub(crate) fn written(lines: &[&str], name: &str, file: &str) -> String {
    let elsewhere: Vec<String> = lines.iter().enumerate().filter(|(_, l)| mentions(l, name)).map(|(i, _)| (i + 1).to_string()).take(5).collect();
    if elsewhere.is_empty() { format!("it is not in {file}") } else { format!("{file} has it on line {}", elsewhere.join(", ")) }
}

pub(crate) fn outside(file: &str) -> String { format!("{file:?} is not a path inside the project; give it relative to the project folder, like src/cart.ts") }
pub(crate) fn not_there(file: &str) -> String { format!("{file} is not in the project; check the path") }

/// `file` is a path inside the project as Claude gives it: relative, `/`-separated, never leaving the folder.
pub(crate) fn project_relative(file: &str) -> bool {
    !(file.is_empty() || file.starts_with('/') || file.contains('\\') || file.split('/').any(|part| part == ".." || part.is_empty())
        || file.chars().nth(1) == Some(':'))
}

/// `file` under `root`, refused when it is not inside the project once links are resolved. A missing file is
/// resolved through its nearest existing folder.
pub fn project_path(root: &Path, file: &str) -> Result<PathBuf, String> {
    if !project_relative(file) { return Err(outside(file)); }
    let root = std::fs::canonicalize(root).map_err(|e| format!("The project folder cannot be read: {e}"))?;
    let path = root.join(file);
    let mut existing = path.as_path();
    while !existing.exists() { existing = existing.parent().ok_or_else(|| outside(file))?; }
    let real = std::fs::canonicalize(existing).map_err(|_| outside(file))?;
    if real.starts_with(&root) { Ok(path) } else { Err(outside(file)) }
}

/// Lines `start..=end` (from 1) of `lines`.
pub(crate) fn span<'a, 'b>(lines: &'b [&'a str], start: u32, end: u32) -> Option<&'b [&'a str]> {
    if start == 0 || end < start { return None; }
    lines.get(start as usize - 1..end as usize)
}

/// The part of a qualified name that is written at its use: `Cart::add` → `add`, `self.qty` → `qty`.
pub(crate) fn short_name(symbol: &str) -> &str {
    let symbol = symbol.trim().trim_end_matches("()");
    let cut = ["::", ".", "#", "->"].iter().filter_map(|sep| symbol.rfind(sep).map(|i| i + sep.len())).max().unwrap_or(0);
    symbol.get(cut..).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(symbol)
}

/// `line` names `name` as a whole word (sigils such as `@`, `$` and `:` belong to the name).
pub(crate) fn mentions(line: &str, name: &str) -> bool {
    if name.is_empty() { return false; }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(i, _)| {
        let before = line.get(..i).and_then(|s| s.chars().next_back());
        let after = line.get(i + name.len()..).and_then(|s| s.chars().next());
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

/// FNV-1a over `lines` joined by `\n`: stable across Lenz versions, unlike `std`'s hasher, since a canvas keeps it.
fn fnv1a<'a>(lines: impl IntoIterator<Item = &'a str>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (i, line) in lines.into_iter().enumerate() {
        for b in if i > 0 { b"\n".as_slice() } else { b"" }.iter().chain(line.as_bytes()) {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

/// [`fnv1a`] as 16 hex digits.
pub(crate) fn hash(lines: &[&str]) -> String { format!("{:016x}", fnv1a(lines.iter().copied())) }

/// Stands before the hash of lines that their file had more than once: where one of them went cannot be told.
const TWICE: char = '~';

/// [`hash`] of `span`, at least one line of `lines`, marked if they have it twice.
pub(crate) fn kept_hash(lines: &[&str], span: &[&str]) -> String {
    let twice = lines.windows(span.len().max(1)).filter(|other| *other == span).nth(1).is_some();
    format!("{}{}", if twice { TWICE.to_string() } else { String::new() }, hash(span))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// An in-memory project.
    #[derive(Default)]
    pub(crate) struct Files(pub HashMap<String, Arc<str>>);

    impl Files {
        pub fn new(files: &[(&str, &str)]) -> Files { Files(files.iter().map(|(f, t)| ((*f).to_owned(), Arc::from(*t))).collect()) }
        pub fn edit(&mut self, file: &str, from: &str, to: &str) {
            let text = self.0.get(file).unwrap().replacen(from, to, 1);
            self.0.insert(file.to_owned(), Arc::from(text));
        }
    }

    impl Snapshot for Files {
        fn text(&self, file: &str) -> Option<Arc<str>> { self.0.get(file).cloned() }
    }

    pub(crate) fn at(file: &str, start: u32, end: u32, symbol: Option<&str>) -> Anchor {
        Anchor { file: file.into(), start, end, symbol: symbol.map(str::to_owned) }
    }

    const RUBY: &str = "class Cart\n  def add(item, qty)\n    @items << [item, qty]\n  end\n\n  def empty?\n    @items.empty?\n  end\nend\n";

    /// The last one left of two alike is as likely the other.
    #[test]
    fn lines_that_stood_twice_are_not_followed_to_the_other_place() {
        let text = "def pay\n  cart.save!\nend\ndef cancel\n  cart.save!\nend\n";
        let before = Files::new(&[("app/orders.rb", text)]);
        let first = at("app/orders.rb", 2, 2, None);
        let (pinned, fresh) = Check::new(&before).adopt(&first, None).unwrap();
        let edited = Files::new(&[("app/orders.rb", &text.replacen("save!", "save", 1))]);
        assert_eq!((fresh, Check::new(&before).of(&pinned)), (Fresh::Current, Fresh::Current));
        assert_eq!(Check::new(&edited).of(&pinned), Fresh::Stale, "line 5 is another call");
        assert_eq!(Check::new(&edited).adopt(&first, Some(&pinned.hash)).unwrap().1, Fresh::Stale, "nor once it was kept");
    }

    #[test]
    fn a_pinned_anchor_is_current_moved_by_edits_above_it_or_stale() {
        let mut files = Files::new(&[("app/cart.rb", RUBY)]);
        let (pinned, _) = Check::new(&files).adopt(&at("app/cart.rb", 6, 7, None), None).unwrap();
        // One that was stale when it was adopted has no hash of its first line; it is followed all the same.
        let older = Pinned { first: None, ..pinned.clone() };
        let fresh = |files: &Files| {
            let fresh = Check::new(files).of(&pinned);
            assert_eq!(Check::new(files).of(&older), fresh);
            fresh
        };
        assert_eq!(fresh(&files), Fresh::Current);
        let windows = Files::new(&[("app/cart.rb", &RUBY.replace('\n', "\r\n"))]);
        assert_eq!(fresh(&windows), Fresh::Current, "line ends are not the lines' text");
        files.edit("app/cart.rb", "class Cart\n", "# A cart.\nclass Cart\n");
        assert_eq!(fresh(&files), Fresh::Moved { start: 7, end: 8 });
        files.edit("app/cart.rb", "@items.empty?", "@items.none?");
        assert_eq!(fresh(&files), Fresh::Stale);
        assert_eq!(fresh(&Files::default()), Fresh::Stale, "the file is gone");
        // the same text twice is not a move Lenz can follow
        let twice = Files::new(&[("app/cart.rb", "x\n  def empty?\n    @items.empty?\n  end\n  def empty?\n    @items.empty?\n")]);
        assert_eq!(fresh(&twice), Fresh::Stale);
        assert_eq!(hash(&["a", "b"]), hash(&["a", "b"]));
        assert_ne!(hash(&["a", "b"]), hash(&["ab"]));
        assert_eq!(hash(&["Lenz"]), "a5a87fb4bb5f35a2", "FNV-1a, stable across versions: a canvas keeps it");
    }

    #[test]
    fn project_path_refuses_links_that_leave_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
        assert_eq!(project_path(&root, "src/new.rs").unwrap(), std::fs::canonicalize(&root).unwrap().join("src/new.rs"));
        assert!(project_path(&root, "../secret.txt").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
            assert!(project_path(&root, "out/secret.txt").unwrap_err().contains("not a path inside the project"));
            std::os::unix::fs::symlink(root.join("src"), root.join("inside")).unwrap();
            assert!(project_path(&root, "inside/new.rs").is_ok());
        }
    }

    #[test]
    fn short_names_and_whole_words() {
        assert_eq!(short_name("Cart::add"), "add");
        assert_eq!(short_name("self.qty"), "qty");
        assert_eq!(short_name("Cart#total()"), "total");
        assert_eq!(short_name("$this->price"), "price");
        assert!(mentions("let total = qty * price;", "qty"));
        assert!(!mentions("let quantity = 1;", "qty") && !mentions("qty2 = 1", "qty") && !mentions("x_qty = 1", "qty"));
        assert!(mentions("  echo \"$TOTAL\"", "$TOTAL") && mentions("界 = 1", "界"));
    }
}
