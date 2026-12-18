use super::*;
use lenz_agent::result::lineage::{Edge, EdgeKind};
use lenz_agent::result::{Anchor, Pinned, Support, Value};

fn node(id: &str, kind: NodeKind, file: &str, line: u32, label: &str, value: Option<&str>) -> Node {
    Node { id: id.into(), kind, source: None, anchor: Pinned { anchor: Anchor { file: file.into(), start: line, end: line, symbol: Some(label.into()) }, hash: String::new() },
        label: label.into(), explanation: String::new(), value: value.map(Value::illustrative), before: None, after: None, support: Support::Claimed }
}

fn edge(from: usize, to: usize) -> Edge {
    Edge { from, to, kind: EdgeKind::Assigned, explanation: String::new(), at: None, support: Support::Claimed, evidence: None }
}

/// price and qty merge into total, stored into the cart.
fn graph() -> Lineage {
    let mut stored = node("stored", NodeKind::Mutation, "cart.rb", 9, "@total", None);
    stored.before = Some(Value::illustrative("0"));
    stored.after = Some(Value::illustrative("36"));
    Lineage { format: lenz_agent::result::FORMAT, direction: Direction::CameFrom, focus: 3,
        nodes: vec![
            node("price", NodeKind::Source, "cart.rb", 2, "price", Some("12")),
            node("qty", NodeKind::Source, "orders.rb", 4, "qty", Some("3")),
            node("total", NodeKind::Merge, "cart.rb", 5, "price * qty", Some("37")),
            stored,
        ],
        edges: vec![edge(0, 2), edge(1, 2), edge(2, 3)],
        steps: vec![0, 1, 2, 3] }
}

fn view() -> LineageView {
    let question = Question { direction: Direction::CameFrom, at: Anchor { file: "cart.rb".into(), start: 9, end: 9, symbol: Some("@total".into()) } };
    let mut v = LineageView::new(1, question, "@total".into(), None);
    let fresh = Freshness { nodes: vec![Fresh::Current; 4], edges: vec![Fresh::Current; 3] };
    v.show(graph(), Origin { model: Model { agent: "claude".into(), model: "default".into() }, cached: false, partial: false }, fresh);
    v
}

#[test]
fn replay_stays_within_its_steps_and_selects_each_step() {
    let mut v = view();
    assert_eq!((v.step, v.selected), (0, Some(3)), "Replay starts at the origin with the asked value selected");
    assert!(!v.go(Step::Back), "Back at the first step stays");
    assert!(v.go(Step::Last));
    assert_eq!((v.step, v.selected), (3, Some(3)));
    assert!(!v.go(Step::Next), "Next at the last step stays");
    assert!(v.go(Step::Back), "End then Up: one step back from the last");
    assert_eq!((v.step, v.selected), (2, Some(2)));
    assert!(v.go(Step::First));
    assert_eq!(v.pointer(), Some(("cart.rb", 2)));
    assert!(v.select(1));
    assert_eq!((v.step, v.pointer()), (1, Some(("orders.rb", 4))));
    assert!(!v.select(9), "a node the graph does not have");
    // A step past the end (a shorter graph) is clamped on use.
    v.step = 40;
    assert_eq!(v.current().map(|(i, _)| i), Some(3));
    assert!(v.go(Step::Back));
    assert_eq!(v.step, 2);

    let mut empty = LineageView::new(2, v.question.clone(), "x".into(), Some(Filter::WhyNil));
    assert!(!empty.go(Step::Last) && !empty.go(Step::Back));
    assert_eq!((empty.pointer(), empty.breadcrumb(), empty.values_so_far()), (None, None, vec![]));
    assert_eq!(empty.title(), "Where did x come from? (why can this be nil?)");
}

#[test]
fn values_breadcrumb_and_chips_follow_replay_and_flag_bad_arithmetic() {
    let mut v = view();
    assert_eq!(v.breadcrumb().as_deref(), Some("came from: price → price * qty → @total"));
    assert_eq!(v.values_so_far(), vec![("price".to_owned(), "12".to_owned())]);
    v.go(Step::Last);
    assert_eq!(v.values_so_far().last(), Some(&("@total".to_owned(), "0 → 36".to_owned())));

    // The diagram shows every step's chip; 12 * 3 is 36, not 37.
    v.view = View::Diagram;
    let chips = v.chips("cart.rb");
    assert_eq!(chips.iter().map(|c| (c.line, c.text.as_str())).collect::<Vec<_>>(),
        vec![(2, "price = 12"), (5, "price * qty = 37"), (9, "@total = 0 → 36")]);
    assert_eq!(chips.get(1).and_then(|c| c.mismatch.as_deref()), Some("36"));
    assert!(chips.get(2).is_some_and(|c| c.current));
    // Replay shows only the steps so far.
    v.view = View::Replay;
    v.go(Step::First);
    assert_eq!(v.chips("cart.rb").len(), 1);
    assert_eq!(v.chips("orders.rb").len(), 0);
    v.go(Step::Next);
    assert_eq!(v.chips("orders.rb").first().map(|c| c.text.as_str()), Some("qty = 3"));

    // An edited step shows no chip, and one moved by edits above it shows at its new line.
    v.view = View::Diagram;
    v.fresh = Some(Freshness { nodes: vec![Fresh::Moved { start: 3, end: 3 }, Fresh::Current, Fresh::Stale, Fresh::Current], edges: vec![] });
    assert_eq!(v.chips("cart.rb").iter().map(|c| c.line).collect::<Vec<_>>(), vec![3, 9]);
    assert_eq!(v.describe(2).as_deref(), Some("merge  price * qty  37  cart.rb:5  (changed since)"));
}

#[test]
fn a_long_path_is_shortened_in_the_middle() {
    let nodes: Vec<Node> = (0..9).map(|i| node(&format!("n{i}"), NodeKind::Transform, "a.py", i + 1, &format!("v{i}"), None)).collect();
    let edges = (0..8).map(|i| edge(i, i + 1)).collect();
    let graph = Lineage { format: lenz_agent::result::FORMAT, direction: Direction::GoesTo, focus: 0, nodes, edges, steps: (0..9).collect() };
    let mut v = LineageView::new(1, Question { direction: Direction::GoesTo, at: Anchor { file: "a.py".into(), start: 1, end: 1, symbol: None } }, "v0".into(), None);
    v.show(graph, Origin { model: Model { agent: "a".into(), model: "m".into() }, cached: true, partial: false }, Freshness { nodes: vec![], edges: vec![] });
    assert_eq!(v.breadcrumb().as_deref(), Some("goes to: v0 → v1 → v2 → … → v6 → v7 → v8"));
    assert_eq!(v.title(), "Where does v0 go?");
    for i in 0..300 { v.note(format!("line {i}")); }
    assert_eq!((v.log.len(), v.log.first().map(String::as_str)), (MAX_LOG, Some("line 100")));
}

#[test]
fn the_tree_starts_at_the_asked_value_and_shows_a_meeting_node_once() {
    let mut v = view();
    let rows = v.rows();
    assert_eq!(rows.iter().map(|r| (r.depth, r.node, r.repeat)).collect::<Vec<_>>(), vec![(0, 3, false), (1, 2, false), (2, 0, false), (2, 1, false)]);
    assert_eq!(rows.get(1).and_then(|r| r.edge), Some((EdgeKind::Assigned, Support::Claimed)));
    assert_eq!(v.selected_row(&rows), Some(0));

    // Two paths into one node: the second is a repeat and is not expanded again.
    let mut graph = graph();
    graph.nodes.push(node("copy", NodeKind::Transform, "cart.rb", 3, "copy", Some("12")));
    graph.edges = vec![edge(0, 4), edge(4, 2), edge(0, 2), edge(1, 2), edge(2, 3)];
    graph.steps = vec![0, 1, 4, 2, 3];
    let fresh = Freshness { nodes: vec![Fresh::Current; 5], edges: vec![Fresh::Current; 5] };
    let origin = v.origin.clone().expect("shown");
    v.show(graph, origin, fresh);
    let rows = v.rows();
    assert_eq!(rows.iter().map(|r| (r.depth, r.node, r.repeat)).collect::<Vec<_>>(),
        vec![(0, 3, false), (1, 2, false), (2, 4, false), (3, 0, false), (2, 0, true), (2, 1, false)]);

    // The diagram's columns: the longest path from an origin, so copy sits between price and the merge.
    assert_eq!(v.columns(), vec![0, 0, 2, 3, 1]);
    // Replay lists the steps in order.
    v.view = View::Replay;
    assert_eq!(v.rows().iter().map(|r| r.node).collect::<Vec<_>>(), vec![0, 1, 4, 2, 3]);
    assert_eq!(v.step_label().as_deref(), Some("Step 1 of 5"));
    v.go(Step::Last);
    assert_eq!(v.step_label().as_deref(), Some("Step 5 of 5"));
    assert_eq!(v.status_text(), "5 steps");
    assert_eq!(v.status_line(), "Step 5 of 5");
    v.view = View::Diagram;
    assert_eq!(v.status_line(), "5 steps");

    let mut empty = LineageView::new(2, v.question.clone(), "x".into(), None);
    assert!(empty.rows().is_empty() && empty.step_label().is_none() && empty.columns().is_empty());
    assert_eq!(empty.status_text(), "Gathering the code…");
    empty.status = Status::Asking { agent: "claude".into() };
    assert_eq!(empty.status_text(), "Asking claude…");
}

#[test]
fn project_files_are_named_relative_with_forward_slashes() {
    let root = Path::new("/work/shop");
    assert_eq!(project_file(root, Path::new("/work/shop/src/cart.rb")).as_deref(), Some("src/cart.rb"));
    assert_eq!(project_file(root, Path::new("/elsewhere/cart.rb")), None);
    assert_eq!(project_file(root, root), None);
}

#[test]
fn a_recording_replaces_examples_with_hits_and_marks_steps_not_reached() {
    use crate::agent::recording::{observe, Probe};
    let mut v = view();
    let probe = |file: &str, line: u32, name: &str, value: &str, hit: u32| Probe { file: file.into(), line, name: name.into(), value: value.into(), hit };
    let probes = [probe("cart.rb", 2, "price", "12", 1), probe("cart.rb", 5, "total", "36", 1), probe("cart.rb", 5, "total", "48", 2), probe("cart.rb", 9, "@total", "36", 1)];
    let recorded = observe(v.graph.as_ref().unwrap(), &probes, &v.examples());
    v.record(recorded);
    let chips: Vec<String> = v.chips("cart.rb").iter().map(Chip::display).collect();
    assert_eq!(chips, ["price = 12", "price * qty = 36 (hit 1 of 2; the Agent said 37)", "@total = 0 → 36"], "recorded values drop the e.g.");
    assert_eq!(v.chips("orders.rb").iter().map(Chip::display).collect::<Vec<_>>(), ["qty: not reached in this run"]);
    assert!(v.arithmetic.iter().all(|a| !matches!(a, Some(Arith::Mismatch { .. }))), "the arithmetic is checked on the recorded values");
    assert!(v.status_text().ends_with("· Recorded 3 of 4 steps · 1 not reached in this run · 1 differs from the Agent's example"), "{}", v.status_text());
    // The hit scrubber moves the selected step through its hits, within them.
    assert!(v.select(2));
    assert!(!v.step_hit(false), "no hit before the first");
    assert!(v.step_hit(true));
    assert_eq!(v.chips("cart.rb")[1].display(), "price * qty = 48 (gives 36)", "Lenz's arithmetic check outranks the note");
    assert_eq!(v.recorded(2).and_then(|r| r.note()).as_deref(), Some("hit 2 of 2; the Agent said 37"));
    assert!(!v.step_hit(true), "none after the last");
    assert!(v.select(1));
    assert!(!v.step_hit(true), "a step not reached has no hits");
}
