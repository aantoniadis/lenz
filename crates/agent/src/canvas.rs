//! A canvas: what Claude draws to show how code works, as a document of meaning only. Lenz lays it out, colours it and
//! works out each time it opens one which parts the project confirms, so a canvas cannot claim that itself.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::anchor::{Anchor, Check, Fresh, Lines, Pinned, Snapshot, kept_hash, mentions, not_there, outside, project_relative, short_name, span, written};

mod states;
pub use states::{Change, MAX_STATES, Stage};

const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_NODES: usize = 120;
pub const MAX_EDGES: usize = 240;
const ID: usize = 40;
/// The lines of a map: as many as a reader can tell apart side by side.
const MAX_LINES: usize = 12;
const LINE_LABEL: usize = 40;
/// Past any file, and far from where counting lines ends.
const MAX_LINE: u32 = 1 << 30;
/// The most problems one refusal lists; Claude fixes those first.
const MAX_PROBLEMS: usize = 20;
/// The most letters of one: it may repeat what the document says.
const PROBLEM: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Map,
    #[default]
    Steps,
    #[schemars(skip)]
    Code,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Code,
    Data,
    Step,
    Note,
    #[schemars(skip)]
    Group,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Canvas {
    #[serde(default = "version")]
    pub version: u32,
    /// `steps`: one way through the code. `map`: several things that travel, side by side, each a line of its own.
    #[serde(default)]
    pub shape: Shape,
    pub title: String,
    /// For a change that is planned: first the code as it is now, then as it will be. The user switches between them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    /// On a map: what travels, the main one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// The id of the stop the question is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct State {
    pub id: String,
    /// What its switch says: Now, After.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Line {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A stop.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Node {
    pub id: String,
    #[serde(default)]
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "said")]
    pub value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "said")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "said")]
    pub after: Option<String>,
    /// `value`, or `before` and `after`, were printed by a run of this code. Without it Lenz calls them an example.
    #[serde(default, skip_serializing_if = "std::ops::Not::not", deserialize_with = "truth")]
    pub from_run: bool,
    /// The states this stop is in, when not in all.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "names")]
    pub states: Vec<String>,
    /// By the id of a later state, what is different there.
    #[serde(default, rename = "in", skip_serializing_if = "BTreeMap::is_empty")]
    pub differs: BTreeMap<String, Differs>,
}

/// What a planned state changes about a stop that is there already.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Differs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
}

impl Node {
    fn valued(&self) -> bool { self.value.is_some() || self.before.is_some() || self.after.is_some() }
}

/// A way from one stop to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// On a map: the id of the line it belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EdgeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
    /// The states this way is in, when not in all that have both its stops.
    #[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "names")]
    pub states: Vec<String>,
}

/// What happens to a value on a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Passed,
    Returned,
    Assigned,
    Renamed,
    Merged,
}

/// A place in the project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct At {
    pub file: String,
    /// The function or type the lines define or lie in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The first and the last line.
    #[serde(deserialize_with = "lines")]
    pub lines: [u32; 2],
    /// [`kept_hash`] of the lines, written by Lenz.
    #[schemars(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
}

/// Code that is not in the project yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Code {
    pub language: String,
    pub text: String,
}

/// The arguments of `show`.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Drawing {
    /// A short name for this canvas; drawing again under it replaces the canvas.
    pub id: String,
    #[schemars(with = "Canvas")]
    #[serde(deserialize_with = "document")]
    pub canvas: Canvas,
}

/// What the project's own text confirms. Lenz looks; Claude's word is never evidence.
pub trait Evidence {
    /// The hand-off `kind` from `from` to `to` happens, at `at` when given: a call passing an argument, a return,
    /// an assignment.
    fn edge(&self, from: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool { let _ = (from, to, at, kind); false }
    /// What `file` declares, in its order; None when Lenz has no index of it.
    fn declared(&self, file: &str) -> Option<Vec<Declared>> { let _ = file; None }
    /// The lines of `from` call `name`, or name it as a value, and mean the one at `to`.
    fn calls(&self, from: &Anchor, to: &Anchor, name: &str) -> bool { let _ = (from, to, name); false }
}

/// No evidence: no way is confirmed.
pub struct NoEvidence;
impl Evidence for NoEvidence {}

/// What Lenz itself knows of a canvas, worked out from the project's text and never from the document's word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// By edge: the project confirms it.
    pub solid: Vec<bool>,
    /// By edge: not confirmed, and it needs no call: it runs on in one function, or goes back to the one that called.
    pub runs: Vec<bool>,
    /// By node; None for one without a place.
    pub fresh: Vec<Option<Fresh>>,
    /// By node, where its lines were and what they said.
    pins: Vec<Option<Pinned>>,
}

/// What Lenz finds of a way it does not confirm.
enum Look {
    /// It needs no call.
    Runs,
    /// It leads into another function that its lines do not call: what is missing.
    Doubt(String),
}

fn version() -> u32 { VERSION }

/// A value as a string, or the number or truth value it is the print of.
fn said<'de, D: Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    Ok(match serde_json::Value::deserialize(d)? {
        serde_json::Value::Null => None,
        serde_json::Value::String(text) => Some(text),
        other => Some(other.to_string()),
    })
}

/// `true` or `false`, in quotes too.
fn truth<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    match said(d)?.as_deref() { Some("true") => Ok(true), None | Some("false") => Ok(false), Some(other) => Err(D::Error::custom(format!("from_run is true or false, not {other}"))) }
}

/// Ids, or one alone.
fn names<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given { One(String), Many(Vec<String>) }
    Ok(match Option::<Given>::deserialize(d)? { None => Vec::new(), Some(Given::One(name)) => vec![name], Some(Given::Many(names)) => names })
}

/// `[8, 21]`, or the one line as `[8]` or `8`.
fn lines<'de, D: Deserializer<'de>>(d: D) -> Result<[u32; 2], D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Given { One(u32), Many(Vec<u32>) }
    match Given::deserialize(d) {
        Ok(Given::One(line)) => Ok([line, line]),
        Ok(Given::Many(lines)) => match (lines.first(), lines.last()) { (Some(&first), Some(&last)) => Ok([first, last]), _ => Err(D::Error::custom("`lines` needs the first and the last line, as [8, 21]")) },
        Err(_) => Err(D::Error::custom("`lines` needs the first and the last line, as [8, 21]")),
    }
}

/// The document itself, or its JSON as one string, which some models send.
fn document<'de, D: Deserializer<'de>>(d: D) -> Result<Canvas, D::Error> {
    struct Either;
    impl<'de> serde::de::Visitor<'de> for Either {
        type Value = Canvas;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str("a canvas document") }
        fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Canvas, E> { serde_json::from_str(text).map_err(E::custom) }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, map: M) -> Result<Canvas, M::Error> { Canvas::deserialize(serde::de::value::MapAccessDeserializer::new(map)) }
    }
    d.deserialize_any(Either)
}

/// A canvas Lenz did not accept: the first things to fix, each prefixed by the field it is about, and how many there are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal { pub problems: Vec<String>, pub count: usize }

impl Refusal {
    pub fn one(why: String) -> Refusal { Refusal { problems: vec![brief(why)], count: 1 } }
}

fn brief(why: String) -> String { match why.char_indices().nth(PROBLEM) { Some((at, _)) => format!("{}…", why.get(..at).unwrap_or_default()), None => why } }


impl std::fmt::Display for Refusal {
    /// The text Claude receives as the tool's error.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(f, "Lenz did not accept this canvas. Fix these and show it again:")?;
        for problem in &self.problems { writeln!(f, "- {problem}")?; }
        if self.count > self.problems.len() { writeln!(f, "- and {} more", self.count - self.problems.len())?; }
        Ok(())
    }
}

/// Problems found while checking one canvas: the first ones, and how many.
#[derive(Default)]
struct Problems { first: Vec<String>, count: usize }

impl Problems {
    fn add(&mut self, place: &str, problem: impl std::fmt::Display) {
        self.count += 1;
        if self.first.len() < MAX_PROBLEMS { self.first.push(brief(format!("{place}: {problem}"))); }
    }

    /// `text` is present, on one line and at most `max` characters long.
    fn text(&mut self, place: &str, text: &str, max: usize) {
        let count = text.chars().count();
        if text.trim().is_empty() { self.add(place, "must not be empty"); }
        else if count > max { self.add(place, format!("{count} characters; keep it to {max}")); }
        else if text.contains('\n') { self.add(place, "keep it to one line"); }
    }

    fn finish<T>(self, what: T) -> Result<T, Refusal> { if self.count == 0 { Ok(what) } else { Err(Refusal { problems: self.first, count: self.count }) } }
}

/// The JSON schema of [`Drawing`], every definition inlined: models follow a flat schema best.
#[cfg(any(unix, test))]
pub(crate) fn schema() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::draft07().with(|s| { s.inline_subschemas = true; }).into_generator();
    let mut schema = generator.into_root_schema_for::<Drawing>().to_value();
    if let Some(object) = schema.as_object_mut() { object.remove("$schema"); object.remove("definitions"); }
    schema
}

fn parse<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, Refusal> {
    if text.len() > MAX_BYTES { return Err(Refusal::one(format!("the canvas is {} KiB; keep it under {} KiB", text.len() / 1024, MAX_BYTES / 1024))); }
    serde_json::from_str(text).map_err(|e| Refusal::one(format!("the JSON does not match the schema: {e}")))
}

/// Reads and checks the arguments of `show`, and pins what they link to. Every problem is listed at once.
pub fn check(arguments: &str, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Drawing, Refusal> {
    let mut drawing: Drawing = parse(arguments)?;
    let mut problems = Problems::default();
    if drawing.id.is_empty() || drawing.id.len() > ID || !drawing.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        problems.add("id", format!("use 1 to {ID} letters, digits, - or _"));
    }
    examine(&mut drawing.canvas, &mut problems, Some(Places { snapshot, evidence, files: HashMap::new() }));
    problems.finish(drawing)
}

/// Reads a canvas's file, which may come from anyone. The code it links to may have changed or be gone since it was saved, which
/// [`Canvas::checked`] finds; a place outside the project refuses it. Its values are examples, whatever it says: nobody saw a run.
pub fn read(text: &str) -> Result<Canvas, Refusal> {
    let (mut canvas, mut problems) = (parse(text.trim_start_matches('\u{feff}'))?, Problems::default());
    examine(&mut canvas, &mut problems, None);
    for node in &mut canvas.nodes { node.from_run = false; }
    problems.finish(canvas)
}

/// Every problem of the document itself, and with `places` of what it links to, which then has to be there.
fn examine(canvas: &mut Canvas, problems: &mut Problems, mut places: Option<Places>) {
    if canvas.version != VERSION { problems.add("version", format!("this Lenz draws version {VERSION}, not {}", canvas.version)); }
    match canvas.shape {
        Shape::Steps | Shape::Map => {}
        Shape::Code => problems.add("shape", "code is not drawn yet; draw it as steps"),
    }
    problems.text("title", &canvas.title, usize::MAX);
    if canvas.nodes.is_empty() { problems.add("nodes", "a canvas needs at least one stop"); }
    let crowded = problems.count;
    if canvas.nodes.len() > MAX_NODES { problems.add("nodes", format!("{} stops; a canvas holds at most {MAX_NODES} and reads well up to 25", canvas.nodes.len())); }
    if canvas.edges.len() > MAX_EDGES { problems.add("edges", format!("{} ways; a canvas holds at most {MAX_EDGES}", canvas.edges.len())); }
    if problems.count > crowded { return; }

    let mut pin = |at: &mut At, place: String, problems: &mut Problems| if inside(at, &place, problems) && let Some(places) = &mut places { places.pin(at, &place, problems); };
    let mut ids: HashMap<String, usize> = HashMap::new();
    for (i, node) in canvas.nodes.iter_mut().enumerate() {
        let place = format!("nodes[{i}]");
        problems.text(&format!("{place}.id"), &node.id, ID);
        if ids.insert(node.id.clone(), i).is_some() { problems.add(&format!("{place}.id"), format!("{} is used by another node", node.id)); }
        if node.kind == Kind::Group { problems.add(&format!("{place}.kind"), "groups are not drawn yet; give each stop a node of its own"); }
        if [&node.title, &node.text].into_iter().flatten().all(|t| t.trim().is_empty()) { problems.add(&place, "a stop needs a title or a text"); }
        for code in node.code.iter_mut().chain(node.differs.values_mut().filter_map(|d| d.code.as_mut())) { if !code.text.contains('\n') { code.text = code.text.replace("\\n", "\n"); } }
        if let Some(at) = &mut node.at { pin(at, format!("{place}.at"), problems); }
    }
    if let Some(asked) = &canvas.asked && !ids.contains_key(asked) { problems.add("asked", format!("{asked} is not a node's id")); }
    let before = problems.count;
    if canvas.lines.len() > MAX_LINES { problems.add("lines", format!("{} lines; a map holds at most {MAX_LINES} and reads well with 2 to 5", canvas.lines.len())); }
    else {
        for (i, line) in canvas.lines.iter().enumerate() {
            problems.text(&format!("lines[{i}].id"), &line.id, ID);
            if canvas.lines.iter().take(i).any(|l| l.id == line.id) { problems.add(&format!("lines[{i}].id"), format!("{} is used by another line", line.id)); }
            if let Some(label) = &line.label { problems.text(&format!("lines[{i}].label"), label, LINE_LABEL); }
        }
    }
    // With the lines themselves wrong, what each way says of them can wait.
    let lines: Vec<&str> = if problems.count > before { Vec::new() } else { canvas.lines.iter().map(|l| l.id.as_str()).collect() };
    // Forgotten on one way, the line is asked for there; on several, once for all.
    let (ways, unnamed) = (canvas.edges.len(), canvas.edges.iter().filter(|e| e.line.is_none()).count());
    if lines.len() > 1 && unnamed > 1 { problems.add("edges", format!("{unnamed} of {ways} do not say which `line` they are on; write {} on each, or leave `lines` out", lines.join(" or "))); }
    for (i, edge) in canvas.edges.iter_mut().enumerate() {
        let place = format!("edges[{i}]");
        for (field, id) in [("from", &edge.from), ("to", &edge.to)] {
            if !ids.contains_key(id) { problems.add(&format!("{place}.{field}"), format!("{id} is not a node's id")); }
        }
        if edge.from == edge.to { problems.add(&place, format!("it goes from {} to itself; leave it out, or say it in the stop's text", edge.from)); }
        match &edge.line {
            None if lines.len() > 1 && unnamed == 1 => problems.add(&format!("{place}.line"), format!("say which line it is on: {}", lines.join(", "))),
            Some(line) if !lines.is_empty() && !lines.contains(&line.as_str()) => problems.add(&format!("{place}.line"), format!("{line} is not one of the lines: {}", lines.join(", "))),
            _ => {}
        }
        if let Some(at) = &mut edge.at { pin(at, format!("{place}.at"), problems); }
    }
    states::examine(canvas, problems);
}

/// Whether `at` can be a place of the project at all.
fn inside(at: &At, place: &str, problems: &mut Problems) -> bool {
    let (file, [start, end], before) = (&at.file, at.lines, problems.count);
    let in_file = format!("{place}.file");
    if !project_relative(file) { problems.add(&in_file, outside(file)); }
    else if file.split('/').any(|part| part.eq_ignore_ascii_case(".git")) { problems.add(&in_file, format!("{file} belongs to Git; link the project's own files")); }
    else if start == 0 { problems.add(place, "lines count from 1"); }
    else if end < start { problems.add(place, "the last line comes before the first"); }
    else if end > MAX_LINE { problems.add(place, format!("no file has {end} lines")); }
    problems.count == before
}

/// The files the places of one canvas are in, each read and asked about once.
struct Places<'a> {
    snapshot: &'a dyn Snapshot,
    evidence: &'a dyn Evidence,
    files: HashMap<String, Option<Read>>,
}

struct Read { text: Arc<str>, declared: Option<Vec<Declared>> }

/// A declaration of a file: what a place's `name` may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    /// With its owner first: `Toolbox::run`.
    pub name: String,
    pub lines: Lines,
    /// A constant has no inside: lines may run over it.
    pub constant: bool,
}

impl Places<'_> {
    /// Checks that `at` is there and in what it names, and writes the hash of its lines.
    fn pin(&mut self, at: &mut At, place: &str, problems: &mut Problems) {
        let file = &at.file;
        let (snapshot, evidence) = (self.snapshot, self.evidence);
        let Some(Read { text, declared }) = self.files.entry(file.clone()).or_insert_with(|| snapshot.text(file).map(|text| Read { text, declared: evidence.declared(file) })) else {
            return problems.add(&format!("{place}.file"), not_there(file));
        };
        let lines: Vec<&str> = text.lines().collect();
        let [start, end] = at.lines;
        let Some(held) = span(&lines, start, end) else {
            return problems.add(place, format!("{file} has {} lines", lines.len()));
        };
        at.hash = Some(kept_hash(&lines, held));
        if let (Some(name), Some(declared)) = (&at.name, declared) && let Some((field, problem)) = misplaced(name, at.lines, &lines, declared, file) { problems.add(&format!("{place}{field}"), problem); }
    }
}

/// `Cart.total()`, `Cart::total` and `Cart#total` as their parts.
fn parts(name: &str) -> Vec<&str> {
    name.trim().trim_end_matches("()").split([':', '.', '#']).flat_map(|p| p.split("->")).map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// What is wrong with calling `start..=end` of a file a part of `name`, with the field it is about: nothing when they hold the
/// beginning of that declaration, or begin in it and do not run on into another one.
fn misplaced(name: &str, [start, end]: [u32; 2], lines: &[&str], declared: &[Declared], file: &str) -> Option<(&'static str, String)> {
    let wanted = parts(name);
    let last = wanted.last()?;
    let is = |d: &Declared| {
        let have = parts(&d.name);
        // `tools::parse` is the file's `parse`, unless the file has a `tools` of its own.
        let longer = || wanted.ends_with(&have) && wanted.len().checked_sub(have.len() + 1).and_then(|i| wanted.get(i)).is_some_and(|owner| !declared.iter().any(|o| parts(&o.name).last() == Some(owner)));
        have.ends_with(&wanted) || !have.is_empty() && longer()
    };
    let size = |d: &&Declared| d.lines.end - d.lines.start;
    let touches = |d: &Declared| d.lines.start <= end && start <= d.lines.end;
    let mut named = declared.iter().filter(|d| is(d)).peekable();
    let first = named.peek().copied();
    let (which, are) = if start == end { (format!("line {start}"), "is") } else { (format!("lines {start}-{end}"), "are") };
    let mut runs_on = None;
    for m in named.filter(|m| touches(m)) {
        if start <= m.lines.start { return None; }
        let into = declared.iter().filter(|d| !d.constant && touches(d) && d.lines.start > m.lines.end && !is(d)).min_by_key(|d| d.lines.start)?;
        runs_on.get_or_insert_with(|| format!("{which} run from {} into {}; keep to one of them", m.name, into.name));
    }
    if let Some(problem) = runs_on { return Some(("", problem)); }
    let short = short_name(name);
    if !declared.iter().any(|d| parts(&d.name).last() == Some(last)) && span(lines, start, end)?.iter().any(|l| mentions(l, short)) { return None; }
    let around = |line: u32| declared.iter().filter(|d| d.lines.start <= line && line <= d.lines.end).min_by_key(size);
    Some(match (around(start).or_else(|| around(end)), first) {
        (Some(d), _) => ("", format!("{which} {are} in {}, not {name}", d.name)),
        (None, Some(m)) => ("", format!("{which} {are} in no function or type; {name} is on lines {}-{}", m.lines.start, m.lines.end)),
        (None, None) => (".name", format!("{name} is not written on {which}; {}", written(lines, short, file))),
    })
}

impl At {
    fn anchor(&self, symbol: Option<&str>) -> Anchor { Anchor { file: self.file.clone(), start: self.lines[0], end: self.lines[1], symbol: symbol.map(str::to_owned) } }
}

impl Node {
    /// The name whose value the stop is about.
    fn symbol(&self) -> Option<&str> { self.title.as_deref().map(short_name) }
    /// What a call of this stop's code names.
    fn called(&self) -> Option<&str> {
        self.at.as_ref()?.name.as_deref().or(self.title.as_deref()).map(|name| name.trim().trim_end_matches("()"))
    }
}

impl Canvas {
    /// What its file says: [`read`] gives the same canvas back.
    pub fn text(&self) -> String { serde_json::to_string_pretty(self).map(|text| text + "\n").unwrap_or_default() }

    /// What Save As writes: without the values from a run, which may be real data, and how many stops lose theirs.
    pub fn to_save(&self) -> (Canvas, usize) {
        let (mut canvas, mut without) = (self.clone(), 0);
        for node in canvas.nodes.iter_mut().filter(|n| n.from_run) {
            without += usize::from(node.valued());
            (node.value, node.before, node.after, node.from_run) = (None, None, None, false);
        }
        (canvas, without)
    }

    /// What the project confirms of this canvas now. Lines that moved since it was drawn are read where they are.
    pub fn checked(&self, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Checked {
        let mut check = Check::new(snapshot);
        let (pins, fresh): (Vec<_>, Vec<_>) = self.nodes.iter().map(|node| {
            let Some(at) = &node.at else { return (None, None) };
            match check.adopt(&at.anchor(None), at.hash.as_deref()) { Some((pin, fresh)) => (Some(pin), Some(fresh)), None => (None, Some(Fresh::Stale)) }
        }).unzip();
        let now = |anchor: Anchor, fresh: Option<Fresh>| match fresh { Some(Fresh::Moved { start, end }) => Anchor { start, end, ..anchor }, _ => anchor };
        let stop = |id: &str| self.nodes.iter().zip(&fresh).find(|(n, _)| n.id == id);
        let solid = self.edges.iter().map(|edge| {
            if !self.holds(edge, 0) { return false; }
            let (Some((from, its)), Some((to, theirs))) = (stop(&edge.from), stop(&edge.to)) else { return false };
            let (Some(a), Some(b)) = (&from.at, &to.at) else { return false };
            let place = edge.at.as_ref().map(|at| now(at.anchor(None), check.adopt(&at.anchor(None), at.hash.as_deref()).map(|found| found.1)));
            edge.kind.is_some_and(|kind| evidence.edge(&now(a.anchor(from.symbol()), *its), &now(b.anchor(to.symbol()), *theirs), place.as_ref(), kind))
                || to.called().is_some_and(|name| evidence.calls(place.as_ref().unwrap_or(&now(a.anchor(None), *its)), &now(b.anchor(None), *theirs), name))
        }).collect::<Vec<bool>>();
        let runs = self.looked(&solid, snapshot, evidence).iter().map(|look| matches!(look, Some(Look::Runs))).collect();
        Checked { solid, runs, fresh, pins }
    }

    /// The ways to look at again, each with what is missing: those that lead from one function into another one that is not
    /// named on their line, nor its type, by whose name a constructor is called. Not a way back to the function that called, and
    /// none where Lenz cannot tell the functions. What is named there is no doubt, even if Lenz cannot tell which one is meant.
    pub fn doubts(&self, checked: &Checked, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Vec<String> {
        self.looked(&checked.solid, snapshot, evidence).into_iter().filter_map(|look| match look { Some(Look::Doubt(said)) => Some(said), _ => None }).collect()
    }

    /// By edge, what Lenz finds of a way of the first state it does not confirm; None where it cannot tell.
    fn looked(&self, solid: &[bool], snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Vec<Option<Look>> {
        let mut files: HashMap<&str, Option<Vec<Declared>>> = HashMap::new();
        for at in self.nodes.iter().filter_map(|n| n.at.as_ref()).chain(self.edges.iter().filter_map(|e| e.at.as_ref())) {
            files.entry(&at.file).or_insert_with(|| evidence.declared(&at.file));
        }
        // The function or type around the last line of a place, which may begin with the comment above it.
        let around = |at: &At| files.get(at.file.as_str())?.as_ref().map(|all| {
            all.iter().filter(|d| !d.constant && d.lines.start <= at.lines[1] && at.lines[1] <= d.lines.end).min_by_key(|d| d.lines.end - d.lines.start)
        });
        let holds = |a: &Declared, b: &Declared| a.lines.start <= b.lines.start && b.lines.end <= a.lines.end;
        let stop = |id: &str| self.nodes.iter().find(|n| n.id == id);
        let said = |node: &Node| node.title.clone().or_else(|| node.at.as_ref()?.name.clone()).unwrap_or_else(|| node.id.clone());
        self.edges.iter().enumerate().map(|(i, edge)| {
            if solid.get(i).copied().unwrap_or(false) || !self.holds(edge, 0) { return None; }
            let (from, to) = (stop(&edge.from)?, stop(&edge.to)?);
            let (leads, next) = (edge.at.as_ref().or(from.at.as_ref())?, to.at.as_ref()?);
            from.at.as_ref()?;
            let (here, there) = (around(leads)?, around(next)??);
            if leads.file == next.file && here.is_some_and(|here| holds(here, there) || holds(there, here)) { return Some(Look::Runs); }
            let names = |file: &str, [start, end]: [u32; 2], name: &str| Some(span(&snapshot.text(file)?.lines().collect::<Vec<_>>(), start, end)?.iter().any(|l| parts(name).iter().any(|part| mentions(l, part))));
            let [start, end] = leads.lines;
            if names(&leads.file, leads.lines, &there.name)? { return None; }
            if let Some(here) = here && names(&next.file, [there.lines.start, there.lines.end], &here.name)? { return Some(Look::Runs); }
            let which = if start == end { format!("line {start}") } else { format!("lines {start}-{end}") };
            Some(Look::Doubt(format!("edges[{i}], {} to {}: no call of {} on {which} of {}", said(from), said(to), short_name(&there.name), leads.file)))
        }).collect()
    }

    /// Brings what `known` says of the stops up to date with edits to the files `of` names.
    pub fn refresh(&self, known: &mut Checked, of: &dyn Fn(&str) -> bool, snapshot: &dyn Snapshot) {
        let mut check = Check::new(snapshot);
        for (pin, fresh) in known.pins.iter().zip(&mut known.fresh) {
            if let Some(pin) = pin && of(&pin.anchor.file) { *fresh = Some(check.of(pin)); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anchor::tests::Files;
    use serde_json::{Value as Json, json};

    const CART: &str = "\
LIMIT = 10

class Cart:
    def add(self, sku, qty):
        capped = min(qty, LIMIT)
        self.lines.append((sku, capped))

    # What the cart costs.
    def total(self):
        return sum(price(s) * q for s, q in self.lines)

def price(sku):
    return PRICES[sku]
";
    const CHECKOUT: &str = "\
def checkout(cart):
    amount = cart.total()
    charge(amount)
    return amount
";

    pub(super) fn files() -> Files { Files::new(&[("shop/cart.py", CART), ("shop/checkout.py", CHECKOUT), (".git/config", "[core]\n")]) }

    /// What an index of the two files above knows, and calls as they are written.
    pub(super) struct Index(pub(super) Files);
    impl Evidence for Index {
        fn edge(&self, from: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool {
            kind == EdgeKind::Assigned && from.symbol.as_deref() == Some("qty") && to.symbol.as_deref() == Some("capped") && at.is_none()
        }
        fn declared(&self, file: &str) -> Option<Vec<Declared>> {
            let d = |name: &str, start, end, constant| Declared { name: name.into(), lines: Lines { start, end }, constant };
            (file == "shop/cart.py").then(|| vec![d("LIMIT", 1, 1, true), d("Cart", 3, 10, false), d("Cart::add", 4, 6, false), d("Cart::total", 9, 10, false), d("price", 12, 13, false)])
        }
        fn calls(&self, from: &Anchor, _: &Anchor, name: &str) -> bool {
            let name = short_name(name);
            let text = self.0.text(&from.file).unwrap();
            text.lines().skip(from.start as usize - 1).take((from.end - from.start + 1) as usize).any(|l| l.contains(&format!("{name}(")))
        }
    }

    fn good() -> Json {
        json!({ "id": "how-checkout", "canvas": {
            "version": 1, "shape": "steps", "title": "How a checkout runs",
            "nodes": [
                { "id": "checkout", "title": "checkout", "at": { "file": "shop/checkout.py", "name": "checkout", "lines": [1, 4] }, "text": "Takes the cart." },
                { "id": "total", "title": "Cart.total", "at": { "file": "shop/cart.py", "name": "Cart.total", "lines": [8, 10] }, "value": "36" },
                { "id": "charged", "kind": "note", "text": "The card is charged." }
            ],
            "edges": [
                { "from": "checkout", "to": "total", "label": "asks for the total", "at": { "file": "shop/checkout.py", "name": "checkout", "lines": [2, 2] } },
                { "from": "total", "to": "charged" }
            ]
        } })
    }

    /// `good()` with `change` made to its canvas.
    fn with(change: impl FnOnce(&mut Json)) -> Json { let mut doc = good(); change(&mut doc["canvas"]); doc }
    pub(super) fn checked(doc: &Json) -> Result<Drawing, Refusal> { check(&doc.to_string(), &files(), &Index(files())) }
    pub(super) fn refused(doc: &Json) -> Vec<String> { checked(doc).expect_err(&doc.to_string()).problems }

    #[test]
    fn a_canvas_of_steps_is_taken_and_its_lines_are_pinned() {
        let drawing = checked(&good()).unwrap();
        assert_eq!((drawing.id.as_str(), drawing.canvas.shape, drawing.canvas.nodes.len(), drawing.canvas.edges.len()), ("how-checkout", Shape::Steps, 3, 2));
        assert_eq!((drawing.canvas.nodes[0].kind, drawing.canvas.nodes[2].kind), (Kind::Code, Kind::Note), "a stop is code unless it says otherwise");
        let at = drawing.canvas.nodes[1].at.as_ref().unwrap();
        assert_eq!(at.hash.as_deref(), Some(crate::anchor::hash(&CART.lines().collect::<Vec<_>>()[7..10]).as_str()));
        assert_eq!(at.hash.as_ref().unwrap().len(), 16);
        assert!(drawing.canvas.edges[0].at.as_ref().unwrap().hash.is_some());
        let again: Canvas = serde_json::from_str(&serde_json::to_string(&drawing.canvas).unwrap()).unwrap();
        assert_eq!(again, drawing.canvas, "written as JSON and read back it is the same");
    }

    #[test]
    fn a_map_with_too_many_or_too_long_lines_is_refused() {
        let map = |lines: Json, on: &str| with(|c| { c["shape"] = json!("map"); c["lines"] = lines; for e in c["edges"].as_array_mut().unwrap() { e["line"] = json!(on); } });
        assert!(checked(&map((0..12).map(|n| json!({ "id": format!("l{n}"), "label": "l".repeat(40) })).collect(), "l3")).is_ok());
        for (lines, on, sentence) in [
            ((0..13).map(|n| json!({ "id": format!("l{n}") })).collect::<Json>(), "l0", "lines: 13 lines; a map holds at most 12 and reads well with 2 to 5"),
            (json!([{ "id": "l".repeat(41) }]), "l", "lines[0].id: 41 characters; keep it to 40"),
            (json!([{ "id": "o", "label": "l".repeat(41) }]), "o", "lines[0].label: 41 characters; keep it to 40"),
            (json!([{ "id": "o" }, { "id": "o" }]), "o", "lines[1].id: o is used by another line"),
        ] { assert_eq!(refused(&map(lines, on)), [sentence]); }
    }

    #[test]
    fn a_canvas_comes_back_from_its_file() {
        let canvas = checked(&good()).unwrap().canvas;
        let text = canvas.text();
        assert!(text.contains("\"version\": 1") && text.ends_with("}\n"), "{text}");
        assert_eq!(read(&text).unwrap(), canvas);
        assert_eq!(read(&format!("\u{feff}{text}")).unwrap(), canvas, "with a byte order mark");
    }

    /// Code goes on changing after a canvas is saved: that refuses nothing, and what was saved says that it changed.
    #[test]
    fn a_file_may_lead_to_code_that_changed_or_is_gone() {
        let mut doc = good()["canvas"].clone();
        (doc["nodes"][0]["at"]["hash"], doc["nodes"][1]["at"]) = (json!("0123456789abcdef"), json!({ "file": "shop/gone.py", "name": "x", "lines": [90, 95] }));
        doc["later"] = json!({ "a field": "of a newer Lenz" });
        let canvas = read(&doc.to_string()).unwrap();
        assert_eq!(canvas.nodes[0].at.as_ref().unwrap().hash.as_deref(), Some("0123456789abcdef"), "it stays as it was saved");
        assert_eq!(canvas.checked(&files(), &Index(files())).fresh, [Some(Fresh::Stale), Some(Fresh::Stale), None]);
    }

    /// The code of a branch comes back with the branch.
    #[test]
    fn a_stop_without_its_code_finds_it_again() {
        let canvas = checked(&good()).unwrap().canvas;
        let mut known = canvas.checked(&Files::default(), &Index(files()));
        assert_eq!(known.fresh, [Some(Fresh::Stale), Some(Fresh::Stale), None]);
        canvas.refresh(&mut known, &|file| file == "shop/cart.py", &files());
        assert_eq!(known.fresh, [Some(Fresh::Stale), Some(Fresh::Current), None]);
    }

    #[test]
    fn a_file_leads_nowhere_outside_the_project() {
        let refused = |change: &dyn Fn(&mut Json)| { let mut doc = good()["canvas"].clone(); change(&mut doc); read(&doc.to_string()).expect_err(&doc.to_string()).problems.join("; ") };
        for file in ["../secrets.txt", "/etc/passwd", "a/../../b", ".git/config", "lib/.GIT/hooks/x", ""] {
            for place in ["nodes", "edges"] {
                let why = refused(&|c| c[place][0]["at"]["file"] = json!(file));
                assert!(why.starts_with(&format!("{place}[0].at.file: ")), "{file}: {why}");
            }
        }
        for (lines, why) in [([0, 2], "lines count from 1"), ([5, 2], "the last line comes before the first"), ([1, u32::MAX], "no file has 4294967295 lines")] {
            assert_eq!(refused(&|c| c["nodes"][0]["at"]["lines"] = json!(lines)), format!("nodes[0].at: {why}"));
        }
        assert_eq!(refused(&|c| c["version"] = json!(2)), "version: this Lenz draws version 1, not 2");
        assert!(refused(&|c| c["edges"][0]["to"] = json!("nobody")).contains("nobody is not a node's id"));
        assert!(read("not a canvas").is_err() && read("").is_err());
        assert!(read(&" ".repeat(MAX_BYTES + 1)).unwrap_err().problems[0].contains("keep it under"));
    }

    #[test]
    fn each_refusal_says_what_to_do() {
        let node = |i: usize, node: Json| with(|c| c["nodes"][i] = node);
        let place = |name: &str, lines: [u32; 2]| node(1, json!({ "id": "total", "title": "t", "at": { "file": "shop/cart.py", "name": name, "lines": lines } }));
        let table: Vec<(Json, &str)> = vec![
            (with(|c| c["version"] = json!(2)), "version: this Lenz draws version 1, not 2"),
            (with(|c| c["shape"] = json!("code")), "shape: code is not drawn yet; draw it as steps"),
            (node(2, json!({ "id": "charged", "kind": "group", "title": "Paying" })), "nodes[2].kind: groups are not drawn yet; give each stop a node of its own"),
            (node(2, json!({ "id": "charged", "title": " " })), "nodes[2]: a stop needs a title or a text"),
            (place("price", [4, 6]), "nodes[1].at: lines 4-6 are in Cart::add, not price"),
            (place("Cart.add", [12, 12]), "nodes[1].at: line 12 is in price, not Cart.add"),
            (place("Cart.add", [2, 2]), "nodes[1].at: line 2 is in no function or type; Cart.add is on lines 4-6"),
            (place("Shelf.add", [4, 6]), "nodes[1].at: lines 4-6 are in Cart::add, not Shelf.add"),
            (place("refund", [4, 6]), "nodes[1].at: lines 4-6 are in Cart::add, not refund"),
            (place("refund", [11, 11]), "nodes[1].at.name: refund is not written on line 11; it is not in shop/cart.py"),
            (place("Cart.add", [5, 10]), "nodes[1].at: lines 5-10 run from Cart::add into Cart::total; keep to one of them"),
            (place("Cart.total", [10, 13]), "nodes[1].at: lines 10-13 run from Cart::total into price; keep to one of them"),
            (place("Cart.total", [200, 210]), "nodes[1].at: shop/cart.py has 13 lines"),
            (place("Cart.total", [0, 2]), "nodes[1].at: lines count from 1"),
            (place("Cart.total", [9, 8]), "nodes[1].at: the last line comes before the first"),
            (with(|c| c["edges"][1]["to"] = json!("totl")), "edges[1].to: totl is not a node's id"),
            (with(|c| c["edges"][1]["from"] = json!("totl")), "edges[1].from: totl is not a node's id"),
            (with(|c| c["asked"] = json!("totl")), "asked: totl is not a node's id"),
            (node(2, json!({ "id": "total", "text": "x" })), "nodes[2].id: total is used by another node"),
            (with(|c| c["edges"][1]["to"] = json!("total")), "edges[1]: it goes from total to itself; leave it out, or say it in the stop's text"),
            (with(|c| { c["lines"] = json!([{ "id": "order" }, { "id": "money" }]); c["edges"][0]["line"] = json!("order"); }), "edges[1].line: say which line it is on: order, money"),
            (with(|c| { c["lines"] = json!([{ "id": "order" }, { "id": "money" }]); c["edges"][0]["line"] = json!("order"); c["edges"][1]["line"] = json!("cash"); }),
                "edges[1].line: cash is not one of the lines: order, money"),
            (with(|c| c["lines"] = json!([{ "id": "order" }, { "id": "money" }])), "edges: 2 of 2 do not say which `line` they are on; write order or money on each, or leave `lines` out"),
            (with(|c| c["nodes"] = (0..121).map(|i| json!({ "id": format!("n{i}"), "text": "x" })).collect()), "nodes: 121 stops; a canvas holds at most 120 and reads well up to 25"),
            (with(|c| c["edges"] = (0..241).map(|_| json!({ "from": "checkout", "to": "total" })).collect()), "edges: 241 ways; a canvas holds at most 240"),
            (with(|c| c["nodes"] = json!([])), "nodes: a canvas needs at least one stop"),
            (with(|c| c["title"] = json!("")), "title: must not be empty"),
            ({ let mut d = good(); d["id"] = json!("how it runs"); d }, "id: use 1 to 40 letters, digits, - or _"),
            ({ let mut d = good(); d["id"] = json!(""); d }, "id: use 1 to 40 letters, digits, - or _"),
            ({ let mut d = good(); d["id"] = json!("x".repeat(41)); d }, "id: use 1 to 40 letters, digits, - or _"),
        ];
        for (doc, sentence) in table {
            let problems = refused(&doc);
            assert!(problems.iter().any(|p| p == sentence), "{sentence}\n got {problems:?}");
        }
        let all = refused(&with(|c| { c["shape"] = json!("code"); c["asked"] = json!("totl"); }));
        assert_eq!(all.len(), 2, "everything there is to fix is said at once: {all:?}");
        let big = with(|c| c["nodes"][0]["text"] = json!("x".repeat(MAX_BYTES)));
        assert_eq!(refused(&big), ["the canvas is 1024 KiB; keep it under 1024 KiB"]);
        assert!(checked(&good()).is_ok() && check("{", &files(), &NoEvidence).unwrap_err().to_string().starts_with("Lenz did not accept this canvas. Fix these and show it again:\n- "));
        let many = { let mut all = Problems::default(); for i in 1..=23 { all.add("here", format!("p{i}")); } all.finish(()).unwrap_err().to_string() };
        assert!(many.contains("- here: p20\n- and 3 more\n") && !many.contains("p21"));
    }

    #[test]
    fn a_place_defines_its_name_or_lies_in_it() {
        for (name, lines) in [("Cart.total", [8, 10]), ("Cart.total", [5, 10]), ("Cart.total", [9, 13]), ("Cart.total", [10, 11]), ("total", [9, 11]), ("Cart", [3, 10]), ("Cart", [5, 5]), ("Cart.add", [3, 6]), ("shop.cart.price()", [12, 13]), ("LIMIT", [1, 2]),
            ("Cart", [1, 4]), ("capped", [5, 5]), ("sum", [10, 10])] {
            let doc = with(|c| c["nodes"][1]["at"] = json!({ "file": "shop/cart.py", "name": name, "lines": lines }));
            assert!(checked(&doc).is_ok(), "{name} {lines:?}: {:?}", checked(&doc));
        }
        let unknown = with(|c| c["nodes"][0]["at"] = json!({ "file": "shop/checkout.py", "name": "nobody", "lines": [1, 2] }));
        assert!(checked(&unknown).is_ok(), "a file Lenz has no index of is not judged by names");
    }

    #[test]
    fn forgiven_forms_mean_the_same() {
        let plain = with(|c| { c["nodes"][1]["value"] = json!("12"); c["nodes"][1]["at"]["lines"] = json!([9, 9]); c["nodes"][2]["code"] = json!({ "language": "python", "text": "a\nb" }); });
        let plain = checked(&plain).unwrap();
        let loose = with(|c| {
            c.as_object_mut().unwrap().remove("version");
            c["nodes"][1]["value"] = json!(12);
            c["nodes"][1]["before"] = Json::Null;
            c["nodes"][1]["at"]["lines"] = json!([9]);
            c["nodes"][1]["colour"] = json!("red");
            c["nodes"][2]["code"] = json!({ "language": "python", "text": "a\\nb" });
        });
        assert_eq!(checked(&loose).unwrap().canvas, plain.canvas);
        let text = json!({ "id": "how-checkout", "canvas": loose["canvas"].to_string() });
        assert_eq!(checked(&text).unwrap().canvas, plain.canvas, "the document as one JSON string");
        let values = checked(&with(|c| { c["nodes"][1]["before"] = json!(false); c["nodes"][1]["after"] = json!(1.5); })).unwrap();
        assert_eq!((values.canvas.nodes[1].before.as_deref(), values.canvas.nodes[1].after.as_deref()), (Some("false"), Some("1.5")));
        let kept = checked(&with(|c| c["nodes"][2]["code"] = json!({ "language": "c", "text": "puts(\"a\\n\");\nexit(0);" }))).unwrap();
        assert_eq!(kept.canvas.nodes[2].code.as_ref().unwrap().text, "puts(\"a\\n\");\nexit(0);", "an escape in code that has real lines is the code's own");
    }

    #[test]
    fn a_track_is_solid_only_where_the_call_or_the_hand_off_is_written() {
        let solid = |doc: &Json| checked(doc).unwrap().canvas.checked(&files(), &Index(files())).solid;
        assert_eq!(solid(&good()), [true, false], "the call is at its `at`; a note has no code to confirm");
        let elsewhere = with(|c| c["edges"][0]["at"]["lines"] = json!([3, 3]));
        assert_eq!(solid(&elsewhere), [false, false], "line 3 does not call total");
        let from_the_stop = with(|c| { c["edges"][0].as_object_mut().unwrap().remove("at"); });
        assert_eq!(solid(&from_the_stop), [true, false], "without `at`, the first stop's own lines are read");
        let handed = with(|c| {
            c["nodes"] = json!([{ "id": "qty", "title": "qty", "at": { "file": "shop/cart.py", "lines": [4, 4] } }, { "id": "capped", "title": "self.capped", "at": { "file": "shop/cart.py", "lines": [5, 5] } }]);
            c["edges"] = json!([{ "from": "qty", "to": "capped", "kind": "assigned" }, { "from": "qty", "to": "capped", "kind": "passed" }]);
        });
        assert_eq!(solid(&handed), [true, false], "the value is assigned there, and not passed");
        assert_eq!(checked(&good()).unwrap().canvas.checked(&files(), &NoEvidence).solid, [false, false]);
    }

    #[test]
    fn a_way_into_another_function_without_its_call_is_in_doubt() {
        /// Knows what the files declare; of the calls it finds only those it is told to.
        struct Known(bool);
        impl Evidence for Known {
            fn declared(&self, file: &str) -> Option<Vec<Declared>> {
                Index(files()).declared(file).or_else(|| (file == "shop/checkout.py").then(|| vec![Declared { name: "checkout".into(), lines: Lines { start: 1, end: 4 }, constant: false }]))
            }
            fn calls(&self, from: &Anchor, to: &Anchor, name: &str) -> bool { self.0 && Index(files()).calls(from, to, name) }
        }
        let doubts_by = |doc: &Json, evidence: &dyn Evidence| { let canvas = checked(doc).unwrap().canvas; canvas.doubts(&canvas.checked(&files(), evidence), &files(), evidence) };
        let doubts = |doc: &Json| doubts_by(doc, &Known(true));
        let none: [String; 0] = [];
        assert_eq!(doubts(&good()), none, "the call is there, and the note has no code");
        let wrong = |line: u32| with(|c| c["edges"][0]["at"]["lines"] = json!([line, line]));
        assert_eq!(doubts(&wrong(3)), ["edges[0], checkout to Cart.total: no call of total on line 3 of shop/checkout.py"]);
        let without = with(|c| { c["nodes"][0]["at"]["lines"] = json!([3, 4]); c["edges"][0].as_object_mut().unwrap().remove("at"); });
        assert_eq!(doubts(&without), ["edges[0], checkout to Cart.total: no call of total on lines 3-4 of shop/checkout.py"], "without `at`, the first stop's own lines");
        assert_eq!(doubts_by(&good(), &NoEvidence), none, "Lenz cannot tell in which function a line is");
        assert_eq!(doubts_by(&good(), &Known(false)), none, "the call is written there, and Lenz cannot tell which total it means");
        let (canvas, mut project) = (checked(&wrong(3)).unwrap().canvas, files());
        project.edit("shop/checkout.py", "charge(amount)", "Cart(amount)");
        assert_eq!(canvas.doubts(&canvas.checked(&project, &NoEvidence), &project, &Known(false)), none, "a constructor is called by its type's name");

        // Two stops, on those lines of those files.
        let way = |from: (&str, [u32; 2]), to: (&str, [u32; 2])| with(|c| {
            c["nodes"] = json!([{ "id": "a", "title": "First", "at": { "file": from.0, "lines": from.1 } }, { "id": "b", "title": "Second", "at": { "file": to.0, "lines": to.1 } }]);
            c["edges"] = json!([{ "from": "a", "to": "b" }]);
        });
        let (cart, checkout) = ("shop/cart.py", "shop/checkout.py");
        assert_eq!(doubts(&way((cart, [5, 5]), (cart, [6, 6]))), none, "inside one function nothing is called");
        assert_eq!(doubts(&way((cart, [3, 3]), (cart, [8, 10]))), none, "a class and its method");
        assert_eq!(doubts(&way((cart, [5, 5]), (cart, [13, 13]))), ["edges[0], First to Second: no call of price on line 5 of shop/cart.py"]);
        assert_eq!(doubts(&way((cart, [10, 10]), (cart, [12, 13]))), none, "line 10 calls price, though the stop does not name it");
        assert_eq!(doubts(&way((cart, [13, 13]), (cart, [10, 10]))), none, "back to the function that called");
        assert_eq!(doubts(&way((cart, [10, 10]), (cart, [1, 1]))), none, "a constant is no function");
        assert_eq!(doubts_by(&way((cart, [10, 10]), (checkout, [3, 3])), &Index(files())), none, "nothing is known of that file");

        // A way Lenz does not confirm that needs no call runs on: drawn thin and solid, never hollow.
        let runs = |doc: &Json| { let canvas = checked(doc).unwrap().canvas; canvas.checked(&files(), &Known(true)).runs };
        assert_eq!(runs(&way((cart, [5, 5]), (cart, [6, 6]))), [true], "inside one function");
        assert_eq!(runs(&way((cart, [3, 3]), (cart, [8, 10]))), [true], "a class and its method");
        assert_eq!(runs(&way((cart, [13, 13]), (cart, [10, 10]))), [true], "back to the function that called");
        assert_eq!(runs(&way((cart, [5, 5]), (cart, [13, 13]))), [false], "a doubt");
        assert_eq!(runs(&good()), [false, false], "Lenz confirms the call; the note has no code");
    }

    #[test]
    fn an_edit_marks_only_the_stops_of_that_file() {
        let canvas = checked(&good()).unwrap().canvas;
        let mut project = files();
        let mut known = canvas.checked(&project, &NoEvidence);
        assert_eq!(known.fresh, [Some(Fresh::Current), Some(Fresh::Current), None], "a stop without a place has nothing to go stale");
        project.edit("shop/cart.py", "LIMIT = 10\n", "# The most of one thing.\nLIMIT = 10\n");
        project.edit("shop/checkout.py", "charge(amount)", "charge(cart, amount)");
        canvas.refresh(&mut known, &|file| file == "shop/cart.py", &project);
        assert_eq!(known.fresh, [Some(Fresh::Current), Some(Fresh::Moved { start: 9, end: 11 }), None], "the other file was not asked about");
        canvas.refresh(&mut known, &|_| true, &project);
        assert_eq!(known.fresh[0], Some(Fresh::Stale));
        project.0.remove("shop/cart.py");
        canvas.refresh(&mut known, &|_| true, &project);
        assert_eq!(known.fresh[1], Some(Fresh::Stale), "its file is gone");
        assert_eq!(canvas.checked(&project, &NoEvidence).fresh, known.fresh, "opened afresh, it says the same");
    }

    #[test]
    fn a_kept_canvas_is_checked_where_its_lines_are_now() {
        let canvas = checked(&good()).unwrap().canvas;
        let with = |edits: &[(&str, &str, &str)]| { let mut project = files(); for (file, from, to) in edits { project.edit(file, from, to); } project };
        let solid = |edits: &[(&str, &str, &str)]| canvas.checked(&with(edits), &Index(with(edits))).solid;
        let moved = [("shop/checkout.py", "def checkout(cart):\n", "# Pays.\n\ndef checkout(cart):\n"), ("shop/cart.py", "LIMIT = 10\n", "# The most of one thing.\nLIMIT = 10\n")];
        assert_eq!(solid(&moved), [true, false], "the call and the function stand further down");
        assert_eq!(solid(&[("shop/checkout.py", "cart.total()", "cart.sum()")]), [false, false], "the call is gone");
    }

    #[test]
    fn a_link_into_git_or_out_of_the_project_is_refused() {
        for (file, says) in [("../secret.txt", "is not a path inside the project"), ("/etc/passwd", "is not a path inside the project"), (".git/config", "belongs to Git"), ("shop/.GIT/config", "belongs to Git"), ("shop/gone.py", "is not in the project")] {
            for doc in [with(|c| c["nodes"][0]["at"]["file"] = json!(file)), with(|c| c["edges"][0]["at"]["file"] = json!(file))] {
                let problems = refused(&doc);
                assert!(problems.len() == 1 && problems[0].contains(".at.file: ") && problems[0].contains(says), "{file}: {problems:?}");
            }
        }
    }

    #[test]
    fn a_value_says_that_a_run_printed_it() {
        let from = |said: Json| checked(&with(|c| c["nodes"][1]["from_run"] = said)).map(|d| d.canvas.nodes[1].from_run);
        for (said, means) in [(json!(true), true), (json!("true"), true), (json!(false), false), (json!("false"), false), (json!(null), false)] { assert_eq!(from(said.clone()).unwrap(), means, "{said}"); }
        assert!(from(json!("yes")).unwrap_err().problems[0].contains("from_run is true or false"));
        assert!(!checked(&good()).unwrap().canvas.text().contains("from_run"), "nothing is written of an example");
        assert!(schema().to_string().contains("were printed by a run of this code"));
    }

    #[test]
    fn what_a_run_printed_is_neither_saved_nor_believed_of_a_file() {
        let canvas = checked(&with(|c| {
            (c["nodes"][0]["before"], c["nodes"][0]["after"], c["nodes"][0]["from_run"]) = (json!("1"), json!("2"), json!(true));
            c["nodes"][2]["from_run"] = json!(true);
        })).unwrap().canvas;
        let (saved, without) = canvas.to_save();
        assert_eq!(without, 1, "the note has no value to leave out");
        assert!(!saved.text().contains("from_run") && saved.nodes[0].before.is_none() && saved.nodes[0].after.is_none());
        assert_eq!((saved.nodes[1].value.as_deref(), saved.nodes[0].at == canvas.nodes[0].at), (Some("36"), true), "an example stays, and so does the place");
        // Whoever wrote a file was not seen running anything.
        assert!(canvas.text().contains("from_run"));
        assert!(read(&canvas.text()).unwrap().nodes.iter().all(|n| !n.from_run));
    }

    #[test]
    fn the_schema_offers_only_what_is_drawn() {
        let schema = schema().to_string();
        for absent in ["\"hash\"", "\"group\""] { assert!(!schema.contains(absent), "{absent} in {schema}"); }
        for there in ["\"steps\"", "\"map\"", "\"data\"", "one way through the code", "several things that travel", "\"note\"", "\"lines\"", "\"asked\"", "\"before\"", "\"merged\"", "\"states\"", "\"in\""] { assert!(schema.contains(there), "{there}"); }
    }
}
