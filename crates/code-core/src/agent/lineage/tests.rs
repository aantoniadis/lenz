use super::*;
use super::panel::{fit, Badge, TWO_COLUMNS};
use crate::agent::sketch::Part;
use crate::session::CommandId;
use lenz_agent::result::lineage::{Edge, EdgeKind, SourceKind};
use lenz_agent::result::{Anchor, Pinned, Support, Value};

fn node(id: &str, kind: NodeKind, file: &str, line: u32, label: &str, value: Option<&str>) -> Node {
    Node { id: id.into(), kind, source: None, anchor: Pinned { anchor: Anchor { file: file.into(), start: line, end: line, symbol: Some(label.into()) }, hash: String::new(), first: None },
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
    assert_eq!((v.step, v.selected), (3, Some(3)), "the asked value, the last step, is selected");
    assert!(!v.go(Step::Next), "Next at the last step stays");
    v.replay();
    assert_eq!((v.view, v.step, v.selected), (View::Replay, 0, Some(0)), "Replay from the last step starts at the origin");
    assert!(!v.go(Step::Back), "Back at the first step stays");
    v.go(Step::Next);
    v.replay();
    assert_eq!(v.step, 1, "from any other step it goes on there");
    assert!(v.go(Step::Last));
    assert_eq!((v.step, v.selected), (3, Some(3)));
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
    assert_eq!((empty.pointer(), empty.breadcrumb(), empty.ledger()), (None, None, vec![]));
    assert_eq!(empty.title(), "Where did x come from? (why can this be nil?)");
    // A graph whose focus is not among its steps still selects one of them.
    let mut lost = graph();
    lost.steps = vec![0, 1];
    empty.show(lost, v.origin.clone().unwrap(), Freshness { nodes: vec![], edges: vec![] });
    assert_eq!((empty.step, empty.selected), (0, Some(0)));
}

#[test]
fn values_breadcrumb_and_chips_follow_replay_and_flag_bad_arithmetic() {
    let mut v = view();
    assert_eq!(v.breadcrumb().as_deref(), Some("came from: price → price * qty → @total"));

    // The diagram shows every step's chip; 12 * 3 is 36, not 37.
    let chips = v.chips("cart.rb");
    assert_eq!(chips.iter().map(|c| (c.line, c.text.as_str())).collect::<Vec<_>>(),
        vec![(2, "price = 12"), (5, "price * qty = 37"), (9, "@total = 0 → 36")]);
    assert_eq!(chips.get(1).and_then(|c| c.mismatch.as_deref()), Some("36"));
    assert!(chips.get(2).is_some_and(|c| c.changed));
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
}

fn text(parts: Vec<(String, Part)>) -> String { parts.into_iter().map(|(t, _)| t).collect() }

#[test]
fn a_row_says_what_a_step_is_and_where_and_marks_what_lenz_cannot_confirm() {
    let mut v = view();
    let graph = v.graph.as_mut().unwrap();
    graph.nodes[0].source = Some(SourceKind::UserInput);
    for node in &mut graph.nodes { node.support = Support::Verified; }
    graph.edges[0].support = Support::Verified;
    graph.edges[2].support = Support::Verified;
    assert_eq!([0, 1, 2, 3].map(|n| v.badge(n)), [Badge::Verified, Badge::Verified, Badge::Claimed, Badge::Verified], "one unconfirmed hand-off into the merge makes it Claimed");
    let rows = v.rows();
    let row = |v: &LineageView, n: usize, cols: usize| text(fit(v.row_parts(&v.rows()[n], n, cols), cols));
    assert_eq!(row(&v, 0, 60), format!("{:<51}cart.rb:9", "@total  0 → 36  you asked here"));
    assert_eq!(row(&v, 1, 70), format!("{:<61}cart.rb:5", "└─ price * qty  37 (gives 36)  assigned · merge · claimed"));
    assert_eq!(v.row_parts(&rows[1], 1, 70)[3], ("37 (gives 36)".into(), Part::Changed), "a value that does not add up needs a look");
    assert_eq!(row(&v, 2, 70).split("  ").map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>(), ["└─ price", "12", "assigned · source · user input", "cart.rb:2"]);
    assert!(row(&v, 3, 70).starts_with("  └┄ qty"), "a dashed line for a claimed hand-off");
    // A short row drops the note, then the place, then cuts the name; it never runs over.
    assert_eq!(row(&v, 1, 45), format!("{:<36}cart.rb:5", "└─ price * qty  37 (gives 36)"));
    assert_eq!(row(&v, 1, 32), "└─ price * qty  37 (gives 36)");
    for cols in 8..90 { for n in 0..4 { assert!(lenz_content::wrap::width(&row(&v, n, cols)) <= cols, "{n} in {cols}"); } }

    v.fresh = Some(Freshness { nodes: vec![Fresh::Current, Fresh::Current, Fresh::Stale, Fresh::Current], edges: vec![] });
    assert_eq!(v.badge(2), Badge::Changed);
    assert!(v.recedes(&rows[1]) && !v.recedes(&rows[0]));
    assert!(row(&v, 1, 90).contains("merge · changed since"));
    v.replay();
    let rows = v.rows();
    assert!(text(v.row_parts(&rows[0], 0, 90)).starts_with("▶  1. price"));
    assert_eq!(rows.iter().map(|r| v.recedes(r)).collect::<Vec<_>>(), [false, true, true, true], "the steps ahead recede");
}

#[test]
fn the_narration_keeps_its_rows_and_puts_lenzs_evidence_first() {
    let mut v = view();
    let graph = v.graph.as_mut().unwrap();
    graph.nodes[2].explanation = "The two meet here.\nThen the cart keeps what they give until the order is paid or the cart is dropped.".into();
    graph.edges[1].evidence = Some("same event name \"order.paid\"".into());
    graph.nodes[0].explanation = "Read\u{202e} once.".into();
    assert!(v.select(2));
    let told = v.narration(60, 2).unwrap();
    assert_eq!((told.badge, told.name.as_str(), told.from, told.lead), (Badge::Claimed, "price * qty", 10, 23));
    assert_eq!(told.rows, ["Linked by the same event name \"order.", "paid\". The two meet here. Then the cart keeps what they giv…"]);
    assert_eq!(v.narration(200, 2).unwrap().rows.len(), 1, "one row holds it all");
    for cols in 1..120 {
        let told = v.narration(cols, 2).unwrap();
        assert!(told.rows.len() <= 2 && told.lead <= cols);
        for (n, row) in told.rows.iter().enumerate() { assert!(lenz_content::wrap::width(row) + if n == 0 { told.lead } else { 0 } <= cols, "{cols}: {told:?}"); }
    }
    assert_eq!(v.narration(60, 0), None);
    assert!(v.select(0));
    assert_eq!(v.narration(60, 1).unwrap().rows, ["Read\u{fffd} once."], "what would reorder the text shows");
}

#[test]
fn the_ledger_keeps_one_value_for_each_name_and_shows_what_a_step_changes() {
    let mut v = view();
    v.graph.as_mut().unwrap().nodes[0].source = Some(SourceKind::Request);
    v.replay();
    let shown = |v: &LineageView| v.ledger().iter().map(|e| text(e.parts())).collect::<Vec<_>>();
    assert_eq!(shown(&v), ["▸ price  12  source · request"]);
    v.go(Step::Next);
    v.go(Step::Next);
    assert_eq!(shown(&v), ["  price  12  source · request", "  qty  3  source", "▸ price * qty  37  assigned from price, qty"]);
    v.go(Step::Next);
    assert_eq!(shown(&v)[3], "▸ @total  0 → 36  assigned from price * qty", "the step that changes it says from what");
    assert_eq!(v.ledger()[3].parts()[3].1, Part::Changed);

    // The same name in the same file is one value, which a later step changes; in another file it is another's.
    let graph = v.graph.as_mut().unwrap();
    graph.nodes[2].label = "price".into();
    graph.nodes[1].label = "@total".into();
    v.go(Step::Back);
    assert_eq!(shown(&v), ["▸ price  12 → 37  assigned from price, @total", "  @total  3  source"]);
    v.go(Step::Next);
    assert_eq!(shown(&v), ["  price  37  assigned from price, @total", "  @total  3  source", "▸ @total  0 → 36  assigned from price"]);
}

#[test]
fn the_panel_gives_up_its_last_row_then_the_narration_and_never_the_body() {
    let mut v = view();
    let shape = |v: &LineageView, cols: usize, rows: usize| { let p = v.plan(cols, rows); (p.status.is_some(), p.narration, p.heads.is_some(), p.footer.len()) };
    // With one row to say at every step one is kept; the longest step decides.
    assert_eq!(shape(&v, 100, 40), (true, 1, false, 3));
    v.graph.as_mut().unwrap().nodes[1].explanation = "It is read from the form as text. ".repeat(12);
    assert_eq!((shape(&v, 100, 40), shape(&v, 60, 40).1), ((true, 4, false, 3), 4));
    let shape = |v: &LineageView, cols: usize, rows: usize| { let p = v.plan(cols, rows); (p.status.is_some(), p.narration, p.heads.is_some(), p.footer.len()) };
    assert_eq!(shape(&v, 100, 12), (true, 2, false, 3));
    assert_eq!(shape(&v, 100, 9), (true, 2, false, 3));
    assert_eq!(shape(&v, 100, 8), (true, 1, false, 3), "a fourth list row before a second row of words");
    assert_eq!(shape(&v, 100, 7), (true, 1, false, 3));
    assert_eq!(shape(&v, 100, 6), (true, 1, false, 0));
    assert_eq!(shape(&v, 100, 5), (true, 0, false, 0));
    assert_eq!(shape(&v, 100, 2), (false, 0, false, 0));
    for rows in 0..30 { for cols in [0, 1, 30, TWO_COLUMNS, 160] { for replay in [false, true] {
        v.view = if replay { View::Replay } else { View::Diagram };
        let (status, narration, heads, footer) = shape(&v, cols, rows);
        let used = 1 + usize::from(status) + narration + usize::from(heads) + usize::from(footer > 0);
        assert!(rows < 2 || used < rows, "{cols}x{rows} leaves the body a row");
    } } }
    v.view = View::Diagram;
    let plan = v.plan(100, 12);
    assert_eq!(plan.status, Some(("Step 4 of 4".into(), false)));
    assert_eq!(plan.crumb, Some((14, "came from: price → price * qty → @total".into())));
    assert_eq!(v.plan(40, 12).crumb, Some((14, "came from: price → price …".into())));
    assert_eq!(v.plan(24, 12).crumb, None);
    v.replay();
    assert_eq!(v.plan(TWO_COLUMNS, 12).split, Some(36));
    assert!(v.plan(TWO_COLUMNS, 12).heads.is_some());
    assert_eq!(v.plan(TWO_COLUMNS - 1, 12).split, None, "the steps alone, which hold the values");

    // Without a graph the body says how it goes; why it failed is told once.
    let mut failed = LineageView::new(2, v.question.clone(), "x".into(), None);
    failed.note("Gathering the code for local".into());
    failed.note("The Agent did not answer".into());
    failed.status = Status::Failed("The Agent did not answer".into());
    let plan = failed.plan(60, 10);
    assert_eq!((plan.status, plan.notes, plan.footer.len(), plan.narration),
        (Some(("The Agent did not answer".into(), true)), vec![("Gathering the code for local".into(), false)], 0, 0));
    assert_eq!(failed.plan(12, 10).notes.iter().filter(|(_, bad)| *bad).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["The Agent", "did not", "answer"], "wrapped where the row above cuts it");
}

#[test]
fn the_controls_keep_their_places_while_stepping() {
    let mut v = view();
    let labels = |v: &LineageView, cols: usize| v.controls(false, cols, "Tree").into_iter().map(|(_, label)| label).collect::<Vec<_>>();
    assert_eq!(labels(&v, 160), ["Open Code", "Record", "Replay", "Last", "Next", "Back", "First"]);
    v.replay();
    assert_eq!(labels(&v, 80), ["Open Code", "Record", "Tree", ">|", ">", "<", "|<"]);
    assert_eq!(v.controls(true, 160, "Tree")[1].1, "Stop Recording");
    v.status = Status::Asking { agent: "local".into() };
    v.graph = None;
    assert_eq!(labels(&v, 160), ["Cancel"]);
}

#[test]
fn a_trace_offers_its_recording_and_the_hits_of_the_stop_it_is_on() {
    let mut v = view();
    assert_eq!(v.actions(false), [(CommandId::RecordValues, "Record")]);
    assert_eq!(v.actions(true), [(CommandId::CancelRecording, "Stop Recording")]);
    // A stop that a loop came to more than once has its hits beside it.
    let hits = |hits: &[&str]| Some(crate::agent::recording::StepRecord { observed: Observed::Recorded, hits: hits.iter().map(|h| h.to_string()).collect(), hit: 0, example: None });
    let on = v.selected.unwrap();
    v.recording = Some(crate::agent::recording::Recorded { steps: (0..v.steps()).map(|n| hits(if n == on { &["1", "2"] } else { &["1"] })).collect(), summary: String::new() });
    assert_eq!(v.actions(false)[1..], [(CommandId::RecordingPreviousHit, "‹ Hit"), (CommandId::RecordingNextHit, "Hit ›")]);
    v.status = Status::Failed("no answer".into());
    v.graph = None;
    assert_eq!(v.actions(false), []);
    v.status = Status::Asking { agent: "local".into() };
    assert_eq!(v.actions(false), [(CommandId::CancelLineage, "Cancel")]);
}

#[test]
fn a_trace_says_how_it_goes_why_it_failed_and_what_there_is_to_know_of_its_answer() {
    let mut v = view();
    assert_eq!((v.waiting(), v.aside()), (None, None), "an answer speaks for itself");
    v.origin.as_mut().unwrap().cached = true;
    v.recording_note = Some("Running the test…".into());
    assert_eq!(v.aside().as_deref(), Some("from the cache · Running the test…"));
    v.graph = None;
    v.log = vec!["Read cart.rb:1–9".into()];
    v.status = Status::Asking { agent: "local".into() };
    let w = v.waiting().unwrap();
    assert_eq!((w.status.as_str(), w.meter.as_deref(), w.failed, w.notes), ("Asking local…", Some("0 s"), false, vec!["Read cart.rb:1–9".to_owned()]));
    (v.report, v.status) = (Some("2 turns".into()), Status::Failed("the Agent gave\nno answer".into()));
    let w = v.waiting().unwrap();
    assert_eq!((w.status.as_str(), w.meter, w.failed, w.notes), ("the Agent gave no answer", None, true, vec!["Read cart.rb:1–9".to_owned(), "2 turns".to_owned()]));
    assert_eq!(v.aside(), None);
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
    v.go(Step::First);
    assert_eq!(v.step_label().as_deref(), Some("Step 1 of 5"));
    v.go(Step::Last);
    assert_eq!(v.step_label().as_deref(), Some("Step 5 of 5"));
    assert_eq!(v.status_text(), "5 steps");
    assert_eq!(v.status_line(), "Step 5 of 5");
    v.view = View::Diagram;
    assert_eq!(v.status_line(), "Step 5 of 5", "the diagram steps too");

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
    let shown = |v: &LineageView, file: &str| v.chips(file).iter().map(|c| { let (lead, text) = c.display(); format!("{lead}{text}") }).collect::<Vec<_>>();
    assert_eq!(shown(&v, "cart.rb"), ["price = 12", "price * qty = 36 (hit 1 of 2; the Agent said 37)", "@total = 0 → 36"], "recorded values drop the e.g.");
    assert_eq!(shown(&v, "orders.rb"), ["qty: not reached in this run"]);
    assert!(v.arithmetic.iter().all(|a| !matches!(a, Some(Arith::Mismatch { .. }))), "the arithmetic is checked on the recorded values");
    assert!(v.status_text().ends_with("· Recorded 3 of 4 steps · 1 not reached in this run · 1 differs from the Agent's example"), "{}", v.status_text());
    // The hit scrubber moves the selected step through its hits, within them.
    assert!(v.select(2));
    assert!(!v.step_hit(false), "no hit before the first");
    assert!(v.step_hit(true));
    assert_eq!(v.chips("cart.rb")[1].display(), ("", "price * qty = 48 (gives 36)".to_owned()), "Lenz's arithmetic check outranks the note");
    assert_eq!(v.recorded(2).and_then(|r| r.note()).as_deref(), Some("hit 2 of 2; the Agent said 37"));
    assert!(!v.step_hit(true), "none after the last");
    assert!(v.select(1));
    assert!(!v.step_hit(true), "a step not reached has no hits");
}

#[test]
fn a_lineage_in_words_holds_recorded_values_only_for_an_agent_on_this_machine() {
    let mut v = view();
    v.graph.as_mut().unwrap().nodes[2].explanation = "Priced\nper item.".into();
    let told = v.told(false).unwrap();
    assert!(told.starts_with("Lineage: Where did @total come from?\n1. cart.rb:2 `price` = 12 (source, claimed): \n2. orders.rb:4 `qty` = 3 ("), "{told}");
    assert!(told.contains("\n3. cart.rb:5 `price * qty` = 37 (gives 36) (merge, assigned from step 1, assigned from step 2, claimed): Priced per item."), "{told}");
    assert_eq!(told, v.told(true).unwrap(), "nothing is recorded yet");

    let probe = crate::agent::recording::Probe { file: "orders.rb".into(), line: 4, name: "qty".into(), value: "secret-7".into(), hit: 1 };
    v.record(crate::agent::recording::observe(v.graph.as_ref().unwrap(), &[probe], &v.examples()));
    assert!(v.told(true).unwrap().contains("`qty` = secret-7 (") && v.told(true).unwrap().contains("recorded in a real run"), "{:?}", v.told(true));
    let told = v.told(false).unwrap();
    assert!(!told.contains("secret-7") && told.contains("`qty` = 3 (an example; the user also has a recording of a real run, which you are not given)"), "{told}");
    // Nor a number worked out from recorded ones, as the arithmetic is then checked on those.
    let probe = |file: &str, line: u32, name: &str, value: &str| crate::agent::recording::Probe { file: file.into(), line, name: name.into(), value: value.into(), hit: 1 };
    let mut v = view();
    let probes = [probe("cart.rb", 2, "price", "12"), probe("orders.rb", 4, "qty", "7001"), probe("cart.rb", 5, "total", "50")];
    v.record(crate::agent::recording::observe(v.graph.as_ref().unwrap(), &probes, &v.examples()));
    assert!(v.told(true).unwrap().contains("50 (gives 84012)"), "{:?}", v.told(true));
    let told = v.told(false).unwrap();
    assert!(!told.contains("7001") && !told.contains("84012") && !told.contains("= 50"), "{told}");
    assert!(LineageView::new(2, v.question.clone(), "x".into(), None).told(true).is_none());
}

/// Nothing is cut in the cards, none is outside the columns or on another, and every hand-off is drawn, at every width
/// that holds a card.
#[test]
fn the_cards_hold_every_name_and_value_whole_at_every_width() {
    let mut v = view();
    let long = "[{ challengeId: 12, rank: 3, points: 120, bestQuery: 'SELECT * FROM orders', difficulty: 'medium' }]";
    {
        let graph = v.graph.as_mut().unwrap();
        graph.nodes[2].value = Some(Value::illustrative(long));
        graph.nodes[0].label = "a_rather_long_name_for_a_price_before_tax_and_discount".into();
        // price is used once more at the end: a hand-off past the sum.
        graph.edges.push(edge(0, 3));
    }
    assert_eq!(v.chart(29), chart::Chart::default(), "no room for a card beside the two lanes");
    for cols in 30..200 {
        let c = v.chart(cols);
        assert_eq!((c.cards.len(), c.wires.len()), (4, 4), "{cols}");
        for card in &c.cards {
            let text = card.cols - chart::PAD;
            assert!(card.left + card.cols <= c.right && c.right <= cols && card.top + card.high <= c.high, "{cols}: {card:?}");
            assert!(card.name.iter().chain(&card.value).all(|row| lenz_content::wrap::width(row) <= text), "{cols}: {card:?}");
            assert!(lenz_content::wrap::width(&card.what) + 2 + lenz_content::wrap::width(&card.place) <= text + 2, "{cols}: {card:?}");
            let squeeze = |rows: &[String]| rows.concat().replace(' ', "");
            assert_eq!(squeeze(&card.name), v.name(card.node).replace(' ', ""), "{cols}");
            assert_eq!(squeeze(&card.value), v.value(card.node).unwrap().0.replace(' ', ""), "{cols}");
            for other in c.cards.iter().filter(|o| o.node != card.node) {
                let apart = card.left + card.cols <= other.left || other.left + other.cols <= card.left || card.top + card.high <= other.top || other.top + other.high <= card.top;
                assert!(apart, "{cols}: {card:?} on {other:?}");
            }
        }
        for wire in &c.wires { assert!(c.cards[wire.from].top < c.cards[wire.to].top, "{cols}: the value goes down"); }
    }
    let wide = v.chart(160);
    assert_eq!(wide.cards.iter().map(|c| c.node).collect::<Vec<_>>(), [0, 1, 2, 3]);
    assert!(wide.cards[0].top == wide.cards[1].top && wide.cards[0].left < wide.cards[1].left, "two sources beside each other");
    assert_eq!(wide.wires.iter().map(|w| w.lane).collect::<Vec<_>>(), [None, None, None, Some(0)], "the one past the sum has a lane");
    assert_eq!((wide.cards[1].beside, wide.cards[1].value.clone(), wide.cards[1].place.as_str()), (true, vec!["3".to_owned()], "orders.rb:4"));
    assert!(v.chart(40).cards[1].top > v.chart(40).cards[0].top, "narrow: one under the other");
    // A whole file as a value ends somewhere.
    v.graph.as_mut().unwrap().nodes[2].value = Some(Value::illustrative(long.repeat(40)));
    let card = v.chart(80).cards[2].clone();
    assert!(card.value.len() == 12 && card.value[11].ends_with('…'));
}

#[test]
fn a_list_puts_a_value_that_does_not_fit_on_rows_of_its_own() {
    let mut v = view();
    let long = "[{ challengeId: 12, rank: 3, points: 120, bestQuery: 'SELECT * FROM orders' }]";
    v.graph.as_mut().unwrap().nodes[0].value = Some(Value::illustrative(long));
    v.replay();
    let rows = v.rows();
    let list = v.list(&rows, 44);
    let said = |parts: &[(String, Part)]| parts.iter().map(|(t, _)| t.as_str()).collect::<String>();
    assert_eq!(list.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [0, 0, 0, 0, 1, 2, 3], "{list:?}");
    assert!(said(&list[0].1).starts_with("▶  1. price") && said(&list[1].1).trim_start().starts_with("[{ challengeId: 12,"));
    assert_eq!(list[1..4].iter().map(|(_, parts)| said(parts)).collect::<String>().replace(' ', ""), long.replace(' ', ""));
    assert!(said(&list[4].1).starts_with("   2. qty  3"), "a short value stays beside its name, without where it is: {:?}", list[4]);
    assert!(list.iter().all(|(_, parts)| lenz_content::wrap::width(&said(parts)) <= 44));
}

#[test]
fn the_code_of_a_step_shows_around_its_lines_without_their_indentation() {
    let lines = ["    def add(qty)", "      count = qty.to_i", "", "      @total = count * 2", "    end", "  end"].map(String::from).to_vec();
    let code = Code { file: "cart.rb".into(), start: 4, end: 4, first: 1, lines };
    assert_eq!(code.place(), "cart.rb:4");
    assert_eq!(code.rows(3), [(3, "", false), (4, "  @total = count * 2", true), (5, "end", false)]);
    assert_eq!(code.rows(9).len(), 6);
    assert_eq!(code.rows(9)[0], (1, "  def add(qty)", false));
    assert_eq!(Code::wanted(1, 1), (1, 5));
    assert_eq!(Code::wanted(40, 900), (36, 56), "a step on a whole file reads a screen of it");
}

/// The trace's stops as its canvas shows them, by row.
fn canvas_rows(v: &LineageView) -> (Vec<String>, crate::agent::canvas::Marks) {
    let (canvas, marks) = v.drawing().unwrap();
    let layout = crate::agent::canvas::lines::layout(&canvas);
    (layout.order.iter().map(|i| canvas.nodes[*i].title.clone().unwrap()).collect(), marks)
}

#[test]
fn a_trace_keeps_recorded_values_out_of_its_document() {
    use crate::agent::canvas::{Here, Shown};
    use crate::agent::recording::{Observed, Recorded, StepRecord};
    let mut v = view();
    let hits = |hits: &[&str], observed| Some(StepRecord { observed, hits: hits.iter().map(|h| (*h).to_owned()).collect(), hit: 0, example: None });
    let mut steps = vec![None, hits(&["secret-7", "secret-8"], Observed::Recorded), hits(&[], Observed::NotReached), hits(&["secret-9"], Observed::Recorded)];
    for (step, example) in steps.iter_mut().zip([None, Some("3"), Some("37"), Some("36")]) { if let Some(step) = step { step.example = example.map(str::to_owned); } }
    v.record(Recorded { steps, summary: "Recorded".into() });
    v.fresh = Some(Freshness { nodes: vec![Fresh::Moved { start: 7, end: 7 }, Fresh::Current, Fresh::Stale, Fresh::Current], edges: vec![] });
    let (canvas, marks) = v.drawing().unwrap();
    let json = serde_json::to_string(&canvas).unwrap();
    assert!(!json.contains("secret") && json.contains("\"value\":\"3\"") && json.contains("\"after\":\"36\""), "{json}");
    assert_eq!(marks.stops.iter().map(|s| s.value.clone().unwrap()).collect::<Vec<_>>(), [Shown::Example("12".into()),
        Shown::Recorded { text: "secret-7".into(), hit: Some("hit 1 of 2".into()) }, Shown::Unreached, Shown::Recorded { text: "0 → secret-9".into(), hit: None }]);
    assert_eq!(marks.stops.iter().map(|s| s.here).collect::<Vec<_>>(), [Here::Moved(7, 7), Here::Same, Here::Changed, Here::Same]);
    assert_eq!(canvas.title, "Where did @total come from?");
}

#[test]
fn a_wrong_sum_says_what_it_gives_and_a_start_says_where_from() {
    use crate::agent::canvas::Shown;
    let mut v = view();
    let graph = v.graph.as_mut().unwrap();
    (graph.nodes[0].source, graph.nodes[1].source) = (Some(SourceKind::Database), Some(SourceKind::Request));
    graph.edges[0].support = Support::Verified;
    graph.edges[1].evidence = Some("same event name \"order.paid\"".into());
    let marks = v.drawing().unwrap().1;
    assert_eq!(marks.stops[2].value, Some(Shown::Wrong { text: "37".into(), gives: "36".into() }));
    assert_eq!(marks.stops.iter().map(|s| (s.word, s.changes)).collect::<Vec<_>>(), [("from the database", false), ("from the request", false), ("", false), ("", true)]);
    assert_eq!((marks.solid.as_slice(), marks.stops[2].link.as_deref()), ([true, false, false].as_slice(), Some("Linked by the same event name \"order.paid\".")));
    assert!(LineageView::new(1, v.question.clone(), "x".into(), None).drawing().is_none(), "nothing to draw without an answer");
}

#[test]
fn a_trace_in_words_numbers_its_stops_as_the_canvas_does() {
    let mut v = view();
    // price goes a long way to the sum, qty straight into it: the canvas sets qty beside the sum, the steps put it second.
    let graph = v.graph.as_mut().unwrap();
    graph.nodes.push(node("net", NodeKind::Transform, "cart.rb", 3, "net", Some("10")));
    graph.nodes.push(node("gross", NodeKind::Transform, "cart.rb", 4, "gross", Some("12")));
    graph.edges = vec![edge(0, 4), edge(4, 5), edge(5, 2), edge(1, 2), edge(2, 3)];
    graph.steps = vec![0, 1, 4, 5, 2, 3];
    v.draw();
    let rows = canvas_rows(&v).0;
    assert_eq!(rows, ["price", "net", "gross", "qty", "price * qty", "@total"]);
    let told = v.told(true).unwrap();
    let names: Vec<&str> = told.lines().skip(1).map(|l| l.split('`').nth(1).unwrap()).collect();
    assert_eq!(names, rows, "{told}");
    assert!(told.contains("\n5. cart.rb:5 `price * qty` = 37 (gives 36) (merge, assigned from step 3, assigned from step 4"), "{told}");
    assert_eq!((v.number(1), v.number(3), v.number(9)), (Some(4), Some(6), None));
}
