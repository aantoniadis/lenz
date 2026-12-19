//! The conversations kept on disk: each test ends a session and starts another over the same folders, as Lenz is.
use super::canvas::{draw, shop, trace, PRICED};
use super::chat::{answer, ask, asked, chat, drawing, draws, fixture, last, replies, sent, view, Fixture};
use super::*;
use crate::agent::canvas::{CanvasView, Shown};
use crate::agent::chat::list::Target;
use crate::agent::chat::rows::RowKind;
use crate::agent::chat::{CardKind, Cite, Status};
use crate::agent::lineage::Step;
use crate::session::lineage_demo::LOCAL;
use crate::session::{CanvasCommand, ChatAct, ChatCommand, LineageCommand};
use lenz_content::field_edit;
use std::sync::atomic::Ordering::Relaxed;

const ALL: &str = "Delete all chats of this project…";

/// Lenz started again: a new session and a new Agent over the same folders.
fn again(d: &Path) -> Fixture { fixture(d, LOCAL, vec![answer("It is cast.", &[("cart.rb", 3, 3)])]) }

fn answered(f: &mut Fixture, question: &str) {
    ask(&mut f.s, question);
    settle(&mut f.s, |s| last(s).question == question && last(s).status == Status::Done);
}

fn read(s: &mut Session) { settle(s, |s| s.state().chats_read_for_test()); }

/// Opens the list; what it shows, sorted: conversations of one second have no order.
fn listed(s: &mut Session) -> Vec<String> {
    if !s.state().chat_listed() { chat(s, ChatCommand::List); }
    read(s);
    let mut rows = names(s);
    rows.sort();
    rows
}

fn names(s: &Session) -> Vec<String> { s.state().chat_rows(60).iter().filter(|r| matches!(r.kind, RowKind::Chat { .. })).map(|r| r.text.split("  ").next().unwrap().trim().to_owned()).collect() }

fn text(s: &Session) -> String { s.state().chat_rows(60).iter().map(|r| r.text.trim().to_owned()).collect::<Vec<_>>().join("\n") }

fn id(s: &Session, title: &str) -> u64 { s.state.chat_list.as_ref().unwrap().past.iter().find(|p| p.title == title).expect("it is listed").id }

fn show(s: &mut Session, title: &str) {
    let id = id(s, title);
    chat(s, ChatCommand::Show(id));
    settle(s, |s| !s.state().chat_listed());
}

/// What a canvas says at its last stop, and which of its ways Lenz confirms.
#[derive(Debug, PartialEq)]
struct Looks { title: String, stops: Vec<(String, Option<Shown>)>, so_far: Vec<(String, Shown)>, solid: Vec<bool> }

fn looks(v: &CanvasView) -> Looks {
    let mut v = v.clone();
    v.step(Step::Last);
    Looks { title: v.canvas().title.clone(), stops: (0..v.rows()).map(|row| (v.title(row), v.value(row).cloned())).collect(), so_far: v.so_far(), solid: v.marks().solid.clone() }
}

/// The canvas in front.
fn shown(s: &Session) -> &CanvasView { s.state().canvas_of(s.state().active().unwrap().id()).expect("a canvas is in front") }

/// Waits until the project's functions are known: a way into one is confirmed by its name.
fn indexed(s: &mut Session) { settle(s, |s| s.state().index.coverage().indexed == 3); }

/// Presses Open on the newest trace's card.
fn open_trace(s: &mut Session) {
    let ChatAct::Go { kind, view } = s.state().card_control_for_test(CardKind::Lineage).act() else { panic!("a card's control") };
    chat(s, ChatCommand::Reopen { kind, view });
}

/// Gives the open trace the values of a real run.
fn record(f: &mut Fixture) {
    let step = || crate::agent::recording::StepRecord { observed: crate::agent::recording::Observed::Recorded, hits: vec!["secret-42".into()], hit: 0, example: None };
    let lineage = f.s.state.lineage.as_mut().unwrap();
    let steps = lineage.graph.as_ref().unwrap().nodes.iter().map(|_| Some(step())).collect();
    lineage.record(crate::agent::recording::Recorded { steps, summary: "Recorded 4 of 4 steps".into() });
    assert!(lineage.told(true).unwrap().contains("secret-42"));
}

/// The conversations' files under the session's state folder.
fn files(d: &Path) -> Vec<PathBuf> {
    let chats = d.join("session/state/lenz-code/chats");
    std::fs::read_dir(chats).into_iter().flatten().flatten().flat_map(|project| std::fs::read_dir(project.path()).unwrap()).map(|f| f.unwrap().path()).collect()
}

#[test]
fn a_chat_of_an_earlier_run_is_listed_and_goes_on_where_it_was() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    chat(&mut f.s, ChatCommand::Open);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("typed only".into())));
    drop(f);
    assert!(files(d.path()).is_empty(), "nothing was asked");
    let mut f = again(d.path());
    answered(&mut f, "Why to_i?");
    chat(&mut f.s, ChatCommand::New);
    answered(&mut f, "What is RATE?");
    assert_eq!(listed(&mut f.s), [ALL, "What is RATE?", "Why to_i?"], "an open one is listed once");
    drop(f);

    // Lenz starts with none shown; the list has them.
    let mut f = again(d.path());
    assert!(f.s.state().chat().is_none());
    chat(&mut f.s, ChatCommand::List);
    assert_eq!(text(&f.s), "Looking for this project’s chats…");
    assert_eq!(listed(&mut f.s), [ALL, "What is RATE?", "Why to_i?"]);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("to_i".into())));
    assert_eq!(names(&f.s), ["Why to_i?"], "the filter finds them too");
    // Enter reads the highlighted one and shows it.
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| !s.state().chat_listed());
    let turn = last(&f.s).clone();
    assert_eq!((turn.question.as_str(), turn.answer.as_deref(), turn.cites.as_slice(), turn.status), ("Why to_i?", Some("It is cast."), &[Cite { file: "cart.rb".into(), start: 3, end: 3 }][..], Status::Done));
    assert!(text(&f.s).contains("It is cast.") && f.s.state().chat_title() == "Why to_i?");
    // The Agent is new: it is told what was said.
    answered(&mut f, "And then?");
    assert!(asked(&f)[0].contains("User: Why to_i?\nYou: It is cast.") && !asked(&f)[0].contains("RATE"), "{}", asked(&f)[0]);
    let numbers: Vec<u64> = view(&f.s).turns.iter().map(|t| t.request).collect();
    assert!(numbers.is_sorted() && numbers[0] > 0 && numbers[0] != numbers[1], "{numbers:?}");
    drop(f);
    // The answer went to its file, not to another.
    assert_eq!(files(d.path()).len(), 2);
    let mut f = again(d.path());
    listed(&mut f.s);
    show(&mut f.s, "Why to_i?");
    assert_eq!(view(&f.s).turns.iter().map(|t| t.question.as_str()).collect::<Vec<_>>(), ["Why to_i?", "And then?"]);
}

#[test]
fn a_question_lenz_ended_on_is_kept_as_cancelled() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    f.agent.hold.store(true, Relaxed);
    ask(&mut f.s, "Why to_i?");
    sent(&mut f, 1);
    f.s.interrupt_for_test();
    let mut f = again(d.path());
    listed(&mut f.s);
    show(&mut f.s, "Why to_i?");
    assert_eq!((last(&f.s).status.clone(), view(&f.s).running().is_some()), (Status::Cancelled, false));
}

#[test]
fn a_card_keeps_its_words_without_recorded_values_and_a_later_view_is_another() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    chat(&mut f.s, ChatCommand::Open);
    trace(&mut f);
    record(&mut f);
    // Open when Lenz ends.
    drop(f);
    let kept = std::fs::read_to_string(&files(d.path())[0]).unwrap();
    assert!(kept.contains("Recorded 4 of 4 steps") && kept.contains("cart.rb:4") && !kept.contains("secret-42"), "{kept}");

    let mut f = again(d.path());
    let row = listed(&mut f.s)[1].clone();
    assert!(row.starts_with("Lineage: "), "{row}");
    let title = f.s.state.chat_list.as_ref().unwrap().past[0].title.clone();
    show(&mut f.s, &title);
    let card = view(&f.s).turns[0].card.clone().unwrap();
    assert_eq!((card.kind, card.reopens, card.notes), (CardKind::Lineage, true, vec![("4 steps · Recorded 4 of 4 steps".into(), false)]));
    answered(&mut f, "Is that right?");
    let told = asked(&f)[0].clone();
    assert!(told.contains("Lenz showed the user a Lineage: ") && told.contains("(as it was then: the code may have changed since)") && told.contains("cart.rb:4"), "{told}");
    // A new Lineage has a card of its own.
    trace(&mut f);
    let cards: Vec<_> = view(&f.s).turns.iter().filter_map(|t| t.card.as_ref()).map(|c| f.s.state().chat_card_open(c.kind, c.view)).collect();
    assert_eq!(cards, [false, true]);
}

#[test]
fn a_chat_opens_again_with_its_canvases_and_traces() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    indexed(&mut f.s);
    draw(&mut f, vec![shop("price", PRICED)]);
    trace(&mut f);
    let price = looks(&view(&f.s).canvas("price").unwrap().view);
    let traced = looks(f.s.state().lineage().unwrap().canvas.as_ref().unwrap());
    assert!(traced.solid.contains(&true) && !traced.so_far.is_empty() && price.stops.len() == 5, "{traced:?}");
    drop(f);

    // Twice: what was opened again is kept again.
    for run in 0..2 {
        let mut f = again(d.path());
        listed(&mut f.s);
        show(&mut f.s, "Draw it");
        assert!(text(&f.s).contains(&format!("{PRICED} · 5 stops")), "{}", text(&f.s));
        chat(&mut f.s, ChatCommand::OpenCanvas { turn: 0, drawn: 0 });
        assert_eq!(looks(shown(&f.s)), price);
        open_trace(&mut f.s);
        assert_eq!(f.s.state().tabs().iter().map(Tab::title).collect::<Vec<_>>(), ["cart.rb", PRICED, traced.title.as_str()], "in a tab of its own");
        // The project is asked again what it confirms.
        settle(&mut f.s, |s| looks(shown(s)).solid == traced.solid);
        assert_eq!(looks(shown(&f.s)), traced);
        // It can be stepped, not recorded.
        f.s.dispatch(Command::Canvas(CanvasCommand::Step(Step::First)));
        f.s.dispatch(Command::Canvas(CanvasCommand::Step(Step::Next)));
        assert_eq!(shown(&f.s).at(), 1);
        assert!(f.s.state().canvas_in(0).unwrap().trace.is_none() && f.s.disabled(CommandId::RecordValues).is_some());
        answered(&mut f, "And then?");
        let told = asked(&f)[0].clone();
        assert!(told.matches("You drew the canvas").count() == 1 && told.contains("Lenz showed the user a Lineage: "), "run {run}: {told}");
    }

    // The Agent may draw as many as before: a trace is none of its canvases.
    let mut f = again(d.path());
    listed(&mut f.s);
    show(&mut f.s, "Draw it");
    draws(&f, (0..16).map(|n| drawing(&format!("more-{n}"), "More", 1)).collect());
    answered(&mut f, "More");
    let told = replies(&f);
    assert_eq!(told.iter().map(|t| t.starts_with("Shown")).collect::<Vec<_>>(), [vec![true; 15], vec![false]].concat(), "{told:?}");
    assert!(!told[15].contains("trace"), "{}", told[15]);
}

#[test]
fn a_kept_trace_is_checked_again_once_the_projects_functions_are_known() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    indexed(&mut f.s);
    chat(&mut f.s, ChatCommand::Open);
    trace(&mut f);
    let traced = looks(f.s.state().lineage().unwrap().canvas.as_ref().unwrap()).solid;
    assert_eq!(traced, [true, true, false], "the first is a call of a function the index names");
    drop(f);
    let mut f = again(d.path());
    let title = listed(&mut f.s)[1].clone();
    show(&mut f.s, &title);
    f.s.state.index = crate::index::DeclIndex::new(usize::MAX);
    f.s.state.index.enqueue(["cart.rb", "orders.rb"].map(Arc::from), false);
    open_trace(&mut f.s);
    settle(&mut f.s, |s| looks(shown(s)).solid == traced);
}

#[test]
fn recorded_values_are_not_in_the_file() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    chat(&mut f.s, ChatCommand::Open);
    trace(&mut f);
    record(&mut f);
    assert!(format!("{:?}", looks(f.s.state().lineage().unwrap().canvas.as_ref().unwrap())).contains("secret-42"));
    let kept = |d: &Path| { let kept = std::fs::read_to_string(&files(d)[0]).unwrap(); (kept.contains(r#""canvas":{"#) && kept.contains("params[:qty]"), kept.contains("secret-42")) };
    // Closed, then open when Lenz ends.
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    f.s.chat_flush_for_test();
    assert_eq!(kept(d.path()), (true, false));
    open_trace(&mut f.s);
    answered(&mut f, "Is that right?");
    drop(f);
    assert_eq!(kept(d.path()), (true, false));
    let mut f = again(d.path());
    listed(&mut f.s);
    show(&mut f.s, "Is that right?");
    open_trace(&mut f.s);
    assert_eq!(looks(shown(&f.s)).so_far.first(), Some(&("params[:qty]".into(), Shown::Example("\"3\"".into()))));
}

#[test]
fn a_canvas_drawn_before_lenz_ended_is_kept_without_its_answer() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    draws(&f, vec![shop("price", PRICED)]);
    f.agent.hold.store(true, Relaxed);
    ask(&mut f.s, "Draw it");
    settle(&mut f.s, |s| !view(s).canvases.is_empty());
    f.s.interrupt_for_test();
    let mut f = again(d.path());
    listed(&mut f.s);
    show(&mut f.s, "Draw it");
    assert_eq!((last(&f.s).status.clone(), view(&f.s).canvases.len()), (Status::Cancelled, 1));
}

#[test]
fn deleting_takes_the_files_of_open_and_past_chats_and_nothing_comes_back() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    for question in ["Why to_i?", "What is RATE?", "Where is add called?"] {
        answered(&mut f, question);
        chat(&mut f.s, ChatCommand::New);
    }
    drop(f);
    assert_eq!(files(d.path()).len(), 3);
    // One of an earlier run, from the list.
    let mut f = again(d.path());
    listed(&mut f.s);
    let doomed = id(&f.s, "Why to_i?");
    chat(&mut f.s, ChatCommand::Delete(Some(Target::Chat(doomed))));
    assert!(text(&f.s).contains("Delete this chat? It cannot be brought back."));
    // It was being opened: it is not shown once it is gone.
    chat(&mut f.s, ChatCommand::Show(doomed));
    chat(&mut f.s, ChatCommand::DeleteNow);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("Deleted the chat “Why to_i?”"));
    f.s.chat_flush_for_test();
    assert_eq!((listed(&mut f.s), files(d.path()).len()), (vec![ALL.to_owned(), "What is RATE?".into(), "Where is add called?".into()], 2));
    // One whose question still runs: its late answer writes nothing.
    chat(&mut f.s, ChatCommand::ListBack);
    f.agent.hold.store(true, Relaxed);
    ask(&mut f.s, "Now?");
    sent(&mut f, 1);
    f.s.chat_flush_for_test();
    assert_eq!(files(d.path()).len(), 3);
    chat(&mut f.s, ChatCommand::Delete(None));
    read(&mut f.s);
    chat(&mut f.s, ChatCommand::DeleteNow);
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while f.agent.cancelled.load(Relaxed) < 1 { assert!(std::time::Instant::now() < until); std::thread::sleep(Duration::from_millis(5)); }
    f.agent.hold.store(false, Relaxed);
    drop(f);
    assert_eq!(files(d.path()).len(), 2);

    // Every one, from the menu of a Lenz just started: the question waits until it knows how many.
    let mut f = again(d.path());
    assert_eq!(f.s.disabled(CommandId::ChatDeleteAll), None);
    chat(&mut f.s, ChatCommand::Delete(Some(Target::All)));
    assert!(!text(&f.s).contains("brought back"));
    chat(&mut f.s, ChatCommand::Send);
    read(&mut f.s);
    assert!(text(&f.s).contains("Delete 2 chats? They cannot be brought back."), "{}", text(&f.s));
    chat(&mut f.s, ChatCommand::Send);
    assert_eq!((text(&f.s).as_str(), f.s.state().messages.last().map(String::as_str)), ("No chats in this project yet.", Some("Deleted 2 chats of this project")));
    assert_eq!(f.s.disabled(CommandId::ChatDeleteAll), Some("This project has no chats"));
    drop(f);
    assert!(files(d.path()).is_empty());
}

#[test]
fn chats_belong_to_their_project_and_outlive_turning_ai_features_off() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    f.agent.hold.store(true, Relaxed);
    ask(&mut f.s, "Why to_i?");
    sent(&mut f, 1);
    // Another folder opens while it runs, and while a list is read: neither is that folder's.
    chat(&mut f.s, ChatCommand::List);
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    f.s.dispatch(Command::OpenRoot(other));
    assert_eq!(listed(&mut f.s), Vec::<String>::new());
    let root = f.root.clone();
    f.s.dispatch(Command::OpenRoot(root));
    assert_eq!(listed(&mut f.s), [ALL, "Why to_i?"]);
    show(&mut f.s, "Why to_i?");
    assert_eq!(last(&f.s).status, Status::Cancelled);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().chat().is_none());
    f.s.dispatch(Command::SetAiFeatures(true));
    assert_eq!(listed(&mut f.s), [ALL, "Why to_i?"]);
}

#[test]
fn a_chat_that_cannot_be_kept_or_read_says_so_and_goes_on() {
    let d = tempfile::tempdir().unwrap();
    let mut f = again(d.path());
    answered(&mut f, "Why to_i?");
    f.s.chat_flush_for_test();
    let file = files(d.path()).pop().unwrap();
    drop(f);
    let mut f = again(d.path());
    listed(&mut f.s);
    let header = std::fs::read_to_string(&file).unwrap().lines().next().unwrap().to_owned();
    std::fs::write(&file, format!("{header}\n[{{")).unwrap();
    let broken = id(&f.s, "Why to_i?");
    chat(&mut f.s, ChatCommand::Show(broken));
    settle(&mut f.s, |s| s.state().messages.last().is_some_and(|m| m == "The chat could not be opened: its turns cannot be read"));
    assert!(f.s.state().chat_listed());
    chat(&mut f.s, ChatCommand::ListBack);
    // Its folder cannot be written.
    let chats = file.parent().unwrap().parent().unwrap().to_owned();
    std::fs::remove_dir_all(&chats).unwrap();
    std::fs::write(&chats, "").unwrap();
    answered(&mut f, "What is RATE?");
    f.s.chat_flush_for_test();
    settle(&mut f.s, |s| s.state().messages.iter().any(|m| m.starts_with("The chat could not be saved: ")));
    answered(&mut f, "And then?");
    f.s.chat_flush_for_test();
    assert_eq!(f.s.state().messages.iter().filter(|m| m.starts_with("The chat could not be saved: ")).count(), 1, "said once");
    assert_eq!(view(&f.s).turns.len(), 2);
}
