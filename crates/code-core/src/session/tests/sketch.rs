//! Sketch through the session with a scripted Agent: Case proposals from branches and callers, a Case's run with
//! proven and model fades, a typed Case, the last attempt kept as Claimed, Compare against expected Change Blocks,
//! the selection's reset on a new Case or an edit, Cancel and Close. Every test uses temporary folders and an
//! in-memory keyring.
use super::*;
use crate::agent::sketch::{Comparison, FadeBy, Pick, Picker, Row, SketchView, Status, Support};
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
    // Callers are found in the files listed so far.
    settle(&mut s, |s| s.state().project().is_some_and(|p| !p.refreshing() && matches!(p.coverage(), crate::project::Coverage::Complete(_))));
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

/// The strip's Cases as chips, without its controls.
fn chips(s: &Session) -> Vec<String> {
    view(s).strip().chips.iter().filter(|c| matches!(c.pick, Pick::Case(_))).map(|c| c.text()).collect()
}

/// Opens the panel (or, with `compare`, its Compare) and waits for its Cases.
fn proposals(s: &mut Session, compare: bool) -> Vec<String> {
    sketch(s, SketchCommand::Open { compare });
    settle(s, |s| !view(s).cases.loading);
    chips(s)
}

/// Presses the chip of the Case whose value is `value`.
fn choose(s: &mut Session, value: &str) {
    let at = view(s).cases.proposals.iter().position(|p| p.case.value == value).expect("the Case is proposed");
    sketch(s, SketchCommand::Pick(Pick::Case(at)));
}

/// A key pressed in the panel, as both adapters send it.
fn key(s: &mut Session, name: &str) {
    let command = s.sketch_key(&lenz_content::field_edit::Key { name, ..Default::default() }, 4).unwrap_or_else(|| panic!("the panel takes {name}"));
    s.dispatch(command);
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
    sketch(s, SketchCommand::Pick(Pick::Other));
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

    // The panel opens on the method with its Cases as chips, no dialog first, and the keys on the first chip.
    assert_eq!(proposals(s, false), [":pickup · 1 caller", ":express · 2 callers"]);
    assert!(s.state().case_picker().is_none() && f.agent.asked.lock().unwrap().is_empty(), "nothing is asked until a Case is picked");
    assert_eq!((view(s).title(), view(s).strip().lead, view(s).chip), ("Sketch of cost".to_owned(), "speed =".to_owned(), Some(0)));
    assert_eq!(view(s).cases.note.as_deref(), Some("3 calls read"));
    assert_eq!(view(s).cases.subjects, ["order", "speed"]);
    assert_eq!(view(s).unit.start..=view(s).unit.end, 2..=13);
    // The Original column reads the method's open lines; nothing fades before a Case is picked.
    let original = s.state().sketch_original(0, 3).expect("the method's file is open");
    assert_eq!(original.iter().map(|l| (l.number, l.fade, l.lit)).collect::<Vec<_>>(), [(2, None, false), (3, None, false), (4, None, false)]);
    assert!(original[0].text.contains("def cost"), "{}", original[0].text);
    assert_eq!(s.state().sketch_original(11, 9).map(|l| l.len()), Some(1), "and no line past its end");
    // Other… lists the same Cases for typing. Up from the first row wraps to the typed row; Down wraps back.
    sketch(s, SketchCommand::Pick(Pick::Other));
    assert_eq!((picker(s).title().as_str(), picker(s).selected), ("Sketch cost for Case…", picker(s).typed_row()));
    assert_eq!(picker(s).rows(), ["speed = :pickup · 1 caller", "speed = :express · 2 callers"]);
    pick(s, PickerCommand::Down);
    assert_eq!(picker(s).selected, 0);
    pick(s, PickerCommand::Up);
    assert_eq!(picker(s).selected, 2);
    pick(s, PickerCommand::Dismiss);
    // Right and Enter pick the second chip.
    sketch(s, SketchCommand::Chip(Some(0)));
    key(s, "right");
    key(s, "enter");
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
    assert!(!s.sketch_packs_for_test()[0].contains("base = base * 2 + 5"), "the Agent reads the method itself");
    let tab = shipping_tab(s);
    assert_eq!(s.state().sketch_fades(tab), [(4, FadeBy::Proven), (8, FadeBy::Model), (9, FadeBy::Proven), (10, FadeBy::Model)]);
    assert!(s.state().sketch_origins(tab).is_empty(), "no line is selected yet");

    // Selecting a line highlights its Origins; a line the Sketch does not have changes nothing.
    sketch(s, SketchCommand::Select { run: 0, line: 1 });
    assert_eq!(view(s).selected, Some((0, 1)));
    assert_eq!(s.state().sketch_origins(tab), std::iter::once(6..=7).collect::<Vec<_>>());
    sketch(s, SketchCommand::Select { run: 0, line: 9 });
    assert_eq!(view(s).selected, Some((0, 1)));
    let marked = |s: &Session| s.state().sketch_original(3, 4).unwrap_or_default().iter().map(|l| (l.number, l.fade, l.lit)).collect::<Vec<_>>();
    assert_eq!(marked(s), [(5, Some(FadeBy::Proven), false), (6, None, false), (7, None, true), (8, None, true)], "the Original fades and lights the same lines");
    // The keys: in the list since the line was selected; Up past its first row goes to the shown Case's chip.
    assert_eq!(view(s).chip, None);
    key(s, "up");
    assert_eq!(view(s).selected, Some((0, 0)));
    key(s, "up");
    assert_eq!(view(s).chip, Some(1));
    key(s, "down");
    assert_eq!((view(s).chip, view(s).selected), (None, Some((0, 0))));
    key(s, "end");
    assert_eq!(view(s).selected, Some((0, 2)));
    key(s, "home");
    key(s, "down");
    assert_eq!(view(s).selected, Some((0, 1)));
    assert!(s.sketch_key(&lenz_content::field_edit::Key { name: "x", ..Default::default() }, 4).is_none(), "other keys are not the panel's");

    // Enter opens what the line came from.
    let command = s.sketch_key(&lenz_content::field_edit::Key { name: "enter", ..Default::default() }, 4);
    assert_eq!(command, Some(Command::OpenResultCode));
    open(s, Command::OpenResultCode, "shipping.rb");
    assert_eq!(view(s).selected, Some((0, 1)), "going to the code changes nothing");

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

    // The chips for the second Case leave out the first; Other… does too, and starts from its subject.
    settle(s, |s| !view(s).cases.loading);
    key(s, "c");
    assert!(view(s).comparing);
    assert_eq!((view(s).strip().lead, chips(s)), ("speed = :express compared with".to_owned(), vec![":pickup · 1 caller".to_owned()]));
    sketch(s, SketchCommand::Pick(Pick::Other));
    assert_eq!(picker(s).title(), "Compare cost with Case…");
    assert_eq!((picker(s).typed.as_str(), picker(s).rows()), ("speed = ", vec!["speed = :pickup · 1 caller".to_owned()]));
    pick(s, PickerCommand::Dismiss);
    s.set_sketch_env(scripted(vec![pickup()]), None);
    choose(s, ":pickup");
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

    // Left and Right pick the side of a shared line.
    key(s, "home");
    key(s, "left");
    assert_eq!(view(s).selected, Some((0, 0)));
    key(s, "right");
    assert_eq!(view(s).selected, Some((1, 0)));

    key(s, "c");
    assert_eq!((view(s).runs.len(), view(s).comparison.is_none(), view(s).selected, view(s).comparing), (1, true, None, false));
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
    // Other… opens at once, while the Cases are still read; what is typed stays when they arrive.
    sketch(s, SketchCommand::Pick(Pick::Other));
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
    settle(s, |s| !picker(s).loading);
    assert_eq!((picker(s).typed.as_str(), picker(s).selected, picker(s).rows().len()), ("fr", picker(s).typed_row(), 2));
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
    assert_eq!(proposals(s, false)[0], ":pickup · 1 caller");
    choose(s, ":pickup");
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
    choose(s, ":pickup");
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
    assert!(s.state().sketch().is_none());

    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(1) }));
    sketch(s, SketchCommand::Open { compare: false });
    sketch(s, SketchCommand::Pick(Pick::Other));
    let escape = lenz_content::field_edit::Key { name: "escape", ..Default::default() };
    let command = s.case_picker_key(&escape).expect("escape dismisses");
    s.dispatch(command);
    assert!(s.state().case_picker().is_none() && s.state().sketch().is_some(), "Escape closes the picker, not the panel behind it");
    // A pick that cannot go says why; closed, its late Cases are dropped.
    sketch(s, SketchCommand::Pick(Pick::Compare));
    assert!(!view(s).comparing && s.state().notices().iter().any(|n| n == "Compare Cases needs a Sketch shown"), "{:?}", s.state().notices());
    sketch(s, SketchCommand::Close);
    wait_quiet(s);
    assert!(s.state().sketch().is_none() && s.state().case_picker().is_none());
    // Cancel stops the read and keeps the panel, where a Case can still be typed.
    back(s, "shipping.rb");
    sketch(s, SketchCommand::Open { compare: false });
    assert_eq!(s.disabled(CommandId::CancelSketch), None);
    sketch(s, SketchCommand::Cancel);
    wait_quiet(s);
    assert_eq!(view(s).strip().lead, "No Case proposed (Cancelled)");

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
    // The caret on `base`: a Lineage question takes the Sketch's tab.
    let tab = s.state().result_tab().map(Tab::id);
    back(s, "shipping.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    assert!(s.state().lineage().is_some(), "the Lineage asks");
    assert!(s.state().sketch().is_none(), "the Sketch closed");
    assert_eq!((s.state().result_tab().map(Tab::id), s.state().result_tab().map(Tab::title)), (tab, Some("Trace back: base".into())));
    assert_eq!(s.disabled(CommandId::FocusAgentPanel), None);
    // Sketch for Case… opens its panel in the Lineage's place.
    back(s, "shipping.rb");
    sketch(s, SketchCommand::Open { compare: false });
    assert!(s.state().sketch().is_some() && s.state().lineage().is_none());
    sketch(s, SketchCommand::Ask { case: case("speed", ":pickup"), compare: false });
    assert!(s.state().lineage().is_none(), "the Lineage closed");
    assert!(s.state().sketch().is_some());
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(s);
    assert!(s.state().lineage().is_none(), "the closed Lineage's late work is dropped");
}

#[test]
fn another_case_keeps_the_open_panel_and_the_command_again_gives_its_chips_the_keys() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![express()]);
    let s = &mut f.s;
    assert_eq!(s.disabled(CommandId::FocusAgentPanel), Some("No Lineage or Sketch is open"));
    proposals(s, false);
    let id = view(s).id;
    choose(s, ":express");
    settle(s, |s| view(s).runs[0].status == Status::Done);
    sketch(s, SketchCommand::Select { run: 0, line: 2 });
    // Selecting a line moved the caret: the Case still goes to the panel's method.
    s.set_sketch_env(scripted(vec![pickup()]), None);
    choose(s, ":pickup");
    assert_eq!((view(s).id, view(s).runs.len(), view(s).selected, view(s).cases.proposals.len()), (id, 1, None, 2), "the same panel with the same chips");
    settle(s, |s| view(s).runs[0].status == Status::Done);
    assert_eq!(view(s).title(), "cost for speed = :pickup");
    // Sketch for Case… on the same method keeps the Sketch; on another one it starts over.
    sketch(s, SketchCommand::Select { run: 0, line: 0 });
    sketch(s, SketchCommand::Open { compare: false });
    assert_eq!((view(s).id, view(s).runs.len(), view(s).chip), (id, 1, Some(0)));
}

/// Two routes whose handlers have no name, and nothing around them that has one.
const ROUTES: &str = "\
import { router } from './router';

router.get('/fast', auth, async (req, res) => {
  const speed = req.query.speed;
  if (speed === 'express') {
    return res.send(rows.map((row) => {
      return row.id;
    }));
  }
  res.send(5);
});
router.post('/slow', (req, res) => {
  const { speed } = req.body;
  if (speed === 'pickup') return res.send(0);
  res.send(1);
});
";

#[test]
fn a_routes_handler_without_a_name_is_sketched_by_its_lines() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), vec![]);
    std::fs::write(f.root.join("routes.ts"), ROUTES).unwrap();
    let s = &mut f.s;
    open(s, Command::Open(f.root.join("routes.ts")), "routes.ts");
    // Inside the callback of `map` too, the route's handler is what a Sketch retells.
    for (line, label, lines, case) in [(4, "router.get('/fast')", (3, 11), "'express'"), (7, "router.get('/fast')", (3, 11), "'express'"),
        (14, "router.post('/slow')", (12, 16), "'pickup'")] {
        back(s, "routes.ts");
        s.dispatch(Command::GoToLine(LineColumn { line, column: Some(3) }));
        assert_eq!(s.disabled(CommandId::SketchCase), None, "line {line}");
        proposals(s, false);
        let v = view(s);
        assert_eq!((v.label.as_str(), v.unit.symbol.as_deref(), (v.unit.start, v.unit.end)), (label, None, lines), "line {line}");
        assert!(v.cases.proposals.iter().any(|p| p.case.value == case), "line {line}: {:?} {:?}", v.cases.proposals, v.cases.note);
    }
    // In no function at all the panel stays as it is, and Lenz says why.
    back(s, "routes.ts");
    s.dispatch(Command::GoToLine(LineColumn { line: 1, column: Some(3) }));
    sketch(s, SketchCommand::Open { compare: false });
    assert_eq!(view(s).label, "router.post('/slow')");
    assert!(s.state().notices().iter().any(|n| n == crate::session::SKETCH_NO_METHOD), "{:?}", s.state().notices());
}
