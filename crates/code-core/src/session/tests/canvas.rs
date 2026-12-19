//! Canvases through the session with a scripted Agent: their tabs beside a trace's, their commands and why one is off, the
//! code and the marks of the one used last, and how their stops follow the project. Every test uses temporary folders and
//! an in-memory keyring.
use super::chat::{answer, ask, chat, draws, drawing, fixture, last, replies, sent, view, Fixture};
use super::*;
use crate::agent::canvas::{mark_of, CanvasId, CanvasView, Here, Step, Text};
use crate::agent::chat::list::Target;
use crate::agent::chat::{Reference, Status};
use crate::session::lineage_demo::{self, LOCAL};
use crate::session::{CanvasCommand, ChatCommand, LineageCommand, ScriptedAgent};
use crate::tabs::ResultOf;
use lenz_agent::result::lineage::Direction;
use lenz_content::field_edit::Key;
use lenz_content::highlight::Capture;
use serde_json::json;

pub(super) const PRICED: &str = "How an item is priced";

/// A value and a rate that meet in `Cart#add`, then a step that is not written yet and one without code.
pub(super) fn shop(id: &str, title: &str) -> serde_json::Value {
    json!({"id": id, "canvas": {"shape": "steps", "title": title, "asked": "add", "nodes": [
        {"id": "qty", "title": "params[:qty]", "value": "\"3\"", "at": {"file": "orders.rb", "lines": [3, 3]}},
        {"id": "rate", "title": "RATE", "value": "0.24", "at": {"file": "lib/tax.rb", "lines": [2, 2]}},
        {"id": "add", "title": "Cart#add", "value": "6", "text": "It counts the items.", "at": {"file": "cart.rb", "lines": [2, 5]}},
        {"id": "total", "title": "total", "code": {"language": "ruby", "text": "def total\n  @total * RATE\nend"}},
        {"id": "done", "kind": "step", "title": "The price is known"}],
        "edges": [{"from": "qty", "to": "add"}, {"from": "rate", "to": "add"}, {"from": "add", "to": "total"}, {"from": "total", "to": "done"}]}})
}

/// Asks the Agent, which draws `all` before it answers.
pub(super) fn draw(f: &mut Fixture, all: Vec<serde_json::Value>) {
    draws(f, all);
    ask(&mut f.s, "Draw it");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    draws(f, vec![]);
}

fn drawn(d: &Path, all: Vec<serde_json::Value>) -> Fixture {
    let mut f = fixture(d, LOCAL, vec![answer("Look at the canvas.", &[])]);
    draw(&mut f, all);
    f
}

/// Asks where `count` in cart.rb came from and waits for the trace.
pub(super) fn trace(f: &mut Fixture) {
    f.s.set_lineage_env(Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer(); 2], ..Default::default() }), None);
    back(&mut f.s, "cart.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    f.s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    settle(&mut f.s, |s| s.state().lineage().is_some_and(|v| v.graph.is_some()));
}

fn id(s: &Session, name: &str) -> CanvasId { CanvasId { chat: view(s).id, name: name.into() } }

fn show(s: &mut Session, name: &str) { let id = id(s, name); s.dispatch(Command::ShowCanvas(id)); }

fn run(s: &mut Session, command: CanvasCommand) -> Effect { s.dispatch(Command::Canvas(command)) }

fn tabs(s: &Session) -> Vec<String> { s.state().tabs().iter().map(Tab::title).collect() }

fn front(s: &Session) -> String { s.state().active().map(Tab::title).unwrap_or_default() }

fn seen(s: &Session) -> &CanvasView { s.state().canvas().expect("a canvas is open") }

fn row(v: &CanvasView, id: &str) -> usize { (0..v.rows()).find(|row| v.node(*row).is_some_and(|n| n.id == id)).unwrap_or_else(|| panic!("no stop {id}")) }

fn select(s: &mut Session, id: &str) { let row = row(seen(s), id); run(s, CanvasCommand::Select(row)); }

fn on(s: &Session) -> &str { let v = seen(s); &v.node(v.at()).expect("a stop").id }

fn here(s: &Session, id: &str) -> Here { let v = seen(s); v.stop(row(v, id)).expect("a stop").here }

/// The code `id` shows: its first line and its lines.
fn snippet(s: &Session, id: &str) -> Option<(u32, Vec<String>)> { let v = seen(s); v.snippets().iter().find(|c| c.row == row(v, id)).map(|c| (c.first, c.lines.clone())) }

fn colours(s: &Session, id: &str) -> Vec<Vec<(std::ops::Range<usize>, Capture)>> { let v = seen(s); v.snippets().iter().find(|c| c.row == row(v, id)).map(|c| c.spans.clone()).unwrap_or_default() }

fn edit(s: &mut Session, from: &str, to: &str) {
    let tab = s.state().active().unwrap().id();
    let source = s.state().source(tab).unwrap();
    let (text, expected) = (source.copy_range(0..source.len_bytes()).unwrap(), source.key());
    let at = text.find(from).unwrap();
    s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: at..at + from.len(), text: to.into() }], kind: crate::text::EditKind::Replace });
}

#[test]
fn only_open_canvases_are_remembered_as_used() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvases.", &[])]);
    draw(&mut f, (0..4).map(|n| shop(&format!("c{n}"), PRICED)).collect());
    for n in 0..4 {
        show(&mut f.s, &format!("c{n}"));
        if n < 3 { let tab = f.s.state().active().unwrap().id(); f.s.dispatch(Command::CloseTab(tab)); }
    }
    assert_eq!(f.s.state.used_results, [crate::tabs::ResultOf::Canvas(id(&f.s, "c3"))]);
}

#[test]
fn an_agent_hears_that_its_stops_lead_to_no_code() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    let mut bare = shop("price", PRICED);
    for node in bare["canvas"]["nodes"].as_array_mut().unwrap() { node.as_object_mut().unwrap().remove("at"); }
    draw(&mut f, vec![shop("price", PRICED), bare]);
    let told = replies(&f);
    assert!(!told[0].contains("where their code is"), "{}", told[0]);
    assert!(told[1].contains(" Only 1 of 5 stops say where their code is: give the others `at`, so that the user can go there."), "{}", told[1]);
}

#[test]
fn a_drawing_opens_behind_the_file_and_show_canvas_brings_it_to_the_front() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    draws(&f, vec![shop("price", PRICED)]);
    ask(&mut f.s, "Draw it");
    let (rx, until) = (f.s.completions(), std::time::Instant::now() + Duration::from_secs(10));
    let mut drew = None;
    while drew.is_none() {
        assert!(std::time::Instant::now() < until, "timed out");
        if let Ok(c) = rx.recv_blocking_timeout() { drew = f.s.dispatch(c).drew; }
    }
    let price = id(&f.s, "price");
    assert_eq!(drew.as_ref(), Some(&price), "the adapter may bring it to the front");
    assert_eq!((tabs(&f.s), front(&f.s)), (vec!["cart.rb".to_owned(), PRICED.into()], "cart.rb".into()));
    assert!(!f.s.state().result_active() && on(&f.s) == "add", "the commands reach it where it is, at the stop asked about");
    f.s.dispatch(Command::ShowCanvas(price));
    assert_eq!((front(&f.s), tabs(&f.s).len()), (PRICED.into(), 2));
    let tab = f.s.state().active().unwrap().id();
    assert!(f.s.state().canvas_of(tab).is_some() && f.s.state().result_active());
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    settle(&mut f.s, |s| last(s).status == Status::Done);

    // Drawn again, its tab stays in its place with the new title, and keeps what the user did.
    select(&mut f.s, "rate");
    run(&mut f.s, CanvasCommand::Hide);
    back(&mut f.s, "cart.rb");
    draw(&mut f, vec![shop("price", "The price")]);
    assert_eq!((tabs(&f.s), front(&f.s), seen(&f.s).hidden()), (vec!["cart.rb".to_owned(), "The price".into()], "cart.rb".into(), 1));
    // Its card in the chat opens it, also once its tab was closed.
    f.s.dispatch(Command::CloseTab(tab));
    assert_eq!(tabs(&f.s), ["cart.rb"]);
    chat(&mut f.s, ChatCommand::OpenCanvas { turn: 0, drawn: 0 });
    assert_eq!((tabs(&f.s).len(), front(&f.s), seen(&f.s).hidden()), (2, "The price".into(), 1));
    show(&mut f.s, "no such canvas");
    assert_eq!(tabs(&f.s).len(), 2);
}

#[test]
fn a_drawing_of_a_chat_that_does_not_show_stays_a_card() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    draws(&f, vec![shop("price", PRICED)]);
    ask(&mut f.s, "Draw it");
    let first = view(&f.s).id;
    chat(&mut f.s, ChatCommand::New);
    settle(&mut f.s, |s| s.state().chat_conversations().any(|v| v.canvases.len() == 1 && v.running().is_none()));
    assert_eq!(tabs(&f.s), ["cart.rb"]);
    assert!(f.s.state().canvas().is_none());
    chat(&mut f.s, ChatCommand::Show(first));
    chat(&mut f.s, ChatCommand::OpenCanvas { turn: 0, drawn: 0 });
    assert_eq!(front(&f.s), PRICED);
    // Its tab is that chat's, whichever one shows.
    chat(&mut f.s, ChatCommand::New);
    assert_eq!((tabs(&f.s).len(), seen(&f.s).rows()), (2, 5));
}

#[test]
fn a_canvas_tab_is_not_the_traces_tab() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    trace(&mut f);
    back(&mut f.s, "cart.rb");
    draw(&mut f, vec![shop("price", PRICED)]);
    let traced = "Trace back: count";
    assert_eq!(tabs(&f.s), ["cart.rb", PRICED, traced]);
    assert_eq!(f.s.state().result_tab().map(Tab::title).as_deref(), Some(traced));
    // Another trace takes the trace's tab and leaves the canvas's alone.
    trace(&mut f);
    assert_eq!((tabs(&f.s), front(&f.s)), (vec!["cart.rb".to_owned(), PRICED.into(), traced.into()], traced.into()));
    assert_eq!((f.s.state().result_pane(), seen(&f.s).rows()), (Some(0), 4));
    show(&mut f.s, "price");
    assert_eq!((f.s.state().result_pane(), seen(&f.s).rows()), (None, 5));
    // Closing the canvas leaves the trace, and the other way round; what comes after closes nothing.
    f.s.dispatch(Command::Close);
    f.s.dispatch(Command::Notice("later".into()));
    assert_eq!(tabs(&f.s), ["cart.rb", traced]);
    assert!(f.s.state().lineage().is_some());
    show(&mut f.s, "price");
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    f.s.dispatch(Command::Notice("later".into()));
    assert_eq!((tabs(&f.s), front(&f.s)), (vec!["cart.rb".to_owned(), PRICED.into()], PRICED.into()));
    trace(&mut f);
    let tab = f.s.state().result_tab().unwrap().id();
    f.s.dispatch(Command::CloseTab(tab));
    f.s.dispatch(Command::Notice("later".into()));
    assert!(tabs(&f.s) == ["cart.rb", PRICED] && f.s.state().lineage().is_none() && view(&f.s).canvas("price").is_some());
}

#[test]
fn deleting_the_chat_closes_its_canvases() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED), drawing("add", "How add works", 2)]);
    let first = view(&f.s).id;
    show(&mut f.s, "price");
    chat(&mut f.s, ChatCommand::New);
    draw(&mut f, vec![drawing("other", "Another chat's", 1)]);
    assert_eq!(tabs(&f.s).len(), 4, "another chat closes nothing: {:?}", tabs(&f.s));
    chat(&mut f.s, ChatCommand::Delete(Some(Target::Chat(first))));
    settle(&mut f.s, |s| s.state().chats_read_for_test());
    chat(&mut f.s, ChatCommand::DeleteNow);
    assert_eq!(tabs(&f.s), ["cart.rb", "Another chat's"]);
    assert_eq!(seen(&f.s).canvas().title, "Another chat's");
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!(tabs(&f.s), ["cart.rb"]);
    assert!(f.s.state().canvas().is_none());

    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    show(&mut f.s, "price");
    f.s.dispatch(Command::OpenRoot(d.path().join("session")));
    settle(&mut f.s, |s| s.state().project.as_ref().is_some_and(|p| p.root().ends_with("session")));
    assert!(!tabs(&f.s).contains(&PRICED.to_owned()), "{:?}", tabs(&f.s));
}

#[test]
fn every_canvas_command_has_a_reason_when_it_is_off() {
    let ids = [CommandId::CanvasFirst, CommandId::CanvasBack, CommandId::CanvasNext, CommandId::CanvasLast, CommandId::CanvasToggleStop, CommandId::CanvasHideStop,
        CommandId::CanvasOnlyLine, CommandId::CanvasShowAll, CommandId::CanvasAttachStop];
    let off = |s: &Session| ids.map(|id| s.disabled(id)).to_vec();
    let (first, end) = (Some("This is the first stop"), Some("This is the last stop"));
    let (stays, one, all, bare) = (Some("The last stop stays"), Some("There is only one line"), Some("Nothing is hidden"), Some("This stop has no code"));
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    assert_eq!(off(&f.s), [Some("Open a canvas first"); 9]);
    assert_eq!([CommandId::FocusAgentPanel, CommandId::OpenResultCode].map(|id| f.s.disabled(id)), [Some("No canvas or Sketch is open"); 2]);
    run(&mut f.s, CanvasCommand::Toggle);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("Open a canvas first"), "a key says why too");

    draw(&mut f, vec![shop("price", PRICED)]);
    assert_eq!(off(&f.s), [None, None, None, None, None, None, None, all, None]);
    run(&mut f.s, CanvasCommand::Step(Step::First));
    assert_eq!(off(&f.s), [first, first, None, None, None, None, None, None, None], "Show All Stops ends the stepping");
    run(&mut f.s, CanvasCommand::Step(Step::Last));
    assert_eq!((off(&f.s), on(&f.s)), (vec![None, None, end, end, None, None, None, None, bare], "done"));
    assert_eq!(f.s.disabled(CommandId::OpenResultCode), bare);
    let before = seen(&f.s).generation();
    assert!(!run(&mut f.s, CanvasCommand::Step(Step::Next)).repaint && seen(&f.s).generation() == before, "a step past the end is quiet");
    run(&mut f.s, CanvasCommand::OnlyLine);
    assert_eq!((f.s.disabled(CommandId::CanvasOnlyLine), seen(&f.s).hidden()), (one, 1));
    for _ in 0..3 { run(&mut f.s, CanvasCommand::Hide); }
    assert_eq!((f.s.disabled(CommandId::CanvasHideStop), seen(&f.s).hidden()), (stays, 4));
    run(&mut f.s, CanvasCommand::Hide);
    assert_eq!((f.s.state().messages.last().map(String::as_str), seen(&f.s).hidden()), (stays, 4));
    run(&mut f.s, CanvasCommand::ShowAll);
    assert_eq!((f.s.disabled(CommandId::CanvasShowAll), seen(&f.s).hidden()), (all, 0));

    // The keys are the canvas's while it is in front, and each runs its command.
    let key = |s: &Session, name: &str| s.canvas_key(&Key { name, ..Default::default() });
    assert_eq!(key(&f.s, "down"), None, "the file is in front");
    show(&mut f.s, "price");
    for (name, command) in [("home", CanvasCommand::Step(Step::First)), ("end", CanvasCommand::Step(Step::Last)), ("up", CanvasCommand::Step(Step::Back)), ("left", CanvasCommand::Step(Step::Back)), ("down", CanvasCommand::Step(Step::Next)),
        ("right", CanvasCommand::Step(Step::Next)), ("space", CanvasCommand::Toggle), (" ", CanvasCommand::Toggle), ("h", CanvasCommand::Hide), ("l", CanvasCommand::OnlyLine), ("a", CanvasCommand::ShowAll), ("c", CanvasCommand::Attach)] {
        assert_eq!(key(&f.s, name), Some(Command::Canvas(command)), "{name}");
    }
    assert_eq!((key(&f.s, "enter"), key(&f.s, "x")), (Some(Command::OpenResultCode), None));
    for held in [Key { name: "h", control: true, ..Default::default() }, Key { name: "a", command: true, ..Default::default() }, Key { name: "left", alt: true, ..Default::default() }, Key { name: "l", shift: true, ..Default::default() }] {
        assert_eq!(f.s.canvas_key(&held), None, "{}", held.name);
    }
    select(&mut f.s, "done");
    run(&mut f.s, CanvasCommand::Hide);
    select(&mut f.s, "add");
    for (id, command) in ids.iter().zip([CanvasCommand::Step(Step::First), CanvasCommand::Step(Step::Back), CanvasCommand::Step(Step::Next), CanvasCommand::Step(Step::Last), CanvasCommand::Toggle, CanvasCommand::Hide, CanvasCommand::OnlyLine, CanvasCommand::ShowAll, CanvasCommand::Attach]) {
        assert_eq!(f.s.action(*id), crate::actions::CatalogAction::Command(Command::Canvas(command)));
        assert!(id.is_ai(), "{id:?}");
    }
}

#[test]
fn a_step_on_a_traces_canvas_moves_its_marks_in_the_code() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    trace(&mut f);
    let cart = f.s.state().tabs().iter().find(|t| t.source().ends_with("cart.rb")).unwrap().id();
    let values = |s: &Session| s.state().agent_marks(cart).chips.iter().map(|c| c.line).collect::<Vec<_>>();
    assert_eq!(values(&f.s), [1, 2, 3]);
    run(&mut f.s, CanvasCommand::Step(Step::First));
    assert_eq!(values(&f.s), [0; 0], "while stepping, only the values so far");
    run(&mut f.s, CanvasCommand::Step(Step::Next));
    assert_eq!(values(&f.s), [1]);
    run(&mut f.s, CanvasCommand::ShowAll);
    assert_eq!(values(&f.s), [1, 2, 3]);
    run(&mut f.s, CanvasCommand::Select(3));
    let at = |s: &Session| s.state().lineage().unwrap().pointer().map(|(file, line)| (file.to_owned(), line));
    assert_eq!(at(&f.s), Some(("cart.rb".into(), 4)));
    run(&mut f.s, CanvasCommand::Step(Step::First));
    assert_eq!(at(&f.s), Some(("orders.rb".into(), 3)));
}

#[test]
fn go_to_code_opens_the_other_pane_and_the_stop() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    let line = |s: &Session| s.state().selection().map(|c| s.state().current().unwrap().line_of(c.head) + 1);
    show(&mut f.s, "price");
    select(&mut f.s, "qty");
    open(&mut f.s, Command::OpenResultCode, "orders.rb");
    assert_eq!((line(&f.s), f.s.state().settings.split), (Some(3), None));
    // Split, the canvas stays beside its code.
    show(&mut f.s, "price");
    f.s.dispatch(Command::Split(Split::Columns));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().shown(0).is_some_and(|t| s.state().view(t.id()).is_some()));
    assert_eq!((front(&f.s), f.s.state().focused_pane()), (PRICED.into(), 1));
    select(&mut f.s, "rate");
    open(&mut f.s, Command::OpenResultCode, "tax.rb");
    assert_eq!((line(&f.s), f.s.state().focused_pane(), f.s.state().shown(1).map(Tab::title)), (Some(2), 0, Some(PRICED.into())));
    select(&mut f.s, "done");
    f.s.dispatch(Command::OpenResultCode);
    assert_eq!((front(&f.s).as_str(), f.s.state().messages.last().map(String::as_str)), ("tax.rb", Some("This stop has no code")));
}

#[test]
fn the_editor_shows_the_marks_of_the_canvas_used_last() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![drawing("add", "How add works", 1), shop("price", PRICED)]);
    let cart = f.s.state().active().unwrap().id();
    let marks = |s: &Session| { let m = s.state().agent_marks(cart); (m.step, m.chips.iter().map(|c| (c.line, c.lead, c.text.clone())).collect::<Vec<_>>()) };
    let priced = (Some(1), vec![(1, "e.g. ", "Cart#add = 6".to_owned())]);
    assert_eq!(marks(&f.s), priced, "the one that landed last");
    let m = f.s.state().agent_marks(cart);
    assert!(m.lit(1) && m.fades.is_empty() && m.origins.is_empty());
    show(&mut f.s, "add");
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (Some(1), vec![]), "the other one has no values");
    show(&mut f.s, "price");
    select(&mut f.s, "qty");
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (None, priced.1.clone()), "its stop is in another file");
    run(&mut f.s, CanvasCommand::Step(Step::Next));
    assert_eq!((on(&f.s), marks(&f.s)), ("rate", (None, vec![])), "while stepping, only the values so far");
    trace(&mut f);
    back(&mut f.s, "cart.rb");
    assert_eq!((marks(&f.s).0, marks(&f.s).1.len()), (Some(3), 3), "the trace's, now that it was used last");
    show(&mut f.s, "price");
    run(&mut f.s, CanvasCommand::ShowAll);
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (None, priced.1));
    for tab in f.s.state().tabs().iter().filter(|t| t.is_result()).map(Tab::id).collect::<Vec<_>>() { f.s.dispatch(Command::CloseTab(tab)); }
    assert!(f.s.state().agent_marks(cart).is_empty());
}

#[test]
fn an_edit_a_deletion_and_a_rename_show_on_the_stop() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    f.s.dispatch(Command::Split(Split::Columns));
    show(&mut f.s, "price");
    // The canvas at the right, its file at the left.
    if f.s.state().focused_pane() == 0 { let tab = f.s.state().active().unwrap().id(); f.s.dispatch(Command::MoveTab { tab, pane: 1, index: 0 }); }
    for stop in ["qty", "rate"] { select(&mut f.s, stop); run(&mut f.s, CanvasCommand::Toggle); run(&mut f.s, CanvasCommand::Toggle); }
    select(&mut f.s, "add");
    let add = ["def add(item, qty)", "  count = qty.to_i", "  @total = count * 2", "end"].map(str::to_owned).to_vec();
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add")), (Here::Same, Some((2, add.clone()))));
    assert_eq!(snippet(&f.s, "qty").map(|s| s.0), Some(1), "one line shows with the two before and after it");
    let cart = f.s.state().tabs.iter().find(|t| t.source.ends_with("cart.rb")).map(|t| (t.id, t.pane)).unwrap();
    f.s.dispatch(Command::FocusPane(cart.1));
    open(&mut f.s, Command::ActivateTab(cart.0), "cart.rb");
    f.s.dispatch(Command::Pin(cart.0));

    // Typed above, the stop goes with its lines.
    edit(&mut f.s, "class Cart", "# a cart\nclass Cart");
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add")), (Here::Moved(3, 6), Some((3, add.clone()))));
    // Edited, it says so over what stands there now.
    edit(&mut f.s, "qty.to_i", "qty.to_f");
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add").is_some(), f.s.disabled(CommandId::OpenResultCode)), (Here::Changed, true, None));
    assert!(f.s.state().agent_marks(cart.0).chips.is_empty(), "its value may not hold any more");
    f.s.dispatch(Command::Undo { tab: cart.0 });
    f.s.dispatch(Command::Undo { tab: cart.0 });
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add")), (Here::Same, Some((2, add))));

    // A file that ends before its lines shows none.
    let source = f.s.state().source(cart.0).unwrap();
    let text = source.copy_range(0..source.len_bytes()).unwrap();
    edit(&mut f.s, &text, "");
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add")), (Here::Changed, None));
    f.s.dispatch(Command::Undo { tab: cart.0 });
    assert_eq!(here(&f.s, "add"), Here::Same);

    // On disk, in files that are not open: changed, then renamed, then back.
    let (orders, gone) = (f.root.join("orders.rb"), Some("The code of this stop is gone"));
    std::fs::write(&orders, lineage_demo::ORDERS.replace("params[:qty]", "params[:count]")).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Changed);
    assert!(snippet(&f.s, "qty").is_some_and(|s| s.1.iter().any(|l| l.contains("params[:count]"))));
    std::fs::rename(&orders, f.root.join("sales.rb")).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Gone);
    assert_eq!(snippet(&f.s, "qty"), None);
    select(&mut f.s, "qty");
    assert_eq!([CommandId::OpenResultCode, CommandId::CanvasAttachStop].map(|id| f.s.disabled(id)), [gone; 2]);
    let before = front(&f.s);
    f.s.dispatch(Command::OpenResultCode);
    assert_eq!((front(&f.s), f.s.state().messages.last().map(String::as_str)), (before, gone));
    std::fs::write(&orders, lineage_demo::ORDERS).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Same);
    assert!(snippet(&f.s, "qty").is_some());

    // Renamed in Lenz with its tab open, and back.
    assert_eq!(here(&f.s, "add"), Here::Same);
    f.s.dispatch(Command::RelocateEntry { kind: crate::relocate::Kind::Rename, from: "cart.rb".into(), input: "basket.rb".into() });
    settle(&mut f.s, |s| here(s, "add") == Here::Gone);
    f.s.dispatch(Command::RelocateEntry { kind: crate::relocate::Kind::Rename, from: "basket.rb".into(), input: "cart.rb".into() });
    settle(&mut f.s, |s| here(s, "add") == Here::Same);
    // Deleted, the editor keeps the text it has in a tab; the stop does not.
    std::fs::remove_file(f.root.join("cart.rb")).unwrap();
    settle(&mut f.s, |s| here(s, "add") == Here::Gone);
    assert_eq!(snippet(&f.s, "add"), None);
    // Nothing happened since: the canvas is as it was.
    let before = seen(&f.s).generation();
    assert!(!f.s.canvas_watch() && !f.s.canvas_watch() && seen(&f.s).generation() == before);
}

#[test]
fn a_canvas_is_checked_again_when_its_tab_opens() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    let tab = f.s.state().tabs().iter().find(|t| t.is_result()).map(Tab::id).unwrap();
    f.s.dispatch(Command::CloseTab(tab));
    edit(&mut f.s, "qty.to_i", "qty.to_f");
    std::fs::remove_file(f.root.join("lib/tax.rb")).unwrap();
    show(&mut f.s, "price");
    assert_eq!((here(&f.s, "add"), here(&f.s, "rate"), here(&f.s, "qty")), (Here::Changed, Here::Gone, Here::Same));
}

#[test]
fn add_stop_to_chat_adds_its_lines_once() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    let pinned = |s: &Session| view(s).pinned.clone();
    let add = |start, end| Reference::Lines { file: "cart.rb".into(), start, end };
    chat(&mut f.s, ChatCommand::Close);
    run(&mut f.s, CanvasCommand::Attach);
    assert!(pinned(&f.s) == [add(2, 5)] && view(&f.s).shown, "the composer shows it");
    run(&mut f.s, CanvasCommand::Attach);
    assert_eq!(pinned(&f.s).len(), 1);
    assert!(f.s.state().messages.last().is_some_and(|m| m.contains("already attached")));
    // Where the lines are now.
    edit(&mut f.s, "class Cart", "# a cart\nclass Cart");
    run(&mut f.s, CanvasCommand::Attach);
    assert_eq!(pinned(&f.s), [add(2, 5), add(3, 6)]);
    select(&mut f.s, "done");
    run(&mut f.s, CanvasCommand::Attach);
    assert_eq!((pinned(&f.s).len(), f.s.state().messages.last().map(String::as_str)), (2, Some("This stop has no code")));
}

#[test]
fn colours_of_an_older_canvas_are_dropped() {
    let d = tempfile::tempdir().unwrap();
    let mut f = drawn(d.path(), vec![shop("price", PRICED)]);
    show(&mut f.s, "price");
    for stop in ["add", "qty", "total"] { select(&mut f.s, stop); run(&mut f.s, CanvasCommand::Toggle); run(&mut f.s, CanvasCommand::Toggle); }
    // The text is there at once; the colours come from a worker, for a file that is not open, code in the drawing and titles.
    assert!(snippet(&f.s, "qty").is_some() && snippet(&f.s, "total").is_some_and(|s| s == (1, ["def total", "  @total * RATE", "end"].map(str::to_owned).to_vec())));
    settle(&mut f.s, |s| ["qty", "total", "add"].iter().all(|stop| colours(s, stop).iter().any(|l| !l.is_empty())) && !seen(s).title_spans(row(seen(s), "qty")).is_empty());
    assert!(colours(&f.s, "total")[0].iter().any(|(at, c)| (at.clone(), *c) == (0..3, Capture::Keyword)), "{:?}", colours(&f.s, "total"));
    assert!(seen(&f.s).title_spans(row(seen(&f.s), "done")).is_empty(), "words are no code");

    let price = ResultOf::Canvas(id(&f.s, "price"));
    let (before, was) = (colours(&f.s, "qty"), seen(&f.s).generation());
    let odd: std::collections::HashMap<u32, _> = (1..=6).map(|line| (line, vec![(0..1, Capture::Comment)])).collect();
    let stale = Completion::Canvas { of: price.clone(), painted: vec![(Text::File("orders.rb".into()), mark_of("what it was"), odd.clone())] };
    f.s.dispatch(stale);
    assert_eq!((colours(&f.s, "qty"), seen(&f.s).generation()), (before, was), "colours of the file as it was");
    // Those of the file as it is are taken, so the test above dropped them for what they were of.
    f.s.dispatch(Completion::Canvas { of: price.clone(), painted: vec![(Text::File("orders.rb".into()), mark_of(lineage_demo::ORDERS), odd.clone())] });
    assert!(colours(&f.s, "qty").iter().all(|l| l.iter().all(|(_, c)| *c == Capture::Comment)) && seen(&f.s).generation() > was);
    // Drawn again, what was asked for the old drawing is not taken either.
    draw(&mut f, vec![shop("price", PRICED)]);
    f.s.dispatch(Completion::Canvas { of: ResultOf::Canvas(CanvasId { chat: 99, name: "price".into() }), painted: vec![(Text::Title(0), mark_of("x"), odd)] });
    settle(&mut f.s, |s| colours(s, "add").iter().any(|l| !l.is_empty()));
}

#[test]
fn the_next_canvas_command_visits_every_card() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    let go = |s: &mut Session, next: bool| { s.dispatch(Command::ShowResult { next }); front(s) };
    draw(&mut f, vec![shop("price", PRICED), drawing("add", "How add works", 1)]);
    trace(&mut f);
    back(&mut f.s, "cart.rb");
    draw(&mut f, vec![drawing("sum", "The sum", 1), shop("price", PRICED)]);
    let traced = "Trace back: count".to_owned();
    // From the code, the one used last; from there on, the chat's cards in their order, each once, and round.
    assert_eq!(f.s.disabled(CommandId::FocusAgentPanel), None);
    assert_eq!(go(&mut f.s, false), PRICED);
    assert_eq!([0; 5].map(|_| go(&mut f.s, true)), ["How add works".to_owned(), traced.clone(), "The sum".into(), PRICED.into(), "How add works".into()]);
    back(&mut f.s, "cart.rb");
    assert_eq!(go(&mut f.s, false), "How add works");
    // Closed ones open again on the way.
    for tab in f.s.state().tabs().iter().filter(|t| t.is_result()).map(Tab::id).collect::<Vec<_>>() { f.s.dispatch(Command::CloseTab(tab)); }
    assert_eq!((tabs(&f.s), f.s.disabled(CommandId::FocusAgentPanel)), (vec!["cart.rb".to_owned()], None));
    let last_closed = go(&mut f.s, false);
    assert!(last_closed != "cart.rb", "the last closed one");
    let round: std::collections::BTreeSet<String> = [0; 4].map(|_| go(&mut f.s, true)).into();
    assert_eq!(round.len(), 4, "{round:?}");
    assert!(round.contains(&traced) && f.s.state().lineage().is_some());
    sent(&mut f, 2);
}
