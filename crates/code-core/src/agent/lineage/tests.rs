use super::*;
use super::panel::Badge;
use crate::agent::canvas::Step;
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

/// Goes to node `node` on the canvas.
fn go(v: &mut LineageView, node: usize) -> bool { let row = v.number(node).unwrap() - 1; v.canvas.as_mut().unwrap().select(row) }

#[test]
fn a_trace_is_where_its_canvas_is() {
    let mut v = view();
    assert_eq!((v.selected(), v.pointer()), (Some(3), Some(("cart.rb", 9))), "it begins at the asked value");
    assert!(v.canvas.as_mut().unwrap().step(Step::First));
    assert_eq!((v.selected(), v.pointer()), (Some(0), Some(("cart.rb", 2))));
    assert!(go(&mut v, 1));
    assert_eq!(v.pointer(), Some(("orders.rb", 4)));
    v.fresh = Some(Freshness { nodes: vec![Fresh::Current, Fresh::Moved { start: 6, end: 6 }, Fresh::Current, Fresh::Current], edges: vec![] });
    assert_eq!(v.pointer(), Some(("orders.rb", 6)), "where its line stands now");
    let empty = LineageView::new(2, v.question.clone(), "x".into(), Some(Filter::WhyNil));
    assert_eq!((empty.selected(), empty.pointer(), empty.chips("cart.rb")), (None, None, vec![]));
    assert_eq!((v.title().as_str(), empty.title().as_str()), ("Where did @total come from?", "Where did x come from? (why can this be nil?)"));
}

#[test]
fn values_in_the_code_follow_the_steps_and_flag_bad_arithmetic() {
    let mut v = view();
    // Before the first step every stop tells; 12 * 3 is 36, not 37.
    let chips = v.chips("cart.rb");
    assert_eq!(chips.iter().map(|c| (c.line, c.text.as_str())).collect::<Vec<_>>(),
        vec![(2, "price = 12"), (5, "price * qty = 37"), (9, "@total = 0 → 36")]);
    assert_eq!(chips.get(1).and_then(|c| c.mismatch.as_deref()), Some("36"));
    assert!(chips.get(2).is_some_and(|c| c.changed));
    // While stepping only those so far do.
    v.canvas.as_mut().unwrap().step(Step::First);
    assert_eq!((v.chips("cart.rb").len(), v.chips("orders.rb").len()), (1, 0));
    v.canvas.as_mut().unwrap().step(Step::Next);
    assert_eq!(v.chips("orders.rb").first().map(|c| c.text.as_str()), Some("qty = 3"));

    // An edited step shows no chip, and one moved by edits above it shows at its new line.
    v.canvas.as_mut().unwrap().show_all();
    v.fresh = Some(Freshness { nodes: vec![Fresh::Moved { start: 3, end: 3 }, Fresh::Current, Fresh::Stale, Fresh::Current], edges: vec![] });
    assert_eq!(v.chips("cart.rb").iter().map(|c| c.line).collect::<Vec<_>>(), vec![3, 9]);
}

#[test]
fn a_step_is_confirmed_only_with_every_hand_off_into_it() {
    let mut v = view();
    let graph = v.graph.as_mut().unwrap();
    for node in &mut graph.nodes { node.support = Support::Verified; }
    graph.edges[0].support = Support::Verified;
    graph.edges[2].support = Support::Verified;
    assert_eq!([0, 1, 2, 3].map(|n| v.badge(n)), [Badge::Verified, Badge::Verified, Badge::Claimed, Badge::Verified], "one unconfirmed hand-off into the merge makes it Claimed");
    v.fresh = Some(Freshness { nodes: vec![Fresh::Current, Fresh::Current, Fresh::Stale, Fresh::Current], edges: vec![] });
    assert_eq!(v.badge(2), Badge::Changed);
}

#[test]
fn a_trace_offers_its_recording_and_the_hits_of_the_stop_it_is_on() {
    let mut v = view();
    assert_eq!(v.actions(false), [(CommandId::RecordValues, "Record")]);
    assert_eq!(v.actions(true), [(CommandId::CancelRecording, "Stop Recording")]);
    // A stop that a loop came to more than once has its hits beside it.
    let hits = |hits: &[&str]| Some(crate::agent::recording::StepRecord { observed: Observed::Recorded, hits: hits.iter().map(|h| h.to_string()).collect(), hit: 0, example: None });
    let on = v.selected().unwrap();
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
    for i in 0..300 { v.note(format!("line {i}")); }
    assert_eq!((v.log.len(), v.log.first().map(String::as_str)), (MAX_LOG, Some("line 100")), "the newest lines are kept");

    // Its card says as much in a line.
    let mut v = view();
    assert_eq!(v.status_text(), "4 steps");
    v.status = Status::Preparing;
    assert_eq!(v.status_text(), "Gathering the code…");
    v.status = Status::Asking { agent: "claude".into() };
    assert_eq!(v.status_text(), "Asking claude…");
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
    assert!(go(&mut v, 2));
    assert!(!v.step_hit(false), "no hit before the first");
    assert!(v.step_hit(true));
    assert_eq!(v.chips("cart.rb")[1].display(), ("", "price * qty = 48 (gives 36)".to_owned()), "Lenz's arithmetic check outranks the note");
    assert_eq!(v.recorded(2).and_then(|r| r.note()).as_deref(), Some("hit 2 of 2; the Agent said 37"));
    assert!(!v.step_hit(true), "none after the last");
    assert!(go(&mut v, 1));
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
