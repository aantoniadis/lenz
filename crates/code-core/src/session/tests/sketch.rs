//! Sketch through the session with a scripted Agent: Case proposals from branches and callers, a Case's run with
//! proven and model fades, a typed Case, the last attempt kept as Claimed, Compare against expected Change Blocks,
//! the selection's reset on a new Case or an edit, Cancel and Close. Every test uses temporary folders and an
//! in-memory keyring.
use super::*;
use crate::agent::sketch::{Comparison, FadeBy, Picker, Row, SketchView, Status, Support};
use crate::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use crate::session::{AgentsPaths, PickerCommand, ScriptedAgent, SketchCommand, TestAgentsHost};
use lenz_agent::result::sketch::Case;

struct Fixture {
    s: Session,
    root: PathBuf,
    agent: Arc<ScriptedAgent>,
}

fn scripted(answers: Vec<String>) -> Arc<ScriptedAgent> { Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// A project with shipping.rb open and the caret inside `cost`; a local Agent that answers `answers`.
fn fixture(d: &Path, answers: Vec<String>) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = scripted(answers);
    s.set_sketch_env(agent.clone(), None);
    open(&mut s, Command::Open(root.join("shipping.rb")), "shipping.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut s, |s| s.disabled(CommandId::SketchCase).is_none());
    Fixture { s, root, agent }
}

fn view(s: &Session) -> &SketchView { s.state().sketch().expect("a Sketch is open") }

fn picker(s: &Session) -> &Picker { s.state().case_picker().expect("the Case picker is open") }

fn sketch(s: &mut Session, command: SketchCommand) { s.dispatch(Command::Sketch(command)); }

fn pick(s: &mut Session, command: PickerCommand) { sketch(s, SketchCommand::Picker(command)); }

fn case(subject: &str, value: &str) -> Case { Case { subject: subject.into(), value: value.into() } }

/// Opens the picker and waits for its proposals.
fn proposals(s: &mut Session, compare: bool) -> Vec<String> {
    sketch(s, SketchCommand::Open { compare });
    settle(s, |s| !picker(s).loading);
    picker(s).proposals.iter().map(|p| p.label()).collect()
}

/// Dispatches whatever workers report for half a second, so late results get their chance to arrive.
fn wait_quiet(s: &mut Session) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < until {
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

fn shipping_tab(s: &Session) -> TabId {
    s.state().tabs.iter().find(|t| t.source.ends_with("shipping.rb")).map(|t| t.id).expect("shipping.rb is open")
}

#[test]
fn turning_ai_features_off_closes_the_sketch_its_picker_and_the_editors_marks() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    let tab = shipping_tab(s);
    sketch(s, SketchCommand::Ask { case: case("speed", ":express"), compare: false });
    settle(s, |s| view(s).runs[0].status == Status::Done);
    assert!(!s.state().sketch_fades(tab).is_empty(), "the editor fades the lines that do not run");
    proposals(s, true);
    assert!(s.state().case_picker().is_some());

    s.dispatch(Command::SetAiFeatures(false));
    assert!(s.state().sketch().is_none() && s.state().case_picker().is_none(), "the Sketch and its picker close");
    assert!(s.state().sketch_fades(tab).is_empty() && s.state().sketch_origins(tab).is_empty(), "and the editor shows no mark");
    assert_eq!(s.disabled(CommandId::SketchCase), Some(crate::session::AI_OFF));
    wait_quiet(s);
    assert!(s.state().sketch().is_none(), "a late answer shows nothing");

    s.dispatch(Command::SetAiFeatures(true));
    assert!(s.state().sketch().is_none(), "on again, nothing comes back by itself");
    assert_eq!(s.disabled(CommandId::SketchCase), None);
}

#[test]
fn cases_are_proposed_from_branches_and_callers_and_a_chosen_case_is_sketched_with_proven_fades() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    for id in [CommandId::SketchCompare, CommandId::SketchEndCompare, CommandId::CancelSketch, CommandId::CloseSketch] {
        assert!(s.disabled(id).is_some(), "{id:?} waits for a Sketch");
    }
    assert!(CommandId::SketchCase.is_ai());
    assert_eq!(CommandId::SketchCase.label(), "Sketch for Case…");
    assert_eq!(s.action(CommandId::SketchCase), crate::actions::CatalogAction::Command(Command::Sketch(SketchCommand::Open { compare: false })));

    assert_eq!(proposals(s, false), ["speed = :pickup · 1 caller", "speed = :express · 2 callers"]);
    assert_eq!(picker(s).title(), "Sketch cost for Case…");
    assert_eq!(picker(s).note.as_deref(), Some("3 calls read"));
    assert_eq!(picker(s).subjects, ["order", "speed"]);
    assert_eq!(picker(s).unit.start..=picker(s).unit.end, 2..=13);
    // Up from the first row wraps to the typed row; Down wraps back.
    pick(s, PickerCommand::Up);
    assert_eq!(picker(s).selected, 2);
    pick(s, PickerCommand::Down);
    pick(s, PickerCommand::Down);
    assert_eq!(picker(s).selected, 1);
    pick(s, PickerCommand::Choose);
    assert!(s.state().case_picker().is_none());
    assert_eq!(view(s).title(), "cost for speed = :express");
    assert!(view(s).running());
    assert_eq!(s.disabled(CommandId::CancelSketch), None);
    settle(s, |s| view(s).runs[0].status == Status::Done);

    let run = &view(s).runs[0];
    assert_eq!(run.proven, [lenz_agent::result::Lines { start: 5, end: 5 }, lenz_agent::result::Lines { start: 10, end: 10 }],
        "`return 0` for :pickup and the else cannot run for :express");
    assert_eq!(run.status_text(), "3 lines · 4 of 12 faded");
    let asked = f.agent.asked.lock().unwrap().clone();
    assert!(asked[0].starts_with("Sketch `cost`, lines 2–13 of shipping.rb, for the Case `speed = :express`"), "{}", asked[0]);
    assert!(s.sketch_packs_for_test()[0].contains("base = base * 2 + 5"), "the pack holds the method");
    let tab = shipping_tab(s);
    assert_eq!(s.state().sketch_fades(tab), [(4, FadeBy::Proven), (8, FadeBy::Model), (9, FadeBy::Proven), (10, FadeBy::Model)]);
    assert!(s.state().sketch_origins(tab).is_empty(), "no line is selected yet");

    // Selecting a line highlights its Origins; a line the Sketch does not have changes nothing.
    sketch(s, SketchCommand::Select { run: 0, line: 1 });
    assert_eq!(view(s).selected, Some((0, 1)));
    assert_eq!(s.state().sketch_origins(tab), std::iter::once(6..=7).collect::<Vec<_>>());
    sketch(s, SketchCommand::Select { run: 0, line: 9 });
    assert_eq!(view(s).selected, Some((0, 1)));

    // Editing the method's file clears the selection and marks the line whose Origins changed.
    s.dispatch(Command::GoToLine(LineColumn { line: 8, column: Some(21) }));
    s.enable_text_input_for_test();
    s.dispatch(Command::InsertText { text: "0".into(), kind: crate::text::EditKind::Typing });
    assert_eq!(view(s).selected, None, "the file changed");
    assert_eq!(view(s).runs[0].stale_lines(), 1);
    assert!(view(s).runs[0].status_text().ends_with("the code changed since"), "{}", view(s).runs[0].status_text());

    sketch(s, SketchCommand::Close);
    assert!(s.state().sketch().is_none());
    assert!(s.state().sketch_fades(tab).is_empty());
}

#[test]
fn compare_asks_a_second_case_and_lines_the_sketches_up() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    sketch(s, SketchCommand::Ask { case: case("speed", ":express"), compare: false });
    settle(s, |s| view(s).runs[0].status == Status::Done);
    sketch(s, SketchCommand::Select { run: 0, line: 0 });
    assert_eq!(s.disabled(CommandId::SketchCompare), None);

    // The picker for the second Case leaves out the first and starts from its subject.
    let listed = proposals(s, true);
    assert_eq!(listed, ["speed = :pickup · 1 caller"]);
    assert_eq!(picker(s).title(), "Compare cost with Case…");
    assert_eq!(picker(s).typed, "speed = ");
    s.set_sketch_env(scripted(vec![pickup()]), None);
    pick(s, PickerCommand::Row(0));
    pick(s, PickerCommand::Choose);
    assert_eq!(view(s).selected, None, "a new Case clears the selection");
    assert_eq!(view(s).title(), "cost: speed = :express vs speed = :pickup");
    settle(s, |s| view(s).runs.get(1).is_some_and(|r| r.status == Status::Done));

    let v = view(s);
    assert_eq!(v.runs[1].proven, [lenz_agent::result::Lines { start: 8, end: 8 }]);
    let Comparison { blocks, differing } = v.comparison.clone().expect("both Sketches are lined up");
    assert_eq!(blocks, [lenz_engine::ChangeBlock { left: 1..3, right: 1..2, ignored: false, inline: None }]);
    assert_eq!(differing, [(0, 0)], "both start from the weight, with different example values");
    assert_eq!(v.comparison.as_ref().map(|c| c.rows(3, 2)), Some(vec![
        Row::Shared { left: 0, right: 0, values_differ: true }, Row::Left(1), Row::Left(2), Row::Right(1),
    ]));
    // The editor fades the selected run's lines.
    sketch(s, SketchCommand::Select { run: 1, line: 1 });
    let tab = shipping_tab(s);
    assert_eq!(s.state().sketch_origins(tab), std::iter::once(3..=4).collect::<Vec<_>>());
    assert!(s.state().sketch_fades(tab).contains(&(7, FadeBy::Proven)));

    sketch(s, SketchCommand::EndCompare);
    assert_eq!((view(s).runs.len(), view(s).comparison.is_none(), view(s).selected), (1, true, None));
    assert!(s.disabled(CommandId::SketchEndCompare).is_some());
}

#[test]
fn a_typed_case_is_asked_and_a_refused_last_attempt_is_kept_as_claimed() {
    let d = tempfile::tempdir().unwrap();
    let mut wrong: serde_json::Value = serde_json::from_str(&express()).unwrap();
    wrong["case"]["value"] = ":freight".into();
    wrong["lines"][2]["origins"] = serde_json::json!([{"start": 40, "end": 40}]);
    let mut f = fixture(d.path(), vec![wrong.to_string()]);
    let s = &mut f.s;
    sketch(s, SketchCommand::Open { compare: false });
    // Keys reach the picker through the core's mapping: typing selects the typed row.
    for text in ["f", "r", "t"] {
        let key = lenz_content::field_edit::Key { name: text, text: Some(text), ..Default::default() };
        let command = s.case_picker_key(&key).expect("the picker edits its field");
        s.dispatch(command);
    }
    let backspace = lenz_content::field_edit::Key { name: "backspace", ..Default::default() };
    let command = s.case_picker_key(&backspace).expect("backspace edits");
    s.dispatch(command);
    assert_eq!((picker(s).typed.as_str(), picker(s).selected), ("fr", picker(s).typed_row()));
    pick(s, PickerCommand::Edit(lenz_content::field_edit::Command::Clear));
    pick(s, PickerCommand::Edit(lenz_content::field_edit::Command::Insert("speed = :freight".into())));
    let enter = lenz_content::field_edit::Key { name: "enter", ..Default::default() };
    let command = s.case_picker_key(&enter).expect("enter chooses");
    s.dispatch(command);
    assert_eq!(view(s).title(), "cost for speed = :freight");
    settle(s, |s| !view(s).running());
    let run = &view(s).runs[0];
    assert_eq!(run.status, Status::Done, "{:?}", run.report);
    let lines: Vec<Support> = run.sketch.as_ref().map(|k| k.lines.iter().map(|l| l.support).collect()).unwrap_or_default();
    assert_eq!(lines, [Support::Verified, Support::Verified, Support::Claimed]);
    assert!(run.report.as_deref().is_some_and(|r| r.contains("Kept the last attempt; 1 of its lines are Claimed")), "{:?}", run.report);
    assert_eq!(run.status_text(), "3 lines · 4 of 12 faded · 1 claimed");
    assert_eq!(run.proven.len(), 2, ":freight takes neither :pickup's return nor :express's arm");
}

#[test]
fn a_sketch_of_another_case_is_refused_so_the_pane_never_shows_it_as_the_asked_one() {
    // The Agent first retells :express when :pickup was asked: refused, and its next answer is the one shown.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express(), pickup()]);
    let s = &mut f.s;
    assert_eq!(proposals(s, false)[0], "speed = :pickup · 1 caller");
    pick(s, PickerCommand::Choose);
    settle(s, |s| !view(s).running());
    let run = &view(s).runs[0];
    assert_eq!(run.status, Status::Done, "{:?}", run.report);
    assert_eq!(run.sketch.as_ref().map(|k| k.case.clone()), Some(case("speed", ":pickup")));
    assert_eq!(view(s).title(), "cost for speed = :pickup");

    // An Agent that only ever retells :express gets no Sketch for :pickup, not even from its last attempt.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    proposals(s, false);
    pick(s, PickerCommand::Choose);
    settle(s, |s| !view(s).running());
    let run = &view(s).runs[0];
    assert!(matches!(run.status, Status::Failed(_)), "{:?}", run.status);
    assert!(run.sketch.is_none(), "no :express lines under the :pickup title");
}

#[test]
fn cancel_close_and_dismiss_drop_late_work_and_the_picker_needs_a_method() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    s.dispatch(Command::GoToLine(LineColumn { line: 1, column: Some(1) }));
    assert_eq!(s.disabled(CommandId::SketchCase), Some(crate::session::SKETCH_NO_METHOD), "the class line is in no method");
    sketch(s, SketchCommand::Open { compare: false });
    assert!(s.state().case_picker().is_none());

    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(1) }));
    sketch(s, SketchCommand::Open { compare: false });
    let escape = lenz_content::field_edit::Key { name: "escape", ..Default::default() };
    let command = s.case_picker_key(&escape).expect("escape dismisses");
    s.dispatch(command);
    assert!(s.state().case_picker().is_none());
    wait_quiet(s);
    assert!(s.state().case_picker().is_none(), "the dismissed picker's proposals are dropped");

    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    sketch(s, SketchCommand::Ask { case: case("speed", ":pickup"), compare: false });
    settle(s, |s| matches!(view(s).runs[0].status, Status::Asking { .. }));
    sketch(s, SketchCommand::Cancel);
    assert_eq!(view(s).runs[0].status, Status::Cancelled);
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(s);
    assert_eq!(view(s).runs[0].status, Status::Cancelled, "the late answer is dropped");
    assert!(s.disabled(CommandId::SketchCompare).is_some(), "nothing to compare with");

    sketch(s, SketchCommand::Ask { case: case("speed", ":pickup"), compare: false });
    sketch(s, SketchCommand::Close);
    wait_quiet(s);
    assert!(s.state().sketch().is_none(), "a closed Sketch stays closed");
    let _ = &f.root;
}

#[test]
fn one_agent_panel_at_a_time_a_sketch_and_a_lineage_replace_each_other() {
    use crate::session::LineageCommand;
    use lenz_agent::result::lineage::Direction;
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    sketch(s, SketchCommand::Ask { case: case("speed", ":express"), compare: false });
    assert!(s.state().sketch().is_some());
    // The caret on `base`: a Lineage question closes the Sketch.
    s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    assert!(s.state().lineage().is_some(), "the Lineage asks");
    assert!(s.state().sketch().is_none(), "the Sketch closed");
    // Sketch for Case… opens its picker over the Lineage; asking a Case closes the Lineage.
    sketch(s, SketchCommand::Open { compare: false });
    assert!(s.state().case_picker().is_some() && s.state().lineage().is_some());
    sketch(s, SketchCommand::Ask { case: case("speed", ":pickup"), compare: false });
    assert!(s.state().lineage().is_none(), "the Lineage closed");
    assert!(s.state().sketch().is_some());
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(s);
    assert!(s.state().lineage().is_none(), "the closed Lineage's late work is dropped");
}
