//! What agents answer with, after Lenz has checked it: a [`lineage::Lineage`], a [`sketch::Sketch`] or a chat
//! [`answer::Answer`], every part anchored to lines of the project. The model claims, Lenz checks:
//! - An agent submits JSON matching a schema generated from the submission types ([`lineage::schema`],
//!   [`sketch::schema`]).
//! - Lenz resolves every anchor against the project's current text ([`Snapshot`]) and refuses the submission with
//!   problems the agent can fix ([`Refusal`]).
//! - Lenz decides Verified or Claimed from its own evidence ([`lineage::Evidence`]), never from the agent.
//! - A checked result keeps a hash of the text under each anchor, so [`Check`] later says which parts
//!   an edit has moved or made stale. Results serialize in a versioned format ([`FORMAT`]) for a later Save As.
pub mod answer;
pub mod canvas;
pub mod lineage;
pub mod recording;
pub mod sketch;

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The version of the saved result format; a reader refuses others.
pub const FORMAT: u32 = 1;

/// The largest submission Lenz reads; a bigger one is refused before parsing.
pub const MAX_SUBMISSION_BYTES: usize = 256 * 1024;

/// The most problems one refusal lists; the agent fixes those first.
const MAX_PROBLEMS: usize = 20;

/// The project's current text, as the editor has it (unsaved edits included).
pub trait Snapshot {
    /// `file`'s text; `file` is relative to the project folder with `/` separators. None: not in the project.
    fn text(&self, file: &str) -> Option<Arc<str>>;
}

/// Lines `start..=end` of a file, counted from 1.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Anchor {
    /// The file, relative to the project folder, with / separators: `src/cart.ts`.
    pub file: String,
    /// The first line, counted from 1.
    pub start: u32,
    /// The last line, inclusive: `start` for one line.
    pub end: u32,
    /// The name of the variable, parameter, field, method or class this is about, as written on these lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

/// Lines `start..=end` of a file the context names, counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Lines {
    /// The first line, counted from 1.
    pub start: u32,
    /// The last line, inclusive: `start` for one line.
    pub end: u32,
}

/// An anchor Lenz resolved, with a hash of the text it pointed at then.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pinned {
    pub anchor: Anchor,
    /// FNV-1a of the anchored lines joined by `\n`, as 16 hex digits, after a [`TWICE`] where the file had them twice.
    pub hash: String,
    /// FNV-1a of the first of them: finds where they moved to without hashing them at every line of the file.
    #[serde(default)]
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
    fn adopt(&mut self, anchor: &Anchor, hash: Option<&str>) -> Option<(Pinned, Fresh)> {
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

/// How sure Lenz is of a node, edge or Sketch line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// The language server or an index confirms it.
    Verified,
    /// Only the model says so.
    Claimed,
}

/// A value shown beside code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Value {
    pub text: String,
    pub kind: ValueKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    /// Proposed by the model as an example.
    Illustrative,
    /// Observed in a Recording.
    Recorded,
}

impl Value {
    pub fn illustrative(text: impl Into<String>) -> Value { Value { text: text.into(), kind: ValueKind::Illustrative } }
}

/// A submission Lenz did not accept, with what to fix, each prefixed by the field it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub what: &'static str,
    pub problems: Vec<String>,
}

impl std::fmt::Display for Refusal {
    /// The text the agent receives as the tool's error.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Lenz did not accept this {}. Fix these and {} it again:", self.what, if self.what == canvas::WHAT { "draw" } else { "submit" })?;
        for problem in self.problems.iter().take(MAX_PROBLEMS) { writeln!(f, "- {problem}")?; }
        if self.problems.len() > MAX_PROBLEMS { writeln!(f, "- and {} more", self.problems.len() - MAX_PROBLEMS)?; }
        Ok(())
    }
}

/// Reads a submission of type `T`, refusing oversized or malformed JSON with serde's message (it names the field
/// and position).
fn parse<T: serde::de::DeserializeOwned>(json: &str, what: &'static str) -> Result<T, Refusal> { parse_within(json, what, MAX_SUBMISSION_BYTES) }

/// [`parse`] for a submission of at most `max` bytes.
fn parse_within<T: serde::de::DeserializeOwned>(json: &str, what: &'static str, max: usize) -> Result<T, Refusal> {
    let refuse = |problem: String| Refusal { what, problems: vec![problem] };
    if json.len() > max {
        return Err(refuse(format!("the submission is {} KiB; keep it under {} KiB", json.len() / 1024, max / 1024)));
    }
    serde_json::from_str(json).map_err(|e| refuse(format!("the JSON does not match the schema: {e}")))
}

/// The JSON schema of a submission type, every definition inlined: small and local models follow a flat schema
/// best, and some tool-calling endpoints refuse `$ref`.
pub(crate) fn schema_of<T: JsonSchema>() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::draft07().with(|s| { s.inline_subschemas = true; }).into_generator();
    let mut schema = generator.into_root_schema_for::<T>().to_value();
    if let Some(object) = schema.as_object_mut() { object.remove("$schema"); object.remove("definitions"); }
    schema
}

/// Problems found while checking one submission.
#[derive(Default)]
struct Problems(Vec<String>);

impl Problems {
    fn add(&mut self, place: &str, problem: impl std::fmt::Display) { self.0.push(format!("{place}: {problem}")); }

    /// `text` is present and short enough: `max` characters, on one line unless `lines`.
    fn text(&mut self, place: &str, text: &str, max: usize, lines: bool) {
        let count = text.chars().count();
        if text.trim().is_empty() { self.add(place, "must not be empty"); }
        else if count > max { self.add(place, format!("{count} characters; keep it to {max}")); }
        else if !lines && text.contains('\n') { self.add(place, "keep it to one line"); }
    }

    fn finish<T>(self, what: &'static str, value: T) -> Result<T, Refusal> {
        if self.0.is_empty() { Ok(value) } else { Err(Refusal { what, problems: self.0 }) }
    }
}

/// Resolves `anchor` against `snapshot`: a project file, existing lines and, when named, a symbol written on them.
fn pin(anchor: &Anchor, place: &str, snapshot: &dyn Snapshot, problems: &mut Problems) -> Option<Pinned> {
    let file = &anchor.file;
    if !project_relative(file) {
        problems.add(&format!("{place}.file"), outside(file));
        return None;
    }
    let Some(text) = snapshot.text(file) else {
        problems.add(&format!("{place}.file"), not_there(file));
        return None;
    };
    let lines: Vec<&str> = text.lines().collect();
    let Some(span) = span(&lines, anchor.start, anchor.end) else {
        let range = if anchor.start == anchor.end { format!("line {} does", anchor.start) } else { format!("lines {}–{} do", anchor.start, anchor.end) };
        let why = if anchor.start == 0 { "lines count from 1".to_owned() }
            else if anchor.end < anchor.start { "end comes before start".to_owned() }
            else { format!("{file} has {} lines", lines.len()) };
        problems.add(place, format!("{range} not exist: {why}"));
        return None;
    };
    if let Some(symbol) = &anchor.symbol {
        let name = short_name(symbol);
        if !span.iter().any(|line| mentions(line, name)) {
            problems.add(&format!("{place}.symbol"), format!("{symbol} is not written on lines {}–{}; {}", anchor.start, anchor.end, written(&lines, name, file)));
            return None;
        }
    }
    Some(Pinned { anchor: anchor.clone(), hash: kept_hash(&lines, span), first: span.first().map(|line| fnv1a([*line])) })
}

/// Where else `file` writes `name`, for a refusal.
fn written(lines: &[&str], name: &str, file: &str) -> String {
    let elsewhere: Vec<String> = lines.iter().enumerate().filter(|(_, l)| mentions(l, name)).map(|(i, _)| (i + 1).to_string()).take(5).collect();
    if elsewhere.is_empty() { format!("it is not in {file}") } else { format!("{file} has it on line {}", elsewhere.join(", ")) }
}

pub(crate) fn outside(file: &str) -> String { format!("{file:?} is not a path inside the project; give it relative to the project folder, like src/cart.ts") }
fn not_there(file: &str) -> String { format!("{file} is not in the project; check the path with the project's search tools") }

/// `file` is a path inside the project as agents give it: relative, `/`-separated, never leaving the folder.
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
fn span<'a, 'b>(lines: &'b [&'a str], start: u32, end: u32) -> Option<&'b [&'a str]> {
    if start == 0 || end < start { return None; }
    lines.get(start as usize - 1..end as usize)
}

/// The part of a qualified name that is written at its use: `Cart::add` → `add`, `self.qty` → `qty`.
fn short_name(symbol: &str) -> &str {
    let symbol = symbol.trim().trim_end_matches("()");
    let cut = ["::", ".", "#", "->"].iter().filter_map(|sep| symbol.rfind(sep).map(|i| i + sep.len())).max().unwrap_or(0);
    symbol.get(cut..).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(symbol)
}

/// `line` names `name` as a whole word (sigils such as `@`, `$` and `:` belong to the name).
fn mentions(line: &str, name: &str) -> bool {
    if name.is_empty() { return false; }
    let word = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(name).any(|(i, _)| {
        let before = line.get(..i).and_then(|s| s.chars().next_back());
        let after = line.get(i + name.len()..).and_then(|s| s.chars().next());
        !before.is_some_and(word) && !after.is_some_and(word)
    })
}

/// FNV-1a of `text`, as 16 hex digits: names for files that hold results.
pub(crate) fn fnv(text: &str) -> String { hash(&[text]) }

/// FNV-1a over `lines` joined by `\n`: stable across Lenz versions, unlike `std`'s hasher, since results are saved.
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
fn hash(lines: &[&str]) -> String { format!("{:016x}", fnv1a(lines.iter().copied())) }

/// Stands before the hash of lines that their file had more than once: where one of them went cannot be told.
const TWICE: char = '~';

/// [`hash`] of `span`, at least one line of `lines`, marked if they have it twice.
fn kept_hash(lines: &[&str], span: &[&str]) -> String {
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

    fn check(anchor: &Anchor, files: &Files) -> Result<Pinned, Vec<String>> {
        let mut problems = Problems::default();
        pin(anchor, "anchor", files, &mut problems).ok_or(problems.0)
    }

    #[test]
    fn anchors_resolve_to_existing_lines_and_name_what_is_written_there() {
        let files = Files::new(&[("app/cart.rb", RUBY)]);
        assert!(check(&at("app/cart.rb", 2, 3, Some("qty")), &files).is_ok());
        assert!(check(&at("app/cart.rb", 3, 3, Some("Cart#@items")), &files).is_ok(), "a sigil belongs to the name");
        assert!(check(&at("app/cart.rb", 6, 6, Some("empty?")), &files).is_ok());
        assert_eq!(check(&at("app/cart.rb", 9, 12, None), &files), Err(vec!["anchor: lines 9–12 do not exist: app/cart.rb has 9 lines".into()]));
        assert_eq!(check(&at("app/cart.rb", 0, 0, None), &files), Err(vec!["anchor: line 0 does not exist: lines count from 1".into()]));
        assert_eq!(check(&at("app/cart.rb", 3, 2, None), &files), Err(vec!["anchor: lines 3–2 do not exist: end comes before start".into()]));
        assert_eq!(check(&at("app/cart.rb", 6, 6, Some("item")), &files),
            Err(vec!["anchor.symbol: item is not written on lines 6–6; app/cart.rb has it on line 2, 3".into()]));
        assert_eq!(check(&at("app/cart.rb", 2, 2, Some("it")), &files).unwrap_err()[0], "anchor.symbol: it is not written on lines 2–2; it is not in app/cart.rb",
            "a part of a word is not the word");
        // `?` stays outside a name: Ruby's `empty?` then also matches `empty`, but Rust's `qty?` and TypeScript's
        // `qty?.x` match `qty`; a check that refuses errs on the side of accepting
        assert!(check(&at("app/cart.rb", 7, 7, Some("empty")), &files).is_ok());
        assert_eq!(check(&at("app/gone.rb", 1, 1, None), &files), Err(vec!["anchor.file: app/gone.rb is not in the project; check the path with the project's search tools".into()]));
        for path in ["/etc/passwd", "../x.rb", "app//cart.rb", "app\\cart.rb", "C:/x.rb", ""] {
            assert!(check(&at(path, 1, 1, None), &files).unwrap_err()[0].contains("is not a path inside the project"), "{path}");
        }
    }

    /// The last one left of two alike is as likely the other.
    #[test]
    fn lines_that_stood_twice_are_not_followed_to_the_other_place() {
        let text = "def pay\n  cart.save!\nend\ndef cancel\n  cart.save!\nend\n";
        let before = Files::new(&[("app/orders.rb", text)]);
        let first = at("app/orders.rb", 2, 2, None);
        let pinned = check(&first, &before).unwrap();
        let edited = Files::new(&[("app/orders.rb", &text.replacen("save!", "save", 1))]);
        assert_eq!(Check::new(&before).of(&pinned), Fresh::Current);
        assert_eq!(Check::new(&edited).of(&pinned), Fresh::Stale, "line 5 is another call");
        let (adopted, fresh) = Check::new(&before).adopt(&first, None).unwrap();
        assert_eq!((fresh, Check::new(&edited).of(&adopted)), (Fresh::Current, Fresh::Stale), "nor when Lenz reads the lines itself");
        assert_eq!(Check::new(&edited).adopt(&first, Some(&pinned.hash)).unwrap().1, Fresh::Stale, "nor once it was kept");
    }

    #[test]
    fn a_pinned_anchor_is_current_moved_by_edits_above_it_or_stale() {
        let mut files = Files::new(&[("app/cart.rb", RUBY)]);
        let pinned = check(&at("app/cart.rb", 6, 7, None), &files).unwrap();
        // One saved before Lenz kept the first line's hash is followed all the same.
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
        assert_eq!(hash(&["Lenz"]), "a5a87fb4bb5f35a2", "FNV-1a, stable across versions: saved results keep it");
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

    #[test]
    fn a_refusal_lists_what_to_fix_and_caps_its_length() {
        let refusal = Refusal { what: "Lineage", problems: (1..=23).map(|i| format!("p{i}")).collect() };
        let text = refusal.to_string();
        assert!(text.starts_with("Lenz did not accept this Lineage. Fix these and submit it again:\n- p1\n"));
        assert!(text.contains("- p20\n- and 3 more\n") && !text.contains("p21"));
        let big = format!("{{\"x\": \"{}\"}}", "a".repeat(MAX_SUBMISSION_BYTES));
        assert!(parse::<serde_json::Value>(&big, "Sketch").unwrap_err().problems[0].contains("keep it under 256 KiB"));
    }
}
