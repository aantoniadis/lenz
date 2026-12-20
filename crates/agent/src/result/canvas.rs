//! A canvas: what the Agent draws to show how code works, as a document of meaning only. Lenz lays it out, colours it
//! and works out each time it opens one which parts the project confirms, so a canvas cannot claim that itself.
//! The `steps` of a chat's drawing and those of a Trace are the same document ([`from_lineage`]).
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use super::lineage::Lineage;
use super::{Anchor, Check, Fresh, Lines, Pinned, Problems, Refusal, Snapshot, Value, mentions, project_relative, short_name, written};

pub(super) const WHAT: &str = "canvas";
const VERSION: u32 = 1;
pub const MAX_BYTES: usize = 1 << 20;
pub const MAX_NODES: usize = 120;
pub const MAX_EDGES: usize = 240;
const ID: usize = 40;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    #[schemars(skip)]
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
    #[serde(default)]
    pub shape: Shape,
    pub title: String,
    #[schemars(skip)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub states: Vec<State>,
    /// What travels, when it is more than one thing; the main one first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<Line>,
    /// The id of the stop the question is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub planned: bool,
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
    #[schemars(skip)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recorded: bool,
}

/// A way from one stop to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<EdgeKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<At>,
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
    /// [`hash`] of the lines, written by Lenz.
    #[schemars(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The name whose value the stop is about, written by Lenz for a Trace.
    #[schemars(skip)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
}

/// Code that is not in the project yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Code {
    pub language: String,
    pub text: String,
}

/// `draw_canvas`'s arguments.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Drawing {
    /// A short name for this canvas; drawing again under it replaces the canvas.
    pub id: String,
    #[schemars(with = "Canvas")]
    #[serde(deserialize_with = "document")]
    pub canvas: Canvas,
}

/// What the project's own text confirms. Lenz looks; the Agent's word is never evidence.
pub trait Evidence {
    /// `symbol` is defined or referenced on `anchor`'s lines.
    fn symbol(&self, anchor: &Anchor, symbol: &str) -> bool { let _ = (anchor, symbol); false }
    /// The hand-off `kind` from `from` to `to` happens, at `at` when given: a call passing an argument, a return,
    /// an assignment.
    fn edge(&self, from: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool { let _ = (from, to, at, kind); false }
    fn link(&self, from: &Anchor, to: &Anchor) -> Option<String> { let _ = (from, to); None }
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
    /// By node; None for one without a place.
    pub fresh: Vec<Option<Fresh>>,
    /// By node, where its lines were and what they said.
    pins: Vec<Option<Pinned>>,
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

/// The refusal of a canvas that is sound but cannot be shown.
pub fn refused(why: String) -> Refusal { Refusal { what: WHAT, problems: vec![why] } }

/// Reads and checks `draw_canvas`'s arguments, and pins what they link to. Every problem is listed at once.
pub fn check(arguments: &str, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Drawing, Refusal> {
    let mut drawing: Drawing = super::parse_within(arguments, WHAT, MAX_BYTES)?;
    let (canvas, mut problems) = (&mut drawing.canvas, Problems::default());
    if drawing.id.is_empty() || drawing.id.len() > ID || !drawing.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        problems.add("id", format!("use 1 to {ID} letters, digits, - or _"));
    }
    if canvas.version != VERSION { problems.add("version", format!("this Lenz draws version {VERSION}, not {}", canvas.version)); }
    match canvas.shape {
        Shape::Steps => {}
        Shape::Map => problems.add("shape", "map is not drawn yet; draw it as steps"),
        Shape::Code => problems.add("shape", "code is not drawn yet; draw it as steps"),
    }
    if canvas.states.len() > 1 { problems.add("states", "a canvas shows one state for now; draw the code as it is, and as it will be under a second id"); }
    problems.text("title", &canvas.title, usize::MAX, false);
    if canvas.nodes.is_empty() { problems.add("nodes", "a canvas needs at least one stop"); }
    let crowded = problems.0.len();
    if canvas.nodes.len() > MAX_NODES { problems.add("nodes", format!("{} stops; a canvas holds at most {MAX_NODES} and reads well up to 25", canvas.nodes.len())); }
    if canvas.edges.len() > MAX_EDGES { problems.add("edges", format!("{} ways; a canvas holds at most {MAX_EDGES}", canvas.edges.len())); }
    if problems.0.len() > crowded { return problems.finish(WHAT, drawing); }

    let mut places = Places { snapshot, evidence, files: HashMap::new() };
    let mut ids: HashMap<String, usize> = HashMap::new();
    for (i, node) in canvas.nodes.iter_mut().enumerate() {
        let place = format!("nodes[{i}]");
        problems.text(&format!("{place}.id"), &node.id, ID, false);
        if ids.insert(node.id.clone(), i).is_some() { problems.add(&format!("{place}.id"), format!("{} is used by another node", node.id)); }
        if node.kind == Kind::Group { problems.add(&format!("{place}.kind"), "groups are not drawn yet; give each stop a node of its own"); }
        if node.recorded { problems.add(&format!("{place}.recorded"), "only Lenz marks a value as recorded; leave it out"); }
        if [&node.title, &node.text].into_iter().flatten().all(|t| t.trim().is_empty()) { problems.add(&place, "a stop needs a title or a text"); }
        if let Some(code) = &mut node.code && !code.text.contains('\n') { code.text = code.text.replace("\\n", "\n"); }
        if let Some(at) = &mut node.at { places.pin(at, &format!("{place}.at"), &mut problems); }
    }
    if let Some(asked) = &canvas.asked && !ids.contains_key(asked) { problems.add("asked", format!("{asked} is not a node's id")); }
    let lines: Vec<&str> = canvas.lines.iter().map(|l| l.id.as_str()).collect();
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
        if let Some(at) = &mut edge.at { places.pin(at, &format!("{place}.at"), &mut problems); }
    }
    problems.finish(WHAT, drawing)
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
    /// Checks that `at` is in the project and in what it names, and writes the hash of its lines.
    fn pin(&mut self, at: &mut At, place: &str, problems: &mut Problems) {
        let file = &at.file;
        let in_file = format!("{place}.file");
        if !project_relative(file) { return problems.add(&in_file, super::outside(file)); }
        if file.split('/').any(|part| part.eq_ignore_ascii_case(".git")) { return problems.add(&in_file, format!("{file} belongs to Git; link the project's own files")); }
        let (snapshot, evidence) = (self.snapshot, self.evidence);
        let Some(Read { text, declared }) = self.files.entry(file.clone()).or_insert_with(|| snapshot.text(file).map(|text| Read { text, declared: evidence.declared(file) })) else {
            return problems.add(&in_file, super::not_there(file));
        };
        let lines: Vec<&str> = text.lines().collect();
        let [start, end] = at.lines;
        let Some(span) = super::span(&lines, start, end) else {
            return problems.add(place, if start == 0 { "lines count from 1".into() } else if end < start { "the last line comes before the first".into() } else { format!("{file} has {} lines", lines.len()) });
        };
        at.hash = Some(super::kept_hash(&lines, span));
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
    if !declared.iter().any(|d| parts(&d.name).last() == Some(last)) && super::span(lines, start, end)?.iter().any(|l| mentions(l, short)) { return None; }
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
    fn symbol(&self) -> Option<&str> { self.at.as_ref()?.symbol.as_deref().or_else(|| self.title.as_deref().map(short_name)) }
    /// What a call of this stop's code names. A Trace's stop is a value, which nobody calls.
    fn called(&self) -> Option<&str> {
        let at = self.at.as_ref()?;
        at.name.as_deref().or_else(|| self.title.as_deref().filter(|_| at.symbol.is_none())).map(|name| name.trim().trim_end_matches("()"))
    }
}

impl Canvas {
    /// Whether this Lenz can draw it: what [`check`] makes sure of but for its places, which may have changed since.
    pub fn sound(&self) -> bool {
        let ids: HashSet<&str> = self.nodes.iter().map(|n| n.id.as_str()).collect();
        // No file is that long, and what is counted from a line stays a number.
        let place = |at: &Option<At>| at.as_ref().is_none_or(|at| 0 < at.lines[0] && at.lines[0] <= at.lines[1] && at.lines[1] < u32::MAX / 2);
        self.version == VERSION && self.shape == Shape::Steps && (1..=MAX_NODES).contains(&self.nodes.len()) && self.edges.len() <= MAX_EDGES && ids.len() == self.nodes.len()
            && self.nodes.iter().all(|n| n.kind != Kind::Group && place(&n.at))
            && self.edges.iter().all(|e| ids.contains(e.from.as_str()) && ids.contains(e.to.as_str()) && place(&e.at))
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
            let (Some((from, its)), Some((to, theirs))) = (stop(&edge.from), stop(&edge.to)) else { return false };
            let (Some(a), Some(b)) = (&from.at, &to.at) else { return false };
            let place = edge.at.as_ref().map(|at| now(at.anchor(at.symbol.as_deref()), check.adopt(&at.anchor(None), at.hash.as_deref()).map(|found| found.1)));
            edge.kind.is_some_and(|kind| evidence.edge(&now(a.anchor(from.symbol()), *its), &now(b.anchor(to.symbol()), *theirs), place.as_ref(), kind))
                || to.called().is_some_and(|name| evidence.calls(place.as_ref().unwrap_or(&now(a.anchor(None), *its)), &now(b.anchor(None), *theirs), name))
        }).collect();
        Checked { solid, fresh, pins }
    }

    /// Brings what `known` says of the stops up to date with edits to the files `of` names.
    pub fn refresh(&self, known: &mut Checked, of: &dyn Fn(&str) -> bool, snapshot: &dyn Snapshot) {
        let mut check = Check::new(snapshot);
        for (pin, fresh) in known.pins.iter().zip(&mut known.fresh) {
            if let Some(pin) = pin && of(&pin.anchor.file) { *fresh = Some(check.of(pin)); }
        }
    }

    /// Whether a stop or a way points into `file`.
    pub fn touches(&self, file: &str) -> bool {
        self.nodes.iter().filter_map(|n| n.at.as_ref()).chain(self.edges.iter().filter_map(|e| e.at.as_ref())).any(|at| at.file == file)
    }
}

/// A checked Lineage as the canvas that shows it and that its chat keeps. Its values are the Agent's examples.
pub fn from_lineage(lineage: &Lineage, title: String) -> Canvas {
    let at = |pinned: &Pinned| { let a = &pinned.anchor; At { file: a.file.clone(), name: None, lines: [a.start, a.end], hash: Some(pinned.hash.clone()), symbol: a.symbol.clone() } };
    let text = |v: &Option<Value>| v.as_ref().map(|v| v.text.clone());
    let id = |i: usize| lineage.nodes.get(i).map(|n| n.id.clone()).unwrap_or_default();
    Canvas {
        version: VERSION, title, asked: Some(id(lineage.focus)),
        nodes: lineage.nodes.iter().map(|n| Node { id: n.id.clone(), title: Some(n.label.clone()), text: Some(n.explanation.clone()), at: Some(at(&n.anchor)),
            value: text(&n.value), before: text(&n.before), after: text(&n.after), ..Node::default() }).collect(),
        edges: lineage.edges.iter().map(|e| Edge { from: id(e.from), to: id(e.to), kind: Some(e.kind), at: e.at.as_ref().map(at), ..Edge::default() }).collect(),
        ..Canvas::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::Support;
    use crate::result::lineage::{Direction, Question, submit};
    use crate::result::tests::{Files, at};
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

    fn files() -> Files { Files::new(&[("shop/cart.py", CART), ("shop/checkout.py", CHECKOUT), (".git/config", "[core]\n")]) }

    /// What an index of the two files above knows, and calls as they are written.
    struct Index(Files);
    impl Evidence for Index {
        fn symbol(&self, _: &Anchor, _: &str) -> bool { false }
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
    fn checked(doc: &Json) -> Result<Drawing, Refusal> { check(&doc.to_string(), &files(), &Index(files())) }
    fn refused(doc: &Json) -> Vec<String> { checked(doc).expect_err(&doc.to_string()).problems }

    #[test]
    fn a_canvas_of_steps_is_taken_and_its_lines_are_pinned() {
        let drawing = checked(&good()).unwrap();
        assert_eq!((drawing.id.as_str(), drawing.canvas.shape, drawing.canvas.nodes.len(), drawing.canvas.edges.len()), ("how-checkout", Shape::Steps, 3, 2));
        assert_eq!((drawing.canvas.nodes[0].kind, drawing.canvas.nodes[2].kind), (Kind::Code, Kind::Note), "a stop is code unless it says otherwise");
        let at = drawing.canvas.nodes[1].at.as_ref().unwrap();
        assert_eq!(at.hash.as_deref(), Some(super::super::hash(&CART.lines().collect::<Vec<_>>()[7..10]).as_str()));
        assert_eq!(at.hash.as_ref().unwrap().len(), 16);
        assert!(drawing.canvas.edges[0].at.as_ref().unwrap().hash.is_some());
        let again: Canvas = serde_json::from_str(&serde_json::to_string(&drawing.canvas).unwrap()).unwrap();
        assert_eq!(again, drawing.canvas, "what the chat keeps is what was drawn");
    }

    #[test]
    fn each_refusal_says_what_to_do() {
        let node = |i: usize, node: Json| with(|c| c["nodes"][i] = node);
        let place = |name: &str, lines: [u32; 2]| node(1, json!({ "id": "total", "title": "t", "at": { "file": "shop/cart.py", "name": name, "lines": lines } }));
        let table: Vec<(Json, &str)> = vec![
            (with(|c| c["version"] = json!(2)), "version: this Lenz draws version 1, not 2"),
            (with(|c| c["shape"] = json!("map")), "shape: map is not drawn yet; draw it as steps"),
            (with(|c| c["shape"] = json!("code")), "shape: code is not drawn yet; draw it as steps"),
            (with(|c| c["states"] = json!([{ "id": "now" }, { "id": "after", "planned": true }])),
                "states: a canvas shows one state for now; draw the code as it is, and as it will be under a second id"),
            (node(2, json!({ "id": "charged", "kind": "group", "title": "Paying" })), "nodes[2].kind: groups are not drawn yet; give each stop a node of its own"),
            (node(2, json!({ "id": "charged", "text": "x", "recorded": true })), "nodes[2].recorded: only Lenz marks a value as recorded; leave it out"),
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
        let all = refused(&with(|c| { c["shape"] = json!("map"); c["asked"] = json!("totl"); }));
        assert_eq!(all.len(), 2, "everything there is to fix is said at once: {all:?}");
        let big = with(|c| c["nodes"][0]["text"] = json!("x".repeat(MAX_BYTES)));
        assert_eq!(refused(&big), ["the submission is 1024 KiB; keep it under 1024 KiB"]);
        assert!(checked(&good()).is_ok() && check("{", &files(), &NoEvidence).unwrap_err().to_string().starts_with("Lenz did not accept this canvas."));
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
        assert_eq!(solid(&handed), [true, false], "a hand-off is checked as a Lineage's");
        assert_eq!(checked(&good()).unwrap().canvas.checked(&files(), &NoEvidence).solid, [false, false]);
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
        assert!(canvas.touches("shop/cart.py") && !canvas.touches("shop/pay.py"));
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
    fn only_a_canvas_this_lenz_can_draw_is_sound() {
        type Break = fn(&mut Canvas);
        let good = checked(&good()).unwrap().canvas;
        assert!(good.sound());
        let broken: [(&str, Break); 12] = [
            ("another version", |c| c.version = 2),
            ("a shape that is not drawn", |c| c.shape = Shape::Map),
            ("no stop", |c| { c.nodes.clear(); c.edges.clear(); }),
            ("too many stops", |c| c.nodes = (0..=MAX_NODES).map(|i| Node { id: i.to_string(), ..Node::default() }).collect()),
            ("too many ways", |c| c.edges = vec![c.edges[0].clone(); MAX_EDGES + 1]),
            ("two stops of one name", |c| c.nodes[1].id = c.nodes[0].id.clone()),
            ("a way to nowhere", |c| c.edges[0].to = "gone".into()),
            ("a group", |c| c.nodes[0].kind = Kind::Group),
            ("line 0", |c| c.nodes[0].at.as_mut().unwrap().lines = [0, 3]),
            ("a line no file has", |c| c.nodes[0].at.as_mut().unwrap().lines = [u32::MAX - 1; 2]),
            ("lines that end before they start", |c| c.nodes[0].at.as_mut().unwrap().lines = [4, 3]),
            ("a line past the last there can be", |c| c.edges[0].at.as_mut().unwrap().lines = [4, u32::MAX]),
        ];
        for (what, change) in broken {
            let mut canvas = good.clone();
            change(&mut canvas);
            assert!(!canvas.sound(), "{what}");
        }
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
    fn a_lineage_keeps_its_solid_tracks_as_a_canvas() {
        let lineage = json!({ "focus": "capped", "nodes": [
            { "id": "qty", "kind": "source", "source": "parameter", "anchor": { "file": "shop/cart.py", "start": 4, "end": 4, "symbol": "qty" }, "label": "qty", "explanation": "How many.", "value": "12" },
            { "id": "limit", "kind": "source", "source": "literal", "anchor": { "file": "shop/cart.py", "start": 1, "end": 1, "symbol": "LIMIT" }, "label": "LIMIT", "explanation": "The most.", "value": "10" },
            { "id": "capped", "kind": "mutation", "anchor": { "file": "shop/cart.py", "start": 5, "end": 5, "symbol": "capped" }, "label": "min(qty, LIMIT)", "explanation": "Capped.", "before": "12", "after": "10" }
        ], "edges": [
            { "from": "qty", "to": "capped", "kind": "assigned", "explanation": "Capped and stored." },
            { "from": "limit", "to": "capped", "kind": "merged", "explanation": "The cap.", "at": { "file": "shop/cart.py", "start": 5, "end": 5 } }
        ] });
        let question = Question { direction: Direction::CameFrom, at: at("shop/cart.py", 5, 5, Some("capped")) };
        let lineage = submit(&lineage.to_string(), &question, &files(), &Index(files())).unwrap();
        let canvas = from_lineage(&lineage, "Where capped comes from".into());
        let support: Vec<bool> = lineage.edges.iter().map(|e| e.support == Support::Verified).collect();
        assert_eq!(support, [true, false]);
        assert_eq!(canvas.checked(&files(), &Index(files())).solid, support, "also though the second's title is a call's");
        assert_eq!((canvas.shape, canvas.asked.as_deref(), canvas.title.as_str()), (Shape::Steps, Some("capped"), "Where capped comes from"));
        let last = &canvas.nodes[2];
        assert_eq!((last.title.as_deref(), last.text.as_deref(), last.before.as_deref(), last.after.as_deref()), (Some("min(qty, LIMIT)"), Some("Capped."), Some("12"), Some("10")));
        assert_eq!(last.at, Some(At { file: "shop/cart.py".into(), name: None, lines: [5, 5], hash: Some(lineage.nodes[2].anchor.hash.clone()), symbol: Some("capped".into()) }));
        let kept: Canvas = serde_json::from_str(&serde_json::to_string(&canvas).unwrap()).unwrap();
        assert_eq!(kept.checked(&files(), &Index(files())).solid, support, "and after it was kept");
        assert_eq!(kept.edges[1].kind, Some(EdgeKind::Merged));
    }

    #[test]
    fn the_schema_offers_only_what_is_drawn() {
        let schema = crate::result::schema_of::<Canvas>().to_string();
        for absent in ["\"hash\"", "\"symbol\"", "\"recorded\"", "\"states\"", "\"map\"", "\"group\""] { assert!(!schema.contains(absent), "{absent} in {schema}"); }
        for there in ["\"steps\"", "\"note\"", "\"lines\"", "\"asked\"", "\"before\"", "\"merged\""] { assert!(schema.contains(there), "{there}"); }
    }
}
