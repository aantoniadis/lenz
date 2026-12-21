//! A canvas in each of its states: the code as it is, which is the first, and after the changes that are planned.
use super::*;

pub const MAX_STATES: usize = 4;
const LABEL: usize = 24;

/// What a state makes of a stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Change {
    #[default]
    Same,
    /// Its code is not written yet.
    New,
    /// Its code is there, and will be another.
    Changes,
    /// It is in none of the planned states.
    Leaves,
}

/// A canvas in one state, as a canvas of its own, and where its parts come from.
#[derive(Clone, Debug)]
pub struct Stage {
    pub canvas: Canvas,
    /// By node, which one of the document it is.
    pub nodes: Vec<usize>,
    pub changes: Vec<Change>,
    /// By edge, the one of the document that tells whether the project confirms it. None: a planned way, which nothing confirms.
    pub ways: Vec<Option<usize>>,
}

impl Canvas {
    fn within(&self, states: &[String], state: usize) -> bool { self.states.len() < 2 || states.is_empty() || self.states.get(state).is_some_and(|s| states.contains(&s.id)) }

    /// Whether a way is there in a state: with both its stops.
    pub(super) fn holds(&self, edge: &Edge, state: usize) -> bool {
        self.within(&edge.states, state) && [&edge.from, &edge.to].into_iter().all(|id| self.nodes.iter().any(|n| n.id == *id && self.within(&n.states, state)))
    }

    /// The canvas in its state number `state`. The same way written again for a later state is one way, and it is there now.
    pub fn stage(&self, state: usize) -> Stage {
        let later = self.states.get(state).filter(|_| state > 0);
        let nodes: Vec<usize> = (0..self.nodes.len()).filter(|i| self.nodes.get(*i).is_some_and(|n| self.within(&n.states, state))).collect();
        let (shown, changes) = nodes.iter().filter_map(|i| self.nodes.get(*i)).map(|node| {
            let mut shown = Node { states: Vec::new(), differs: BTreeMap::new(), ..node.clone() };
            let Some(later) = later else {
                let stays = self.states.len() < 2 || (1..self.states.len()).any(|state| self.within(&node.states, state));
                return (shown, if stays { Change::Same } else { Change::Leaves });
            };
            let differs = node.differs.get(&later.id).filter(|d| **d != Differs::default());
            if let Some(Differs { title, text, code }) = differs.cloned() { (shown.title, shown.text, shown.code) = (title.or(shown.title), text.or(shown.text), code.or(shown.code)); }
            shown.from_run = false;
            let change = if node.at.is_none() && !self.within(&node.states, 0) { Change::New } else if differs.is_some() || shown.code.is_some() { Change::Changes } else { Change::Same };
            (shown, change)
        }).unzip();

        let edges = || self.edges.iter().enumerate().filter(|(_, e)| self.holds(e, state));
        let same = |a: &Edge, b: &Edge| a.from == b.from && a.to == b.to && a.line == b.line;
        let today: Vec<(usize, &Edge)> = self.edges.iter().enumerate().filter(|(_, e)| self.holds(e, 0)).collect();
        let origin = |i: usize, edge: &Edge| if today.iter().any(|(t, _)| *t == i) { Some(i) } else {
            let alike = || today.iter().filter(|(_, e)| same(e, edge));
            alike().find(|(_, e)| e.label == edge.label).or_else(|| alike().next()).map(|(t, _)| *t)
        };
        let again: Vec<usize> = edges().filter_map(|(i, e)| origin(i, e).filter(|o| *o != i)).collect();
        let (edges, ways) = edges().filter(|(i, _)| !again.contains(i)).map(|(i, e)| (Edge { states: Vec::new(), ..e.clone() }, origin(i, e))).unzip();
        let asked = self.asked.clone().filter(|id| nodes.iter().any(|i| self.nodes.get(*i).is_some_and(|n| n.id == *id)));
        Stage { canvas: Canvas { version: self.version, shape: self.shape, title: self.title.clone(), states: self.states.clone(), lines: self.lines.clone(), asked, nodes: shown, edges }, nodes, changes, ways }
    }

    /// Whether a later state shows nothing but what is there now.
    fn repeats(&self, state: usize) -> bool {
        let (now, later) = (self.stage(0), self.stage(state));
        now.nodes == later.nodes && later.changes.iter().all(|c| *c == Change::Same) && now.ways.len() == later.ways.len()
            && later.ways.iter().zip(&later.canvas.edges).all(|(way, edge)| way.and_then(|i| self.edges.get(i)).is_some_and(|e| e.label == edge.label))
    }
}

/// What is wrong with a canvas's states, once its stops and ways are known to be right.
pub(super) fn examine(canvas: &Canvas, problems: &mut Problems) {
    let before = problems.count;
    let ids: Vec<&str> = canvas.states.iter().map(|s| s.id.as_str()).collect();
    if ids.len() > MAX_STATES { return problems.add("states", format!("{} states; a canvas holds at most {MAX_STATES}", ids.len())); }
    for (i, state) in canvas.states.iter().enumerate() {
        problems.text(&format!("states[{i}].id"), &state.id, ID);
        if ids.iter().take(i).any(|id| *id == state.id) { problems.add(&format!("states[{i}].id"), format!("{} is used by another state", state.id)); }
        if let Some(label) = &state.label { problems.text(&format!("states[{i}].label"), label, LABEL); }
    }
    let counts = canvas.nodes.iter().enumerate().flat_map(|(i, n)| [(format!("nodes[{i}].states"), n.states.len()), (format!("nodes[{i}].in"), n.differs.len())])
        .chain(canvas.edges.iter().enumerate().map(|(i, e)| (format!("edges[{i}].states"), e.states.len())));
    for (place, count) in counts.filter(|(_, count)| *count > MAX_STATES) { problems.add(&place, format!("{count} states; a canvas holds at most {MAX_STATES}")); }
    if problems.count > before { return; }
    let named = canvas.nodes.iter().enumerate().flat_map(|(i, n)| n.states.iter().map(move |s| (format!("nodes[{i}].states"), s)).chain(n.differs.keys().map(move |s| (format!("nodes[{i}].in"), s))))
        .chain(canvas.edges.iter().enumerate().flat_map(|(i, e)| e.states.iter().map(move |s| (format!("edges[{i}].states"), s))));
    let unknown: Vec<(String, &String)> = named.filter(|(_, id)| !ids.contains(&id.as_str())).collect();
    if !unknown.is_empty() && ids.len() < 2 {
        problems.add("states", "name the states first, the code as it is before what is planned: \"states\": [{\"id\": \"now\", \"label\": \"Now\"}, {\"id\": \"after\", \"label\": \"After\"}]");
    } else {
        for (place, id) in unknown { problems.add(&place, format!("{id} is not one of the states: {}", ids.join(", "))); }
    }
    let [now, later, ..] = ids.as_slice() else { return };
    if problems.count > before { return; }

    for (i, node) in canvas.nodes.iter().enumerate() {
        let place = format!("nodes[{i}]");
        if node.code.is_some() && canvas.within(&node.states, 0) {
            // Only code that is there can become another.
            let or = if node.at.is_some() { format!(", or put it under \"in\": {{\"{later}\": ...}}") } else { String::new() };
            problems.add(&format!("{place}.code"), format!("code that is not in the project yet cannot be in {now}: say \"states\": [\"{later}\"]{or}"));
        }
        else if node.at.is_none() && canvas.within(&node.states, 0) && node.differs.values().any(|d| d.code.is_some()) {
            problems.add(&format!("{place}.in"), format!("it has no code now that could change: say \"states\": [\"{later}\"] if it is new, or where its code is with `at`"));
        }
        for id in node.differs.keys() {
            if id == now { problems.add(&format!("{place}.in"), format!("{now} is the code as it is; write that on the stop itself")); }
            else if !node.states.is_empty() && !node.states.contains(id) { problems.add(&format!("{place}.in"), format!("this stop is not in {id}")); }
        }
    }
    let stop = |id: &str, state: usize| canvas.nodes.iter().any(|n| n.id == id && canvas.within(&n.states, state));
    for (i, edge) in canvas.edges.iter().enumerate() {
        if [&edge.from, &edge.to].into_iter().any(|id| canvas.nodes.iter().all(|n| n.id != *id)) { continue; }
        if edge.states.is_empty() {
            if !(0..ids.len()).any(|state| canvas.holds(edge, state)) { problems.add(&format!("edges[{i}]"), format!("{} and {} are in no state together", edge.from, edge.to)); }
            continue;
        }
        for (state, id) in ids.iter().enumerate().filter(|(_, id)| edge.states.iter().any(|s| s == *id)) {
            for end in [&edge.from, &edge.to] { if !stop(end, state) { problems.add(&format!("edges[{i}].states"), format!("{end} is not in {id}")); } }
        }
    }
    for (state, id) in ids.iter().enumerate() {
        if !canvas.nodes.iter().any(|n| canvas.within(&n.states, state)) { problems.add("states", format!("{id} has no stop")); }
        else if state > 0 && problems.count == before && canvas.repeats(state) {
            problems.add("states", format!("{id} shows the same as {now}; say what differs, by `states` on stops and ways and by `in` on a stop that changes"));
        }
    }
}

impl Checked {
    /// What is known of the stage with these nodes and ways of the document ([`Stage`]).
    pub fn part(&self, nodes: &[usize], ways: &[Option<usize>]) -> Checked {
        let by_way = |all: &[bool]| ways.iter().map(|way| way.and_then(|i| all.get(i).copied()).unwrap_or(false)).collect();
        Checked { solid: by_way(&self.solid), runs: by_way(&self.runs), fresh: nodes.iter().map(|i| self.fresh.get(*i).copied().flatten()).collect(), pins: Vec::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::{Index, checked, files, refused};
    use serde_json::{Value as Json, json};

    /// Pricing moves out of `Cart.total`: `price` goes, `Cart.add` has new code, `subtotal` is new. The unchanged way is there twice.
    fn plan() -> Json {
        let at = |file: &str, name: &str, lines: [u32; 2]| json!({ "file": file, "name": name, "lines": lines });
        json!({ "id": "split", "canvas": {
            "title": "Split Cart.total", "states": [{ "id": "now", "label": "Now" }, { "id": "after", "label": "After" }], "asked": "price",
            "nodes": [
                { "id": "checkout", "title": "checkout", "at": at("shop/checkout.py", "checkout", [1, 4]), "value": "36", "from_run": true },
                { "id": "total", "title": "Cart.total", "text": "Prices every line.", "at": at("shop/cart.py", "Cart.total", [8, 10]),
                    "in": { "after": { "text": "Adds the tax.", "code": { "language": "python", "text": "def total(self):\\n    return self.subtotal()" } } } },
                { "id": "price", "title": "price", "at": at("shop/cart.py", "price", [12, 13]), "states": "now" },
                { "id": "subtotal", "title": "Cart.subtotal", "states": ["after"], "code": { "language": "python", "text": "def subtotal(self):\n    return 1" } }
            ],
            "edges": [
                { "from": "checkout", "to": "total", "at": at("shop/checkout.py", "checkout", [2, 2]) },
                { "from": "total", "to": "price" },
                { "from": "checkout", "to": "total", "label": "asks for it", "states": ["after"] },
                { "from": "total", "to": "subtotal", "at": at("shop/cart.py", "Cart.total", [10, 10]) }
            ]
        } })
    }

    fn with(change: impl FnOnce(&mut Json)) -> Json { let mut doc = plan(); change(&mut doc["canvas"]); doc }
    fn ids(stage: &Stage) -> Vec<&str> { stage.canvas.nodes.iter().map(|n| n.id.as_str()).collect() }
    fn ways(stage: &Stage) -> Vec<(&str, &str, Option<usize>)> { stage.canvas.edges.iter().zip(&stage.ways).map(|(e, way)| (e.from.as_str(), e.to.as_str(), *way)).collect() }

    #[test]
    fn a_canvas_in_each_of_its_states() {
        use Change::{Changes, Leaves, New, Same};
        let canvas = checked(&plan()).unwrap().canvas;
        let (now, after) = (canvas.stage(0), canvas.stage(1));
        assert_eq!((ids(&now), &now.nodes, &now.changes), (vec!["checkout", "total", "price"], &vec![0, 1, 2], &vec![Same, Same, Leaves]));
        assert_eq!((ids(&after), &after.nodes, &after.changes), (vec!["checkout", "total", "subtotal"], &vec![0, 1, 3], &vec![Same, Changes, New]));
        assert_eq!(ways(&now), [("checkout", "total", Some(0)), ("total", "price", Some(1))]);
        assert_eq!(ways(&after), [("checkout", "total", Some(0)), ("total", "subtotal", None)], "the way that is there twice is one, and it is the one there is now");
        assert_eq!(after.canvas.edges[0].label.as_deref(), Some("asks for it"), "in the words of the later state");
        assert_eq!((now.canvas.nodes[1].text.as_deref(), &now.canvas.nodes[1].code), (Some("Prices every line."), &None));
        let total = &after.canvas.nodes[1];
        assert_eq!((total.title.as_deref(), total.text.as_deref(), total.at == now.canvas.nodes[1].at), (Some("Cart.total"), Some("Adds the tax."), true), "what it does not say stays");
        assert_eq!(total.code.as_ref().unwrap().text, "def total(self):\n    return self.subtotal()");
        assert_eq!((now.canvas.asked.as_deref(), after.canvas.asked.as_deref()), (Some("price"), None));
        assert_eq!((now.canvas.nodes[0].from_run, after.canvas.nodes[0].from_run, after.canvas.nodes[0].value.as_deref()), (true, false, Some("36")), "nobody ran the planned code");
    }

    #[test]
    fn a_canvas_without_states_is_its_only_stage() {
        for states in [json!([]), json!([{ "id": "now" }])] {
            let canvas = checked(&with(|c| { c["states"] = states; c["nodes"].as_array_mut().unwrap().truncate(2); c["nodes"][1].as_object_mut().unwrap().remove("in"); c["edges"].as_array_mut().unwrap().truncate(1); c["asked"] = Json::Null; })).unwrap().canvas;
            let stage = canvas.stage(0);
            assert_eq!((&stage.canvas, stage.nodes, stage.changes, stage.ways), (&canvas, vec![0, 1], vec![Change::Same; 2], vec![Some(0)]));
        }
    }

    /// What is there already is not new because only a later state leads to it.
    #[test]
    fn only_what_has_no_code_is_new() {
        let change = |node: Json| { let doc = with(|c| c["nodes"][3] = node); checked(&doc).unwrap_or_else(|e| panic!("{e}")).canvas.stage(1).changes[2] };
        let at = json!({ "file": "shop/cart.py", "name": "Cart.add", "lines": [4, 6] });
        assert_eq!(change(json!({ "id": "subtotal", "title": "Cart.add", "states": ["after"], "at": at })), Change::Same);
        assert_eq!(change(json!({ "id": "subtotal", "title": "Cart.add", "states": ["after"], "at": at, "code": { "language": "python", "text": "pass" } })), Change::Changes);
        assert_eq!(change(json!({ "id": "subtotal", "title": "A new service", "states": ["after"] })), Change::New);
    }

    #[test]
    fn ways_of_one_state_replace_only_the_same_way() {
        // Two ways between the same stops, told apart by their labels; the plan writes the second one again.
        let canvas = checked(&with(|c| {
            c["edges"][0]["label"] = json!("first");
            c["edges"][1] = json!({ "from": "checkout", "to": "total", "label": "second" });
            c["edges"][2]["label"] = json!("second");
        })).unwrap().canvas;
        let after = canvas.stage(1);
        assert_eq!(after.canvas.edges.iter().map(|e| e.label.as_deref()).collect::<Vec<_>>(), [Some("first"), Some("second"), None]);
        assert_eq!(after.ways, [Some(0), Some(1), None]);
        // On another line it is another way.
        let canvas = checked(&with(|c| {
            c["lines"] = json!([{ "id": "order" }, { "id": "money" }]);
            for i in [0, 1, 3] { c["edges"][i]["line"] = json!("order"); }
            c["edges"][2]["line"] = json!("money");
        })).unwrap().canvas;
        assert_eq!(canvas.stage(1).ways, [Some(0), None, None]);
    }

    /// Everything is confirmed, if anyone asks.
    struct Yes;
    impl Evidence for Yes {
        fn edge(&self, _: &Anchor, _: &Anchor, _: Option<&Anchor>, _: EdgeKind) -> bool { true }
        fn calls(&self, _: &Anchor, _: &Anchor, _: &str) -> bool { true }
        fn declared(&self, file: &str) -> Option<Vec<Declared>> { Index(files()).declared(file) }
    }

    #[test]
    fn planned_ways_are_never_confirmed_nor_in_doubt() {
        // After the change `checkout` calls `Cart.add`, which is there today.
        let doc = with(|c| {
            c["nodes"][3] = json!({ "id": "subtotal", "title": "Cart.add", "states": ["after"], "at": { "file": "shop/cart.py", "name": "Cart.add", "lines": [4, 6] } });
            c["edges"][3] = json!({ "from": "checkout", "to": "subtotal", "kind": "passed" });
        });
        let canvas = checked(&doc).unwrap().canvas;
        let known = canvas.checked(&files(), &Yes);
        assert_eq!(known.solid, [true, true, false, false]);
        assert_eq!(canvas.stage(1).ways, [Some(0), None]);
        let nothing = canvas.checked(&files(), &NoEvidence);
        assert_eq!(nothing.solid, [false; 4]);
        assert!(canvas.doubts(&nothing, &files(), &Yes).iter().all(|d| !d.starts_with("edges[2]") && !d.starts_with("edges[3]")));
    }

    #[test]
    fn what_is_wrong_with_states_is_said() {
        let first = "name the states first, the code as it is before what is planned: \"states\": [{\"id\": \"now\", \"label\": \"Now\"}, {\"id\": \"after\", \"label\": \"After\"}]";
        let table: Vec<(Json, String)> = vec![
            (with(|c| c["states"] = json!([])), format!("states: {first}")),
            (with(|c| c["states"] = json!((0..5).map(|i| json!({ "id": format!("s{i}") })).collect::<Vec<_>>())), "states: 5 states; a canvas holds at most 4".into()),
            (with(|c| c["states"][1]["id"] = json!("now")), "states[1].id: now is used by another state".into()),
            (with(|c| c["states"][1]["label"] = json!("After the whole of the refactoring")), "states[1].label: 34 characters; keep it to 24".into()),
            (with(|c| c["states"][1]["label"] = json!("")), "states[1].label: must not be empty".into()),
            (with(|c| c["nodes"][3]["states"] = json!(["later"])), "nodes[3].states: later is not one of the states: now, after".into()),
            (with(|c| c["edges"][2]["states"] = json!(["later"])), "edges[2].states: later is not one of the states: now, after".into()),
            (with(|c| c["nodes"][1]["in"] = json!({ "later": { "text": "x" } })), "nodes[1].in: later is not one of the states: now, after".into()),
            (with(|c| c["nodes"][1]["in"] = json!({ "now": { "text": "x" } })), "nodes[1].in: now is the code as it is; write that on the stop itself".into()),
            (with(|c| c["nodes"][2]["in"] = json!({ "after": { "text": "x" } })), "nodes[2].in: this stop is not in after".into()),
            (with(|c| { c["nodes"][3].as_object_mut().unwrap().remove("states"); }), "nodes[3].code: code that is not in the project yet cannot be in now: say \"states\": [\"after\"]".into()),
            (with(|c| { let stop = c["nodes"][1].as_object_mut().unwrap(); let code = stop["in"]["after"]["code"].clone(); stop.insert("code".into(), code); }), "nodes[1].code: code that is not in the project yet cannot be in now: say \"states\": [\"after\"], or put it under \"in\": {\"after\": ...}".into()),
            (with(|c| { let stop = c["nodes"][3].as_object_mut().unwrap(); stop.remove("states"); let code = stop.remove("code"); stop.insert("in".into(), json!({ "after": { "code": code } })); }), "nodes[3].in: it has no code now that could change: say \"states\": [\"after\"] if it is new, or where its code is with `at`".into()),
            (with(|c| c["edges"][3]["states"] = json!(["now"])), "edges[3].states: subtotal is not in now".into()),
            (with(|c| c["edges"][3]["from"] = json!("price")), "edges[3]: price and subtotal are in no state together".into()),
            (with(|c| for i in [0, 1, 3] { c["nodes"][i]["states"] = json!(["after"]); c["nodes"][i].as_object_mut().unwrap().remove("in"); c["nodes"][2] = json!({ "id": "price", "title": "price", "states": ["after"] }); }), "states: now has no stop".into()),
            (with(|c| { c["nodes"][1]["in"] = json!({ "after": {} }); c["nodes"].as_array_mut().unwrap().truncate(2); c["edges"].as_array_mut().unwrap().truncate(1); c["asked"] = Json::Null; }), "states: after shows the same as now; say what differs, by `states` on stops and ways and by `in` on a stop that changes".into()),
            (with(|c| { c["nodes"].as_array_mut().unwrap().truncate(1); c["edges"] = json!([]); c["asked"] = Json::Null; }), "states: after shows the same as now; say what differs, by `states` on stops and ways and by `in` on a stop that changes".into()),
        ];
        for (doc, sentence) in table {
            let problems = refused(&doc);
            assert!(problems.contains(&sentence), "{sentence}\n got {problems:?}");
        }
    }

    /// A file may come from anyone: what is wrong with it is said in a few words, however much of it is wrong.
    #[test]
    fn a_refusal_stays_small_whatever_the_file_says() {
        let (long, many) = ("a".repeat(2000), vec!["x"; 2000]);
        let mut lines = plan();
        lines["canvas"]["lines"] = (0..200).map(|n| json!({ "id": format!("{n}{}", "l".repeat(200)) })).collect();
        lines["canvas"]["edges"] = (0..MAX_EDGES).map(|_| json!({ "from": "checkout", "to": "total", "line": "x" })).collect();
        for (doc, first) in [
            (with(|c| { c["states"][0]["id"] = json!(long); c["nodes"][0]["states"] = json!(many); }), "states[0].id: 2000 characters; keep it to 40"),
            (with(|c| c["nodes"][0]["states"] = json!(many)), "nodes[0].states: 2000 states; a canvas holds at most 4"),
            (with(|c| c["nodes"][1]["in"] = (0..2000).map(|n| (format!("x{n}"), json!({ "text": "x" }))).collect::<serde_json::Map<_, _>>().into()), "nodes[1].in: 2000 states; a canvas holds at most 4"),
            (with(|c| c["edges"][0]["states"] = json!(many)), "edges[0].states: 2000 states; a canvas holds at most 4"),
            (lines, "lines: 200 lines; a map holds at most 12"),
            (with(|c| c["asked"] = json!(long)), "asked: aaaa"),
            (with(|c| c["version"] = json!(long)), "the JSON does not match the schema"),
        ] {
            let refusal = read(&doc["canvas"].to_string()).unwrap_err();
            assert!(refusal.problems.iter().any(|p| p.starts_with(first)), "{first}: {:.300?}", refusal.problems);
            assert!(refusal.to_string().len() < 8 * 1024 && refusal.problems.iter().map(String::len).sum::<usize>() < 8 * 1024, "{first}: {}", refusal.to_string().len());
        }
        // More than are listed are still counted.
        let refusal = read(&with(|c| for n in 0..30 { c["edges"].as_array_mut().unwrap().push(json!({ "from": format!("x{n}"), "to": "total" })); })["canvas"].to_string()).unwrap_err();
        assert!(refusal.count == 30 && refusal.problems.len() == 20 && refusal.to_string().ends_with("- and 10 more\n"), "{refusal}");
    }

    #[test]
    fn a_file_keeps_its_states() {
        let canvas = checked(&with(|c| c["nodes"][0]["from_run"] = json!(false))).unwrap().canvas;
        assert_eq!(read(&canvas.text()).unwrap(), canvas);
        assert!(canvas.to_save().0.text().contains("\"in\""));
        let refused = read(&plan()["canvas"].to_string().replace("[\"after\"]", "[\"later\"]")).unwrap_err().problems;
        assert!(refused.iter().any(|p| p.contains("later is not one of the states")), "{refused:?}");
    }
}
