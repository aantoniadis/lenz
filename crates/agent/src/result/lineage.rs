//! Lineage: the steps a value takes, as a graph of anchored nodes, for **Where Did This Come From?** (sources
//! lead to the asked value) or **Where Does This Go?** (the asked value leads to where it ends up). Replay walks
//! [`Lineage::steps`] in order. Values are Illustrative unless a Recording observed them.
use std::collections::{BTreeSet, HashMap};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::canvas::Declared;
use super::{Anchor, Check, FORMAT, Fresh, Pinned, Problems, Refusal, Snapshot, Support, Value, pin};

mod arith;
pub use arith::Arith;

const MAX_NODES: usize = 60;
const MAX_EDGES: usize = 120;
const ID: usize = 40;
const LABEL: usize = 80;
const EXPLANATION: usize = 400;
const VALUE: usize = 200;

/// What the user asked about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub direction: Direction,
    /// The line of the asked variable, parameter or field, with its name as the symbol.
    pub at: Anchor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Every step leads to the asked value, the focus.
    CameFrom,
    /// The asked value, the focus, leads to every step.
    GoesTo,
}

/// What the language server and Lenz's indexes confirm. Lenz asks; the agent's word is never evidence.
pub trait Evidence {
    /// `symbol` is defined or referenced on `anchor`'s lines.
    fn symbol(&self, anchor: &Anchor, symbol: &str) -> bool;
    /// The hand-off `kind` from `from` to `to` happens, at `at` when given: a call passing an argument, a return,
    /// an assignment.
    fn edge(&self, from: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool;
    /// For a hand-off the evidence does not confirm: why `from` and `to` may still be linked, from Lenz's
    /// string-keyed links ([`crate::markers::Rules::link_between`]): `same event name "order.paid"`. The edge
    /// stays Claimed.
    fn link(&self, from: &Anchor, to: &Anchor) -> Option<String> { let _ = (from, to); None }
    /// What `file` declares, in its order; None when Lenz has no index of it.
    fn declared(&self, file: &str) -> Option<Vec<Declared>> { let _ = file; None }
    /// The lines of `from` call `name`, or name it as a value.
    fn calls(&self, from: &Anchor, name: &str) -> bool { let _ = (from, name); false }
}

/// No evidence: everything stays Claimed.
pub struct NoEvidence;

impl Evidence for NoEvidence {
    fn symbol(&self, _: &Anchor, _: &str) -> bool { false }
    fn edge(&self, _: &Anchor, _: &Anchor, _: Option<&Anchor>, _: EdgeKind) -> bool { false }
}

/// A Lineage: the steps a value takes through the code, each anchored to the lines where it happens, and the
/// hand-offs between them. Edges run in the direction the value flows.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct Submission {
    /// The id of the node for the value the user asked about.
    pub focus: String,
    /// The steps, at most 60.
    pub nodes: Vec<NodeIn>,
    /// The hand-offs between steps, from where the value is to where it goes next; at most 120.
    pub edges: Vec<EdgeIn>,
}

/// One step of the value.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct NodeIn {
    /// A short id that edges use, unique in this Lineage: `qty_param`.
    pub id: String,
    /// source: where the value enters the program; transform: a computation from it; merge: several values
    /// combine; mutation: a stored value changes in place; target: where it ends up.
    pub kind: NodeKind,
    /// For a source only: what kind of input it is.
    #[serde(default)]
    pub source: Option<SourceKind>,
    /// The lines where this step happens, with the variable, parameter, field or method as the symbol.
    pub anchor: Anchor,
    /// The value's name or expression here: `qty`, `cart.total`, `params[:qty]`.
    pub label: String,
    /// One or two sentences: what happens to the value here and why.
    pub explanation: String,
    /// An example value here, as the language would print it: an illustration, not a recording.
    #[serde(default)]
    pub value: Option<String>,
    /// For a mutation: the example value before the change.
    #[serde(default)]
    pub before: Option<String>,
    /// For a mutation: the example value after the change.
    #[serde(default)]
    pub after: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NodeKind {
    Source,
    Transform,
    Merge,
    Mutation,
    Target,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    Literal,
    Parameter,
    Request,
    Environment,
    Config,
    Database,
    File,
    Network,
    UserInput,
    Clock,
    Random,
    Other,
}

/// A hand-off of the value from one step to the next.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct EdgeIn {
    /// The id of the step the value comes from.
    pub from: String,
    /// The id of the step it goes to.
    pub to: String,
    /// passed: as an argument; returned: as a return value; assigned: stored into a variable or field; renamed:
    /// the same value under another name; merged: combined with other values.
    pub kind: EdgeKind,
    /// One sentence: how the value gets there.
    pub explanation: String,
    /// Where the hand-off is written, such as the call passing the argument, when it is not at either step.
    #[serde(default)]
    pub at: Option<Anchor>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EdgeKind {
    Passed,
    Returned,
    Assigned,
    Renamed,
    Merged,
}

/// A checked Lineage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lineage {
    pub format: u32,
    pub direction: Direction,
    /// The asked value's node.
    pub focus: usize,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    /// Replay's order: every node once, each after the nodes leading to it, ties in submission order.
    pub steps: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    pub kind: NodeKind,
    pub source: Option<SourceKind>,
    pub anchor: Pinned,
    pub label: String,
    pub explanation: String,
    pub value: Option<Value>,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub support: Support,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
    pub kind: EdgeKind,
    pub explanation: String,
    pub at: Option<Pinned>,
    pub support: Support,
    /// For a Claimed edge, what suggests it anyway: `same event name "order.paid"`.
    #[serde(default)]
    pub evidence: Option<String>,
}

/// Which parts of a Lineage an edit has moved or made stale, by index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Freshness {
    pub nodes: Vec<Fresh>,
    /// An edge with no `at` of its own is as fresh as both its ends.
    pub edges: Vec<Fresh>,
}

/// `submit_lineage`'s input schema.
pub fn schema() -> serde_json::Value { super::schema_of::<Submission>() }

/// Reads and checks an agent's `submit_lineage` JSON.
pub fn submit(json: &str, question: &Question, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Lineage, Refusal> {
    check(&super::parse(json, WHAT)?, question, snapshot, evidence)
}

const WHAT: &str = "Lineage";

/// Checks `submission` against the project and decides what is Verified. Every problem is listed at once.
pub fn check(submission: &Submission, question: &Question, snapshot: &dyn Snapshot, evidence: &dyn Evidence) -> Result<Lineage, Refusal> {
    let mut problems = Problems::default();
    let (nodes_in, edges_in) = (&submission.nodes, &submission.edges);
    if nodes_in.is_empty() { problems.add("nodes", "a Lineage needs at least the asked value's node"); }
    if nodes_in.len() > MAX_NODES { problems.add("nodes", format!("{} nodes; keep it to {MAX_NODES}: merge minor steps", nodes_in.len())); }
    if edges_in.len() > MAX_EDGES { problems.add("edges", format!("{} edges; keep it to {MAX_EDGES}", edges_in.len())); }
    if !problems.0.is_empty() { return Err(Refusal { what: WHAT, problems: problems.0 }); }

    let mut ids: HashMap<&str, usize> = HashMap::new();
    let mut nodes = vec![];
    for (i, n) in nodes_in.iter().enumerate() {
        let place = format!("nodes[{i}]");
        problems.text(&format!("{place}.id"), &n.id, ID, false);
        if ids.insert(n.id.as_str(), i).is_some() { problems.add(&format!("{place}.id"), format!("{} is used by another node", n.id)); }
        problems.text(&format!("{place}.label"), &n.label, LABEL, false);
        problems.text(&format!("{place}.explanation"), &n.explanation, EXPLANATION, true);
        for (field, value) in [("value", &n.value), ("before", &n.before), ("after", &n.after)] {
            if let Some(value) = value { problems.text(&format!("{place}.{field}"), value, VALUE, false); }
        }
        if n.kind == NodeKind::Source && n.source.is_none() { problems.add(&format!("{place}.source"), "a source says what kind of input it is"); }
        if n.kind == NodeKind::Mutation && (n.before.is_none() || n.after.is_none()) {
            problems.add(&place, "a mutation gives example values before and after the change");
        }
        nodes.push(pin(&n.anchor, &format!("{place}.anchor"), snapshot, &mut problems));
    }
    let focus = ids.get(submission.focus.as_str()).copied();
    match (focus, focus.and_then(|f| nodes_in.get(f))) {
        (Some(_), Some(n)) if !overlaps(&n.anchor, &question.at) => problems.add("focus", format!(
            "node {} is at {}:{}–{}, but the question is about {}:{}–{}; the focus is the asked value's node",
            n.id, n.anchor.file, n.anchor.start, n.anchor.end, question.at.file, question.at.start, question.at.end)),
        (Some(_), Some(_)) => {}
        _ => problems.add("focus", format!("{} is not a node's id", submission.focus)),
    }

    let mut edges = vec![];
    let mut seen = BTreeSet::new();
    for (i, e) in edges_in.iter().enumerate() {
        let place = format!("edges[{i}]");
        problems.text(&format!("{place}.explanation"), &e.explanation, EXPLANATION, true);
        let end = |id: &str, field: &str, problems: &mut Problems| {
            let found = ids.get(id).copied();
            if found.is_none() { problems.add(&format!("{place}.{field}"), format!("{id} is not a node's id")); }
            found
        };
        let (from, to) = (end(&e.from, "from", &mut problems), end(&e.to, "to", &mut problems));
        let at = e.at.as_ref().map(|at| pin(at, &format!("{place}.at"), snapshot, &mut problems));
        if let (Some(from), Some(to)) = (from, to) {
            if from == to { problems.add(&place, "an edge joins two different nodes"); }
            else if !seen.insert((from, to)) { problems.add(&place, format!("{} → {} is given twice; keep one edge per pair", e.from, e.to)); }
            else { edges.push((from, to, i, at)); }
        }
    }

    let pairs: Vec<(usize, usize)> = edges.iter().map(|&(f, t, _, _)| (f, t)).collect();
    let steps = order(nodes_in.len(), &pairs);
    if steps.len() < nodes_in.len() {
        let looped: Vec<&str> = (0..nodes_in.len()).filter(|i| !steps.contains(i)).filter_map(|i| nodes_in.get(i)).map(|n| n.id.as_str()).collect();
        problems.add("edges", format!("they loop through {}; a Lineage runs one way: give a repeated step once and say in its explanation that it repeats", looped.join(", ")));
    } else if let Some(focus) = focus {
        graph_rules(question.direction, focus, nodes_in, &pairs, &mut problems);
    }
    if !problems.0.is_empty() { return Err(Refusal { what: WHAT, problems: problems.0 }); }

    // every part resolved: Lenz decides what its evidence confirms
    let nodes: Vec<Node> = nodes_in.iter().zip(nodes).enumerate().filter_map(|(i, (n, anchor))| {
        let anchor = anchor?;
        // A source has nothing before it and a merge has several: any other is a step on the way. Asking the agent to
        // relabel it would cost the whole submission again.
        let inputs = pairs.iter().filter(|&&(_, to)| to == i).count();
        let kind = if n.kind == NodeKind::Source && inputs > 0 || n.kind == NodeKind::Merge && inputs < 2 { NodeKind::Transform } else { n.kind };
        let support = support(n.anchor.symbol.as_deref().is_some_and(|s| evidence.symbol(&anchor.anchor, s)));
        let illustrative = |v: &Option<String>| v.clone().map(Value::illustrative);
        Some(Node { id: n.id.clone(), kind, source: n.source.filter(|_| kind == NodeKind::Source), anchor, label: n.label.clone(),
            explanation: n.explanation.clone(), value: illustrative(&n.value), before: illustrative(&n.before), after: illustrative(&n.after), support })
    }).collect();
    let edges: Vec<Edge> = edges.into_iter().filter_map(|(from, to, i, at)| {
        let e = edges_in.get(i)?;
        let at = at.flatten();
        let ends = (&nodes.get(from)?.anchor.anchor, &nodes.get(to)?.anchor.anchor);
        let support = support(evidence.edge(ends.0, ends.1, at.as_ref().map(|p| &p.anchor), e.kind));
        let link = (support == Support::Claimed).then(|| evidence.link(ends.0, ends.1)).flatten();
        Some(Edge { from, to, kind: e.kind, explanation: e.explanation.clone(), at, support, evidence: link })
    }).collect();
    let focus = focus.unwrap_or_default();
    Ok(Lineage { format: FORMAT, direction: question.direction, focus, nodes, edges, steps })
}

fn support(verified: bool) -> Support { if verified { Support::Verified } else { Support::Claimed } }

/// Whether `a` and `b` share a line of the same file.
fn overlaps(a: &Anchor, b: &Anchor) -> bool { a.file == b.file && a.start <= b.end && b.start <= a.end }

/// Nodes `0..count` in an order where each comes after every node with an edge into it, ties by index; shorter
/// than `count` when edges loop.
fn order(count: usize, edges: &[(usize, usize)]) -> Vec<usize> {
    let mut incoming = vec![0usize; count];
    for &(_, to) in edges { if let Some(n) = incoming.get_mut(to) { *n += 1; } }
    let mut ready: BTreeSet<usize> = (0..count).filter(|&i| incoming.get(i) == Some(&0)).collect();
    let mut order = vec![];
    while let Some(next) = ready.pop_first() {
        order.push(next);
        for &(from, to) in edges {
            if from != next { continue; }
            if let Some(n) = incoming.get_mut(to) {
                *n -= 1;
                if *n == 0 { ready.insert(to); }
            }
        }
    }
    order
}

/// The shape a question asks for: every node leads to the focus (came from) or follows from it (goes to).
fn graph_rules(direction: Direction, focus: usize, nodes: &[NodeIn], edges: &[(usize, usize)], problems: &mut Problems) {
    let id = |i: usize| nodes.get(i).map_or("", |n| n.id.as_str());
    let reach = |start: usize, forward: bool| {
        let mut seen = BTreeSet::from([start]);
        let mut todo = vec![start];
        while let Some(at) = todo.pop() {
            for &(from, to) in edges {
                let next = if forward && from == at { to } else if !forward && to == at { from } else { continue };
                if seen.insert(next) { todo.push(next); }
            }
        }
        seen
    };
    let (connected, wrong_way, rule) = match direction {
        Direction::CameFrom => (reach(focus, false), edges.iter().any(|&(f, _)| f == focus), "every step leads to the focus, and nothing leaves it"),
        Direction::GoesTo => (reach(focus, true), edges.iter().any(|&(_, t)| t == focus), "every step follows from the focus, and nothing leads into it"),
    };
    let loose: Vec<&str> = (0..nodes.len()).filter(|i| !connected.contains(i)).map(id).collect();
    if !loose.is_empty() || wrong_way {
        let what = if loose.is_empty() { format!("edges touch {} the wrong way", id(focus)) } else { format!("{} not connected that way", loose.join(", ")) };
        problems.add("edges", format!("{what}: for this question {rule}"));
    }
}

impl Lineage {
    /// Which parts an edit has moved or made stale.
    pub fn freshness(&self, snapshot: &dyn Snapshot) -> Freshness {
        let mut check = Check::new(snapshot);
        let nodes: Vec<Fresh> = self.nodes.iter().map(|n| check.of(&n.anchor)).collect();
        let edges = self.edges.iter().map(|e| match &e.at {
            Some(at) => check.of(at),
            None => nodes.get(e.from).copied().max(nodes.get(e.to).copied()).unwrap_or(Fresh::Stale),
        }).collect();
        Freshness { nodes, edges }
    }

    /// Brings `fresh` up to date with edits to `files`: only what points into them is checked again.
    pub fn refresh(&self, fresh: &mut Freshness, files: &dyn Fn(&str) -> bool, snapshot: &dyn Snapshot) {
        let mut check = Check::new(snapshot);
        for (node, fresh) in self.nodes.iter().zip(&mut fresh.nodes) {
            if files(&node.anchor.anchor.file) { *fresh = check.of(&node.anchor); }
        }
        let nodes = &fresh.nodes;
        for (edge, fresh) in self.edges.iter().zip(&mut fresh.edges) {
            match &edge.at {
                Some(at) if files(&at.anchor.file) => *fresh = check.of(at),
                Some(_) => {}
                None => *fresh = nodes.get(edge.from).copied().max(nodes.get(edge.to).copied()).unwrap_or(Fresh::Stale),
            }
        }
    }

    /// Whether a node or a hand-off points into `file`.
    pub fn touches(&self, file: &str) -> bool {
        self.nodes.iter().any(|n| n.anchor.anchor.file == file) || self.edges.iter().any(|e| e.at.as_ref().is_some_and(|at| at.anchor.file == file))
    }

    /// The node `steps[step]` names.
    pub fn step(&self, step: usize) -> Option<&Node> { self.steps.get(step).and_then(|&n| self.nodes.get(n)) }

    /// A saved Lineage, refused unless its format is this one and its indices point inside it.
    pub fn load(json: &str) -> Result<Lineage, String> {
        let lineage: Lineage = serde_json::from_str(json).map_err(|e| format!("This Lineage cannot be read: {e}"))?;
        if lineage.format != FORMAT { return Err(format!("This Lineage was saved in format {}; this Lenz reads format {FORMAT}", lineage.format)); }
        let n = lineage.nodes.len();
        let fits = lineage.focus < n && lineage.edges.iter().all(|e| e.from < n && e.to < n) && lineage.steps.iter().all(|&s| s < n);
        if fits { Ok(lineage) } else { Err("This Lineage is damaged: it names steps it does not have".into()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::result::tests::{Files, at};

    const TS: &str = "\
export function handler(req: Request) {
  const qty = Number(req.query.qty);
  const cart = loadCart(req.session);
  cart.add(sku(req), qty);
  return render(cart);
}
";
    const CART: &str = "\
export class Cart {
  items: Line[] = [];
  add(sku: string, qty: number) {
    const capped = Math.min(qty, 10);
    this.items.push({ sku, qty: capped });
  }
}
";

    fn files() -> Files { Files::new(&[("src/handler.ts", TS), ("src/cart.ts", CART)]) }

    fn question() -> Question { Question { direction: Direction::CameFrom, at: at("src/cart.ts", 5, 5, Some("capped")) } }

    /// The Lineage of the capped quantity pushed into the cart, from the request.
    fn good() -> serde_json::Value {
        serde_json::json!({
            "focus": "pushed",
            "nodes": [
                {"id": "query", "kind": "source", "source": "request", "anchor": {"file": "src/handler.ts", "start": 2, "end": 2, "symbol": "req.query.qty"},
                 "label": "req.query.qty", "explanation": "The quantity arrives as query text.", "value": "\"12\""},
                {"id": "qty", "kind": "transform", "anchor": {"file": "src/handler.ts", "start": 2, "end": 2, "symbol": "qty"},
                 "label": "qty", "explanation": "Number() parses the text.", "value": "12"},
                {"id": "param", "kind": "transform", "anchor": {"file": "src/cart.ts", "start": 3, "end": 3, "symbol": "qty"},
                 "label": "qty", "explanation": "Cart.add receives it.", "value": "12", "verified": true},
                {"id": "capped", "kind": "transform", "anchor": {"file": "src/cart.ts", "start": 4, "end": 4, "symbol": "capped"},
                 "label": "capped", "explanation": "Capped at 10.", "value": "10"},
                {"id": "pushed", "kind": "mutation", "anchor": {"file": "src/cart.ts", "start": 5, "end": 5, "symbol": "capped"},
                 "label": "this.items", "explanation": "The line is stored.", "before": "[]", "after": "[{sku, qty: 10}]"}
            ],
            "edges": [
                {"from": "query", "to": "qty", "kind": "assigned", "explanation": "Parsed and assigned.", "verified": true},
                {"from": "qty", "to": "param", "kind": "passed", "explanation": "Passed to add.", "at": {"file": "src/handler.ts", "start": 4, "end": 4, "symbol": "add"}},
                {"from": "param", "to": "capped", "kind": "assigned", "explanation": "Math.min caps it."},
                {"from": "capped", "to": "pushed", "kind": "assigned", "explanation": "Stored as qty."}
            ]
        })
    }

    /// Evidence that confirms the `qty` symbol and the call passing it, nothing else; it links the cap to the
    /// push by a (pretend) shared key.
    struct Index;
    impl Evidence for Index {
        fn symbol(&self, _: &Anchor, symbol: &str) -> bool { symbol == "qty" }
        fn edge(&self, _: &Anchor, to: &Anchor, at: Option<&Anchor>, kind: EdgeKind) -> bool {
            kind == EdgeKind::Passed && to.file == "src/cart.ts" && at.is_some_and(|a| a.start == 4)
        }
        fn link(&self, from: &Anchor, to: &Anchor) -> Option<String> {
            (from.start == 4 && to.start == 5 || from.file == "src/handler.ts" && to.start == 3).then(|| "same event name \"cart.add\"".into())
        }
    }

    fn submit_value(json: &serde_json::Value, question: &Question) -> Result<Lineage, Refusal> {
        submit(&json.to_string(), question, &files(), &Index)
    }

    #[test]
    fn a_valid_lineage_is_accepted_and_only_lenz_decides_what_is_verified() {
        let lineage = submit_value(&good(), &question()).unwrap();
        assert_eq!(lineage.focus, 4);
        assert_eq!(lineage.steps, [0, 1, 2, 3, 4]);
        let support: Vec<_> = lineage.nodes.iter().map(|n| (n.id.as_str(), n.support)).collect();
        assert_eq!(support, [("query", Support::Claimed), ("qty", Support::Verified), ("param", Support::Verified), ("capped", Support::Claimed), ("pushed", Support::Claimed)],
            "param's \"verified\": true is ignored; the index confirms qty only");
        let edges: Vec<_> = lineage.edges.iter().map(|e| (e.kind, e.support, e.evidence.as_deref())).collect();
        assert_eq!(edges, [(EdgeKind::Assigned, Support::Claimed, None), (EdgeKind::Passed, Support::Verified, None),
            (EdgeKind::Assigned, Support::Claimed, None), (EdgeKind::Assigned, Support::Claimed, Some("same event name \"cart.add\""))],
            "a link explains a Claimed edge and leaves it Claimed; a Verified edge needs none");
        assert_eq!(lineage.nodes[0].value, Some(Value { text: "\"12\"".into(), kind: super::super::ValueKind::Illustrative }));
        assert_eq!(lineage.step(4).map(|n| n.id.as_str()), Some("pushed"));
        let no_evidence = submit(&good().to_string(), &question(), &files(), &NoEvidence).unwrap();
        assert!(no_evidence.nodes.iter().all(|n| n.support == Support::Claimed) && no_evidence.edges.iter().all(|e| e.support == Support::Claimed));
    }

    #[test]
    fn bad_anchors_and_shapes_are_refused_with_what_to_fix() {
        let mut json = good();
        json["nodes"][3]["anchor"]["start"] = 40.into();
        json["nodes"][3]["anchor"]["end"] = 41.into();
        json["nodes"][1]["anchor"]["file"] = "src/handlr.ts".into();
        json["nodes"][2]["anchor"]["symbol"] = "quantity".into();
        json["nodes"][4]["before"] = serde_json::Value::Null;
        json["nodes"][0]["source"] = serde_json::Value::Null;
        json["edges"][1]["to"] = "nowhere".into();
        let refusal = submit_value(&json, &question()).unwrap_err();
        assert_eq!(refusal.problems, [
            "nodes[0].source: a source says what kind of input it is",
            "nodes[1].anchor.file: src/handlr.ts is not in the project; check the path with the project's search tools",
            "nodes[2].anchor.symbol: quantity is not written on lines 3–3; it is not in src/cart.ts",
            "nodes[3].anchor: lines 40–41 do not exist: src/cart.ts has 7 lines",
            "nodes[4]: a mutation gives example values before and after the change",
            "edges[1].to: nowhere is not a node's id",
            "edges: query, qty not connected that way: for this question every step leads to the focus, and nothing leaves it",
        ]);
        assert!(refusal.to_string().starts_with("Lenz did not accept this Lineage. Fix these and submit it again:\n- nodes[0].source"));
    }

    #[test]
    fn the_graph_must_run_one_way_to_or_from_the_focus() {
        let mut looped = good();
        looped["edges"].as_array_mut().unwrap().push(serde_json::json!({"from": "capped", "to": "qty", "kind": "passed", "explanation": "x"}));
        assert_eq!(submit_value(&looped, &question()).unwrap_err().problems,
            ["edges: they loop through qty, param, capped, pushed; a Lineage runs one way: give a repeated step once and say in its explanation that it repeats"]);
        let mut wrong_focus = good();
        wrong_focus["focus"] = "query".into();
        assert!(submit_value(&wrong_focus, &question()).unwrap_err().problems[0].starts_with("focus: node query is at src/handler.ts:2–2, but the question is about src/cart.ts:5–5"));
        // the same graph read as where the request's quantity goes
        let goes = Question { direction: Direction::GoesTo, at: at("src/handler.ts", 2, 2, Some("qty")) };
        let mut forward = good();
        forward["focus"] = "query".into();
        let lineage = submit_value(&forward, &goes).unwrap();
        assert_eq!((lineage.direction, lineage.steps.first()), (Direction::GoesTo, Some(&0)));
        assert_eq!(submit_value(&good(), &goes).unwrap_err().problems[0].split(':').next(), Some("focus"));
        let mut merge = good();
        merge["nodes"][3]["kind"] = "merge".into();
        merge["nodes"][1]["kind"] = "source".into();
        merge["nodes"][1]["source"] = "literal".into();
        let relabelled = submit_value(&merge, &question()).unwrap();
        assert_eq!([1, 3].map(|i: usize| (relabelled.nodes[i].kind, relabelled.nodes[i].source)), [(NodeKind::Transform, None); 2],
            "a source with something before it and a merge of one value are steps on the way: no reason to ask again");
        let mut doubled = good();
        doubled["edges"].as_array_mut().unwrap().push(serde_json::json!({"from": "query", "to": "qty", "kind": "renamed", "explanation": "again"}));
        doubled["nodes"][1]["id"] = "query".into();
        let problems = submit_value(&doubled, &question()).unwrap_err().problems;
        assert!(problems.contains(&"nodes[1].id: query is used by another node".to_owned()), "{problems:?}");
        assert!(submit_value(&serde_json::json!({"focus": "x", "nodes": [], "edges": []}), &question()).unwrap_err().problems[0].starts_with("nodes: a Lineage needs"));
        let malformed = submit("{\"focus\": \"x\", \"nodes\": [{\"id\": 1}]}", &question(), &files(), &Index).unwrap_err();
        assert!(malformed.problems[0].starts_with("the JSON does not match the schema: invalid type: integer `1`, expected a string"), "{malformed:?}");
    }

    #[test]
    fn editing_an_anchored_line_makes_exactly_that_part_stale() {
        let mut files = files();
        let lineage = submit(&good().to_string(), &question(), &files, &Index).unwrap();
        let fresh = lineage.freshness(&files);
        assert!(fresh.nodes.iter().chain(&fresh.edges).all(|f| *f == Fresh::Current));
        files.edit("src/cart.ts", "Math.min(qty, 10)", "Math.min(qty, 20)");
        let fresh = lineage.freshness(&files);
        assert_eq!(fresh.nodes, [Fresh::Current, Fresh::Current, Fresh::Current, Fresh::Stale, Fresh::Current]);
        assert_eq!(fresh.edges, [Fresh::Current, Fresh::Current, Fresh::Stale, Fresh::Stale], "edges without their own anchor follow their ends");
        files.edit("src/handler.ts", "export function", "// Checkout.\nexport function");
        assert_eq!(lineage.freshness(&files).nodes[0], Fresh::Moved { start: 3, end: 3 });
        // Brought up to date a file at a time: the other file's parts stay as they were checked.
        let mut kept = fresh;
        lineage.refresh(&mut kept, &|file| file == "src/cart.ts", &files);
        assert_eq!((kept.nodes[0], kept.edges[1]), (Fresh::Current, Fresh::Current));
        lineage.refresh(&mut kept, &|file| file == "src/handler.ts", &files);
        assert_eq!(kept, lineage.freshness(&files));
        assert!(lineage.touches("src/handler.ts") && !lineage.touches("src/other.ts"));
    }

    /// `cargo test --release -p lenz-agent --lib lineage_refresh_perf -- --ignored --nocapture`: what one keystroke
    /// costs while a Lineage of 60 steps (one of 300 lines) goes through a file of 20,000 lines, unmoved and with a line typed above it.
    #[test]
    #[ignore = "release-mode performance probe"]
    fn lineage_refresh_perf() {
        let text: String = (0..20_000).map(|n| format!("    const value{n} = compute(value{}, {n});\n", n / 2)).collect();
        let files = Files::new(&[("big.ts", &text)]);
        let node = |n: usize| { let line = 300 * (n + 1); serde_json::json!({"id": format!("n{n}"), "kind": if n == 0 { "source" } else { "transform" }, "source": (n == 0).then_some("literal"),
            "anchor": {"file": "big.ts", "start": line, "end": line + if n == 30 { 299 } else { n % 3 }}, "label": "v", "explanation": "e", "value": "1"}) };
        let edges: Vec<_> = (1..60).map(|n| serde_json::json!({"from": format!("n{}", n - 1), "to": format!("n{n}"), "kind": "assigned", "explanation": "e"})).collect();
        let json = serde_json::json!({"focus": "n59", "nodes": (0..60).map(node).collect::<Vec<_>>(), "edges": edges});
        let question = Question { direction: Direction::CameFrom, at: at("big.ts", 18_000, 18_000, None) };
        let lineage = submit(&json.to_string(), &question, &files, &Index).unwrap();
        let moved = Files::new(&[("big.ts", &format!("// new\n{text}"))]);
        let mut fresh = lineage.freshness(&files);
        for (name, files, is_moved) in [("unmoved", &files, false), ("moved", &moved, true)] {
            let mut took: Vec<_> = (0..9).map(|_| { let t = std::time::Instant::now(); lineage.refresh(&mut fresh, &|_| true, files); t.elapsed() }).collect();
            took.sort();
            assert!(fresh.nodes.iter().all(|f| matches!(f, Fresh::Moved { .. }) == is_moved));
            eprintln!("lineage_refresh {name}: median {:.3} ms, worst {:.3} ms", took[4].as_secs_f64() * 1e3, took[8].as_secs_f64() * 1e3);
        }
    }

    #[test]
    fn a_lineage_saves_and_loads_in_its_versioned_format() {
        let lineage = submit_value(&good(), &question()).unwrap();
        let saved = serde_json::to_string(&lineage).unwrap();
        assert!(saved.starts_with("{\"format\":1,"));
        assert_eq!(Lineage::load(&saved), Ok(lineage.clone()));
        let mut newer = serde_json::to_value(&lineage).unwrap();
        newer["format"] = 2.into();
        assert_eq!(Lineage::load(&newer.to_string()), Err("This Lineage was saved in format 2; this Lenz reads format 1".into()));
        let mut damaged = serde_json::to_value(&lineage).unwrap();
        damaged["steps"][0] = 99.into();
        assert!(Lineage::load(&damaged.to_string()).unwrap_err().contains("damaged"));
    }

    #[test]
    fn the_schema_is_generated_flat_and_describes_each_field() {
        let schema = schema();
        let text = schema.to_string();
        assert!(!text.contains("$ref") && !text.contains("$schema"), "{text}");
        assert_eq!(schema["required"], serde_json::json!(["focus", "nodes", "edges"]));
        let node = &schema["properties"]["nodes"]["items"];
        assert!(node["properties"]["explanation"]["description"].as_str().unwrap().starts_with("One or two sentences"));
        assert_eq!(node["properties"]["kind"]["enum"], serde_json::json!(["source", "transform", "merge", "mutation", "target"]));
        assert!(!text.contains("verified") && !text.contains("support"), "the agent is never offered a say in support");
    }
}
