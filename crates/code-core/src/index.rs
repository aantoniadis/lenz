//! The project's declaration index: compact syntactic records per file, built progressively in background work
//! within a byte budget. No parse tree survives a file's indexing; files that change are re-indexed; coverage
//! (indexed, still to go, too large, over budget, with syntax errors) is always visible.

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    sync::Arc,
};

use lenz_content::highlight::{self, Declaration};

use crate::cache::Stamp;

/// Bytes of declaration records kept at most; indexing stops there and says so.
pub const INDEX_BYTES: usize = 32 << 20;
/// Files indexed per background job, so visible work interleaves.
pub const INDEX_CHUNK: usize = 32;
/// Workers that share one chunk's files: one fewer than [`crate::jobs::MAX_JOBS`], which stays for visible work.
pub const INDEX_WORKERS: usize = 2;
/// Declaration results kept, best first.
pub const DECL_LIMIT: usize = 200;

/// One indexed declaration: its record and where it sits (line, and the line's start byte).
#[derive(Clone, Debug)]
pub struct Indexed {
    pub decl: Declaration,
    pub line: u32,
    pub line_start: u32,
    lower: Box<str>,
}

impl Indexed {
    pub fn new(decl: Declaration, line: u32, line_start: u32) -> Self {
        // an impl is never ranked: no lowercase copy
        let lower = if decl.kind == highlight::DeclKind::Impl { Box::default() } else { decl.name.to_lowercase().into() };
        Self { decl, line, line_start, lower }
    }

    pub(crate) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() - std::mem::size_of::<Declaration>() + self.decl.bytes() + self.lower.len()
    }
}

/// What indexing one file found.
#[derive(Clone)]
pub enum FileIndex {
    Done { stamp: Option<Stamp>, items: Arc<[Indexed]>, syntax_errors: bool, fingerprint: Option<[u8; 32]>, decoded_digest: [u8; 32] },
    /// Over the large-file thresholds: not parsed.
    TooLarge,
    Unreadable,
}

/// How much of the project the index covers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Coverage {
    /// Files with a language that has declarations.
    pub candidates: usize,
    pub indexed: usize,
    pub too_large: usize,
    pub unreadable: usize,
    pub syntax_errors: usize,
    /// Indexing stopped at the byte budget.
    pub limited: bool,
    /// Still indexing (or files changed and wait to be indexed again).
    pub pending: usize,
}

impl Coverage {
    pub fn complete(&self) -> bool {
        self.pending == 0 && !self.limited
    }
}

/// One file's records: the stamp it was read as, its declarations, and whether it had syntax errors.
type Records = (Option<Stamp>, Arc<[Indexed]>, bool, Option<[u8; 32]>, [u8; 32], Option<crate::session::SemanticSource>);
/// Accounted per indexed file beyond its records: the map entry, the path and the shared slice's header.
const FILE_OVERHEAD: usize = std::mem::size_of::<(Arc<str>, Records)>() + 2 * std::mem::size_of::<usize>();
/// Ranked declarations (file and record) and how many matched in all.
pub type Ranked = (Vec<(Arc<str>, Indexed)>, usize);

pub struct DeclIndex {
    files: HashMap<Arc<str>, Records>,
    queue: VecDeque<Arc<str>>,
    /// What `queue` holds, for constant-time membership.
    queued: std::collections::HashSet<Arc<str>>,
    known: std::collections::HashSet<Arc<str>>,
    /// Files that could not be indexed, and whether because they were too large.
    failed: HashMap<Arc<str>, bool>,
    bytes: usize,
    limit: usize,
    limited: bool,
    /// A chunk is being indexed.
    pub(crate) running: bool,
    /// Files declaring a subtype of each supertype name, and files declaring each type name (by last segment).
    // shortcut: these maps are not counted in the byte budget (a few entries per type); count them if it binds.
    subs: HashMap<Box<str>, Vec<Arc<str>>>,
    types: HashMap<Box<str>, Vec<Arc<str>>>,
}

/// A declaration found through the relations: its file and record.
pub type Found = (Arc<str>, Indexed);

/// A line's hierarchy markers: ↑ it overrides or extends something, ↓ something overrides or extends it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub line: u32,
    pub up: bool,
    pub down: bool,
}
/// Relations followed at most per question, as a type hierarchy level is.
pub const RELATION_LIMIT: usize = 200;

fn type_like(kind: highlight::DeclKind) -> bool {
    matches!(kind, highlight::DeclKind::Module | highlight::DeclKind::Type | highlight::DeclKind::Interface)
}

fn method_like(kind: highlight::DeclKind) -> bool {
    matches!(kind, highlight::DeclKind::Method | highlight::DeclKind::Function)
}

/// The name a type declaration answers to in relations: a Rust impl's type (its last segment), else its name. Indexed
/// impls already carry that name; an impl header (`impl<T> Show for a::S<T>`) is read for it.
pub(crate) fn relation_name(decl: &Declaration) -> std::borrow::Cow<'_, str> {
    if decl.kind != highlight::DeclKind::Impl || !decl.name.strip_prefix("impl").is_some_and(|rest| rest.starts_with([' ', '<'])) { return (&*decl.name).into(); }
    let ty = crate::reference::impl_type(&decl.name);
    ty.rsplit("::").next().unwrap_or_default().to_owned().into()
}

/// Whether a supertype written `written` can be the type whose namespace path is `qualified`: an unqualified name
/// can be every type of that name (its last segment already matched); `Admin::Base` matches a path ending in
/// `Admin::Base`; `::Base` only a top-level `Base`. Which of several such types it is, the namespaces of the type
/// writing it decide ([`DeclIndex::lexical`]).
fn written_matches(written: &str, qualified: &str) -> bool {
    match written.strip_prefix("::") {
        Some(root) => qualified == root,
        None => !written.contains("::") || qualified == written || qualified.strip_suffix(written).is_some_and(|rest| rest.ends_with("::")),
    }
}

/// The relation keys `items` adds under `path`: the supertype names its declarations name, and its type names.
fn relation_keys(items: &[Indexed]) -> (std::collections::BTreeSet<&str>, std::collections::BTreeSet<&str>) {
    let subs = items.iter().flat_map(|i| i.decl.supers().iter().map(|s| s.last())).collect();
    let types = items.iter().filter(|i| type_like(i.decl.kind)).map(|i| &*i.decl.name).collect();
    (subs, types)
}

impl DeclIndex {
    pub fn new(limit: usize) -> Self {
        Self {
            files: HashMap::new(),
            queue: VecDeque::new(),
            queued: Default::default(),
            known: Default::default(),
            failed: HashMap::new(),
            bytes: 0,
            limit,
            limited: false,
            running: false,
            subs: HashMap::new(),
            types: HashMap::new(),
        }
    }

    /// Whether `path` is in a language the index understands.
    pub fn wants(path: &str) -> bool {
        highlight::detect(Path::new(path), "").is_some_and(|l| l != highlight::Language::Markdown && highlight::has_declarations(l))
    }

    /// Queue files the inventory found (those with declarations); `first` jumps the queue (a visible document).
    pub fn enqueue(&mut self, paths: impl IntoIterator<Item = Arc<str>>, first: bool) {
        for p in paths {
            if !Self::wants(&p) {
                continue;
            }
            let new = self.known.insert(p.clone());
            if first {
                if !self.queued.insert(p.clone()) {
                    self.queue.retain(|q| *q != p);
                }
                self.queue.push_front(p);
            } else if new && !self.has(&p) && self.queued.insert(p.clone()) {
                self.queue.push_back(p);
            }
        }
    }

    /// Whether `path` has been indexed (or found unindexable).
    pub fn has(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.failed.contains_key(path)
    }

    pub(crate) fn fingerprint(&self, path: &str) -> Option<[u8; 32]> {
        self.files.get(path).and_then(|record| record.3)
    }

    /// None while a fresh read is pending; unknown or unavailable contents require notification.
    pub(crate) fn changed_since(&self, path: &str, fingerprint: [u8; 32]) -> Option<bool> {
        (self.has(path) || self.limited || !self.known.contains(path))
            .then(|| self.fingerprint(path) != Some(fingerprint))
    }

    /// Only current, successfully indexed files can authorize suppressing an overflow notification.
    pub(crate) fn fingerprints(&self) -> HashMap<Arc<str>, [u8; 32]> {
        self.files.iter().filter_map(|(path, record)| record.3.map(|hash| (path.clone(), hash))).collect()
    }

    /// Forget `path`'s records (it changed or went) and index it again if it was a candidate and still exists.
    pub fn invalidate(&mut self, path: &Arc<str>, exists: bool) {
        if let Some((_, items, _, _, _, _)) = self.files.remove(path) {
            self.bytes -= file_bytes(path, &items);
            let (subs, types) = relation_keys(&items);
            for (map, keys) in [(&mut self.subs, subs), (&mut self.types, types)] {
                for key in keys {
                    if let Some(files) = map.get_mut(key) {
                        files.retain(|f| f != path);
                        if files.is_empty() { map.remove(key); }
                    }
                }
            }
            self.limited = self.limited && self.bytes >= self.limit;
        }
        self.failed.remove(path);
        if exists && self.known.remove(path) {
            self.enqueue([path.clone()], false);
        } else {
            self.known.remove(path);
            if self.queued.remove(path) {
                self.queue.retain(|q| q != path);
            }
        }
    }

    /// Rebuild affected descendants, including queued/in-flight files. The rescan removes vanished paths.
    pub(crate) fn invalidate_changed(&mut self, root: &Path, change: &crate::watch::Change) {
        let affected: Vec<_> = self.known.iter().filter(|p| change.touches(&root.join(p.as_ref()))).cloned().collect();
        for path in affected {
            self.invalidate(&path, true);
        }
    }

    /// Check completed reads made before a watch was registered; in-flight/failed reads must try again.
    pub(crate) fn registration_checks(&mut self, root: &Path, folders: &std::collections::BTreeSet<std::path::PathBuf>) -> Vec<(std::path::PathBuf, Stamp)> {
        let mut checks = Vec::new();
        let mut retry = Vec::new();
        for rel in &self.known {
            let path = root.join(rel.as_ref());
            if !path.ancestors().any(|p| folders.contains(p)) { continue; }
            match self.files.get(rel).and_then(|(stamp, _, _, _, _, _)| *stamp) {
                Some(stamp) => checks.push((path, stamp)),
                None if !self.queued.contains(rel) => retry.push(rel.clone()),
                None => {}
            }
        }
        for rel in retry { self.invalidate(&rel, true); }
        checks
    }

    /// Keep only candidates still in the inventory `now` (after a rescan), and queue the new ones.
    pub fn retain(&mut self, now: &std::collections::HashSet<Arc<str>>) {
        // A removed directory can discard thousands of queued files; compact the queue once.
        self.queue.retain(|p| now.contains(p));
        self.queued.retain(|p| now.contains(p));
        let gone: Vec<Arc<str>> = self.known.iter().filter(|p| !now.contains(*p)).cloned().collect();
        for p in &gone {
            self.invalidate(p, false);
        }
        self.enqueue(now.iter().cloned(), false);
    }

    /// The next files to index, unless indexing is paused at its budget or already running.
    pub fn next_chunk(&mut self) -> Vec<Arc<str>> {
        if self.running || self.limited {
            return Vec::new();
        }
        let n = self.queue.len().min(INDEX_CHUNK);
        let chunk: Vec<_> = self.queue.drain(..n).collect();
        for p in &chunk {
            self.queued.remove(p);
        }
        self.running = !chunk.is_empty();
        chunk
    }

    pub fn add(&mut self, path: Arc<str>, result: FileIndex) {
        if !self.known.contains(&path) || self.queued.contains(&path) {
            return; // removed, or changed and queued again, while it was being indexed
        }
        self.invalidate(&path, false); // replaced records (re-indexing a visible file) are no longer counted
        self.known.insert(path.clone());
        match result {
            FileIndex::Done { stamp, items, syntax_errors, fingerprint, decoded_digest } => {
                let bytes = file_bytes(&path, &items);
                if self.limited || self.bytes + bytes > self.limit {
                    // Over budget: stop here, keep what fits, and say the index is limited.
                    self.limited = true;
                    self.queued.insert(path.clone());
                    self.queue.push_front(path);
                    return;
                }
                self.bytes += bytes;
                let (subs, types) = relation_keys(&items);
                for (map, keys) in [(&mut self.subs, subs), (&mut self.types, types)] {
                    for key in keys { map.entry(key.into()).or_default().push(path.clone()); }
                }
                self.files.insert(path, (stamp, items, syntax_errors, fingerprint, decoded_digest, None));
            }
            FileIndex::TooLarge => _ = self.failed.insert(path, true),
            FileIndex::Unreadable => _ = self.failed.insert(path, false),
        }
    }

    pub fn coverage(&self) -> Coverage {
        Coverage {
            candidates: self.known.len(),
            indexed: self.files.len(),
            too_large: self.failed.values().filter(|t| **t).count(),
            unreadable: self.failed.values().filter(|t| !**t).count(),
            syntax_errors: self.files.values().filter(|f| f.2).count(),
            limited: self.limited,
            pending: self.queue.len() + usize::from(self.running),
        }
    }

    /// Bytes held by the records, by their accounting.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn scoped(&self, path: &str, snapshot: &crate::text::TextSnapshot) -> Option<(Arc<[Indexed]>, bool)> {
        let record = self.files.get(path)?;
        record.5.as_ref().filter(|source| source.matches(snapshot))?;
        Some((record.1.clone(), record.2))
    }

    pub(crate) fn add_scoped(&mut self, path: Arc<str>, result: FileIndex, source: crate::session::SemanticSource) {
        let expected = match &result { FileIndex::Done { items, decoded_digest, .. } => Some((items.clone(), *decoded_digest)), _ => None };
        self.add(path.clone(), result);
        if let (Some(record), Some((items, digest))) = (self.files.get_mut(&path), expected)
            && Arc::ptr_eq(&record.1, &items) && record.4 == digest { record.5 = Some(source); }
    }

    /// Whether `path` has a record (read, or read from an unsaved draft).
    pub(crate) fn holds(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// The types, Rust impls and methods named on `line` of `path`.
    pub(crate) fn named_on(&self, path: &str, line: u32) -> Vec<Indexed> {
        self.files.get(path).map_or_else(Vec::new, |r| r.1.iter()
            .filter(|i| i.line == line && (type_like(i.decl.kind) || method_like(i.decl.kind) || i.decl.kind == highlight::DeclKind::Impl)).cloned().collect())
    }

    pub(crate) fn source(&self, path: &str) -> Option<crate::search::DiskSource> {
        let record = self.files.get(path)?;
        Some(crate::search::DiskSource { stamp: record.0?, digest: record.4 })
    }

    /// The declarations naming the type (or Rust impl) `target` in `path` as a direct supertype (`class X < Target`,
    /// `include Target`, `impl Target for X`): all of them (a hierarchy level shows its own limit).
    pub fn subtypes(&self, path: &str, target: &Indexed) -> Vec<Found> {
        let name = relation_name(&target.decl);
        let qualified = self.qualified(path, target);
        // every namespace path a type of this name has: what a subtype's own namespaces are looked through for
        let known = self.paths_named(&name);
        self.related(&self.subs, &name, usize::MAX, |p, d| d.decl.supers().iter().any(|s| s.last() == name && written_matches(&s.name, &qualified)
            && self.lexical(p, d, s, &known).is_none_or(|named| named == qualified)))
    }

    /// The type, module or Rust impl declared in `path` starting, or with its name, on `line`, named `name` (or ending
    /// in it). Ruby LSP's items start at the `class` keyword.
    pub fn type_at(&self, path: &str, line: u32, name: &str) -> Option<Indexed> {
        let last = name.rsplit("::").next().unwrap_or(name);
        self.files.get(path)?.1.iter().find(|i| (i.line == line || i.decl.first_line == line) && (type_like(i.decl.kind) || i.decl.kind == highlight::DeclKind::Impl)
            && (&*i.decl.name == last || relation_name(&i.decl) == last)).cloned()
    }

    /// The innermost type, module, Rust impl or method in `path` whose lines hold `line`.
    pub fn enclosing(&self, path: &str, line: u32) -> Option<Indexed> {
        self.files.get(path)?.1.iter().rfind(|i| (type_like(i.decl.kind) || method_like(i.decl.kind) || i.decl.kind == highlight::DeclKind::Impl)
            && i.decl.first_line <= line && line <= i.decl.last_line).cloned()
    }

    /// The innermost function or method (or JS component) in `path` whose lines hold `line` (0-based).
    pub fn function_at(&self, path: &str, line: u32) -> Option<Indexed> {
        self.files.get(path)?.1.iter().filter(|i| (method_like(i.decl.kind) || i.decl.kind == highlight::DeclKind::Component)
            && i.decl.first_line <= line && line <= i.decl.last_line).min_by_key(|i| i.decl.last_line - i.decl.first_line).cloned()
    }

    /// The innermost class, module, object, interface or Rust impl in `path` whose lines hold `line` (0-based), else
    /// the owner of the method there (a Rust struct owns the methods of its impls), with the lines (0-based) it and the
    /// methods it owns cover.
    pub fn class_at(&self, path: &str, line: u32) -> Option<(Indexed, (u32, u32))> {
        let items = &self.files.get(path)?.1;
        let class = |i: &Indexed| type_like(i.decl.kind) || i.decl.kind == highlight::DeclKind::Impl;
        let holds = |i: &Indexed| i.decl.first_line <= line && line <= i.decl.last_line;
        let span = |(_, i): &(usize, &Indexed)| i.decl.last_line - i.decl.first_line;
        let (at, found) = items.iter().enumerate().filter(|(_, i)| class(i) && holds(i)).min_by_key(span).or_else(|| {
            let (_, method) = items.iter().enumerate().filter(|(_, i)| method_like(i.decl.kind) && holds(i)).min_by_key(span)?;
            let owner = method.decl.parent? as usize;
            items.get(owner).filter(|o| class(o)).map(|o| (owner, o))
        })?;
        let owned = items.iter().filter(|i| i.decl.parent == Some(at as u32));
        let lines = owned.fold((found.decl.first_line, found.decl.last_line), |(a, b), i| (a.min(i.decl.first_line), b.max(i.decl.last_line)));
        Some((found.clone(), lines))
    }

    /// The type and module declarations named `name` (a reopened class gives one per file that opens it).
    pub fn types_named(&self, name: &str) -> Vec<Found> {
        self.related(&self.types, name, RELATION_LIMIT, |_, d| type_like(d.decl.kind) && &*d.decl.name == name)
    }

    fn related(&self, map: &HashMap<Box<str>, Vec<Arc<str>>>, name: &str, limit: usize, keep: impl Fn(&Arc<str>, &Indexed) -> bool) -> Vec<Found> {
        let mut found: Vec<Found> = map.get(name).into_iter().flatten()
            .filter_map(|path| Some((path, self.files.get(path)?)))
            .flat_map(|(path, record)| record.1.iter().filter(|i| keep(path, i)).map(move |i| (path.clone(), i.clone())))
            .collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.decl.range.start.cmp(&b.1.decl.range.start)));
        found.truncate(limit);
        found
    }

    /// The direct supertypes of the type (or Rust impl) `item` in `path`, in the order it names them.
    pub fn supertypes(&self, path: &str, item: &Indexed) -> Vec<Found> {
        let mut found: Vec<Found> = item.decl.supers().iter().flat_map(|s| self.resolve(path, item, s)).collect();
        found.truncate(RELATION_LIMIT);
        found
    }

    /// The declarations the supertype `s` written by `item` (in `path`) names (a reopened class gives one per file
    /// that opens it). Among types of that name in several namespaces, the one `item`'s own namespaces lead to (see
    /// [`Self::lexical`]); when none of them holds such a type, every type the written name can be.
    fn resolve(&self, path: &str, item: &Indexed, s: &highlight::Super) -> Vec<Found> {
        let mut found: Vec<(Found, String)> = self.types.get(s.last()).into_iter().flatten()
            .filter_map(|p| Some((p, self.files.get(p)?)))
            .flat_map(|(p, record)| record.1.iter().filter(|d| type_like(d.decl.kind) && &*d.decl.name == s.last()).map(move |d| (p, d)))
            .filter_map(|(p, d)| { let qualified = self.qualified(p, d); written_matches(&s.name, &qualified).then(|| ((p.clone(), d.clone()), qualified)) })
            .collect();
        let known: Vec<&str> = found.iter().map(|(_, q)| q.as_str()).collect();
        if let Some(named) = self.lexical(path, item, s, &known) { found.retain(|(_, q)| *q == named); }
        let mut found: Vec<Found> = found.into_iter().map(|(f, _)| f).collect();
        found.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.decl.range.start.cmp(&b.1.decl.range.start)));
        found.truncate(RELATION_LIMIT);
        found
    }

    /// The namespace paths of the types and modules named `name` (by last segment), each once.
    fn paths_named(&self, name: &str) -> Vec<String> {
        let mut paths: Vec<String> = self.types.get(name).into_iter().flatten()
            .filter_map(|p| Some((p, self.files.get(p)?)))
            .flat_map(|(p, record)| record.1.iter().filter(|d| type_like(d.decl.kind) && &*d.decl.name == name).map(move |d| self.qualified(p, d)))
            .collect();
        paths.sort();
        paths.dedup();
        paths
    }

    /// Which of the `known` namespace paths the supertype `s`, written by `item` in `path`, names: the first one found
    /// looking through `item`'s namespaces from the innermost out, as Ruby looks a constant up (inside `module Admin`,
    /// `Base` is `Admin::Base` when there is one, else the top-level `Base`). A mixin is looked up from inside the type
    /// that includes it, a superclass from the namespace around it; the namespace written before the type's own name
    /// (`class Admin::Dog < Base`) is tried last, since Ruby does not open it. `None`: no namespace of `item` holds
    /// such a type (it is inherited, imported, or `::`-rooted and already exact), so the name alone decides.
    fn lexical<S: AsRef<str>>(&self, path: &str, item: &Indexed, s: &highlight::Super, known: &[S]) -> Option<String> {
        if s.name.starts_with("::") { return None; }
        let segments = |d: &Declaration, own: bool| -> Vec<String> {
            let scope = d.scope().trim_start_matches("::");
            let mut parts: Vec<String> = scope.split("::").filter(|p| !p.is_empty()).map(str::to_owned).collect();
            if own { parts.push(relation_name(d).into_owned()); }
            parts
        };
        // the types and modules around `item`, outermost first
        let mut around: Vec<Vec<String>> = Vec::new();
        if let Some(record) = self.files.get(path) {
            let mut parent = item.decl.parent;
            while let Some(owner) = parent.and_then(|p| record.1.get(p as usize)) {
                if type_like(owner.decl.kind) { around.push(segments(&owner.decl, true)); }
                parent = owner.decl.parent;
            }
        }
        around.reverse();
        let opened: Vec<String> = around.into_iter().flatten().collect();
        let named = |namespace: &[String]| -> Option<String> {
            let candidate = if namespace.is_empty() { s.name.to_string() } else { format!("{}::{}", namespace.join("::"), s.name) };
            known.iter().any(|k| k.as_ref() == candidate).then_some(candidate)
        };
        let written = segments(&item.decl, false);
        let inside: Vec<String> = opened.iter().cloned().chain(written.iter().cloned()).chain([relation_name(&item.decl).into_owned()]).collect();
        s.interface.then(|| named(&inside)).flatten()
            .or_else(|| (0..=opened.len()).rev().find_map(|n| named(opened.get(..n).unwrap_or_default())))
            .or_else(|| (opened.len() + 1..inside.len()).rev().find_map(|n| named(inside.get(..n).unwrap_or_default())))
    }

    /// A type's namespace path in `path`, its own name last (`Admin::Dog`), from the types and modules enclosing it and
    /// the namespace written before each name.
    fn qualified(&self, path: &str, item: &Indexed) -> String {
        let part = |d: &Declaration| -> String {
            let scope = d.scope().trim_start_matches("::");
            let name = relation_name(d);
            if scope.is_empty() { name.into_owned() } else { format!("{scope}::{name}") }
        };
        let mut parts = vec![part(&item.decl)];
        if let Some(record) = self.files.get(path) {
            let mut parent = item.decl.parent;
            while let Some(owner) = parent.and_then(|p| record.1.get(p as usize)) {
                if type_like(owner.decl.kind) { parts.push(part(&owner.decl)); }
                parent = owner.decl.parent;
            }
        }
        parts.reverse();
        parts.join("::")
    }

    /// The methods (or functions) named as `like` directly inside the declaration at `owner` in `path`'s records; in
    /// Ruby, only class methods for a class method (`def self.x`) and only instance methods for an instance method.
    fn methods_in(&self, path: &Arc<str>, owner: &Indexed, like: &Indexed) -> Vec<Found> {
        let Some(record) = self.files.get(path) else { return Vec::new() };
        let Some(at) = record.1.iter().position(|i| i.decl.range == owner.decl.range && i.decl.name_range == owner.decl.name_range) else { return Vec::new() };
        let ruby = is_ruby(path);
        record.1.iter().filter(|i| i.decl.parent == Some(at as u32) && method_like(i.decl.kind) && i.decl.name == like.decl.name
            && (!ruby || singleton(i) == singleton(like)))
            .map(|i| (path.clone(), i.clone())).collect()
    }

    /// The declaration holding `method` in `path`, if it is a type, module or impl.
    pub(crate) fn owner(&self, path: &Arc<str>, method: &Indexed) -> Option<Indexed> {
        let owner = self.files.get(path)?.1.get(method.decl.parent? as usize)?;
        (type_like(owner.decl.kind) || owner.decl.kind == highlight::DeclKind::Impl).then(|| owner.clone())
    }

    /// The methods `method` (in `path`) overrides: the same name in the nearest supertypes that define it, the
    /// superclass chain and modules level by level (Ruby: the one method its `super` calls).
    pub fn super_methods(&self, path: &Arc<str>, method: &Indexed) -> Vec<Found> {
        let Some(owner) = self.owner(path, method) else { return Vec::new() };
        if is_ruby(path) {
            let mut seen = std::collections::HashSet::new();
            return self.ruby_super_method(path, &owner, method, &mut seen).unwrap_or_default();
        }
        let mut level = self.supertypes(path, &owner);
        let mut seen = std::collections::HashSet::new();
        while !level.is_empty() {
            level.retain(|(p, i)| seen.insert((p.clone(), i.decl.range.start)));
            let found: Vec<Found> = level.iter().flat_map(|(p, t)| self.methods_in(p, t, method)).take(RELATION_LIMIT).collect();
            if !found.is_empty() { return found; }
            level = level.iter().flat_map(|(p, t)| self.supertypes(p, t)).take(RELATION_LIMIT).collect();
        }
        Vec::new()
    }

    /// The method Ruby's `super` calls from `owner`'s method `name`: the ancestors in Ruby's order, the included
    /// modules last included first (each followed by the modules it includes), then the superclass and its own
    /// ancestors; the first ancestor defining `method`'s name wins. A class method (`def self.x`) looks only up the
    /// superclass chain: included modules give instance methods. Shortcut: a module the superclass chain also includes
    /// is visited where the subclass includes it (Ruby skips that include); `prepend`, `extend` and `class << self` are
    /// not recorded.
    fn ruby_super_method(&self, path: &str, owner: &Indexed, method: &Indexed, seen: &mut std::collections::HashSet<(Arc<str>, u32)>) -> Option<Vec<Found>> {
        let supers = owner.decl.supers();
        let modules = supers.iter().filter(|s| s.interface && !singleton(method)).rev();
        for s in modules.chain(supers.iter().filter(|s| !s.interface)) {
            let group: Vec<Found> = self.resolve(path, owner, s).into_iter().filter(|(p, i)| seen.len() < RELATION_LIMIT && seen.insert((p.clone(), i.decl.range.start))).collect();
            let found: Vec<Found> = group.iter().flat_map(|(p, t)| self.methods_in(p, t, method)).collect();
            if !found.is_empty() { return Some(found); }
            if let Some(found) = group.iter().find_map(|(p, t)| self.ruby_super_method(p, t, method, seen)) { return Some(found); }
        }
        None
    }

    /// Every type below `target` (in `path`), nearest first: what a ↓ marker lists, as [`Self::overriding_methods`]
    /// looks at every level. The type hierarchy unfolds [`Self::subtypes`] one level at a time instead.
    pub fn descendants(&self, path: &Arc<str>, target: &Indexed) -> Vec<Found> {
        self.relatives(path, target, false).into_iter().map(|(f, _)| f).collect()
    }

    /// The methods overriding `method` (in `path`): the same name in every subtype below its owner.
    pub fn overriding_methods(&self, path: &Arc<str>, method: &Indexed) -> Vec<Found> {
        let Some(owner) = self.owner(path, method) else { return Vec::new() };
        let mut level = self.subtypes(path, &owner);
        let (mut seen, mut found) = (std::collections::HashSet::new(), Vec::new());
        while !level.is_empty() && found.len() < RELATION_LIMIT {
            level.retain(|(p, i)| seen.insert((p.clone(), i.decl.range.start)));
            found.extend(level.iter().flat_map(|(p, t)| self.methods_in(p, t, method)));
            level = level.iter().flat_map(|(p, t)| self.subtypes(p, t)).take(RELATION_LIMIT).collect();
        }
        found.truncate(RELATION_LIMIT);
        found
    }

    /// The hierarchy markers of `path`'s declarations, by line: ↑ on a type with an indexed supertype and on a method
    /// whose super Go to Super finds, ↓ on a type with subtypes and on a method overridden below (as
    /// [`Self::super_methods`] and [`Self::overriding_methods`] answer, each type's relatives read once).
    pub fn hierarchy(&self, path: &str) -> Vec<Mark> {
        use std::collections::HashSet;
        let Some((path, record)) = self.files.get_key_value(path) else { return Vec::new() };
        let ruby = is_ruby(path);
        let key = |m: &Indexed| (m.decl.name.clone(), ruby && singleton(m));
        // per owner: the (name, class method) of the methods above it and below it
        type Names = HashSet<(Box<str>, bool)>;
        let mut owners: HashMap<u32, (Names, Names)> = HashMap::new();
        let mut marks: Vec<Mark> = Vec::new();
        for item in record.1.iter() {
            let kind = item.decl.kind;
            let (up, down) = if type_like(kind) || kind == highlight::DeclKind::Impl {
                (!self.supertypes(path, item).is_empty(), type_like(kind) && !self.subtypes(path, item).is_empty())
            } else if let Some(at) = item.decl.parent.filter(|_| method_like(kind))
                && let Some(owner) = self.owner(path, item) {
                let (above, below) = owners.entry(at).or_insert_with(|| {
                    // Ruby: instance methods from every ancestor, class methods from the superclass chain only
                    let above = self.relatives(path, &owner, true).into_iter()
                        .flat_map(|((p, t), chain)| self.members(&p, &t).into_iter().map(key).filter(move |k| !k.1 || chain).collect::<Vec<_>>()).collect();
                    let below = self.relatives(path, &owner, false).into_iter()
                        .flat_map(|((p, t), _)| self.members(&p, &t).into_iter().map(key).collect::<Vec<_>>()).collect();
                    (above, below)
                });
                (above.contains(&key(item)), below.contains(&key(item)))
            } else { continue };
            if up || down { marks.push(Mark { line: item.line, up, down }); }
        }
        marks.sort_by_key(|m| m.line);
        marks.dedup_by(|b, a| a.line == b.line && { a.up |= b.up; a.down |= b.down; true });
        marks
    }

    /// `owner`'s ancestors (`up`) or descendants, at most [`RELATION_LIMIT`], each with whether it is on the superclass
    /// chain (no included module on the way).
    fn relatives(&self, path: &Arc<str>, owner: &Indexed, up: bool) -> Vec<(Found, bool)> {
        let mut seen = std::collections::HashSet::from([(path.clone(), owner.decl.range.start)]);
        let (mut found, mut level) = (Vec::new(), vec![((path.clone(), owner.clone()), true)]);
        while !level.is_empty() && found.len() < RELATION_LIMIT {
            let mut next = Vec::new();
            for ((p, t), chain) in &level {
                let near: Vec<(Found, bool)> = if up {
                    t.decl.supers().iter().flat_map(|s| self.resolve(p, t, s).into_iter().map(move |f| (f, *chain && !s.interface))).collect()
                } else {
                    self.subtypes(p, t).into_iter().map(|f| (f, true)).collect()
                };
                next.extend(near.into_iter().filter(|(f, _)| seen.insert((f.0.clone(), f.1.decl.range.start))));
            }
            found.extend(next.iter().cloned());
            level = next;
        }
        found.truncate(RELATION_LIMIT);
        found
    }

    /// The methods directly inside the declaration `owner` in `path`'s records.
    fn members(&self, path: &Arc<str>, owner: &Indexed) -> Vec<&Indexed> {
        let Some(record) = self.files.get(path) else { return Vec::new() };
        let Some(at) = record.1.iter().position(|i| i.decl.range == owner.decl.range && i.decl.name_range == owner.decl.name_range) else { return Vec::new() };
        record.1.iter().filter(|i| i.decl.parent == Some(at as u32) && method_like(i.decl.kind)).collect()
    }

    /// The records as they are now, shared, for a ranking job.
    pub fn snapshot(&self) -> Vec<(Arc<str>, Arc<[Indexed]>)> {
        self.files.iter().map(|(p, (_, items, _, _, _, _))| (p.clone(), items.clone())).collect()
    }
}

fn is_ruby(path: &str) -> bool {
    highlight::detect(Path::new(path), "") == Some(highlight::Language::Ruby)
}

/// Whether a Ruby method is a class method (`def self.x`, `def Name.x`): its name does not follow `def ` directly.
fn singleton(method: &Indexed) -> bool {
    method.decl.name_range.start.saturating_sub(method.decl.range.start) > 4
}

fn file_bytes(path: &str, items: &[Indexed]) -> usize {
    items.iter().map(Indexed::bytes).sum::<usize>() + path.len() + FILE_OVERHEAD
}

/// Index one file off the UI thread: read, decode, extract declarations, keep only records. A cancelled job's
/// `Unreadable` is never counted: cancellation only follows a new root, whose index discards this one's results.
pub fn index_file(root: &Path, rel: &str, current: impl Fn() -> bool + Send + Clone + 'static) -> FileIndex {
    index_file_cached(root, rel, current, None)
}

/// The cache is locked for its lookup and for its insert only, never across a read or a parse: two workers index
/// one chunk's files at once.
pub(crate) fn index_file_cached(root: &Path, rel: &str, current: impl Fn() -> bool + Send + Clone + 'static, cache: Option<&std::sync::Mutex<crate::index_cache::Cache>>) -> FileIndex {
    if !current() { return FileIndex::Unreadable; }
    let path = root.join(rel);
    let Ok(meta) = std::fs::metadata(&path) else { return FileIndex::Unreadable };
    if meta.len() as usize > crate::document::LARGE_BYTES {
        return FileIndex::TooLarge;
    }
    let stamp = Some(Stamp::from(&meta));
    let Ok(bytes) = std::fs::read(&path) else { return FileIndex::Unreadable };
    if !current() || Stamp::of(&path) != stamp { return FileIndex::Unreadable; }
    let doc = crate::document::Document::decode(path, 0, &bytes);
    let decoded_digest = crate::search::decoded_digest(doc.text().as_bytes());
    let fingerprint = cache.and_then(|_| doc.language()).map(|language| {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new(); hash.update(format!("{language:?}\0")); hash.update(&bytes);
        hash.finalize()
    });
    let key = fingerprint.as_ref().map(|hash| crate::index_cache::hex(hash));
    let fingerprint = fingerprint.map(Into::into);
    drop(bytes);
    if doc.is_large() {
        return FileIndex::TooLarge;
    }
    let saved = key.as_ref().and_then(|key| cache?.lock().unwrap_or_else(|e| e.into_inner()).get(key));
    if let Some((items, syntax_errors)) = saved
        && items.iter().all(|i| {
            let d = &i.decl;
            d.range.start <= d.range.end && d.name_range.start <= d.name_range.end
                && d.range.end as usize <= doc.text().len() && d.name_range.end as usize <= doc.text().len()
                && doc.text().is_char_boundary(d.name_range.start as usize) && doc.text().is_char_boundary(d.name_range.end as usize)
                && (i.line as usize) < doc.line_count() && doc.line_range(i.line as usize).start == i.line_start as usize
                && doc.line_of(d.name_range.start as usize) == i.line as usize
        }) {
        return FileIndex::Done { stamp, items, syntax_errors, fingerprint, decoded_digest };
    }
    let Some((items, syntax_errors)) = declaration_records(&doc, current.clone()) else { return FileIndex::Unreadable };
    if current() && let (Some(cache), Some(key)) = (cache, key) { cache.lock().unwrap_or_else(|e| e.into_inner()).insert(key, items.clone(), syntax_errors); }
    FileIndex::Done { stamp, items, syntax_errors, fingerprint, decoded_digest }
}

/// Current-buffer declarations reuse the admitted Document and never persist a draft in the disk cache.
pub(crate) fn index_document(doc: &crate::document::Document, stamp: Option<Stamp>, current: impl Fn() -> bool + Send + Clone + 'static) -> FileIndex {
    if doc.is_large() { return FileIndex::TooLarge; }
    let decoded_digest = crate::search::decoded_digest(doc.text().as_bytes());
    let Some((items, syntax_errors)) = declaration_records(doc, current.clone()) else { return FileIndex::Unreadable };
    let fingerprint = stamp.filter(|_| !doc.source_meta().had_bom() && !doc.source_meta().is_lossy() && doc.source_meta().original_encoding() == "UTF-8")
        .and_then(|_| doc.language()).map(|language| {
            use sha2::{Digest, Sha256};
            let mut hash = Sha256::new(); hash.update(format!("{language:?}\0")); hash.update(doc.text().as_bytes()); hash.finalize().into()
        });
    FileIndex::Done { stamp, items, syntax_errors, fingerprint, decoded_digest }
}

fn declaration_records(doc: &crate::document::Document, current: impl Fn() -> bool + Send + Clone + 'static) -> Option<(Arc<[Indexed]>, bool)> {
    let lang = doc.language()?;
    let found = highlight::declarations_with_supers_while(lang, doc.text().clone(), current)?;
    // Markdown sections are scopes for sticky lines and breadcrumbs, not names to search for. A trait's `impl` block
    // stays, for the trait it implements and the methods it holds, named by its type's last segment and never ranked
    // ([`rank`]); an inherent `impl` relates nothing. Parents are renumbered past the dropped ones.
    let keep = |d: &Declaration| match d.kind {
        highlight::DeclKind::Heading => false,
        highlight::DeclKind::Impl => !d.supers().is_empty(),
        _ => true,
    };
    let kept: Vec<Option<u32>> = found.items.iter().scan(0u32, |n, d| Some(keep(d).then(|| { *n += 1; *n - 1 }))).collect();
    let items: Arc<[Indexed]> = found
        .items
        .into_iter()
        .filter(keep)
        .map(|mut d| {
            d.parent = d.parent.and_then(|p| kept.get(p as usize).copied().flatten());
            if d.kind == highlight::DeclKind::Impl { d.name = relation_name(&d).into_owned().into(); }
            let line = doc.line_of(d.name_range.start as usize);
            let start = doc.line_range(line).start;
            Indexed::new(d, line as u32, start as u32)
        })
        .collect();
    Some((items, found.syntax_errors))
}

/// The best [`DECL_LIMIT`] declarations for `query` (Lenz's fuzzy ranking over names), with how many matched.
/// `None` once `current` says it was superseded.
pub fn rank(files: &[(Arc<str>, Arc<[Indexed]>)], query: &str, current: impl Fn() -> bool) -> Option<Ranked> {
    let q = query.to_lowercase();
    let mut hits: Vec<(i64, &Arc<str>, &Indexed)> = Vec::new();
    let mut matched = 0;
    for (i, (path, items)) in files.iter().enumerate() {
        if i % 256 == 0 && !current() {
            return None;
        }
        for item in items.iter().filter(|i| ranked(i)) {
            if let Some(s) = lenz_content::fuzzy::score_lowered(&q, &item.lower, item.decl.name.len()) {
                matched += 1;
                hits.push((s, path, item));
                if hits.len() >= DECL_LIMIT * 8 {
                    keep_best(&mut hits);
                }
            }
        }
    }
    keep_best(&mut hits);
    Some((hits.into_iter().map(|(_, p, i)| (p.clone(), i.clone())).collect(), matched))
}

/// Merge already-ranked chunks without retaining every draft declaration.
pub(crate) fn merge_ranked(previous: Ranked, next: Ranked, query: &str) -> Ranked {
    let matched = previous.1 + next.1;
    let mut items = previous.0;
    items.extend(next.0);
    let lower = query.to_lowercase();
    let mut scored: Vec<_> = items.iter().filter(|(_, item)| ranked(item)).filter_map(|(path, item)|
        lenz_content::fuzzy::score_lowered(&lower, &item.lower, item.decl.name.len()).map(|score| (score, path, item))).collect();
    keep_best(&mut scored);
    (scored.into_iter().map(|(_, path, item)| (path.clone(), item.clone())).collect(), matched)
}

/// Whether a record is a name to search for: `impl` headers are kept for their relations only.
fn ranked(item: &Indexed) -> bool {
    item.decl.kind != highlight::DeclKind::Impl
}

fn keep_best(hits: &mut Vec<(i64, &Arc<str>, &Indexed)>) {
    // Best score first; ties by path and position, so results are stable across runs.
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)).then(a.2.decl.name_range.start.cmp(&b.2.decl.name_range.start)));
    hits.truncate(DECL_LIMIT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_content_checks_wait_for_current_reads_and_fall_back_at_limits() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("a.rb");
        std::fs::write(&file, "class Alpha; end\n").unwrap();
        let time = std::fs::metadata(&file).unwrap().modified().unwrap();
        let mut cache = crate::index_cache::Cache::new(d.path(), d.path()); cache.load();
        let cache = std::sync::Mutex::new(cache);
        let read = |cache: &std::sync::Mutex<crate::index_cache::Cache>| index_file_cached(d.path(), "a.rb", || true, Some(cache));
        let mut ix = DeclIndex::new(INDEX_BYTES);
        let path: Arc<str> = "a.rb".into();
        ix.enqueue([path.clone()], false); ix.next_chunk(); ix.add(path.clone(), read(&cache)); ix.running = false;
        let old = ix.fingerprint(&path).unwrap();
        assert_eq!(ix.changed_since(&path, old), Some(false));
        ix.invalidate(&path, true); ix.next_chunk();
        let stale = read(&cache);
        std::fs::write(&file, "class Omega; end\n").unwrap();
        std::fs::File::options().write(true).open(&file).unwrap().set_modified(time).unwrap();
        ix.invalidate(&path, true); ix.add(path.clone(), stale); ix.running = false;
        assert_eq!(ix.changed_since(&path, old), None, "a requeued read cannot settle recovery");
        ix.next_chunk(); ix.add(path.clone(), read(&cache)); ix.running = false;
        assert_eq!(ix.changed_since(&path, old), Some(true), "same size and mtime do not establish equality");
        ix.invalidate(&path, true); ix.next_chunk(); ix.add(path.clone(), FileIndex::Unreadable); ix.running = false;
        assert_eq!(ix.changed_since(&path, old), Some(true));
        let mut limited = DeclIndex::new(0); limited.enqueue([path.clone()], false); limited.next_chunk();
        limited.add(path.clone(), read(&cache)); limited.running = false;
        assert_eq!(limited.changed_since(&path, old), Some(true), "a byte-budget stop must not wait forever");
        ix.invalidate(&path, true); ix.next_chunk(); ix.add(path.clone(), index_file(d.path(), "a.rb", || true)); ix.running = false;
        assert!(ix.fingerprints().is_empty(), "reuse off has no suppression baseline");
        assert_eq!(ix.changed_since(&path, old), Some(true));
    }

    /// An index of `files` (path, text) written under `dir`.
    fn indexed(dir: &Path, files: &[(&str, &str)]) -> DeclIndex {
        let mut ix = DeclIndex::new(INDEX_BYTES);
        for (path, text) in files {
            if let Some(parent) = dir.join(path).parent() { std::fs::create_dir_all(parent).unwrap(); }
            std::fs::write(dir.join(path), text).unwrap();
            ix.enqueue([Arc::from(*path)], false);
        }
        while !ix.next_chunk().is_empty() {}
        for (path, _) in files { ix.add(Arc::from(*path), index_file(dir, path, || true)); }
        ix.running = false;
        ix
    }

    fn names(found: &[Found]) -> Vec<String> {
        found.iter().map(|(p, i)| format!("{p}:{}", i.decl.name)).collect()
    }

    #[test]
    fn relations_answer_subtypes_supers_and_overrides_and_follow_changes() {
        let d = tempfile::tempdir().unwrap();
        let ruby = [
            ("animal.rb", "class Animal\n  def speak\n    \"...\"\n  end\nend\n"),
            ("dog.rb", "module Loud\n  def shout; end\nend\n\nclass Dog < Animal\n  include Loud\n\n  def speak\n    super + \"woof\"\n  end\nend\n"),
            ("puppy.rb", "class Puppy < Dog\n  def speak\n    \"yip\"\n  end\nend\n"),
            // namespaces: `Admin::Dog` is not the top-level `Dog`
            ("admin.rb", "module Admin\n  class Dog < ::Animal\n  end\nend\nclass Admin::Cat < Admin::Dog\nend\nclass Stray < ::Dog\nend\n"),
        ];
        let mut ix = indexed(d.path(), &ruby);
        let find = |ix: &DeclIndex, path: &str, name: &str, line: u32| -> (Arc<str>, Indexed) {
            let record = ix.files.get(path).unwrap();
            (Arc::from(path), record.1.iter().find(|i| &*i.decl.name == name && i.line == line).unwrap_or_else(|| panic!("{path}:{name}:{line} in {:?}", record.1.iter().map(|i| (&*i.decl.name, i.line)).collect::<Vec<_>>())).clone())
        };
        let subs = |ix: &DeclIndex, path: &str, name: &str, line: u32| { let (p, t) = find(ix, path, name, line); names(&ix.subtypes(&p, &t)) };
        assert_eq!(subs(&ix, "animal.rb", "Animal", 0), ["admin.rb:Dog", "dog.rb:Dog"]);
        assert_eq!(subs(&ix, "dog.rb", "Dog", 4), ["admin.rb:Stray", "puppy.rb:Puppy"], "a top-level `Dog` is the top-level one; `::Dog` and `Admin::Dog` say so");
        assert_eq!(subs(&ix, "admin.rb", "Dog", 1), ["admin.rb:Cat"], "`class Puppy < Dog` outside `Admin` is not `Admin::Dog`'s");
        assert_eq!(subs(&ix, "dog.rb", "Loud", 0), ["dog.rb:Dog"], "a mixin's includers");
        let (_, dog) = find(&ix, "dog.rb", "Dog", 4);
        assert_eq!(names(&ix.supertypes("dog.rb", &dog)), ["animal.rb:Animal", "dog.rb:Loud"]);
        let (_, cat) = find(&ix, "admin.rb", "Cat", 4);
        assert_eq!(names(&ix.supertypes("admin.rb", &cat)), ["admin.rb:Dog"], "`Admin::Dog`, not the top-level `Dog`");
        let (_, puppy) = find(&ix, "puppy.rb", "Puppy", 0);
        assert_eq!(names(&ix.supertypes("puppy.rb", &puppy)), ["dog.rb:Dog"], "outside `Admin`, `Dog` is the top-level one");
        let (path, animal_speak) = find(&ix, "animal.rb", "speak", 1);
        assert_eq!(names(&ix.overriding_methods(&path, &animal_speak)), ["dog.rb:speak", "puppy.rb:speak"], "every subtype below");
        let (path, puppy_speak) = find(&ix, "puppy.rb", "speak", 1);
        assert_eq!(names(&ix.super_methods(&path, &puppy_speak)), ["dog.rb:speak"], "the nearest");
        let (path, shout) = find(&ix, "dog.rb", "shout", 1);
        assert!(ix.super_methods(&path, &shout).is_empty() && ix.overriding_methods(&path, &shout).is_empty());
        // a rewrite drops and adds relations with the file's records
        std::fs::write(d.path().join("puppy.rb"), "class Puppy < Animal\nend\n").unwrap();
        let puppy: Arc<str> = "puppy.rb".into();
        ix.invalidate(&puppy, true); ix.next_chunk(); ix.add(puppy.clone(), index_file(d.path(), "puppy.rb", || true)); ix.running = false;
        assert_eq!(subs(&ix, "animal.rb", "Animal", 0), ["admin.rb:Dog", "dog.rb:Dog", "puppy.rb:Puppy"]);
        assert_eq!(subs(&ix, "dog.rb", "Dog", 4), ["admin.rb:Stray"]);
        ix.invalidate(&puppy, false);
        assert_eq!(subs(&ix, "animal.rb", "Animal", 0), ["admin.rb:Dog", "dog.rb:Dog"], "a removed file's relations go");
        assert!(!ix.subs.values().flatten().any(|p| *p == puppy) && !ix.types.values().flatten().any(|p| *p == puppy));

        // Rust: a trait's implementations and their methods, through impl blocks whose parents survive the index
        let rust = [("lib.rs", "pub trait Show {\n    fn show(&self);\n}\n\npub struct S;\n\nimpl Show for S {\n    fn show(&self) {}\n}\n\nimpl S {\n    fn new() -> Self { S }\n}\n")];
        let ix = indexed(d.path(), &rust);
        assert_eq!(subs(&ix, "lib.rs", "Show", 0), ["lib.rs:S"], "the trait impl, named by its type; the inherent one is not kept");
        assert_eq!(ix.files["lib.rs"].1.iter().filter(|i| i.decl.kind == highlight::DeclKind::Impl).count(), 1);
        let (path, trait_show) = find(&ix, "lib.rs", "show", 1);
        let (_, impl_show) = find(&ix, "lib.rs", "show", 7);
        assert_eq!(ix.overriding_methods(&path, &trait_show).iter().map(|f| f.1.line).collect::<Vec<_>>(), [7]);
        assert_eq!(ix.super_methods(&path, &impl_show).iter().map(|f| f.1.line).collect::<Vec<_>>(), [1]);
        let marks: Vec<(u32, bool, bool)> = ix.hierarchy("lib.rs").iter().map(|m| (m.line, m.up, m.down)).collect();
        assert_eq!(marks, [(0, false, true), (1, false, true), (6, true, false), (7, true, false)], "the trait and its signature ↓, the impl and its method ↑");
        assert!(rank(&ix.snapshot(), "impl", || true).unwrap().0.is_empty(), "impl headers are not names to search for");
        assert_eq!(rank(&ix.snapshot(), "show", || true).unwrap().1, 3, "the trait's signature, its implementation and the trait");
    }

    #[test]
    fn a_supertype_is_looked_up_through_the_namespaces_of_the_type_naming_it() {
        let d = tempfile::tempdir().unwrap();
        let ruby = [
            ("base.rb", "class BaseTest\n  def setup; end\nend\nmodule Helpers\n  def help; end\nend\n"),
            ("admin/base.rb", "module Admin\n  class BaseTest\n    def setup; end\n  end\n  module Helpers\n    def help; end\n  end\nend\n"),
            ("api/base.rb", "module Api\n  class BaseTest\n    def setup; end\n  end\n  module V1\n    class Other; end\n  end\nend\n"),
            ("admin/users.rb", "module Admin\n  class UsersTest < BaseTest\n    include Helpers\n    def setup; super; end\n    def help; super; end\n  end\nend\n"),
            ("api/users.rb", "module Api\n  module V1\n    class UsersTest < BaseTest\n      def setup; super; end\n    end\n  end\nend\n"),
            ("users.rb", "class UsersTest < BaseTest\n  include Helpers\n  def setup; super; end\nend\n"),
            // written compactly, Ruby opens no `Admin`: the top-level one, unless only `Admin` has such a type
            ("admin/compact.rb", "class Admin::CompactTest < BaseTest\nend\nclass Admin::LoneTest < Lone\nend\nmodule Admin\n  class Lone; end\nend\n"),
            // no namespace of the type holds one: every type of that name, as before
            ("billing.rb", "module Billing\n  class InvoiceTest < Other\n  end\n  class Nested\n    module Mixin; end\n    include Mixin\n  end\nend\nmodule Mixin; end\n"),
        ];
        let ix = indexed(d.path(), &ruby);
        let item = |path: &str, name: &str| ix.files[path].1.iter().find(|i| &*i.decl.name == name).unwrap_or_else(|| panic!("{path}:{name}")).clone();
        let supers = |path: &str, name: &str| ix.supertypes(path, &item(path, name)).iter().map(|(p, i)| format!("{p}:{}", i.line)).collect::<Vec<_>>();
        assert_eq!(supers("admin/users.rb", "UsersTest"), ["admin/base.rb:1", "admin/base.rb:4"], "inside `Admin`: `Admin::BaseTest` and `Admin::Helpers`");
        assert_eq!(supers("api/users.rb", "UsersTest"), ["api/base.rb:1"], "`Api::V1` holds none: `Api::BaseTest`, the next namespace out");
        assert_eq!(supers("users.rb", "UsersTest"), ["base.rb:0", "base.rb:3"], "at the top level: the top-level ones");
        assert_eq!(supers("admin/compact.rb", "CompactTest"), ["base.rb:0"], "`class Admin::X < BaseTest` opens no `Admin`");
        assert_eq!(supers("admin/compact.rb", "LoneTest"), ["admin/compact.rb:5"], "but finds the only one there is, in the namespace it wrote");
        assert_eq!(supers("billing.rb", "InvoiceTest"), ["api/base.rb:5"], "`Other` is in none of its namespaces: found by name");
        assert_eq!(supers("billing.rb", "Nested"), ["billing.rb:4"], "a mixin is looked up from inside the type including it");
        // the same answers from the other side, for the methods, and for the markers
        let subs = |path: &str, line: u32| { let t = ix.files[path].1.iter().find(|i| i.line == line).unwrap().clone(); names(&ix.subtypes(path, &t)) };
        assert_eq!(subs("base.rb", 0), ["admin/compact.rb:CompactTest", "users.rb:UsersTest"]);
        assert_eq!(subs("admin/base.rb", 1), ["admin/users.rb:UsersTest"]);
        assert_eq!(subs("api/base.rb", 1), ["api/users.rb:UsersTest"]);
        assert_eq!(subs("admin/base.rb", 4), ["admin/users.rb:UsersTest"], "`Admin::Helpers`' includer");
        assert_eq!(subs("base.rb", 3), ["users.rb:UsersTest"]);
        let method = |path: &str, name: &str| { let p: Arc<str> = path.into(); ix.super_methods(&p, &item(path, name)).iter().map(|f| format!("{}:{}", f.0, f.1.line)).collect::<Vec<_>>() };
        assert_eq!(method("admin/users.rb", "setup"), ["admin/base.rb:2"]);
        assert_eq!(method("admin/users.rb", "help"), ["admin/base.rb:5"]);
        assert_eq!(method("api/users.rb", "setup"), ["api/base.rb:2"]);
        assert_eq!(method("users.rb", "setup"), ["base.rb:1"]);
        let base: Arc<str> = "admin/base.rb".into();
        let overriding = ix.overriding_methods(&base, &item("admin/base.rb", "setup"));
        assert_eq!(names(&overriding), ["admin/users.rb:setup"], "only the `Admin` test overrides `Admin::BaseTest#setup`");
    }

    #[test]
    fn a_ruby_method_supers_in_rubys_own_lookup_order() {
        let d = tempfile::tempdir().unwrap();
        let ruby = [
            ("animal.rb", "class Animal\n  include Tame\n  def speak; end\n  def eat; end\nend\n"),
            ("mods.rb", "module Tame\n  def eat; end\n  def sit; end\nend\nmodule Base\n  def sleep; end\nend\nmodule Loud\n  include Base\n  def speak; end\nend\nmodule Quiet\n  def speak; end\nend\n"),
            ("dog.rb", "class Dog < Animal\n  include Loud\n  include Quiet\n  def speak; super; end\n  def eat; super; end\n  def sleep; super; end\n  def sit; super; end\n  def self.speak; super; end\n  def self.find; super; end\nend\n"),
            ("pet.rb", "class Pet\n  def self.find; end\n  def find; end\nend\nclass Cat < Pet\n  def find; super; end\n  def self.find; super; end\nend\n"),
        ];
        let ix = indexed(d.path(), &ruby);
        let path: Arc<str> = "dog.rb".into();
        let supers = |name: &str| {
            let method = ix.files["dog.rb"].1.iter().find(|i| &*i.decl.name == name).unwrap().clone();
            ix.super_methods(&path, &method).iter().map(|f| (f.0.to_string(), f.1.line)).collect::<Vec<_>>()
        };
        let at = |path: &str, line: u32| vec![(path.to_string(), line)];
        assert_eq!(supers("speak"), at("mods.rb", 12), "`Quiet#speak`, included last: before `Loud#speak` and the superclass");
        assert_eq!(supers("sleep"), at("mods.rb", 5), "a module's own include comes before the superclass");
        assert_eq!(supers("eat"), at("animal.rb", 3), "the superclass before its own modules");
        assert_eq!(supers("sit"), at("mods.rb", 2), "then the superclass's modules");
        let method = |path: &str, line: u32| ix.files[path].1.iter().find(|i| i.line == line && method_like(i.decl.kind)).unwrap().clone();
        let of = |path: &str, line: u32| { let p: Arc<str> = path.into(); ix.super_methods(&p, &method(path, line)).iter().map(|f| (f.0.to_string(), f.1.line)).collect::<Vec<_>>() };
        assert_eq!(of("dog.rb", 7), [], "a class method: the modules' and the superclass's instance `speak` are not its super");
        assert_eq!(of("pet.rb", 5), at("pet.rb", 2), "an instance method's super is an instance method");
        assert_eq!(of("pet.rb", 6), at("pet.rb", 1), "a class method's super is a class method");
        let pet: Arc<str> = "pet.rb".into();
        assert_eq!(ix.overriding_methods(&pet, &method("pet.rb", 1)).iter().map(|f| f.1.line).collect::<Vec<_>>(), [6]);
        // what tells a class method: never a comment above a method, nor `private def`
        let notes = [("notes.rb", "class Notes\n  # says hi\n  def hi; end\n  private def hide; end\n  def self.make; end\n  def Notes.build; end\nend\n")];
        let nx = indexed(d.path(), &notes);
        let kinds: Vec<(String, bool)> = nx.files["notes.rb"].1.iter().filter(|i| method_like(i.decl.kind)).map(|i| (i.decl.name.to_string(), singleton(i))).collect();
        assert_eq!(kinds, [("hi".into(), false), ("hide".into(), false), ("make".into(), true), ("build".into(), true)]);
        let mark = |line, up, down| Mark { line, up, down };
        assert_eq!(ix.hierarchy("pet.rb"), [mark(0, false, true), mark(1, false, true), mark(2, false, true), mark(4, true, false), mark(5, true, false), mark(6, true, false)]);
        assert_eq!(ix.hierarchy("dog.rb"), [mark(0, true, false), mark(3, true, false), mark(4, true, false), mark(5, true, false), mark(6, true, false)],
            "every instance method has a super; the class methods `self.speak` and `self.find` have none");
        assert_eq!(ix.hierarchy("mods.rb")[..2], [mark(0, false, true), mark(1, false, true)], "a module is included; its `eat` is overridden in `Dog`");
        // every method's arrows agree with what clicking them finds
        for (path, record) in &ix.files {
            for m in record.1.iter().filter(|i| method_like(i.decl.kind)) {
                let at = ix.hierarchy(path).into_iter().find(|k| k.line == m.line).unwrap_or(mark(m.line, false, false));
                assert_eq!((at.up, at.down), (!ix.super_methods(path, m).is_empty(), !ix.overriding_methods(path, m).is_empty()), "{path}:{}", m.decl.name);
            }
        }
    }

    #[test]
    fn an_unchanged_inventory_does_not_queue_the_running_chunk_again() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.rb"), "class Alpha; end\n").unwrap();
        let mut ix = DeclIndex::new(INDEX_BYTES);
        let path: Arc<str> = "a.rb".into();
        ix.enqueue([path.clone()], false);
        assert_eq!(ix.next_chunk().len(), 1);
        ix.retain(&[path.clone()].into());
        assert_eq!(ix.coverage().pending, 1, "only the running job, no duplicate queued read");
        ix.add(path, index_file(d.path(), "a.rb", || true));
        ix.running = false;
        assert_eq!(ix.coverage().indexed, 1);
        assert!(ix.coverage().complete());
    }

    #[test]
    fn indexing_is_bounded_invalidated_and_honest_about_coverage() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.rs"), "fn alpha() {}\nstruct Beta;\n").unwrap();
        std::fs::write(d.path().join("b.py"), "def gamma(): pass\n").unwrap();
        std::fs::write(d.path().join("c.txt"), "not code\n").unwrap();
        std::fs::write(d.path().join("big.rs"), "fn x() {}\n".repeat(crate::document::LARGE_LINES + 1)).unwrap();
        let mut ix = DeclIndex::new(INDEX_BYTES);
        ix.enqueue(["a.rs", "b.py", "c.txt", "big.rs"].map(Arc::<str>::from), false);
        let chunk = ix.next_chunk();
        assert_eq!(chunk.len(), 3, "only files with declarations are queued");
        assert!(ix.next_chunk().is_empty(), "one chunk at a time");
        for p in chunk {
            let r = index_file(d.path(), &p, || true);
            ix.add(p, r);
        }
        ix.running = false;
        let c = ix.coverage();
        assert_eq!((c.candidates, c.indexed, c.too_large, c.pending, c.complete()), (3, 2, 1, 0, true));
        let (hits, matched) = rank(&ix.snapshot(), "bet", || true).unwrap();
        assert_eq!((matched, hits[0].1.decl.name.as_ref(), hits[0].1.line), (1, "Beta", 1));
        // A change: records go and the file waits to be indexed again.
        let before = ix.bytes();
        ix.invalidate(&Arc::from("a.rs"), true);
        assert!(ix.bytes() < before);
        assert_eq!(ix.coverage().pending, 1);
        assert!(rank(&ix.snapshot(), "alpha", || true).unwrap().0.is_empty());
        ix.invalidate(&Arc::from("b.py"), false);
        assert_eq!(ix.coverage().candidates, 2, "a deleted file leaves the index");
        // A large file that changes is counted once; one that goes leaves every count.
        ix.invalidate(&Arc::from("big.rs"), true);
        for p in ix.next_chunk() {
            let r = index_file(d.path(), &p, || true);
            ix.add(p, r);
        }
        ix.running = false;
        let c = ix.coverage();
        assert_eq!((c.candidates, c.indexed, c.too_large, c.pending), (2, 1, 1, 0));
        ix.retain(&[Arc::<str>::from("a.rs")].into_iter().collect());
        let c = ix.coverage();
        assert_eq!((c.candidates, c.indexed, c.too_large), (1, 1, 0));
        // A file outside the inventory is not indexed because it changed.
        ix.invalidate(&Arc::from("new.rs"), true);
        assert_eq!(ix.coverage().pending, 0);
    }

    #[test]
    fn the_budget_stops_indexing_and_says_so() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..4 {
            std::fs::write(d.path().join(format!("f{i}.rs")), (0..50).map(|j| format!("fn f{i}_{j}() {{}}\n")).collect::<String>()).unwrap();
        }
        let mut ix = DeclIndex::new(5_000);
        ix.enqueue((0..4).map(|i| Arc::<str>::from(format!("f{i}.rs"))), false);
        for p in ix.next_chunk() {
            let r = index_file(d.path(), &p, || true);
            ix.add(p, r);
        }
        ix.running = false;
        let c = ix.coverage();
        assert!(c.limited && !c.complete() && c.indexed < 4, "{c:?}");
        assert!(ix.bytes() <= 5_000);
        assert!(ix.next_chunk().is_empty(), "paused at the budget");
    }
}
