//! Every trace and every Sketch in a tab of its own: several open at once, each with its own work, card and marks. Every test
//! uses temporary folders and an in-memory keyring.
use super::canvas::{front, tabs, trace};
use super::chat::{chat, fixture, view, Fixture};
use super::*;
use crate::agent::chat::CardKind;
use crate::agent::lineage::Status;
use crate::session::lineage_demo::{self, LOCAL};
use crate::session::sketch_demo::{express, order_paid, ORDER, SHIPPING};
use crate::session::{CanvasCommand, ChatCommand, LineageCommand, ScriptedAgent, SketchCommand};
use lenz_agent::ask::Filter;
use lenz_agent::result::lineage::Direction;
use lenz_agent::result::sketch::Case;
use std::sync::atomic::Ordering::Relaxed;

const BACK: &str = "Trace back: count";
const NIL: &str = "Why nil: count";

/// Asks about `count` in cart.rb, which must be open.
fn asks(s: &mut Session, filter: Option<Filter>) {
    back(s, "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter }));
}

fn tracer(f: &mut Fixture) -> Arc<ScriptedAgent> {
    let agent = Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer()], ..Default::default() });
    f.s.set_lineage_env(agent.clone(), None);
    agent
}

fn status(s: &Session) -> Option<Status> { s.state().lineage().map(|v| v.status.clone()) }

fn go(s: &mut Session, title: &str) {
    let tab = s.state().tabs().iter().find(|t| t.title() == title).unwrap_or_else(|| panic!("no tab {title}: {:?}", tabs(s))).id();
    s.dispatch(Command::ActivateTab(tab));
}

/// Opens `file` with the caret on `line` and waits until a command can ask about the method there.
fn at(f: &mut Fixture, file: &str, text: &str, line: u32, id: CommandId) {
    std::fs::write(f.root.join(file), text).unwrap();
    // Each file keeps its tab.
    for tab in f.s.state().tabs().iter().map(Tab::id).collect::<Vec<_>>() { f.s.dispatch(Command::Pin(tab)); }
    open(&mut f.s, Command::Open(f.root.join(file)), file);
    f.s.dispatch(Command::GoToLine(LineColumn { line, column: Some(5) }));
    settle(&mut f.s, |s| s.disabled(id).is_none());
}

fn case(subject: &str, value: &str) -> SketchCommand { SketchCommand::Ask { case: Case { subject: subject.into(), value: value.into() }, compare: false } }

fn sketched(s: &Session) -> bool { s.state().sketch().is_some_and(|v| v.runs.first().is_some_and(|r| r.sketch.is_some())) }

#[test]
fn each_trace_opens_in_a_tab_of_its_own_and_the_same_question_in_the_one_it_has() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    trace(&mut f);
    let agent = tracer(&mut f);
    f.s.dispatch(Command::Canvas(CanvasCommand::Select(0)));
    asks(&mut f.s, Some(Filter::WhyNil));
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    assert_eq!((tabs(&f.s), front(&f.s)), (vec!["cart.rb".to_owned(), NIL.into(), BACK.into()], NIL.into()));
    // Each shows its own answer, at the stop the user left it on.
    let on = |s: &Session| s.state().canvas().map(|v| v.at());
    assert_eq!(on(&f.s), Some(3));
    go(&mut f.s, BACK);
    assert_eq!((on(&f.s), f.s.state().lineage().unwrap().filter), (Some(0), None));

    // Asked again, it is answered again in its own tab.
    let tab = f.s.state().active().unwrap().id();
    asks(&mut f.s, None);
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    assert_eq!((tabs(&f.s).len(), front(&f.s), f.s.state().active().map(Tab::id)), (3, BACK.into(), Some(tab)));
    assert_eq!((on(&f.s), agent.asked.lock().unwrap().len()), (Some(3), 2));

    // The editor's marks are those of the one used last; closing it leaves the other.
    f.s.dispatch(Command::Close);
    f.s.dispatch(Command::Notice("later".into()));
    assert_eq!(tabs(&f.s), ["cart.rb", NIL]);
    assert!(f.s.state().lineage().is_some_and(|v| v.filter.is_some()));
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    f.s.dispatch(Command::Notice("later".into()));
    assert!(tabs(&f.s) == ["cart.rb"] && f.s.state().lineage().is_none());
}

#[test]
fn a_trace_goes_on_while_another_is_asked_and_cancel_stops_the_one_in_front() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    let agent = tracer(&mut f);
    agent.hold.store(true, Relaxed);
    asks(&mut f.s, None);
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Asking { .. })));
    asks(&mut f.s, Some(Filter::WhyNil));
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Asking { .. })));
    asks(&mut f.s, Some(Filter::WritesBefore));
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Asking { .. })));
    assert_eq!(tabs(&f.s).len(), 4);
    go(&mut f.s, NIL);
    assert_eq!(f.s.disabled(CommandId::CancelLineage), None);
    f.s.dispatch(Command::Lineage(LineageCommand::Cancel));
    assert_eq!((status(&f.s), f.s.disabled(CommandId::CancelLineage)), (Some(Status::Cancelled), Some("No Lineage question is running")));
    go(&mut f.s, BACK);
    assert!(matches!(status(&f.s), Some(Status::Asking { .. })), "{:?}", status(&f.s));
    // A closed one stops too, and its answer goes nowhere.
    f.s.dispatch(Command::Close);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while agent.cancelled.load(Relaxed) < 2 { assert!(std::time::Instant::now() < until, "both stop"); std::thread::sleep(Duration::from_millis(2)); }
    agent.hold.store(false, Relaxed);
    go(&mut f.s, "Writes before: count");
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    go(&mut f.s, NIL);
    assert_eq!(status(&f.s), Some(Status::Cancelled));
}

#[test]
fn a_sketch_leaves_the_traces_tab_and_every_method_has_its_own() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    trace(&mut f);
    f.s.set_sketch_env(Arc::new(ScriptedAgent { answers: vec![express(), order_paid()], ..Default::default() }), None);
    at(&mut f, "shipping.rb", SHIPPING, 3, CommandId::SketchCase);
    f.s.dispatch(Command::Sketch(case("speed", ":express")));
    settle(&mut f.s, sketched);
    assert!(f.s.state().lineage().is_some());
    at(&mut f, "order.rb", ORDER, 1, CommandId::SketchClass);
    f.s.dispatch(Command::Sketch(SketchCommand::OpenClass));
    settle(&mut f.s, |s| s.state().sketch().is_some_and(|v| !v.cases.loading));
    f.s.dispatch(Command::Sketch(case("status", ":paid")));
    settle(&mut f.s, sketched);
    let results = |s: &Session| tabs(s).into_iter().filter(|t| t.contains(": ")).collect::<std::collections::BTreeSet<_>>();
    let all = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<std::collections::BTreeSet<_>>();
    assert_eq!(results(&f.s), all(&["Sketch: Order", "Sketch: cost", BACK]));
    let label = |s: &Session| s.state().sketch().map(|v| (v.label.clone(), v.runs.len()));
    assert_eq!(label(&f.s), Some(("Order".into(), 1)));
    // The marks in the code are those of the one used last.
    let tab = |s: &Session, name: &str| s.state().tabs().iter().find(|t| t.title() == name).unwrap().id();
    let faded = |s: &Session, name: &str| !s.state().agent_marks(tab(s, name)).fades.is_empty();
    assert!(faded(&f.s, "order.rb") && !faded(&f.s, "shipping.rb"));
    go(&mut f.s, "Sketch: cost");
    assert_eq!(label(&f.s), Some(("cost".into(), 1)));
    assert!(!faded(&f.s, "order.rb") && faded(&f.s, "shipping.rb"));
    // Asked from its method again, it comes to the front as it is.
    go(&mut f.s, BACK);
    back(&mut f.s, "shipping.rb");
    f.s.dispatch(Command::Sketch(SketchCommand::Open { compare: false }));
    assert_eq!((front(&f.s), label(&f.s), results(&f.s).len()), ("Sketch: cost".into(), Some(("cost".into(), 1)), 3));
    f.s.dispatch(Command::Close);
    f.s.dispatch(Command::Notice("later".into()));
    assert_eq!(results(&f.s), all(&["Sketch: Order", BACK]));
}

#[test]
fn the_chats_cards_follow_every_open_result_and_open_a_closed_one_beside_the_others() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    chat(&mut f.s, ChatCommand::Open);
    let agent = tracer(&mut f);
    f.s.set_sketch_env(Arc::new(ScriptedAgent { answers: vec![express()], ..Default::default() }), None);
    asks(&mut f.s, None);
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    at(&mut f, "shipping.rb", SHIPPING, 3, CommandId::SketchCase);
    f.s.dispatch(Command::Sketch(case("speed", ":express")));
    settle(&mut f.s, sketched);
    agent.hold.store(true, Relaxed);
    asks(&mut f.s, Some(Filter::WhyNil));
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Asking { .. })));
    let cards = |s: &Session| view(s).turns.iter().filter_map(|t| t.card.as_ref()).map(|c| (c.kind, c.view)).collect::<Vec<_>>();
    let keys = cards(&f.s);
    assert_eq!(keys.iter().map(|k| k.0).collect::<Vec<_>>(), [CardKind::Lineage, CardKind::Sketch, CardKind::Lineage]);
    assert!(keys.iter().all(|(kind, view)| f.s.state().chat_card_open(*kind, *view)));
    let says = |s: &Session, text: &str| s.state().chat_rows(60).iter().filter(|r| r.text.contains(text)).count();
    assert_eq!((says(&f.s, "4 steps"), says(&f.s, "Asking local…"), says(&f.s, "Open ")), (1, 1, 3));
    assert!(f.s.state().agent_works(true) && f.s.state().chat_wait(2).is_some());

    // One closes: its card keeps what it showed. It opens again while the other's Agent works, and takes no place.
    let (kind, first) = keys[0];
    go(&mut f.s, BACK);
    f.s.dispatch(Command::Close);
    assert!(!f.s.state().chat_card_open(kind, first) && f.s.state().chat_card_open(keys[1].0, keys[1].1) && f.s.state().chat_card_open(keys[2].0, keys[2].1));
    assert_eq!((says(&f.s, "4 steps"), says(&f.s, "Open "), tabs(&f.s).contains(&BACK.to_owned())), (1, 3, false));
    chat(&mut f.s, ChatCommand::Reopen { kind, view: first });
    assert_eq!((front(&f.s), f.s.state().chat_card_shown(kind, first), f.s.state().chat_card_shown(keys[1].0, keys[1].1)), (BACK.into(), true, false));
    assert!(tabs(&f.s).contains(&NIL.to_owned()) && tabs(&f.s).contains(&"Sketch: cost".to_owned()));
    agent.hold.store(false, Relaxed);
    settle(&mut f.s, |s| says(s, "4 steps") == 2);
    assert_eq!(front(&f.s), BACK, "an answer brings nothing to the front");
    // Go to Canvas or Sketch goes round all three.
    let round: Vec<String> = (0..3).map(|_| { f.s.dispatch(Command::ShowResult { next: true }); front(&f.s) }).collect();
    assert_eq!(round, ["Sketch: cost", NIL, BACK]);
}

#[test]
fn a_new_result_opens_beside_the_code_where_one_shows() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    trace(&mut f);
    f.s.dispatch(Command::Split(Split::Columns));
    f.s.dispatch(Command::FocusPane(0));
    go(&mut f.s, "cart.rb");
    if f.s.state().focused_pane() != 0 { f.s.dispatch(Command::FocusPane(0)); }
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().shown(1).is_some_and(Tab::is_result));
    tracer(&mut f);
    asks(&mut f.s, Some(Filter::WhyNil));
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    assert_eq!((f.s.state().shown(0).map(Tab::title), f.s.state().shown(1).map(Tab::title)), (Some("cart.rb".into()), Some(NIL.into())));
    assert_eq!(f.s.state().focused_pane(), 1);
}

#[test]
fn a_confirmation_another_question_replaces_tells_only_its_own_question() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), super::lineage::REMOTE, vec![]);
    let agent = tracer(&mut f);
    asks(&mut f.s, None);
    settle(&mut f.s, |s| s.consent_text().is_some());
    asks(&mut f.s, Some(Filter::WhyNil));
    settle(&mut f.s, |s| status(s) == Some(Status::Confirming));
    let how = |s: &Session, filter| s.state.traces.iter().find(|v| v.filter == filter).map(|v| (v.status.clone(), v.log.iter().any(|l| l.contains("Nothing was sent")))).unwrap();
    assert_eq!((how(&f.s, None), how(&f.s, Some(Filter::WhyNil))), ((Status::Cancelled, true), (Status::Confirming, false)));
    // Closing the one that no longer waits leaves the other's confirmation; its answer goes to the one that asked.
    go(&mut f.s, BACK);
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert!(f.s.consent_text().is_some());
    f.s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Send));
    settle(&mut f.s, |s| status(s) == Some(Status::Done));
    assert_eq!((f.s.state().lineage().unwrap().filter, agent.asked.lock().unwrap().len()), (Some(Filter::WhyNil), 1));
}

#[test]
fn every_open_result_is_kept_with_its_chat() {
    let d = tempfile::tempdir().unwrap();
    {
        let mut f = fixture(d.path(), LOCAL, vec![]);
        chat(&mut f.s, ChatCommand::Open);
        tracer(&mut f);
        for filter in [None, Some(Filter::WhyNil), Some(Filter::WritesBefore)] {
            asks(&mut f.s, filter);
            settle(&mut f.s, |s| status(s) == Some(Status::Done));
        }
        assert_eq!(tabs(&f.s).len(), 4);
    }
    // The next run opens each from its card.
    let mut f = fixture(d.path(), LOCAL, vec![]);
    chat(&mut f.s, ChatCommand::List);
    settle(&mut f.s, |s| s.state().chats_read_for_test());
    let past = f.s.state.chat_list.as_ref().unwrap().past.first().expect("the chat is listed").id;
    chat(&mut f.s, ChatCommand::Show(past));
    settle(&mut f.s, |s| s.state().chat().is_some_and(|c| c.turns.len() == 3));
    let cards: Vec<_> = view(&f.s).turns.iter().map(|t| t.card.clone().expect("a card")).collect();
    assert!(cards.iter().all(|c| c.reopens && c.notes.last().is_some_and(|n| n.0 == "4 steps")), "{cards:?}");
}
