//! The columns of a project's models, read from their SQL as dbt would run it: what each is called, what it is made of, who
//! reads it, and which names no relation has. Columns are followed through common table expressions, joins, `select *` and
//! `ref()`. What only the warehouse or a macro knows leaves a relation `open`: a name that is missing there is not said to be wrong.
use std::{cell::RefCell, collections::{BTreeMap, HashMap, HashSet}, ops::{ControlFlow, Range}, path::{Path, PathBuf}, rc::Rc};

use sqlparser::{ast::{self, Expr, Ident, JoinConstraint, JoinOperator, ObjectName, Query, Select, SelectItem, SelectItemQualifiedWildcardKind as Whose, SetExpr, SetOperator, Statement, TableFactor, Visit, Visitor}, dialect, parser::Parser};

use super::{Column as Said, Mention, Of, Place, Project, Target, What, graph::{Graph, Id}, masked::{self, Mark, Stands}, yaml_file};

/// Longer texts are generated.
const MAX_BYTES: usize = 512 << 10;
/// The name that stands at the caret while its text is completed.
const CURSOR: &str = "zz_lenz_cursor";
const NAMED: usize = 8;

/// A column of a model, seed, snapshot or source, by its name in small letters.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Root { pub id: Id, pub column: String }

/// Where a column gets its name.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At { /** In the file being read. */ Here(Place), /** In another file: a source's YAML, say. */ Said(Target), /** Where that relation gets it. */ There(Root) }

#[derive(Clone, Debug)]
struct Col { name: String, at: At, /** The columns of other relations it is made of. */ roots: Rc<[Root]>, /** It is its one root and nothing done to it. */ same: bool }

#[derive(Clone, Debug, Default)]
struct Rel { cols: Vec<Col>, /** It may have more columns than these. */ open: bool }

impl Rel {
    fn unknown() -> Rc<Rel> { Rc::new(Rel { cols: Vec::new(), open: true }) }
    fn col(&self, name: &str) -> Option<&Col> { self.cols.iter().find(|c| c.name.eq_ignore_ascii_case(name)) }
}

/// A column named in a file.
#[derive(Clone, Debug)]
struct Use {
    range: Range<usize>,
    at: At,
    /// The columns of other relations it is made of.
    roots: Rc<[Root]>,
    /// The relation it names instead: a common table expression or an alias.
    rel: Option<Rc<Rel>>,
    /// One name for the columns of several relations (`using`).
    shared: bool,
    /// It gives the column of a query its name too.
    names: bool,
}
impl Use {
    fn of(range: Range<usize>, col: &Col) -> Use { Use { range, at: col.at.clone(), roots: col.roots.clone(), rel: None, shared: false, names: false } }
}

/// What one file's SQL has.
#[derive(Debug, Default)]
struct Sheet { path: PathBuf, rel: Rel, uses: Vec<Use>, wrong: Vec<(Range<usize>, String)>, starts: Vec<usize>, /** Its SQL could not be read. */ unread: bool, /** The columns that have their names only from what is selected. */ bare: Vec<Range<usize>> }

/// A name that no relation has, or a model that is not there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wrong { pub range: Range<usize>, pub message: String, /** dbt stops at it. */ pub fails: bool }

/// A place where a column is read, or gets its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mentioned { pub target: Target, pub shared: bool, /** Its query's column has this name only because it is written so. */ pub names: bool }

/// What can be written at a caret.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Offer { pub columns: Vec<(String, String, Option<String>)>, pub relations: Vec<String>, /** It is where a relation goes. */ pub from: bool }

pub(crate) struct Columns<'a> {
    project: &'a Project,
    graph: &'a Graph<'a>,
    text: &'a dyn Fn(&Path) -> Option<String>,
    current: &'a dyn Fn() -> bool,
    done: RefCell<HashMap<usize, Rc<Sheet>>>,
}

fn starts(text: &str) -> Vec<usize> { lenz_content::lines::line_starts(text) }
fn place(starts: &[usize], range: &Range<usize>) -> Place {
    let line = starts.partition_point(|&s| s <= range.start).saturating_sub(1);
    let base = starts.get(line).copied().unwrap_or(0);
    Place { line: line as u32, start: range.start.saturating_sub(base) as u32, end: range.end.saturating_sub(base) as u32 }
}

impl<'a> Columns<'a> {
    pub fn new(project: &'a Project, graph: &'a Graph<'a>, text: &'a dyn Fn(&Path) -> Option<String>, current: &'a dyn Fn() -> bool) -> Self {
        Self { project, graph, text, current, done: RefCell::default() }
    }

    /// Node `i`, and first all it needs: a chain of models may be longer than the stack is deep.
    fn sheet(&self, i: usize) -> Rc<Sheet> {
        let mut waiting = vec![i];
        let mut begun = HashSet::new();
        while let Some(&next) = waiting.last() {
            if !(self.current)() { return Rc::default(); }
            if self.done.borrow().contains_key(&next) { waiting.pop(); continue; }
            if begun.insert(next) {
                let first = waiting.len();
                waiting.extend(self.graph.needs(&Id::Node(next)).into_iter().filter_map(|id| match id { Id::Node(n) if !begun.contains(&n) => Some(n), _ => None }));
                if waiting.len() > first { continue; }
            }
            let sheet = Rc::new(self.read(next));
            self.done.borrow_mut().insert(next, sheet);
            waiting.pop();
        }
        self.done.borrow().get(&i).cloned().unwrap_or_default()
    }

    /// What YAML says of the columns of node `i`.
    fn said(&self, i: usize) -> Option<(&'a Path, &'a [Said])> {
        let node = self.project.nodes.get(i)?;
        self.project.property(&Of::Node(node.what), &node.name, Some(node.package)).map(|(_, path, p)| (path, p.columns.as_slice()))
    }

    fn read(&self, i: usize) -> Sheet {
        let Some(node) = self.project.nodes.get(i) else { return Sheet::default() };
        let told = || Rel { open: true, cols: self.said(i).map(|(path, columns)| said(path, columns)).unwrap_or_default() };
        let empty = || Sheet { path: node.path.clone(), rel: told(), ..Sheet::default() };
        if yaml_file(&node.path) {
            let below = self.graph.needs(&Id::Node(i)).into_iter().next();
            return Sheet { rel: Rel { open: true, cols: below.map(|id| self.rel_of(&id).cols.clone()).unwrap_or_default() }, ..empty() };
        }
        let extension = node.path.extension().and_then(|e| e.to_str()).unwrap_or_default();
        let Some(mut text) = (extension != "py").then(|| (self.text)(&node.path)).flatten().filter(|t| t.len() <= MAX_BYTES) else { return empty() };
        if node.what == What::Seed {
            let (cols, open) = header(&text);
            return Sheet { rel: Rel { cols, open }, ..empty() };
        }
        // Only its own block of a file with several snapshots.
        if node.what == What::Snapshot { text = only(&text, node.place); }
        let mut sheet = self.sql(&node.path, &text, None).0;
        if sheet.rel.cols.is_empty() { sheet.rel = told(); }
        if node.what == What::Snapshot { sheet.rel.open = true; }
        sheet
    }

    /// The relation that `id` is to those who read it.
    fn rel_of(&self, id: &Id) -> Rc<Rel> {
        let there = |rel: &Rel| Rc::new(Rel { open: rel.open, cols: rel.cols.iter().map(|c| { let root = Root { id: id.clone(), column: c.name.to_ascii_lowercase() }; Col { name: c.name.clone(), at: At::There(root.clone()), roots: [root].into(), same: true } }).collect() });
        match id {
            // Not there yet: the models need each other.
            Id::Node(i) => self.done.borrow().get(i).map_or_else(Rel::unknown, |s| there(&s.rel)),
            Id::Source { .. } => there(&self.source(id)),
            Id::Exposure { .. } => Rel::unknown(),
        }
    }

    fn source(&self, id: &Id) -> Rel {
        let Id::Source { source, table } = id else { return Rel::default() };
        let cols = self.project.property(&Of::Table { source: source.clone() }, table, None).map(|(_, path, p)| said(path, &p.columns)).unwrap_or_default();
        Rel { cols, open: true }
    }

    /// The SQL of the file at `path`, and what can be written at `cursor`, a caret in it.
    fn sql(&self, path: &Path, text: &str, cursor: Option<Range<usize>>) -> (Sheet, Option<Offer>) {
        let text = match &cursor { Some(word) => { let mut t = text.to_owned(); t.replace_range(word.clone(), CURSOR); t } None => text.to_owned() };
        let starts = starts(&text);
        let out = Sheet { path: path.to_owned(), rel: Rel { cols: Vec::new(), open: true }, starts, unread: true, ..Sheet::default() };
        // What is being typed lacks its end.
        let ends: &[&str] = if cursor.is_some() { &["", ")", "))", " then 1 end", " end", " then 1 end)", " = 1", ")))"] } else { &[""] };
        for end in ends {
            for mut way in masked::ways(&text) {
                if !(self.current)() { return (out, None); }
                let mut sql = way.text;
                if let Some(at) = cursor.as_ref().map(|word| word.start + CURSOR.len()) {
                    sql.insert_str(at, end);
                    for mark in way.marks.iter_mut().filter(|m| m.at.start >= at) { mark.at = mark.at.start + end.len()..mark.at.end + end.len(); }
                }
                let Some(query) = parse(&sql) else { continue };
                let mut reader = Reader { columns: self, path, starts: self::starts(&sql), sql: &sql, marks: &way.marks, ctes: Vec::new(), scopes: Vec::new(), uses: Vec::new(), wrong: Vec::new(), offer: None, params: HashSet::new(), bare: Vec::new() };
                let rel = reader.query(&query);
                let (mut uses, mut wrong, offer, bare) = (reader.uses, reader.wrong, reader.offer, reader.bare);
                uses.sort_by_key(|u| (u.range.start, u.range.end));
                wrong.sort_by_key(|(r, _)| r.start);
                wrong.dedup();
                return (Sheet { rel: (*rel).clone(), uses, wrong, unread: false, bare, ..out }, offer);
            }
        }
        (out, None)
    }

    /// Where `at`, met in `sheet`, is written.
    fn place(&self, at: &At, path: &Path) -> Option<Target> {
        let mut at = at.clone();
        let mut path = path.to_owned();
        // Through each relation that only passes it on.
        for _ in 0..1000 {
            let root = match at { At::Here(place) => return Some(Target { path, place }), At::Said(target) => return Some(target), At::There(root) => root };
            let (found, home) = match &root.id {
                Id::Node(i) => { let sheet = self.sheet(*i); (sheet.rel.col(&root.column).map(|c| c.at.clone()), sheet.path.clone()) }
                id => (self.source(id).col(&root.column).map(|c| c.at.clone()), PathBuf::new()),
            };
            (at, path) = (found?, home);
        }
        None
    }

    /// The file at `path` as itself: a model, or a test or analysis, which nobody reads.
    fn file(&self, path: &Path, line: u32) -> Option<(Option<usize>, Rc<Sheet>)> {
        if let Some(Id::Node(i)) = self.graph.at(path, line) { return Some((Some(i), self.sheet(i))); }
        // What its names need is read first.
        for id in self.project.facts_of(path)?.mentions.iter().filter_map(|(m, _)| self.graph.id(m, path)) { if let Id::Node(i) = id { self.sheet(i); } }
        Some((None, Rc::new(self.sql(path, &(self.text)(path)?, None).0)))
    }

    /// The column that `offset` in the file at `path` names, where it leads and where it is written: `None` when none is there.
    pub fn at(&self, path: &Path, offset: usize) -> Option<Found> {
        let text = (self.text)(path)?;
        let starts = starts(&text);
        let line = place(&starts, &(offset..offset)).line;
        if yaml_file(path) {
            let facts = self.project.facts_of(path)?;
            let on = |p: &Place| starts.get(p.line as usize).is_some_and(|s| s + p.start as usize <= offset && offset <= s + p.end as usize);
            let (property, column) = facts.properties.iter().find_map(|p| p.columns.iter().find(|c| on(&c.place)).map(|c| (p, c)))?;
            let id = self.owner(property, path)?;
            if let Id::Node(i) = id { self.sheet(i); }
            let root = Root { id, column: column.name.to_ascii_lowercase() };
            return Some(Found { name: column.name.clone(), leads: self.place(&At::There(root.clone()), path).into_iter().collect(), roots: vec![root.clone()], root: Some(root), written: Target { path: path.to_owned(), place: column.place }, passed: true, relation: None, gives: None });
        }
        let (node, sheet) = self.file(path, line)?;
        let gives = || sheet.rel.cols.iter().find(|c| matches!(&c.at, At::Here(p) if p.line == line && starts.get(p.line as usize).is_some_and(|s| s + p.start as usize <= offset && offset <= s + p.end as usize))).zip(node).map(|(c, i)| Root { id: Id::Node(i), column: c.name.to_ascii_lowercase() });
        let own = |target: &Target| node.and_then(|i| sheet.rel.cols.iter().find(|c| self.place(&c.at, path).as_ref() == Some(target)).map(|c| Root { id: Id::Node(i), column: c.name.to_ascii_lowercase() }));
        if let Some(found) = sheet.uses.iter().filter(|u| u.range.start <= offset && offset <= u.range.end).min_by_key(|u| u.range.len()) {
            let target = self.place(&found.at, path)?;
            let root = match &found.at { _ if found.rel.is_some() => None, At::There(root) => Some(root.clone()), _ => own(&target) };
            return Some(Found { name: bare(text.get(found.range.clone())?).to_owned(), leads: vec![target], root, written: Target { path: path.to_owned(), place: place(&starts, &found.range) }, passed: true,
                roots: found.roots.to_vec(), relation: found.rel.as_ref().map(|r| (r.cols.iter().map(|c| c.name.clone()).collect(), r.open)), gives: gives() });
        }
        // Where it gets its name, it leads to what it is made of.
        let col = sheet.rel.cols.iter().find(|c| matches!(&c.at, At::Here(p) if starts.get(p.line as usize).is_some_and(|s| s + p.start as usize <= offset && offset <= s + p.end as usize)))?;
        let At::Here(written) = col.at else { return None };
        let root = node.map(|i| Root { id: Id::Node(i), column: col.name.to_ascii_lowercase() });
        let mut leads: Vec<Target> = Vec::new();
        for target in col.roots.iter().filter_map(|r| self.place(&At::There(r.clone()), path)) { if !leads.contains(&target) { leads.push(target); } }
        Some(Found { gives: root.clone(), name: col.name.clone(), leads, root, written: Target { path: path.to_owned(), place: written }, passed: false, roots: col.roots.to_vec(), relation: None })
    }

    /// The node or source that a property of the file at `path` is of.
    fn owner(&self, property: &super::Property, path: &Path) -> Option<Id> {
        match &property.of {
            Of::Node(_) => self.graph.id(&Mention::Ref { package: None, name: property.name.clone(), version: None }, path),
            Of::Table { source } => Some(Id::Source { source: source.clone(), table: property.name.clone() }),
            Of::Macro => None,
        }
    }

    /// Everywhere what `found` names is read or named, where it is written included. `None`: superseded.
    pub fn usages(&self, found: &Found) -> Option<Vec<Mentioned>> {
        let defined = found.defined();
        let mut out = Vec::new();
        // Nobody else knows a name of one query alone.
        if found.root.is_none() && let Some((_, sheet)) = self.file(&defined.path, defined.place.line) {
            self.used(&sheet, defined, &mut out);
            return Some(sorted(out, defined));
        }
        let below = self.below(defined)?;
        let mut files: BTreeMap<PathBuf, Vec<Rc<Sheet>>> = BTreeMap::new();
        for i in 0..self.project.nodes.len() {
            if !(self.current)() { return None; }
            if !below.contains(&Id::Node(i)) { continue; }
            let sheet = self.sheet(i);
            files.entry(sheet.path.clone()).or_default().push(sheet);
        }
        for (package, path, facts) in &self.project.files {
            if !(self.current)() { return None; }
            if self.project.builtin(*package) { continue; }
            if yaml_file(path) {
                for (property, column) in facts.properties.iter().flat_map(|p| p.columns.iter().map(move |c| (p, c))) {
                    let Some(id) = self.owner(property, path).filter(|id| below.contains(id)) else { continue };
                    let target = Target { path: path.clone(), place: column.place };
                    if self.place(&At::There(Root { id, column: column.name.to_ascii_lowercase() }), path).as_ref() == Some(defined) || target == *defined { out.push(Mentioned { target, shared: false, names: false }); }
                }
            } else if !files.contains_key(path) && self.project.packages.get(*package).and_then(|p| p.part(path)).is_some_and(|p| p != super::Part::Macros) && path.extension().is_some_and(|e| e == "sql")
                && facts.mentions.iter().any(|(m, _)| self.graph.id(m, path).is_some_and(|id| below.contains(&id)))
                && let Some((_, sheet)) = self.file(path, 0) { files.entry(path.clone()).or_default().push(sheet); }
        }
        for sheets in files.values() {
            for sheet in sheets {
                if !(self.current)() { return None; }
                self.used(sheet, defined, &mut out);
            }
        }
        Some(sorted(out, defined))
    }

    /// What may read a column that is written at `defined`: what is written in its file, and all below that.
    fn below(&self, defined: &Target) -> Option<HashSet<Id>> {
        let own = self.project.nodes.iter().enumerate().filter(|(_, n)| n.path == defined.path).map(|(i, _)| Id::Node(i));
        let said = yaml_file(&defined.path).then(|| self.project.facts_of(&defined.path)).flatten().into_iter().flat_map(|f| &f.properties).filter_map(|p| self.owner(p, &defined.path));
        self.graph.below(own.chain(said), self.current)
    }

    fn used(&self, sheet: &Sheet, defined: &Target, out: &mut Vec<Mentioned>) {
        for u in sheet.uses.iter().filter(|u| self.place(&u.at, &sheet.path).as_ref() == Some(defined)) { out.push(Mentioned { target: Target { path: sheet.path.clone(), place: place(&sheet.starts, &u.range) }, shared: u.shared, names: u.names }); }
    }

    /// Whether the column that gets its name at `target` has it only from what is selected there.
    pub fn bare(&self, target: &Target) -> bool {
        self.file(&target.path, target.place.line).is_some_and(|(_, sheet)| sheet.bare.iter().any(|r| place(&sheet.starts, r) == target.place))
    }

    /// The files below `found` whose SQL could not be read and that write its name: what they do with it is not known.
    pub fn unread(&self, found: &Found) -> Vec<PathBuf> {
        let name = found.name.as_str();
        let below = self.below(found.defined()).unwrap_or_default();
        let mut out: Vec<PathBuf> = (0..self.project.nodes.len()).filter(|i| below.contains(&Id::Node(*i))).map(|i| self.sheet(i)).filter(|s| s.unread && s.path.extension().is_some_and(|e| e == "sql")).map(|s| s.path.clone())
            .filter(|path| (self.text)(path).is_some_and(|t| t.split(|c: char| !c.is_alphanumeric() && c != '_').any(|w| w.eq_ignore_ascii_case(name)))).collect();
        out.dedup();
        out
    }

    /// What is known of `found`, as Markdown.
    pub fn documentation(&self, found: &Found) -> String {
        let listed = |names: &[String]| names.iter().take(100).map(|n| format!("`{n}`")).collect::<Vec<_>>().join(", ");
        let label = |root: &Root| format!("`{}.{}`", self.graph.link(&root.id).name, root.column);
        if let Some((columns, open)) = &found.relation {
            let more = match (columns.is_empty(), open) { (true, true) => "Lenz cannot read its columns from the files.".to_owned(), (_, true) => format!("Columns: {}, and maybe others", listed(columns)), _ => format!("Columns: {}", listed(columns)) };
            return format!("**{}** · a name of this query\n\n{more}", found.name);
        }
        let mut out = match &found.root {
            Some(root) => { let link = self.graph.link(&root.id); format!("**{}** · column of {} `{}`", found.name, link.what, link.name) }
            None => format!("**{}** · column of this query", found.name),
        };
        let told = found.root.as_ref().or_else(|| found.roots.first().filter(|_| found.roots.len() == 1 && found.passed));
        let (kind, text) = told.map(|root| self.told(root)).unwrap_or_default();
        if let Some(kind) = kind { out += &format!(" · *{kind}*"); }
        if let Some(text) = text { out += &format!("\n\n{text}"); }
        let made = match &found.root { Some(root) => self.next(root, false).unwrap_or_default(), None => found.roots.clone() };
        if !made.is_empty() { out += &format!("\n\nMade of {}", made.iter().take(20).map(label).collect::<Vec<_>>().join(", ")); }
        out
    }

    /// What `root` is made of, or, `down`, what is made of it. `None`: superseded.
    pub fn next(&self, root: &Root, down: bool) -> Option<Vec<Root>> {
        if !down {
            let Id::Node(i) = root.id else { return Some(Vec::new()) };
            return Some(self.sheet(i).rel.col(&root.column).map(|c| c.roots.to_vec()).unwrap_or_default());
        }
        let mut out = Vec::new();
        for id in self.graph.used_by(&root.id, self.current)? {
            let Id::Node(i) = id else { continue };
            let sheet = self.sheet(i);
            out.extend(sheet.rel.cols.iter().filter(|c| c.roots.contains(root)).map(|c| Root { id: Id::Node(i), column: c.name.to_ascii_lowercase() }));
        }
        (self.current)().then_some(out)
    }

    /// Where `root` gets its name.
    pub fn written(&self, root: &Root) -> Option<Target> {
        if let Id::Node(i) = root.id { self.sheet(i); }
        self.place(&At::There(root.clone()), Path::new(""))
    }

    /// Whether `root` is still there.
    pub fn has(&self, root: &Root) -> bool { self.written(root).is_some() }

    /// What YAML says of `root`, or of the column that it only passes on: its type and its text.
    pub fn told(&self, root: &Root) -> (Option<String>, Option<String>) {
        let mut at = Some(root.clone());
        let (mut kind, mut text) = (None, None);
        for _ in 0..1000 {
            let Some(root) = at.take() else { break };
            let (column, package) = match &root.id {
                Id::Node(i) => (self.said(*i).and_then(|(_, all)| all.iter().find(|c| c.name.eq_ignore_ascii_case(&root.column))), self.project.nodes.get(*i).map_or(0, |n| n.package)),
                Id::Source { source, table } => match self.project.property(&Of::Table { source: source.clone() }, table, None) { Some((package, _, p)) => (p.columns.iter().find(|c| c.name.eq_ignore_ascii_case(&root.column)), package), None => (None, 0) },
                Id::Exposure { .. } => (None, 0),
            };
            kind = kind.or_else(|| column.and_then(|c| c.kind.clone()));
            text = text.or_else(|| column.and_then(|c| c.description.as_ref()).map(|d| self.project.told(d, package)));
            if kind.is_some() && text.is_some() { break; }
            if let Id::Node(i) = root.id && let Some(col) = self.sheet(i).rel.col(&root.column).filter(|c| c.same) { at = col.roots.first().cloned(); }
        }
        (kind, text)
    }

    /// The columns of `id`, and whether it may have more.
    pub fn of(&self, id: &Id) -> (Vec<String>, bool) {
        if let Id::Node(i) = id { self.sheet(*i); }
        let rel = self.rel_of(id);
        (rel.cols.iter().map(|c| c.name.clone()).collect(), rel.open)
    }

    /// What is wrong with the names of the file at `path`.
    pub fn wrong(&self, path: &Path) -> Vec<Wrong> {
        let Some(text) = (self.text)(path) else { return Vec::new() };
        let mut out = self.missing(path, &text);
        if yaml_file(path) {
            let starts = starts(&text);
            let facts = self.project.facts_of(path).filter(|_| self.whole());
            for property in facts.iter().flat_map(|f| &f.properties).filter(|p| matches!(p.of, Of::Node(_))) {
                let mut add = |at: Place, message: String| if let Some(base) = starts.get(at.line as usize) { out.push(Wrong { range: base + at.start as usize..base + at.end as usize, message, fails: false }); };
                let Some(id) = self.owner(property, path) else { add(property.place, format!("No model, seed or snapshot is named {}", property.name)); continue };
                // Each version may have others.
                if !property.versions.is_empty() || property.columns.is_empty() { continue; }
                let (columns, open) = self.of(&id);
                if open { continue; }
                for c in property.columns.iter().filter(|c| !columns.iter().any(|n| n.eq_ignore_ascii_case(&c.name))) { add(c.place, format!("{} has no column {}{}", property.name, c.name, it_has(columns.iter().map(String::as_str)))); }
            }
            out.sort_by_key(|w| w.range.start);
            return out;
        }
        if path.extension().is_none_or(|e| e != "sql") { return out; }
        let nodes: Vec<usize> = self.project.nodes.iter().enumerate().filter(|(_, n)| n.path == path).map(|(i, _)| i).collect();
        let sheets: Vec<Rc<Sheet>> = if nodes.is_empty() { self.file(path, 0).map(|(_, s)| s).into_iter().collect() } else { nodes.into_iter().map(|i| self.sheet(i)).collect() };
        out.extend(sheets.iter().flat_map(|s| &s.wrong).map(|(range, message)| Wrong { range: range.clone(), message: message.clone(), fails: false }));
        out.sort_by_key(|w| w.range.start);
        out
    }

    /// Whether every name of the project is known: packages that are not installed have others.
    fn whole(&self) -> bool {
        let waits = || self.project.packages.first().is_some_and(|p| ["packages.yml", "dependencies.yml"].iter().any(|f| p.root.join(f).is_file()) && self.project.packages.iter().skip(1).all(|p| p.builtin));
        !self.project.limited && !waits()
    }

    /// The models and sources that the file at `path` names and the project does not have, where that is sure.
    fn missing(&self, path: &Path, text: &str) -> Vec<Wrong> {
        let project = self.project;
        let Some(facts) = project.facts_of(path).filter(|_| self.whole()) else { return Vec::new() };
        let starts = starts(text);
        facts.mentions.iter().filter_map(|(mention, at)| {
            let message = match mention {
                Mention::Ref { package, name, .. } if package.as_ref().is_none_or(|p| project.packages.iter().any(|k| k.name == *p)) && self.graph.id(mention, path).is_none() => {
                    let known = project.nodes.iter().any(|n| n.name == *name);
                    if known { format!("This version of {name} is not there") } else { format!("No model, seed or snapshot is named {name}") }
                }
                Mention::Source { source, table } if project.definition(mention, path).is_none() => format!("No YAML of this project declares the source {source}.{table}"),
                _ => return None,
            };
            let base = starts.get(at.line as usize)?;
            Some(Wrong { range: base + at.start as usize..base + at.end as usize, message, fails: true })
        }).collect()
    }

    /// What can be written at `word`, the name that the caret of the file at `path` is in.
    pub fn offer(&self, path: &Path, word: Range<usize>) -> Option<Offer> {
        let text = (self.text)(path)?;
        for id in self.project.facts_of(path)?.mentions.iter().filter_map(|(m, _)| self.graph.id(m, path)) { if let Id::Node(i) = id { self.sheet(i); } }
        self.sql(path, &text, Some(word)).1
    }
}

/// A column in a file.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub name: String,
    /// Where it leads: a name to where it is written, and where it is written to what it is made of.
    pub leads: Vec<Target>,
    /// The column of a model or source that it is, unless it is one of this query alone.
    pub root: Option<Root>,
    /// Its own place.
    pub written: Target,
    /// It names a column written elsewhere.
    pub passed: bool,
    /// The columns of other relations it is made of.
    pub roots: Vec<Root>,
    /// It is a common table expression or an alias, with these columns, and maybe others.
    pub relation: Option<(Vec<String>, bool)>,
    /// The column of a model that gets its name here, whatever else is named here.
    pub gives: Option<Root>,
}
impl Found {
    /// Where what it names is written.
    pub fn defined(&self) -> &Target { if self.passed { self.leads.first().unwrap_or(&self.written) } else { &self.written } }
}

fn said(path: &Path, columns: &[Said]) -> Vec<Col> {
    columns.iter().map(|c| Col { name: c.name.clone(), at: At::Said(Target { path: path.to_owned(), place: c.place }), roots: [].into(), same: false }).collect()
}

/// The columns that a seed's first line names, and whether there may be others.
fn header(text: &str) -> (Vec<Col>, bool) {
    let line = text.split(['\n', '\r']).next().unwrap_or_default();
    let mut cols = Vec::new();
    let mut from = 0;
    let mut quoted = false;
    for (i, c) in line.char_indices().chain([(line.len(), ',')]) {
        if c == '"' { quoted = !quoted; }
        if c != ',' || (quoted && i < line.len()) { continue; }
        let field = line.get(from..i).unwrap_or_default();
        let lead = field.len() - field.trim_start().len();
        let name = field.trim();
        let bare = name.strip_prefix('"').and_then(|n| n.strip_suffix('"'));
        let start = from + lead + usize::from(bare.is_some());
        let name = bare.unwrap_or(name);
        if !name.is_empty() { cols.push(Col { name: name.to_owned(), at: At::Here(Place { line: 0, start: start as u32, end: (start + name.len()) as u32 }), roots: [].into(), same: false }); }
        from = i + 1;
    }
    // Another delimiter is the project's to say.
    let open = cols.len() == 1 && line.contains([';', '\t', '|']);
    (if open { Vec::new() } else { cols }, open)
}

/// `text` with all but the block that begins at `at` blank.
fn only(text: &str, at: Place) -> String {
    let starts = starts(text);
    let from = starts.get(at.line as usize).copied().unwrap_or(0);
    let tags = lenz_content::jinja::tags(text);
    let from = tags.iter().rev().find(|t| t.range.start <= from + at.start as usize).map_or(from, |t| t.range.start);
    let to = tags.iter().filter(|t| t.range.start > from).find(|t| text.get(t.code.clone()).is_some_and(|c| c.trim().starts_with("endsnapshot"))).map_or(text.len(), |t| t.range.end);
    let bytes = text.bytes().enumerate().map(|(i, b)| if (from..to).contains(&i) || matches!(b, b'\n' | b'\r') { b } else { b' ' }).collect();
    String::from_utf8(bytes).unwrap_or_default()
}

fn parse(sql: &str) -> Option<Box<Query>> {
    let dialects: [&dyn dialect::Dialect; 6] = [&dialect::DuckDbDialect {}, &dialect::RedshiftSqlDialect {}, &dialect::PostgreSqlDialect {}, &dialect::SnowflakeDialect {}, &dialect::BigQueryDialect {}, &dialect::GenericDialect {}];
    let parsed = dialects.into_iter().find_map(|d| Parser::parse_sql(d, sql).ok())?;
    parsed.into_iter().find_map(|s| match s { Statement::Query(q) => Some(q), _ => None })
}

struct Named { alias: String, /** Where it is called that, in this file. */ at: Option<At>, mention: Option<Mention>, rel: Rc<Rel> }
/// A common table expression.
#[derive(Clone)]
struct Common { name: String, at: At, rel: Rc<Rel> }
#[derive(Default)]
struct Scope { rels: Vec<Named>, /** The names that this query gives. */ given: Vec<Col> }

/// One file's query, read once from the inside out.
struct Reader<'r, 'a> {
    columns: &'r Columns<'a>, path: &'r Path, sql: &'r str, starts: Vec<usize>, marks: &'r [Mark],
    ctes: Vec<Common>, scopes: Vec<Scope>, uses: Vec<Use>, wrong: Vec<(Range<usize>, String)>, offer: Option<Offer>,
    /// The names that functions in the text take.
    params: HashSet<String>,
    bare: Vec<Range<usize>>,
}

type Name = (String, Range<usize>);
enum Marked<'m> { No, Whole(&'m Stands), Part }

/// The columns that an expression names, and its queries, which have names of their own.
#[derive(Default)]
struct Names { names: Vec<Vec<Ident>>, queries: Vec<Query>, params: Vec<String>, depth: usize }
impl Visitor for Names {
    type Break = ();
    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        if self.depth == 0 { self.queries.push(query.clone()); }
        self.depth += 1;
        ControlFlow::Continue(())
    }
    fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> { self.depth -= 1; ControlFlow::Continue(()) }
    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.depth > 0 { return ControlFlow::Continue(()); }
        match expr {
            Expr::Identifier(name) => self.names.push(vec![name.clone()]),
            Expr::CompoundIdentifier(names) => self.names.push(names.clone()),
            Expr::Lambda(lambda) => match &lambda.params { ast::OneOrManyWithParens::One(p) => self.params.push(p.name.value.to_ascii_lowercase()), ast::OneOrManyWithParens::Many(all) => self.params.extend(all.iter().map(|p| p.name.value.to_ascii_lowercase())) },
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

/// Names that a warehouse knows without a relation: parts of dates and what it writes itself.
const KNOWN: &[&str] = &["year", "years", "quarter", "quarters", "month", "months", "week", "weeks", "day", "days", "hour", "hours", "minute", "minutes", "second", "seconds", "millisecond", "milliseconds", "microsecond", "microseconds",
    "dow", "doy", "isodow", "isoyear", "epoch", "dayofweek", "dayofyear", "weekday", "yearday", "decade", "century", "millennium", "y", "yr", "yrs", "q", "qtr", "qtrs", "mon", "mons", "mm", "w", "d", "h", "hr", "hrs", "m", "mi", "min", "mins", "s", "sec", "secs", "ms", "us", "dd", "yy", "yyyy", "ww", "wk",
    "current_date", "current_time", "current_timestamp", "localtime", "localtimestamp", "current_user", "session_user", "user", "current_schema", "current_catalog", "current_role", "sysdate", "systimestamp", "getdate",
    "rowid", "rownum", "ctid", "oid", "xmin", "xmax", "tableoid", "filename", "file_row_number", "excluded", "default", "true", "false", "null", "value", "level", "both", "leading", "trailing"];

impl Reader<'_, '_> {
    fn offset(&self, at: sqlparser::tokenizer::Location) -> usize {
        let line = self.starts.get((at.line as usize).saturating_sub(1)).copied().unwrap_or(self.sql.len());
        let rest = self.sql.get(line..).unwrap_or_default();
        let column = (at.column as usize).saturating_sub(1);
        line + if rest.as_bytes().get(..column).is_some_and(<[u8]>::is_ascii) { column } else { rest.char_indices().nth(column).map_or(rest.len(), |(i, _)| i) }
    }
    fn range(&self, name: &Ident) -> Range<usize> { self.offset(name.span.start)..self.offset(name.span.end) }
    fn name(&self, name: &Ident) -> Name { (name.value.clone(), self.range(name)) }
    fn here(&self, range: &Range<usize>) -> At { At::Here(place(&self.starts, range)) }
    fn marked(&self, range: &Range<usize>) -> Marked<'_> {
        let near = self.marks.partition_point(|m| m.at.end <= range.start);
        match self.marks.get(near) { Some(m) if m.at == *range => Marked::Whole(&m.stands), Some(m) if m.at.start < range.end => Marked::Part, _ => Marked::No }
    }

    fn query(&mut self, query: &Query) -> Rc<Rel> {
        let outer = self.ctes.len();
        for cte in query.with.iter().flat_map(|w| &w.cte_tables) {
            let (name, range) = self.name(&cte.alias.name);
            let at = self.here(&range);
            // One that reads itself.
            let recursive = query.with.as_ref().is_some_and(|w| w.recursive);
            if recursive { self.ctes.push(Common { name: name.clone(), at: at.clone(), rel: Rel::unknown() }); }
            let rel = self.query(&cte.query);
            let rel = self.renamed(rel, &cte.alias.columns);
            self.relation(range, &at, &rel);
            self.ctes.push(Common { name, at, rel });
        }
        let rel = self.body(&query.body, query.order_by.as_ref());
        self.ctes.truncate(outer);
        rel
    }

    /// Notes that `range` names `rel`, called that at `at`.
    fn relation(&mut self, range: Range<usize>, at: &At, rel: &Rc<Rel>) { self.uses.push(Use { range, at: at.clone(), roots: [].into(), rel: Some(rel.clone()), shared: false, names: false }); }

    fn body(&mut self, body: &SetExpr, order: Option<&ast::OrderBy>) -> Rc<Rel> {
        match body {
            SetExpr::Select(select) => Rc::new(self.select(select, order)),
            SetExpr::Query(query) => self.query(query),
            SetExpr::SetOperation { left, right, op, set_quantifier } => {
                let (left, right) = (self.body(left, None), self.body(right, None));
                if left.open || right.open || *op == SetOperator::Except || matches!(set_quantifier, ast::SetQuantifier::ByName | ast::SetQuantifier::AllByName | ast::SetQuantifier::DistinctByName) { return left; }
                // Its columns have the first query's names and the values of both.
                Rc::new(Rel { open: false, cols: left.cols.iter().enumerate().map(|(i, c)| Col { roots: joined(c.roots.iter().chain(right.cols.get(i).into_iter().flat_map(|r| r.roots.iter())).cloned()), same: false, ..c.clone() }).collect() })
            }
            _ => Rel::unknown(),
        }
    }

    fn renamed(&self, rel: Rc<Rel>, names: &[ast::TableAliasColumnDef]) -> Rc<Rel> {
        if names.is_empty() { return rel; }
        let mut out = (*rel).clone();
        for (i, def) in names.iter().enumerate() {
            let (name, range) = self.name(&def.name);
            let at = self.here(&range);
            match out.cols.get_mut(i) { Some(col) if !rel.open => { col.name = name; col.at = at; } _ => { out.cols.truncate(i); out.cols.push(Col { name, at, roots: [].into(), same: false }); } }
        }
        Rc::new(out)
    }

    fn select(&mut self, select: &Select, order: Option<&ast::OrderBy>) -> Rel {
        self.scopes.push(Scope::default());
        let mut using: Vec<Name> = Vec::new();
        for table in &select.from {
            self.factor(&table.relation);
            for join in &table.joins {
                self.factor(&join.relation);
                self.join(&join.join_operator, &mut using);
            }
        }
        let mut out = Rel { cols: Vec::new(), open: select.from.is_empty() && select.projection.iter().any(|i| matches!(i, SelectItem::Wildcard(_))) };
        // A column may be made of another of this list.
        let given: Vec<Col> = select.projection.iter().filter_map(|item| match item { SelectItem::ExprWithAlias { alias, .. } => { let (name, range) = self.name(alias); Some(Col { name, at: self.here(&range), roots: [].into(), same: false }) } _ => None }).collect();
        if let Some(scope) = self.scopes.last_mut() { scope.given = given; }
        for item in &select.projection { self.item(item, select, &using, &mut out); }
        let mut rest = Names::default();
        let _ = select.distinct.visit(&mut rest);
        let _ = select.lateral_views.visit(&mut rest);
        for part in [&select.prewhere, &select.selection, &select.having, &select.qualify] { let _ = part.visit(&mut rest); }
        let _ = select.connect_by.visit(&mut rest);
        let _ = select.group_by.visit(&mut rest);
        for part in [&select.cluster_by, &select.distribute_by] { let _ = part.visit(&mut rest); }
        let _ = select.sort_by.visit(&mut rest);
        let _ = select.named_window.visit(&mut rest);
        if let Some(order) = order { let _ = order.visit(&mut rest); }
        self.names(rest);
        self.scopes.pop();
        out
    }

    fn join(&mut self, join: &JoinOperator, using: &mut Vec<Name>) {
        let mut found = Names::default();
        let _ = join.visit(&mut found);
        self.names(found);
        let constraint = match join {
            JoinOperator::Join(c) | JoinOperator::Inner(c) | JoinOperator::Left(c) | JoinOperator::LeftOuter(c) | JoinOperator::Right(c) | JoinOperator::RightOuter(c) | JoinOperator::FullOuter(c) | JoinOperator::CrossJoin(c)
            | JoinOperator::Semi(c) | JoinOperator::LeftSemi(c) | JoinOperator::RightSemi(c) | JoinOperator::Anti(c) | JoinOperator::LeftAnti(c) | JoinOperator::RightAnti(c) | JoinOperator::AsOf { constraint: c, .. } => c,
            _ => return,
        };
        let (JoinConstraint::Using(names) | JoinConstraint::UsingAlias(names, _)) = constraint else { return };
        for name in names.iter().filter_map(|n| n.0.last()?.as_ident()) {
            let name = self.name(name);
            let cols: Vec<Col> = self.scopes.last().into_iter().flat_map(|s| &s.rels).filter_map(|r| r.rel.col(&name.0)).cloned().collect();
            if self.at_cursor(&name) { self.offers(None); }
            self.uses.extend(cols.iter().map(|c| Use { shared: true, ..Use::of(name.1.clone(), c) }));
            using.push(name);
        }
    }

    /// Resolves what an expression names, and reads its queries: the columns it is made of.
    fn names(&mut self, found: Names) -> Vec<Root> {
        self.params.extend(found.params);
        let mut roots = Vec::new();
        for parts in found.names {
            let parts: Vec<Name> = parts.iter().map(|p| self.name(p)).collect();
            if let Some(col) = self.column(&parts) { roots.extend(col.roots.iter().cloned()); }
        }
        for query in &found.queries { roots.extend(self.query(query).cols.iter().flat_map(|c| c.roots.to_vec())); }
        roots
    }

    fn item(&mut self, item: &SelectItem, select: &Select, using: &[Name], out: &mut Rel) {
        let made = |reader: &mut Self, expr: &Expr| { let mut names = Names::default(); let _ = expr.visit(&mut names); joined(reader.names(names)) };
        let same = |expr: &Expr, roots: &[Root]| roots.len() == 1 && matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_));
        match item {
            SelectItem::ExprWithAlias { expr, alias } => {
                let roots = made(self, expr);
                let (name, range) = self.name(alias);
                if !matches!(self.marked(&range), Marked::No) { out.open = true; return; }
                let col = Col { name, at: self.here(&range), same: same(expr, &roots), roots };
                if let Some(given) = self.scopes.last_mut().and_then(|s| s.given.iter_mut().find(|g| g.at == col.at)) { *given = col.clone(); }
                out.cols.push(col);
            }
            SelectItem::UnnamedExpr(expr) => {
                let last = match expr { Expr::Identifier(name) => Some(name), Expr::CompoundIdentifier(names) => names.last(), _ => None }.map(|n| self.name(n));
                let count = self.uses.len();
                let roots = made(self, expr);
                match last {
                    Some((name, range)) if matches!(self.marked(&range), Marked::No) => {
                        for u in self.uses.iter_mut().skip(count).filter(|u| u.range == range) { u.names = true; }
                        self.bare.push(range.clone());
                        out.cols.push(Col { name, at: self.here(&range), same: same(expr, &roots), roots });
                    }
                    // Each warehouse calls it something else, and a macro may write several.
                    _ => out.open = true,
                }
            }
            SelectItem::ExprWithAliases { expr, .. } => { made(self, expr); out.open = true; }
            SelectItem::Wildcard(options) => {
                let rels: Vec<Rc<Rel>> = self.scopes.last().into_iter().flat_map(|s| &s.rels).map(|r| r.rel.clone()).collect();
                self.star(&rels, options, select, using, out);
            }
            SelectItem::QualifiedWildcard(Whose::ObjectName(name), options) => {
                let of: Vec<Name> = name.0.iter().filter_map(|p| p.as_ident()).map(|i| self.name(i)).collect();
                let rel = of.last().and_then(|n| self.named(n)).unwrap_or_else(Rel::unknown);
                self.star(&[rel], options, select, &[], out);
            }
            SelectItem::QualifiedWildcard(Whose::Expr(expr), _) => { made(self, expr); out.open = true; }
        }
    }

    /// The columns of `rels` that a `*` passes on.
    fn star(&mut self, rels: &[Rc<Rel>], options: &ast::WildcardAdditionalOptions, select: &Select, using: &[Name], out: &mut Rel) {
        out.open |= options.opt_ilike.is_some() || rels.is_empty() || rels.iter().any(|r| r.open);
        let mut cols: Vec<Col> = Vec::new();
        for col in rels.iter().flat_map(|r| &r.cols) {
            // A name of two relations is one column where they are joined by it, and otherwise nobody's own.
            if (using.iter().any(|(n, _)| n.eq_ignore_ascii_case(&col.name)) || rels.len() > 1) && cols.iter().any(|c| c.name.eq_ignore_ascii_case(&col.name)) { continue; }
            cols.push(col.clone());
        }
        let last = |name: &ObjectName| name.0.last().and_then(|p| p.as_ident()).cloned();
        let mut dropped: Vec<Ident> = Vec::new();
        for list in [&options.opt_exclude, &select.exclude].into_iter().flatten() {
            match list { ast::ExcludeSelectItem::Single(name) => dropped.extend(last(name)), ast::ExcludeSelectItem::Multiple(names) => dropped.extend(names.iter().filter_map(last)) }
        }
        if let Some(except) = &options.opt_except { dropped.push(except.first_element.clone()); dropped.extend(except.additional_elements.iter().cloned()); }
        for name in &dropped {
            let name = self.name(name);
            if self.at_cursor(&name) { self.offers(None); }
            let Some(i) = cols.iter().position(|c| c.name.eq_ignore_ascii_case(&name.0)) else { continue };
            let col = cols.remove(i);
            self.uses.push(Use::of(name.1, &col));
        }
        if let Some(rename) = &options.opt_rename {
            let all = match rename { ast::RenameSelectItem::Single(one) => std::slice::from_ref(one), ast::RenameSelectItem::Multiple(all) => all };
            for one in all {
                let (from, to) = (self.name(&one.ident), self.name(&one.alias));
                let at = self.here(&to.1);
                let Some(col) = cols.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&from.0)) else { continue };
                self.uses.push(Use::of(from.1, col));
                col.at = at;
                col.name = to.0;
            }
        }
        for one in options.opt_replace.iter().flat_map(|r| &r.items) {
            let mut names = Names::default();
            let _ = one.expr.visit(&mut names);
            let roots = joined(self.names(names));
            let name = self.name(&one.column_name);
            let at = self.here(&name.1);
            if let Some(col) = cols.iter_mut().find(|c| c.name.eq_ignore_ascii_case(&name.0)) { (col.at, col.roots, col.same) = (at, roots, false); }
        }
        out.cols.extend(cols);
    }

    fn factor(&mut self, table: &TableFactor) {
        let add = |reader: &mut Self, alias: Option<&ast::TableAlias>, name: String, mention: Option<Mention>, rel: Rc<Rel>| {
            let rel = match alias { Some(a) => reader.renamed(rel, &a.columns), None => rel };
            let (alias, at) = match alias {
                Some(a) => { let (name, range) = reader.name(&a.name); let at = reader.here(&range); reader.relation(range, &at, &rel); (name, Some(at)) }
                None => { let at = reader.ctes.iter().rev().find(|c| mention.is_none() && c.name.eq_ignore_ascii_case(&name)).map(|c| c.at.clone()); (name, at) }
            };
            if let Some(scope) = reader.scopes.last_mut() { scope.rels.push(Named { alias, at, mention, rel }); }
        };
        match table {
            TableFactor::Table { name, alias, args, .. } => {
                let parts: Vec<Name> = name.0.iter().filter_map(|p| p.as_ident()).map(|i| self.name(i)).collect();
                let Some(last) = parts.last().cloned() else { return };
                if self.at_cursor(&last) {
                    let mut relations: Vec<String> = self.ctes.iter().map(|c| c.name.clone()).collect();
                    relations.dedup();
                    self.offer.get_or_insert(Offer { relations, from: parts.len() == 1, columns: Vec::new() });
                }
                if parts.len() > 1 || args.is_some() { return add(self, alias.as_ref(), last.0, None, Rel::unknown()); }
                let mention = match self.marked(&last.1) { Marked::Whole(Stands::Relation(m)) => Some(m.clone()), Marked::No => None, _ => return add(self, alias.as_ref(), last.0, None, Rel::unknown()) };
                match mention {
                    Some(m) => {
                        let rel = self.columns.graph.id(&m, self.path).map_or_else(Rel::unknown, |id| self.columns.rel_of(&id));
                        let name = match &m { Mention::Source { table, .. } => table.clone(), m => m.label() };
                        add(self, alias.as_ref(), name, Some(m), rel);
                    }
                    None => {
                        let known = self.ctes.iter().rev().find(|c| c.name.eq_ignore_ascii_case(&last.0)).cloned();
                        if let Some(known) = &known { self.relation(last.1.clone(), &known.at, &known.rel); }
                        let rel = known.map_or_else(Rel::unknown, |c| c.rel);
                        add(self, alias.as_ref(), last.0, None, rel);
                    }
                }
            }
            TableFactor::Derived { subquery, alias, .. } => { let rel = self.query(subquery); add(self, alias.as_ref(), String::new(), None, rel); }
            TableFactor::NestedJoin { table_with_joins, alias } => {
                let before = self.scopes.last().map_or(0, |s| s.rels.len());
                self.factor(&table_with_joins.relation);
                for join in &table_with_joins.joins { self.factor(&join.relation); self.join(&join.join_operator, &mut Vec::new()); }
                if alias.is_some() {
                    if let Some(scope) = self.scopes.last_mut() { scope.rels.truncate(before); }
                    add(self, alias.as_ref(), String::new(), None, Rel::unknown());
                }
            }
            TableFactor::Pivot { table, alias, .. } | TableFactor::Unpivot { table, alias, .. } | TableFactor::MatchRecognize { table, alias, .. } => {
                let before = self.scopes.last().map_or(0, |s| s.rels.len());
                self.factor(table);
                if let Some(scope) = self.scopes.last_mut() { scope.rels.truncate(before); }
                add(self, alias.as_ref(), String::new(), None, Rel::unknown());
            }
            TableFactor::TableFunction { alias, .. } | TableFactor::Function { alias, .. } | TableFactor::UNNEST { alias, .. } | TableFactor::JsonTable { alias, .. } | TableFactor::OpenJsonTable { alias, .. } => add(self, alias.as_ref(), String::new(), None, Rel::unknown()),
            _ => add(self, None, String::new(), None, Rel::unknown()),
        }
    }

    /// The relation called `name` here, or the one that the same `ref()` is.
    fn named(&mut self, name: &Name) -> Option<Rc<Rel>> {
        let mention = match self.marked(&name.1) { Marked::Whole(Stands::Relation(m)) => Some(m), _ => None };
        let found = self.scopes.iter().rev().flat_map(|s| s.rels.iter().rev()).find(|r| match mention { Some(m) => r.mention.as_ref() == Some(m), None => r.alias.eq_ignore_ascii_case(&name.0) }).map(|r| (r.at.clone(), r.rel.clone()));
        let (at, rel) = found?;
        if let Some(at) = at.filter(|_| matches!(self.marked(&name.1), Marked::No)) { self.relation(name.1.clone(), &at, &rel); }
        Some(rel)
    }

    fn at_cursor(&self, name: &Name) -> bool { name.0 == CURSOR }

    /// Every column in reach, or those of `rel`.
    fn offers(&mut self, rel: Option<&Rel>) {
        let Some(scope) = self.scopes.last().filter(|_| self.offer.is_none()) else { return };
        let mut offer = Offer::default();
        let of = |c: &Col, whose: &str| (c.name.clone(), whose.to_owned(), match &c.at { At::There(root) => self.columns.told(root).1, _ => None });
        match rel {
            Some(rel) => offer.columns.extend(rel.cols.iter().map(|c| of(c, ""))),
            None => {
                offer.columns.extend(scope.rels.iter().flat_map(|r| r.rel.cols.iter().map(|c| of(c, &r.alias))));
                offer.columns.extend(scope.given.iter().filter(|c| c.name != CURSOR).map(|c| of(c, "this query")));
                offer.relations.extend(scope.rels.iter().filter(|r| !r.alias.is_empty() && r.mention.as_ref().is_none_or(|m| m.label() != r.alias)).map(|r| r.alias.clone()));
            }
        }
        self.offer = Some(offer);
    }

    /// The column that `parts` name, noted as a use of it; one that is surely missing is noted as wrong.
    fn column(&mut self, parts: &[Name]) -> Option<Col> {
        let (first, last) = (parts.first()?, parts.last()?);
        if parts.len() > 1 {
            if self.at_cursor(last) && let Some(rel) = parts.get(parts.len() - 2).and_then(|q| self.named(q)) { self.offers(Some(&rel)); return None; }
            // `table.column.field`, or `schema.table.column`.
            let whose = self.named(first).map(|rel| (first, 1, rel)).or_else(|| { let at = parts.len() - 2; let q = parts.get(at)?; Some((q, at + 1, self.named(q)?)) });
            if let Some((of, at, rel)) = whose {
                let name = parts.get(at)?;
                if !matches!(self.marked(&name.1), Marked::No) { return None; }
                if let Some(col) = rel.col(&name.0).cloned() { self.uses.push(Use::of(name.1.clone(), &col)); return Some(col); }
                if !rel.open && !KNOWN.contains(&name.0.to_ascii_lowercase().as_str()) {
                    let whose = match self.marked(&of.1) { Marked::Whole(Stands::Relation(m)) => m.label(), _ => of.0.clone() };
                    self.wrong.push((name.1.clone(), format!("No column {} in {whose}{}", name.0, has(&[&rel]))));
                }
                return None;
            }
        }
        if self.at_cursor(first) { self.offers(None); return None; }
        match self.marked(&first.1) {
            Marked::No => {}
            // Macros are given names of columns as strings.
            Marked::Whole(Stands::Written(strings)) => {
                let mut roots = Vec::new();
                for name in strings.clone() { if let Some(col) = self.find(&name.0) { roots.extend(col.roots.iter().cloned()); self.uses.push(Use::of(name.1, &col)); } }
                return Some(Col { name: String::new(), at: self.here(&first.1), roots: joined(roots), same: false });
            }
            _ => return None,
        }
        if let Some(col) = self.find(&first.0) { self.uses.push(Use::of(first.1.clone(), &col)); return Some(col); }
        let lower = first.0.to_ascii_lowercase();
        let rels: Vec<&Named> = self.scopes.iter().flat_map(|s| &s.rels).collect();
        let sure = parts.len() == 1 && !rels.is_empty() && rels.iter().all(|r| !r.rel.open && !r.alias.eq_ignore_ascii_case(&first.0)) && !KNOWN.contains(&lower.as_str()) && !self.params.contains(&lower);
        if sure {
            let inner: Vec<&Rel> = self.scopes.last().map(|s| s.rels.iter().map(|r| &*r.rel).collect()).unwrap_or_default();
            let whose = self.scopes.last().map(|s| s.rels.iter().map(|r| r.alias.as_str()).filter(|a| !a.is_empty()).collect::<Vec<_>>().join(", ")).unwrap_or_default();
            self.wrong.push((first.1.clone(), format!("No column {}{}{}", first.0, if whose.is_empty() { String::new() } else { format!(" in {whose}") }, has(&inner))));
        }
        None
    }

    /// The column called `name` in reach: of the relations of the innermost query that has it, else one that query gives.
    fn find(&self, name: &str) -> Option<Col> {
        for scope in self.scopes.iter().rev() {
            if let Some(col) = scope.rels.iter().find_map(|r| r.rel.col(name)) { return Some(col.clone()); }
            if let Some(col) = scope.given.iter().find(|c| c.name.eq_ignore_ascii_case(name)) { return Some(col.clone()); }
            // It may be one that is not known.
            if scope.rels.iter().any(|r| r.rel.open) { return None; }
        }
        None
    }
}

fn joined(roots: impl IntoIterator<Item = Root>) -> Rc<[Root]> {
    let mut seen = HashSet::new();
    roots.into_iter().filter(|r| seen.insert(r.clone())).collect::<Vec<_>>().into()
}

/// A name without the quotes that SQL writes around it.
pub(super) fn bare(name: &str) -> &str { ['"', '`'].iter().find_map(|q| name.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(name) }

fn sorted(mut out: Vec<Mentioned>, defined: &Target) -> Vec<Mentioned> {
    if !out.iter().any(|m| m.target == *defined) { out.push(Mentioned { target: defined.clone(), shared: false, names: false }); }
    out.sort_by(|a, b| (&a.target.path, a.target.place).cmp(&(&b.target.path, b.target.place)));
    out.dedup_by(|a, b| { let same = a.target == b.target; if same { b.shared |= a.shared; b.names |= a.names; } same });
    out
}

/// The columns there are instead.
fn has(rels: &[&Rel]) -> String { it_has(rels.iter().flat_map(|r| r.cols.iter().map(|c| c.name.as_str()))) }
fn it_has<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let all: Vec<&str> = names.collect();
    if all.is_empty() { return String::new(); }
    let more = if all.len() > NAMED { format!(" and {} more", all.len() - NAMED) } else { String::new() };
    format!(". It has {}{more}", all.iter().take(NAMED).copied().collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
#[path = "columns_tests.rs"]
mod tests;
