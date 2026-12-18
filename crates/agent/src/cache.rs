//! Results kept between questions, per project, outside the checkout: `$XDG_CACHE_HOME/lenz/agent-results/<project>/`,
//! one private JSON file per question and model.
//!
//! - **Keys:** a question is keyed by what was asked, not where. A Lineage uses the asked line's text, file,
//!   symbol and direction; a Sketch uses its unit and Case. A question about moved code therefore finds its
//!   result.
//! - **Freshness:** a hit is never silently reused. It comes with the freshness of each part, so stale parts are
//!   shown as stale.
//! - **Other models:** a result from another Agent or model is not reused unless the user chooses it
//!   ([`Cache::others`], [`Cache::get_from`]).
//! - **Overlap:** a Lineage question about a step of a cached Lineage gets the part of that graph leading to (or
//!   from) the step.
//! - **Bounds:** disk holds at most [`MAX_ENTRIES`] files and [`MAX_BYTES`] per project, evicting the oldest. Memory
//!   keeps the [`MEMORY`] most recently used.
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::result::{self, FORMAT, Snapshot, lineage, sketch};

pub const MAX_ENTRIES: usize = 200;
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
pub const MEMORY: usize = 16;
const PRIVATE: u32 = 0o600;

/// What was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Lineage(lineage::Question),
    Sketch { unit: result::Anchor, subject: String, value: String },
}

/// Who answered.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Model {
    pub agent: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cached {
    Lineage(lineage::Lineage),
    Sketch(sketch::Sketch),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stored {
    format: u32,
    key: String,
    model: Model,
    /// Nanoseconds since the epoch, for eviction.
    stored: u128,
    result: Cached,
}

/// A cached result with the freshness of its parts now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub result: Cached,
    pub model: Model,
    pub fresh: Freshness,
    /// Cut from a larger cached Lineage that the question overlaps.
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Freshness {
    Lineage(lineage::Freshness),
    Sketch(sketch::Freshness),
}

impl Freshness {
    /// Every part is current or only moved.
    pub fn all_current(&self) -> bool {
        let ok = |f: &result::Fresh| *f != result::Fresh::Stale;
        match self {
            Freshness::Lineage(f) => f.nodes.iter().chain(&f.edges).all(ok),
            Freshness::Sketch(f) => f.lines.iter().all(ok),
        }
    }
}

/// One project's cache.
pub struct Cache {
    dir: PathBuf,
    memory: VecDeque<Arc<Stored>>,
    max_entries: usize,
    max_bytes: u64,
}

/// `$XDG_CACHE_HOME/lenz/agent-results`; none without a home folder.
pub fn root() -> Option<PathBuf> {
    let base = lenz_content::dirs::xdg("XDG_CACHE_HOME").map(PathBuf::from).filter(|p| p.is_absolute())
        .or_else(|| lenz_content::dirs::home().map(PathBuf::from).filter(|p| p.is_absolute()).map(|h| h.join(".cache")))?;
    Some(base.join("lenz").join("agent-results"))
}

impl Cache {
    /// The cache of the project at `project` (a real path) under `root`. Nothing is read or written yet.
    pub fn open(root: &Path, project: &Path) -> Cache {
        let name = result::fnv(&project.to_string_lossy());
        Cache { dir: root.join(name), memory: VecDeque::new(), max_entries: MAX_ENTRIES, max_bytes: MAX_BYTES }
    }

    /// The same with other bounds, for tests.
    pub fn with_bounds(mut self, entries: usize, bytes: u64) -> Cache { self.max_entries = entries; self.max_bytes = bytes; self }

    /// Keeps `result` for `ask` from `model`, then evicts the oldest entries past the bounds.
    pub fn put(&mut self, ask: &Ask, model: &Model, result: Cached, snapshot: &dyn Snapshot) -> Result<(), String> {
        let key = key(ask, snapshot).ok_or("The asked code is no longer there")?;
        let stored = Arc::new(Stored { format: FORMAT, key: key.clone(), model: model.clone(), stored: now(), result });
        let json = serde_json::to_vec(&*stored).map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let file = self.dir.join(file_name(&key, model));
        lenz_content::write::put(&file, &lenz_content::write::Entry::File { bytes: json, mode: Some(PRIVATE) }).map_err(|e| e.to_string())?;
        self.remember(stored);
        self.evict();
        Ok(())
    }

    /// The result `model` gave for `ask`, with its freshness now.
    pub fn get(&mut self, ask: &Ask, model: &Model, snapshot: &dyn Snapshot) -> Option<Hit> {
        let key = key(ask, snapshot)?;
        let stored = self.load(&key, model)?;
        Some(hit(&stored, snapshot, false))
    }

    /// The result `model` gave, for a user who chose it among [`Cache::others`].
    pub fn get_from(&mut self, ask: &Ask, model: &Model, snapshot: &dyn Snapshot) -> Option<Hit> { self.get(ask, model, snapshot) }

    /// The other Agents and models that answered `ask`, to offer instead of asking again.
    pub fn others(&self, ask: &Ask, model: &Model, snapshot: &dyn Snapshot) -> Vec<Model> {
        let Some(key) = key(ask, snapshot) else { return vec![] };
        let mut found: Vec<Model> = self.entries().filter(|s| s.key == key && s.model != *model).map(|s| s.model.clone()).collect();
        found.sort_by(|a, b| (&a.agent, &a.model).cmp(&(&b.agent, &b.model)));
        found.dedup();
        found
    }

    /// For a Lineage question no result answers, the part of a cached Lineage from `model` in the same direction
    /// that has a node at the asked line and symbol: its ancestors (came from) or descendants (goes to).
    pub fn overlapping(&mut self, question: &lineage::Question, model: &Model, snapshot: &dyn Snapshot) -> Option<Hit> {
        let found = self.entries().filter(|s| s.model == *model).find_map(|s| match &s.result {
            Cached::Lineage(l) if l.direction == question.direction => cut(l, question).map(|cut| (cut, s.model.clone())),
            _ => None,
        })?;
        let stored = Stored { format: FORMAT, key: String::new(), model: found.1, stored: 0, result: Cached::Lineage(found.0) };
        Some(hit(&stored, snapshot, true))
    }

    /// Forgets every result of this project.
    pub fn clear(&mut self) -> Result<(), String> {
        self.memory.clear();
        match std::fs::remove_dir_all(&self.dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("The cached results cannot be removed: {e}")),
        }
    }

    fn load(&mut self, key: &str, model: &Model) -> Option<Arc<Stored>> {
        if let Some(i) = self.memory.iter().position(|s| s.key == key && s.model == *model) {
            let stored = self.memory.remove(i)?;
            self.memory.push_front(Arc::clone(&stored));
            return Some(stored);
        }
        let stored = Arc::new(read(&self.dir.join(file_name(key, model)))?);
        if stored.key != key || stored.model != *model { return None; }
        self.remember(Arc::clone(&stored));
        Some(stored)
    }

    fn remember(&mut self, stored: Arc<Stored>) {
        self.memory.retain(|s| !(s.key == stored.key && s.model == stored.model));
        self.memory.push_front(stored);
        self.memory.truncate(MEMORY);
    }

    /// Every readable entry on disk, oldest first.
    fn entries(&self) -> impl Iterator<Item = Stored> {
        let mut all: Vec<Stored> = self.files().into_iter().filter_map(|(path, _)| read(&path)).collect();
        all.sort_by_key(|s| s.stored);
        all.into_iter()
    }

    fn files(&self) -> Vec<(PathBuf, u64)> {
        let Ok(dir) = std::fs::read_dir(&self.dir) else { return vec![] };
        dir.filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| Some((e.path(), e.metadata().ok()?.len()))).collect()
    }

    /// Removes the oldest entries until the project is within both bounds.
    fn evict(&mut self) {
        let mut files: Vec<(PathBuf, u64, u128)> = self.files().into_iter()
            .map(|(path, len)| { let stored = read(&path).map_or(0, |s| s.stored); (path, len, stored) }).collect();
        files.sort_by_key(|f| f.2);
        let mut bytes: u64 = files.iter().map(|f| f.1).sum();
        let mut count = files.len();
        for (path, len, _) in files {
            if count <= self.max_entries && bytes <= self.max_bytes { break; }
            if std::fs::remove_file(&path).is_ok() { count -= 1; bytes = bytes.saturating_sub(len); }
        }
        let kept: BTreeSet<PathBuf> = self.files().into_iter().map(|(p, _)| p).collect();
        self.memory.retain(|s| kept.contains(&self.dir.join(file_name(&s.key, &s.model))));
    }
}

/// `ask`'s key: what was asked, by text rather than line number. None when the asked lines are gone.
fn key(ask: &Ask, snapshot: &dyn Snapshot) -> Option<String> {
    match ask {
        Ask::Lineage(q) => {
            let text = snapshot.text(&q.at.file)?;
            let lines: Vec<&str> = text.lines().collect();
            let asked = lines.get(q.at.start.checked_sub(1)? as usize..q.at.end as usize)?;
            let direction = match q.direction { lineage::Direction::CameFrom => "came_from", lineage::Direction::GoesTo => "goes_to" };
            Some(format!("lineage\u{0}{direction}\u{0}{}\u{0}{}\u{0}{}", q.at.file, q.at.symbol.as_deref().unwrap_or(""), asked.join("\n").trim()))
        }
        Ask::Sketch { unit, subject, value } => {
            // A unit without a name (a route's handler) is known by its text.
            let name = match &unit.symbol {
                Some(name) => name.clone(),
                None => {
                    let text = snapshot.text(&unit.file)?;
                    let lines: Vec<&str> = text.lines().collect();
                    format!("#{}", result::fnv(&lines.get(unit.start.checked_sub(1)? as usize..unit.end as usize)?.join("\n")))
                }
            };
            Some(format!("sketch\u{0}{}\u{0}{name}\u{0}{subject}\u{0}{value}", unit.file))
        }
    }
}

fn file_name(key: &str, model: &Model) -> String { format!("{}.json", result::fnv(&format!("{key}\u{0}{}\u{0}{}", model.agent, model.model))) }

/// A stored entry, none when it is unreadable or from another format (which is then simply ignored).
fn read(path: &Path) -> Option<Stored> {
    let stored: Stored = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let fits = match &stored.result {
        Cached::Lineage(l) => lineage::Lineage::load(&serde_json::to_string(l).ok()?).is_ok(),
        Cached::Sketch(s) => s.format == FORMAT,
    };
    (stored.format == FORMAT && fits).then_some(stored)
}

fn hit(stored: &Stored, snapshot: &dyn Snapshot, partial: bool) -> Hit {
    let fresh = match &stored.result {
        Cached::Lineage(l) => Freshness::Lineage(l.freshness(snapshot)),
        Cached::Sketch(s) => Freshness::Sketch(s.freshness(snapshot)),
    };
    Hit { result: stored.result.clone(), model: stored.model.clone(), fresh, partial }
}

/// The part of `lineage` that answers `question`: from its node at the asked line and symbol, the nodes leading to
/// it (came from) or following from it (goes to), renumbered.
fn cut(lineage: &lineage::Lineage, question: &lineage::Question) -> Option<lineage::Lineage> {
    let at = &question.at;
    let focus = lineage.nodes.iter().position(|n| {
        let a = &n.anchor.anchor;
        a.file == at.file && a.start <= at.end && at.start <= a.end && (at.symbol.is_none() || a.symbol == at.symbol)
    })?;
    let backward = question.direction == lineage::Direction::CameFrom;
    let mut keep = BTreeSet::from([focus]);
    let mut todo = vec![focus];
    while let Some(n) = todo.pop() {
        for e in &lineage.edges {
            let next = if backward && e.to == n { e.from } else if !backward && e.from == n { e.to } else { continue };
            if keep.insert(next) { todo.push(next); }
        }
    }
    let index = |old: usize| keep.iter().position(|&k| k == old);
    let nodes = keep.iter().filter_map(|&k| lineage.nodes.get(k).cloned()).collect();
    let edges = lineage.edges.iter().filter_map(|e| Some(lineage::Edge { from: index(e.from)?, to: index(e.to)?, ..e.clone() })).collect();
    let steps = lineage.steps.iter().filter_map(|&s| index(s)).collect();
    Some(lineage::Lineage { format: FORMAT, direction: question.direction, focus: index(focus)?, nodes, edges, steps })
}

fn now() -> u128 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::{Files, at};
    use crate::result::{Fresh, lineage::{Direction, NoEvidence, Question}};

    const CODE: &str = "def handler(params)\n  qty = Integer(params[:qty])\n  total = qty * 3\n  render(total)\nend\n";

    fn files() -> Files { Files::new(&[("app/h.rb", CODE)]) }

    fn question() -> Question { Question { direction: Direction::CameFrom, at: at("app/h.rb", 4, 4, Some("total")) } }

    fn lineage(files: &Files) -> lineage::Lineage {
        let json = serde_json::json!({"focus": "shown", "nodes": [
            {"id": "param", "kind": "source", "source": "request", "anchor": {"file": "app/h.rb", "start": 2, "end": 2, "symbol": "params"}, "label": "params[:qty]", "explanation": "From the request."},
            {"id": "qty", "kind": "transform", "anchor": {"file": "app/h.rb", "start": 2, "end": 2, "symbol": "qty"}, "label": "qty", "explanation": "Parsed."},
            {"id": "total", "kind": "transform", "anchor": {"file": "app/h.rb", "start": 3, "end": 3, "symbol": "total"}, "label": "total", "explanation": "Tripled."},
            {"id": "shown", "kind": "target", "anchor": {"file": "app/h.rb", "start": 4, "end": 4, "symbol": "total"}, "label": "total", "explanation": "Rendered."}
        ], "edges": [
            {"from": "param", "to": "qty", "kind": "assigned", "explanation": "a"},
            {"from": "qty", "to": "total", "kind": "assigned", "explanation": "b"},
            {"from": "total", "to": "shown", "kind": "passed", "explanation": "c"}
        ]});
        lineage::submit(&json.to_string(), &question(), files, &NoEvidence).unwrap()
    }

    fn model(name: &str) -> Model { Model { agent: "claude".into(), model: name.into() } }

    #[test]
    fn a_result_is_found_again_with_its_freshness_even_after_its_lines_move() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/work/shop"));
        let ask = Ask::Lineage(question());
        assert_eq!(cache.get(&ask, &model("opus"), &files), None);
        cache.put(&ask, &model("opus"), Cached::Lineage(lineage(&files)), &files).unwrap();
        let hit = cache.get(&ask, &model("opus"), &files).unwrap();
        assert!(hit.fresh.all_current() && !hit.partial);
        // a new process reads it from disk
        let mut again = Cache::open(dir.path(), Path::new("/work/shop"));
        assert_eq!(again.get(&ask, &model("opus"), &files).map(|h| h.result), Some(Cached::Lineage(lineage(&files))));
        // a line added above: the same question at its new line still hits, with moved parts
        files.edit("app/h.rb", "def handler", "# Shop.\ndef handler");
        let moved = Ask::Lineage(Question { direction: Direction::CameFrom, at: at("app/h.rb", 5, 5, Some("total")) });
        let hit = again.get(&moved, &model("opus"), &files).unwrap();
        let Freshness::Lineage(fresh) = &hit.fresh else { panic!("a Lineage") };
        assert_eq!(fresh.nodes[2], Fresh::Moved { start: 4, end: 4 });
        assert!(hit.fresh.all_current());
        assert_eq!(Cache::open(dir.path(), Path::new("/work/other")).get(&ask, &model("opus"), &files), None, "another project");
    }

    #[test]
    fn stale_parts_are_marked_not_reused_silently() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/p"));
        let ask = Ask::Lineage(question());
        cache.put(&ask, &model("opus"), Cached::Lineage(lineage(&files)), &files).unwrap();
        files.edit("app/h.rb", "qty * 3", "qty * 4");
        let hit = cache.get(&ask, &model("opus"), &files).unwrap();
        let Freshness::Lineage(fresh) = &hit.fresh else { panic!("a Lineage") };
        assert_eq!(fresh.nodes, [Fresh::Current, Fresh::Current, Fresh::Stale, Fresh::Current]);
        assert!(!hit.fresh.all_current());
    }

    #[test]
    fn another_model_is_offered_never_reused_unless_chosen() {
        let dir = tempfile::tempdir().unwrap();
        let files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/p"));
        let ask = Ask::Lineage(question());
        cache.put(&ask, &model("opus"), Cached::Lineage(lineage(&files)), &files).unwrap();
        assert_eq!(cache.get(&ask, &model("qwen"), &files), None);
        assert_eq!(cache.others(&ask, &model("qwen"), &files), [model("opus")]);
        assert!(cache.get_from(&ask, &model("opus"), &files).is_some());
        assert!(cache.others(&ask, &model("opus"), &files).is_empty());
    }

    #[test]
    fn a_question_about_a_step_of_a_cached_lineage_gets_that_part() {
        let dir = tempfile::tempdir().unwrap();
        let files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/p"));
        cache.put(&Ask::Lineage(question()), &model("opus"), Cached::Lineage(lineage(&files)), &files).unwrap();
        let about_total = Question { direction: Direction::CameFrom, at: at("app/h.rb", 3, 3, Some("total")) };
        assert_eq!(cache.get(&Ask::Lineage(about_total.clone()), &model("opus"), &files), None);
        let hit = cache.overlapping(&about_total, &model("opus"), &files).unwrap();
        let Cached::Lineage(part) = &hit.result else { panic!("a Lineage") };
        assert!(hit.partial);
        assert_eq!(part.nodes.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["param", "qty", "total"]);
        assert_eq!((part.focus, part.edges.len(), part.steps.as_slice()), (2, 2, [0, 1, 2].as_slice()));
        let goes = Question { direction: Direction::GoesTo, at: at("app/h.rb", 3, 3, Some("total")) };
        assert_eq!(cache.overlapping(&goes, &model("opus"), &files), None, "another direction is another question");
        assert_eq!(cache.overlapping(&about_total, &model("qwen"), &files), None);
    }

    /// Two functions without a name in one file (a route's handlers), asked for the same Case.
    #[test]
    fn a_sketch_of_one_nameless_function_is_not_shown_for_another() {
        let dir = tempfile::tempdir().unwrap();
        let files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/p"));
        let nameless = |start, end| Ask::Sketch { unit: at("app/h.rb", start, end, None), subject: "qty".into(), value: "1".into() };
        let sketch = sketch::submit(r#"{"case": {"subject": "qty", "value": "1"}, "lines": [{"text": "qty", "origins": [{"start": 2, "end": 2}]}]}"#,
            &at("app/h.rb", 1, 2, None), None, &files, false).unwrap();
        cache.put(&nameless(1, 2), &model("opus"), Cached::Sketch(sketch), &files).unwrap();
        assert!(cache.get(&nameless(1, 2), &model("opus"), &files).is_some());
        assert_eq!(cache.get(&nameless(3, 4), &model("opus"), &files), None);
    }

    #[test]
    fn the_cache_evicts_the_oldest_at_its_bounds_and_clears_per_project() {
        let dir = tempfile::tempdir().unwrap();
        let files = files();
        let mut cache = Cache::open(dir.path(), Path::new("/p")).with_bounds(3, u64::MAX);
        let sketch_ask = |value: &str| Ask::Sketch { unit: at("app/h.rb", 1, 5, Some("handler")), subject: "qty".into(), value: value.into() };
        let sketch = sketch::submit(r#"{"case": {"subject": "qty", "value": "1"}, "lines": [{"text": "render qty * 3", "origins": [{"start": 3, "end": 4}]}]}"#,
            &at("app/h.rb", 1, 5, Some("handler")), None, &files, false).unwrap();
        for value in ["1", "2", "3", "4"] {
            cache.put(&sketch_ask(value), &model("opus"), Cached::Sketch(sketch.clone()), &files).unwrap();
        }
        assert_eq!(cache.files().len(), 3);
        assert_eq!(cache.get(&sketch_ask("1"), &model("opus"), &files), None, "the oldest went");
        assert!(cache.get(&sketch_ask("4"), &model("opus"), &files).is_some());
        let size = cache.files()[0].1;
        let mut small = Cache::open(dir.path(), Path::new("/p")).with_bounds(100, size * 2);
        small.put(&sketch_ask("5"), &model("opus"), Cached::Sketch(sketch.clone()), &files).unwrap();
        assert_eq!(small.files().len(), 2, "the byte bound");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&small.files()[0].0).unwrap().permissions().mode() & 0o777, 0o600, "results quote code: private");
        }
        let other = Cache::open(dir.path(), Path::new("/q"));
        let mut other = other;
        other.put(&sketch_ask("1"), &model("opus"), Cached::Sketch(sketch), &files).unwrap();
        small.clear().unwrap();
        assert_eq!(small.get(&sketch_ask("5"), &model("opus"), &files), None);
        assert!(other.get(&sketch_ask("1"), &model("opus"), &files).is_some(), "another project's results stay");
        std::fs::write(other.dir.join("junk.json"), "{").unwrap();
        assert_eq!(other.entries().count(), 1, "an unreadable entry is ignored");
    }
}
