//! What of a project needs what, read from its files as dbt reads it: a model needs the models and sources that its text, and
//! the macros it calls, name. From that come a model's lineage, what a change touches, and where each of dbt's ids is.
use std::{collections::{BTreeSet, HashMap, HashSet}, path::{Path, PathBuf}};

use super::{builtin, Declared, Mention, Node, Of, PROJECT_FILE, Part, Place, Project, Target, What, facts, items, yaml_file};

/// One thing in the graph.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Id {
    /// By its place in the project's nodes.
    Node(usize),
    Source { source: String, table: String },
    Exposure { path: PathBuf, name: String },
}

/// A thing next to another in the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link { pub id: Id, pub name: String, pub what: &'static str, /** Where it is defined; none for a source nobody declares. */ pub at: Option<Target> }

/// Where dbt's `model.shop.orders` or a test of it is: its file, 1-based line and name there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spot { pub path: PathBuf, pub line: u32, pub name: String }

/// What a change of some files touches, as dbt's selectors.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touched {
    /// What gives other rows, or may: these are built with all that uses them.
    pub changed: BTreeSet<String>,
    /// Only what is said of these, or a test, changed.
    pub said: BTreeSet<String>,
    /// The macros behind some of `changed`.
    pub macros: BTreeSet<String>,
    /// The project's own file changed, whose effect dbt alone knows.
    pub project: bool,
}

/// A project's names looked up once for a question about all of it.
pub(crate) struct Graph<'a> { project: &'a Project, nodes: HashMap<&'a str, Vec<usize>>, macros: HashMap<&'a str, Vec<usize>>, /** The macros that are a warehouse's own way of one, by its name. */ ways: HashMap<&'a str, Vec<usize>>, facts: HashMap<&'a Path, usize> }

impl<'a> Graph<'a> {
    pub fn new(project: &'a Project) -> Self {
        let mut nodes: HashMap<&str, Vec<usize>> = HashMap::new();
        let mut macros: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, n) in project.nodes.iter().enumerate() { nodes.entry(&n.name).or_default().push(i); }
        for (i, m) in project.macros.iter().enumerate() { macros.entry(&m.declared.name).or_default().push(i); }
        let mut ways: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, m) in project.macros.iter().enumerate() { if let Some(name) = builtin::general(&m.declared.name) { ways.entry(name).or_default().push(i); } }
        Self { project, nodes, macros, ways, facts: project.files.iter().enumerate().map(|(i, (_, path, _))| (path.as_path(), i)).collect() }
    }

    fn node_named(&self, package: Option<&str>, name: &str, version: Option<&str>, from: usize) -> Option<usize> {
        let p = self.project;
        self.nodes.get(name)?.iter().copied().filter_map(|i| Some((i, p.nodes.get(i)?)))
            .filter(|(_, n)| package.is_none_or(|want| p.package_name(n.package) == want) && match version { Some(v) => n.version.as_deref() == Some(v), None => n.version.is_none() || n.latest })
            .min_by_key(|(_, n)| (n.package != from, n.package)).map(|(i, _)| i)
    }

    fn macro_named(&self, package: Option<&str>, name: &str, from: usize) -> Option<usize> {
        let p = self.project;
        self.macros.get(name)?.iter().copied().filter_map(|i| Some((i, p.macros.get(i)?)))
            .filter(|(_, m)| p.reaches(package, from, m.package))
            .min_by_key(|(_, m)| (m.package != from, m.package)).map(|(i, _)| i)
    }

    /// What `mention`, read in the file at `path`, is.
    pub fn id(&self, mention: &Mention, path: &Path) -> Option<Id> {
        match mention {
            Mention::Ref { package, name, version } => self.node_named(package.as_deref(), name, version.as_deref(), self.project.package_of(path)).map(Id::Node),
            Mention::Source { source, table } => Some(Id::Source { source: source.clone(), table: table.clone() }),
            Mention::Macro { .. } | Mention::Dispatch { .. } | Mention::Doc { .. } => None,
        }
    }

    /// `id` for a later reading of the project, which has its nodes in other places.
    pub fn key(&self, id: &Id) -> serde_json::Value {
        match id {
            Id::Node(i) => self.project.nodes.get(*i).map(|n| serde_json::json!({ "path": n.path, "line": n.place.line })).unwrap_or_default(),
            Id::Source { source, table } => serde_json::json!({ "source": source, "table": table }),
            Id::Exposure { path, name } => serde_json::json!({ "exposure": name, "path": path }),
        }
    }

    /// What [`Graph::key`] was of, while the project still has it.
    pub fn find(&self, key: &serde_json::Value) -> Option<Id> {
        let text = |k: &str| key[k].as_str().map(str::to_owned);
        if let (Some(source), Some(table)) = (text("source"), text("table")) { return Some(Id::Source { source, table }); }
        if let Some(name) = text("ref") { return self.id(&crate::session::dbt_named(&name), &self.project.packages.first()?.root); }
        let path = PathBuf::from(text("path")?);
        match text("exposure") { Some(name) => Some(Id::Exposure { path, name }), None => self.at(&path, key["line"].as_u64()? as u32) }
    }

    /// The model, seed or snapshot that the file at `path` holds, on this line where it holds several.
    pub fn at(&self, path: &Path, line: u32) -> Option<Id> {
        self.project.nodes.iter().enumerate().filter(|(_, n)| n.path == path && n.place.line <= line.max(n.place.line * u32::from(self.alone(n)))).max_by_key(|(_, n)| n.place.line).map(|(i, _)| Id::Node(i))
    }

    /// Whether `node` is all its file holds.
    fn alone(&self, node: &Node) -> bool { self.project.nodes.iter().filter(|n| n.path == node.path).count() == 1 }

    /// The names in the file at `path` from `place` to where the next macro or snapshot of it begins.
    fn body(&self, path: &Path, place: Place) -> impl Iterator<Item = &'a Mention> + use<'a> {
        let facts = self.facts.get(path).and_then(|&i| self.project.files.get(i)).map(|(_, _, facts)| facts);
        let next = facts.and_then(|f| f.declared.iter().map(|d| d.place).filter(|p| *p > place).min());
        facts.into_iter().flat_map(|f| &f.mentions).filter(move |(_, at)| *at >= place && next.is_none_or(|n| *at < n)).map(|(m, _)| m)
    }

    /// The macros that node `i` calls, and those they call: by their places in the project.
    fn macros_of(&self, i: usize) -> Vec<usize> {
        let Some(node) = self.project.nodes.get(i).filter(|n| !yaml_file(&n.path)) else { return Vec::new() };
        let mut out: Vec<usize> = Vec::new();
        let mut seen = HashSet::new();
        let mut waiting: Vec<(PathBuf, Place)> = vec![(node.path.clone(), node.place)];
        while let Some((path, place)) = waiting.pop() {
            let from = self.project.package_of(&path);
            for mention in self.body(&path, place) {
                let found: Vec<usize> = match mention {
                    Mention::Macro { package, name } => self.macro_named(package.as_deref(), name, from).into_iter().collect(),
                    Mention::Dispatch { package, name } => self.ways.get(name.as_str()).into_iter().flatten().copied().filter(|&i| self.project.macros.get(i).is_some_and(|m| self.project.dispatched(m, package.as_deref(), name, from))).collect(),
                    _ => continue,
                };
                for found in found {
                    // What dbt's own macros call is dbt's.
                    let Some(m) = self.project.macros.get(found).filter(|m| !self.project.builtin(m.package)) else { continue };
                    if !seen.insert(found) { continue; }
                    out.push(found);
                    waiting.push((m.path.clone(), m.declared.place));
                }
            }
        }
        out
    }

    /// What `id` needs, in the order of the text, each once.
    pub fn needs(&self, id: &Id) -> Vec<Id> {
        let p = self.project;
        let mut out: Vec<Id> = Vec::new();
        match id {
            Id::Node(i) => {
                let Some(node) = p.nodes.get(*i) else { return out };
                // A snapshot that YAML declares names its relation there.
                if yaml_file(&node.path) { return self.relation(node).into_iter().collect(); }
                let own = std::iter::once((node.path.as_path(), node.place));
                let macros = self.macros_of(*i);
                for (path, place) in own.chain(macros.iter().filter_map(|&m| p.macros.get(m)).map(|m| (m.path.as_path(), m.declared.place))) {
                    // A macro of a package names what its caller's project has.
                    out.extend(self.body(path, place).filter_map(|m| self.id(m, path)));
                }
                out.retain(|found| found != id);
            }
            Id::Source { .. } => {}
            Id::Exposure { path, name } => out.extend(p.files.iter().filter(|(_, at, _)| at == path).flat_map(|(_, at, f)| f.exposures.iter().filter(|e| e.name == *name).flat_map(|e| &e.needs).filter_map(|m| self.id(m, at)))),
        }
        let mut seen = HashSet::new();
        out.retain(|id| seen.insert(id.clone()));
        out
    }

    /// The relation of a snapshot declared in YAML: the first name after its own there.
    fn relation(&self, node: &Node) -> Option<Id> {
        let (_, _, facts) = self.facts.get(node.path.as_path()).and_then(|&i| self.project.files.get(i))?;
        let next = facts.properties.iter().map(|p| p.place).filter(|p| *p > node.place).min();
        facts.mentions.iter().filter(|(_, at)| *at > node.place && next.is_none_or(|n| *at < n)).find_map(|(m, _)| self.id(m, &node.path))
    }

    /// Everything that needs `id` itself, by name. `None`: superseded.
    pub fn used_by(&self, id: &Id, current: &dyn Fn() -> bool) -> Option<Vec<Id>> {
        let mut out = Vec::new();
        for i in 0..self.project.nodes.len() {
            if !current() { return None; }
            if self.needs(&Id::Node(i)).contains(id) { out.push(Id::Node(i)); }
        }
        out.extend(self.project.files.iter().flat_map(|(_, path, f)| f.exposures.iter().map(move |e| (path, e))).filter(|(path, e)| e.needs.iter().any(|m| self.id(m, path).as_ref() == Some(id)))
            .map(|(path, e)| Id::Exposure { path: path.clone(), name: e.name.clone() }));
        out.sort_by_key(|id| self.link(id).name);
        Some(out)
    }

    /// All of `from` and every model, seed or snapshot below them. `None`: superseded.
    pub fn below(&self, from: impl IntoIterator<Item = Id>, current: &dyn Fn() -> bool) -> Option<HashSet<Id>> {
        let mut readers: HashMap<Id, Vec<Id>> = HashMap::new();
        for i in 0..self.project.nodes.len() {
            if !current() { return None; }
            for id in self.needs(&Id::Node(i)) { readers.entry(id).or_default().push(Id::Node(i)); }
        }
        let mut waiting: Vec<Id> = from.into_iter().collect();
        let mut out = HashSet::new();
        while let Some(id) = waiting.pop() {
            if !out.contains(&id) { waiting.extend(readers.get(&id).into_iter().flatten().cloned()); out.insert(id); }
        }
        Some(out)
    }

    /// `id` as a list shows it.
    pub fn link(&self, id: &Id) -> Link {
        let p = self.project;
        let (name, what, at) = match id {
            Id::Node(i) => match p.nodes.get(*i) {
                Some(n) => (match &n.version { Some(v) => format!("{}.v{v}", n.name), None => n.name.clone() }, n.what.label(), Some(Target { path: n.path.clone(), place: n.place })),
                None => (String::new(), "", None),
            },
            Id::Source { source, table } => (format!("{source}.{table}"), "source", p.property(&Of::Table { source: source.clone() }, table, None).map(|(_, path, p)| Target { path: path.to_owned(), place: p.place })),
            Id::Exposure { path, name } => (name.clone(), "exposure", p.files.iter().filter(|(_, at, _)| at == path).flat_map(|(_, _, f)| &f.exposures).find(|e| e.name == *name).map(|e| Target { path: path.clone(), place: e.place })),
        };
        Link { id: id.clone(), name, what, at }
    }

    /// What the `changed` files touch, `old` giving each one's text as it was (`None`: it was not there). `None`: superseded.
    pub fn touched(&self, changed: &[PathBuf], old: &dyn Fn(&Path) -> Option<String>, current: &dyn Fn() -> bool) -> Option<Touched> {
        let p = self.project;
        let mut out = Touched::default();
        let mut macros: HashSet<usize> = HashSet::new();
        let main = p.packages.first()?;
        for path in changed {
            if !current() { return None; }
            if *path == main.root.join(PROJECT_FILE) { out.project = true; continue; }
            let Some(part) = main.part(path) else { continue };
            if yaml_file(path) {
                let Ok(now) = std::fs::read_to_string(path) else { continue };
                let before = old(path).unwrap_or_default();
                let (now, before) = (said(&now), said(&before));
                // What of the file is about a macro or a column's text of no test says nothing to dbt's runs.
                out.said.extend(now.iter().filter(|(name, text)| before.get(*name) != Some(text)).map(|(name, _)| items::selector(name)));
                continue;
            }
            match part {
                Part::Models | Part::Seeds | Part::Snapshots => out.changed.extend(p.nodes.iter().filter(|n| n.path == *path).map(selected)),
                Part::Tests if path.extension().is_some_and(|e| e == "sql") && p.facts_of(path).is_some_and(|f| f.declared.is_empty()) => out.said.extend(path.file_stem().map(|s| s.to_string_lossy().into_owned())),
                Part::Macros | Part::Tests => {
                    let Ok(now) = std::fs::read_to_string(path) else { continue };
                    let before = old(path).unwrap_or_default();
                    let before: HashMap<String, String> = declared(path, &before).into_iter().map(|(d, text)| (d.name, text)).collect();
                    for (d, text) in declared(path, &now) {
                        if before.get(&d.name) == Some(&text) { continue; }
                        macros.extend(p.macros.iter().enumerate().filter(|(_, m)| m.path == *path && m.declared.name == d.name).map(|(i, _)| i));
                    }
                }
                Part::Analyses => {}
            }
        }
        if !macros.is_empty() {
            for (i, n) in p.nodes.iter().enumerate().filter(|(_, n)| n.package == 0) {
                if !current() { return None; }
                let used: Vec<usize> = self.macros_of(i).into_iter().filter(|m| macros.contains(m)).collect();
                if used.is_empty() { continue; }
                out.changed.insert(selected(n));
                out.macros.extend(used.into_iter().filter_map(|m| p.macros.get(m)).map(|m| m.declared.name.clone()));
            }
        }
        out.said.retain(|name| !out.changed.contains(name));
        Some(out)
    }

    /// Where every id that dbt reports is, by the id (without the letters that end a test's). A test that is not found by
    /// its name goes with what it is of: `of.shop.orders`.
    pub fn spots(&self) -> HashMap<String, Spot> {
        let p = self.project;
        let mut out = HashMap::new();
        for n in &p.nodes {
            let package = p.package_name(n.package);
            let id = format!("{}.{package}.{}{}", n.what.label(), n.name, n.version.as_ref().map(|v| format!(".v{v}")).unwrap_or_default());
            // As the file's own control is named.
            let name = if n.what == What::Model { stem(&n.path) } else { n.name.clone() };
            out.insert(id, Spot { path: n.path.clone(), line: n.place.line + 1, name });
        }
        for (package, path, facts) in &p.files {
            let name = p.package_name(*package);
            for (item, line) in &facts.tested {
                let spot = Spot { path: path.clone(), line: line + 1, name: item.clone() };
                match item.split_once(items::APART) {
                    Some((of, test)) => { out.entry(format!("test.{name}.{test}")).or_insert_with(|| spot.clone()); out.entry(format!("unit_test.{name}.{of}.{test}")).or_insert(spot); }
                    None => { out.entry(format!("of.{name}.{item}")).or_insert(spot); }
                }
            }
            let part = p.packages.get(*package).and_then(|k| k.part(path));
            if let (Some(kind), false) = (match part { Some(Part::Tests) if facts.declared.is_empty() => Some("test"), Some(Part::Analyses) => Some("analysis"), _ => None }, yaml_file(path)) {
                out.insert(format!("{kind}.{name}.{}", stem(path)), Spot { path: path.clone(), line: 1, name: stem(path) });
            }
        }
        out
    }
}

impl Project {
    pub(super) fn facts_of(&self, path: &Path) -> Option<&super::Facts> { self.files.iter().find(|(_, p, _)| p == path).map(|(_, _, f)| &**f) }
}

fn stem(path: &Path) -> String { path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default() }

/// What selects `node` in dbt's command.
fn selected(node: &Node) -> String { if node.what == What::Model { stem(&node.path) } else { node.name.clone() } }

/// What YAML `text` says of each model, source or unit test, by its name.
fn said(text: &str) -> HashMap<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    items::in_yaml(text).into_iter().filter(|t| t.parent.is_none()).map(|t| (t.name, lines.get(t.first_line as usize..=t.last_line as usize).unwrap_or_default().join("\n"))).collect()
}

/// The macros of a file with their texts.
fn declared(path: &Path, text: &str) -> Vec<(Declared, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let all = facts(path, text).declared;
    let ends: Vec<usize> = all.iter().skip(1).map(|d| d.place.line as usize).chain([lines.len()]).collect();
    all.into_iter().zip(ends).map(|(d, end)| { let text = lines.get(d.place.line as usize..end.max(d.place.line as usize)).unwrap_or_default().join("\n").trim().to_owned(); (d, text) }).collect()
}

/// The files that dbt may have written the SQL of a node to, below its folder of results `target`: that of the test or model
/// `name` in the file `relative` of `package`.
pub(crate) fn compiled(target: &Path, package: &str, relative: &Path, name: &str) -> Option<PathBuf> {
    let base = target.join("compiled").join(package);
    if !yaml_file(relative) { return Some(base.join(relative)).filter(|p| p.is_file()); }
    // dbt v1 keeps a test's below the YAML file's name, v2 in a folder of its own; a long name ends in letters that dbt makes.
    [base.join(relative), base.join("generic_tests")].into_iter().find_map(|dir| {
        let file = dir.join(format!("{name}.sql"));
        if file.is_file() { return Some(file); }
        let start = name.get(..30).filter(|_| name.len() >= 64)?;
        let mut found = std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "sql") && stem(p).strip_prefix(start).is_some_and(|rest| rest.len() == 33 && rest.starts_with('_')));
        found.next().filter(|_| found.next().is_none())
    })
}
