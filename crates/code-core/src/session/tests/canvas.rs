//! Canvases through the session, drawn by a stand-in for Claude Code over the real port: their tabs, their commands and why one
//! is off, the code and the marks of the one used last, and how their stops follow the project. Every folder is the test's own.
use super::companion::{fixture, F};
use super::*;
use crate::agent::canvas::{mark_of, CanvasId, CanvasView, Here, Step, Text};
use crate::session::canvas_demo::{way, CART, ORDERS};
use crate::session::CanvasCommand;
use lenz_content::field_edit::Key;
use lenz_content::highlight::Capture;
use serde_json::json;

const PRICED: &str = "How an item is priced";

/// A value and a rate that meet in `Cart#add`, then a step that is not written yet and one without code.
fn priced(id: &str, title: &str) -> serde_json::Value {
    json!({"id": id, "canvas": {"shape": "steps", "title": title, "asked": "add", "nodes": [
        {"id": "qty", "title": "params[:qty]", "value": "\"3\"", "at": {"file": "orders.rb", "lines": [3, 3]}},
        {"id": "rate", "title": "RATE", "value": "0.24", "at": {"file": "lib/tax.rb", "lines": [2, 2]}},
        {"id": "add", "title": "Cart#add", "value": "6", "text": "It counts the items.", "at": {"file": "cart.rb", "lines": [2, 5]}},
        {"id": "total", "title": "total", "code": {"language": "ruby", "text": "def total\n  @total * RATE\nend"}},
        {"id": "done", "kind": "step", "title": "The price is known"}],
        "edges": [{"from": "qty", "to": "add"}, {"from": "rate", "to": "add"}, {"from": "add", "to": "total"}, {"from": "total", "to": "done"}]}})
}

/// `shop` in Ruby, with cart.rb open.
fn cart() -> F {
    let mut f = fixture();
    let root = f.root("shop");
    std::fs::create_dir_all(root.join("lib")).unwrap();
    for (name, text) in [("cart.rb", CART), ("orders.rb", ORDERS), ("lib/tax.rb", "module Tax\n  RATE = 0.24\nend\n")] { std::fs::write(root.join(name), text).unwrap(); }
    f.s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut f.s, scanned);
    open(&mut f.s, Command::Open(root.join("cart.rb")), "cart.rb");
    f
}

/// Draws `all`; nothing opens by itself.
fn draw(f: &mut F, all: Vec<serde_json::Value>) { for drawing in all { let (said, refused) = f.shows(drawing); assert!(!refused, "{said}"); } }

/// The same project with `all` drawn and a tab for each, the last one in front.
fn drawn(all: Vec<serde_json::Value>) -> F {
    let (mut f, names) = (cart(), all.iter().map(|d| d["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>());
    draw(&mut f, all);
    for name in names { show(&mut f.s, &name); }
    f
}

fn id(name: &str) -> CanvasId { CanvasId(name.into()) }

fn show(s: &mut Session, name: &str) { s.dispatch(Command::ShowCanvas(id(name))); }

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
fn a_command_means_an_open_canvas() {
    let mut f = cart();
    draw(&mut f, (0..4).map(|n| priced(&format!("c{n}"), PRICED)).collect());
    for n in 0..4 {
        show(&mut f.s, &format!("c{n}"));
        if n != 1 { let tab = f.s.state().active().unwrap().id(); f.s.dispatch(Command::CloseTab(tab)); }
    }
    assert_eq!(f.s.state.canvas_meant(), Some(&id("c1")), "those used after it are closed");
}

#[test]
fn claude_hears_that_its_stops_lead_to_no_code() {
    let mut f = cart();
    let mut bare = priced("price", PRICED);
    for node in bare["canvas"]["nodes"].as_array_mut().unwrap() { node.as_object_mut().unwrap().remove("at"); }
    let (with, without) = (f.shows(priced("price", PRICED)).0, f.shows(bare).0);
    assert!(!with.contains("where their code is"), "{with}");
    assert!(without.contains(" Only 1 of 5 stops say where their code is: give the others `at`, so that the user can go there."), "{without}");
}

#[test]
fn a_canvas_keeps_its_tab_and_what_the_user_did_when_it_is_drawn_again() {
    let mut f = drawn(vec![priced("price", PRICED)]);
    assert_eq!((tabs(&f.s), front(&f.s), on(&f.s)), (vec!["cart.rb".to_owned(), PRICED.into()], PRICED.into(), "add"), "at the stop asked about");
    let tab = f.s.state().active().unwrap().id();
    assert!(f.s.state().canvas_of(tab).is_some() && f.s.state().canvas_active());
    select(&mut f.s, "rate");
    run(&mut f.s, CanvasCommand::Hide);
    back(&mut f.s, "cart.rb");
    assert!(!f.s.state().canvas_active() && on(&f.s) == "add", "the commands reach it where it is");
    draw(&mut f, vec![priced("price", "The price")]);
    assert_eq!((tabs(&f.s), front(&f.s), seen(&f.s).hidden()), (vec!["cart.rb".to_owned(), "The price".into()], "cart.rb".into(), 1));
    f.s.dispatch(Command::CloseTab(tab));
    assert_eq!(tabs(&f.s), ["cart.rb"]);
    show(&mut f.s, "price");
    assert_eq!((tabs(&f.s).len(), front(&f.s), seen(&f.s).hidden()), (2, "The price".into(), 1));
    show(&mut f.s, "no such canvas");
    assert_eq!(tabs(&f.s).len(), 2);
}

#[test]
fn canvases_go_with_ai_features_and_with_their_project() {
    let mut f = drawn(vec![priced("price", PRICED), way("add", "How add works", 2)]);
    assert_eq!(tabs(&f.s).len(), 3);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!(tabs(&f.s), ["cart.rb"]);
    assert!(f.s.state().canvas().is_none());
    let mut f = drawn(vec![priced("price", PRICED)]);
    let other = f.root("other");
    f.s.dispatch(Command::OpenRoot(other));
    settle(&mut f.s, |s| s.state().project.as_ref().is_some_and(|p| p.root().ends_with("other")));
    assert!(!tabs(&f.s).contains(&PRICED.to_owned()) && f.s.disabled(CommandId::GoToCanvas).is_some(), "{:?}", tabs(&f.s));
}

/// The code beside a canvas stays when another one opens.
#[test]
fn a_new_canvas_opens_in_the_pane_that_shows_one() {
    let mut f = drawn(vec![way("add", "How add works", 1)]);
    f.s.dispatch(Command::Split(Split::Columns));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().shown(0).is_some_and(|t| t.title() == "cart.rb") && s.state().shown(1).is_some_and(Tab::is_canvas));
    f.s.dispatch(Command::FocusPane(0));
    draw(&mut f, vec![priced("price", PRICED)]);
    show(&mut f.s, "price");
    assert_eq!([0, 1].map(|pane| f.s.state().shown(pane).map(Tab::title)), [Some("cart.rb".into()), Some(PRICED.into())]);
    assert_eq!(f.s.state().focused_pane(), 1);
}

#[test]
fn every_canvas_command_has_a_reason_when_it_is_off() {
    let ids = [CommandId::CanvasFirst, CommandId::CanvasBack, CommandId::CanvasNext, CommandId::CanvasLast, CommandId::CanvasToggleStop, CommandId::CanvasHideStop,
        CommandId::CanvasOnlyLine, CommandId::CanvasShowAll, CommandId::CanvasExpandAll];
    let off = |s: &Session| ids.map(|id| s.disabled(id)).to_vec();
    let (first, end) = (Some("This is the first stop"), Some("This is the last stop"));
    let (stays, one, all, bare) = (Some("The last stop stays"), Some("There is only one line"), Some("Nothing is hidden"), Some("This stop has no code"));
    let mut f = cart();
    assert_eq!(off(&f.s), [Some("Open a canvas first"); 9]);
    assert_eq!([CommandId::GoToCanvas, CommandId::OpenCanvasCode].map(|id| f.s.disabled(id)), [Some("Claude Code has not drawn a canvas yet"), Some("Open a canvas first")]);
    run(&mut f.s, CanvasCommand::Toggle);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("Open a canvas first"), "a key says why too");

    draw(&mut f, vec![priced("price", PRICED)]);
    show(&mut f.s, "price");
    back(&mut f.s, "cart.rb");
    assert_eq!(off(&f.s), [None, None, None, None, None, None, None, all, None]);
    run(&mut f.s, CanvasCommand::Step(Step::First));
    assert_eq!(off(&f.s), [first, first, None, None, None, None, None, None, None], "Show All Stops ends the stepping");
    run(&mut f.s, CanvasCommand::Step(Step::Last));
    assert_eq!((off(&f.s), on(&f.s)), (vec![None, None, end, end, None, None, None, None, None], "done"));
    assert_eq!(f.s.disabled(CommandId::OpenCanvasCode), bare);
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
        ("right", CanvasCommand::Step(Step::Next)), ("space", CanvasCommand::Toggle), (" ", CanvasCommand::Toggle), ("h", CanvasCommand::Hide), ("l", CanvasCommand::OnlyLine), ("a", CanvasCommand::ShowAll), ("e", CanvasCommand::ExpandAll)] {
        assert_eq!(key(&f.s, name), Some(Command::Canvas(command)), "{name}");
    }
    assert_eq!((key(&f.s, "enter"), key(&f.s, "f"), key(&f.s, "x")), (Some(Command::OpenCanvasCode), Some(Command::Walk(WalkCommand::ShowInFiles)), None));
    for held in [Key { name: "h", control: true, ..Default::default() }, Key { name: "a", command: true, ..Default::default() }, Key { name: "left", alt: true, ..Default::default() }, Key { name: "l", shift: true, ..Default::default() }] {
        assert_eq!(f.s.canvas_key(&held), None, "{}", held.name);
    }
    select(&mut f.s, "done");
    run(&mut f.s, CanvasCommand::Hide);
    select(&mut f.s, "add");
    for (id, command) in ids.iter().zip([CanvasCommand::Step(Step::First), CanvasCommand::Step(Step::Back), CanvasCommand::Step(Step::Next), CanvasCommand::Step(Step::Last), CanvasCommand::Toggle, CanvasCommand::Hide, CanvasCommand::OnlyLine, CanvasCommand::ShowAll, CanvasCommand::ExpandAll]) {
        assert_eq!(f.s.action(*id), crate::actions::CatalogAction::Command(Command::Canvas(command)));
        assert!(id.is_ai(), "{id:?}");
    }
}

#[test]
fn go_to_code_opens_the_other_pane_and_the_stop() {
    let mut f = drawn(vec![priced("price", PRICED)]);
    let line = |s: &Session| s.state().selection().map(|c| s.state().current().unwrap().line_of(c.head) + 1);
    show(&mut f.s, "price");
    select(&mut f.s, "qty");
    open(&mut f.s, Command::OpenCanvasCode, "orders.rb");
    assert_eq!((line(&f.s), f.s.state().settings.split), (Some(3), None));
    // Split, the canvas stays beside its code.
    show(&mut f.s, "price");
    f.s.dispatch(Command::Split(Split::Columns));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().shown(0).is_some_and(|t| s.state().view(t.id()).is_some()));
    assert_eq!((front(&f.s), f.s.state().focused_pane()), (PRICED.into(), 1));
    select(&mut f.s, "rate");
    open(&mut f.s, Command::OpenCanvasCode, "tax.rb");
    assert_eq!((line(&f.s), f.s.state().focused_pane(), f.s.state().shown(1).map(Tab::title)), (Some(2), 0, Some(PRICED.into())));
    select(&mut f.s, "done");
    f.s.dispatch(Command::OpenCanvasCode);
    assert_eq!((front(&f.s).as_str(), f.s.state().messages.last().map(String::as_str)), ("tax.rb", Some("This stop has no code")));
}

#[test]
fn the_editor_shows_the_marks_of_the_canvas_used_last() {
    let mut f = drawn(vec![way("add", "How add works", 1), priced("price", PRICED)]);
    back(&mut f.s, "cart.rb");
    let cart = f.s.state().active().unwrap().id();
    let marks = |s: &Session| { let m = s.state().agent_marks(cart); (m.step, m.chips.iter().map(|c| (c.line, c.text.clone())).collect::<Vec<_>>()) };
    let priced = (Some(1), vec![(1, "Cart#add = 6".to_owned())]);
    assert_eq!(marks(&f.s), priced, "the one used last");
    assert!(f.s.state().agent_marks(cart).lit(1));
    show(&mut f.s, "add");
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (Some(1), vec![]), "the other one has no values");
    show(&mut f.s, "price");
    select(&mut f.s, "qty");
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (None, priced.1.clone()), "its stop is in another file");
    run(&mut f.s, CanvasCommand::Step(Step::Next));
    assert_eq!((on(&f.s), marks(&f.s)), ("rate", (None, vec![])), "while stepping, only the values so far");
    run(&mut f.s, CanvasCommand::ShowAll);
    back(&mut f.s, "cart.rb");
    assert_eq!(marks(&f.s), (None, priced.1));
    for tab in f.s.state().tabs().iter().filter(|t| t.is_canvas()).map(Tab::id).collect::<Vec<_>>() { f.s.dispatch(Command::CloseTab(tab)); }
    assert!(f.s.state().agent_marks(cart).is_empty());
}

#[test]
fn an_edit_a_deletion_and_a_rename_show_on_the_stop() {
    let mut f = drawn(vec![priced("price", PRICED)]);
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
    assert_eq!((here(&f.s, "add"), snippet(&f.s, "add").is_some(), f.s.disabled(CommandId::OpenCanvasCode)), (Here::Changed, true, None));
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
    let (orders, gone) = (f.root("shop").join("orders.rb"), Some("The code of this stop is gone"));
    std::fs::write(&orders, ORDERS.replace("params[:qty]", "params[:count]")).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Changed);
    assert!(snippet(&f.s, "qty").is_some_and(|s| s.1.iter().any(|l| l.contains("params[:count]"))));
    std::fs::rename(&orders, f.root("shop").join("sales.rb")).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Gone);
    assert_eq!(snippet(&f.s, "qty"), None);
    select(&mut f.s, "qty");
    assert_eq!(f.s.disabled(CommandId::OpenCanvasCode), gone);
    let before = front(&f.s);
    f.s.dispatch(Command::OpenCanvasCode);
    assert_eq!((front(&f.s), f.s.state().messages.last().map(String::as_str)), (before, gone));
    std::fs::write(&orders, ORDERS).unwrap();
    settle(&mut f.s, |s| here(s, "qty") == Here::Same);
    assert!(snippet(&f.s, "qty").is_some());

    // Renamed in Lenz with its tab open, and back.
    assert_eq!(here(&f.s, "add"), Here::Same);
    f.s.dispatch(Command::RelocateEntry { kind: crate::relocate::Kind::Rename, from: "cart.rb".into(), input: "basket.rb".into() });
    settle(&mut f.s, |s| here(s, "add") == Here::Gone);
    f.s.dispatch(Command::RelocateEntry { kind: crate::relocate::Kind::Rename, from: "basket.rb".into(), input: "cart.rb".into() });
    settle(&mut f.s, |s| here(s, "add") == Here::Same);
    // Deleted, the editor keeps the text it has in a tab; the stop does not.
    std::fs::remove_file(f.root("shop").join("cart.rb")).unwrap();
    settle(&mut f.s, |s| here(s, "add") == Here::Gone);
    assert_eq!(snippet(&f.s, "add"), None);
    // Nothing happened since: the canvas is as it was.
    let before = seen(&f.s).generation();
    assert!(!f.s.canvas_watch() && !f.s.canvas_watch() && seen(&f.s).generation() == before);
}

#[test]
fn a_canvas_is_checked_again_when_its_tab_opens() {
    let mut f = drawn(vec![priced("price", PRICED)]);
    let tab = f.s.state().tabs().iter().find(|t| t.is_canvas()).map(Tab::id).unwrap();
    f.s.dispatch(Command::CloseTab(tab));
    back(&mut f.s, "cart.rb");
    edit(&mut f.s, "qty.to_i", "qty.to_f");
    std::fs::remove_file(f.root("shop").join("lib/tax.rb")).unwrap();
    show(&mut f.s, "price");
    assert_eq!((here(&f.s, "add"), here(&f.s, "rate"), here(&f.s, "qty")), (Here::Changed, Here::Gone, Here::Same));
}

#[test]
fn colours_of_an_older_canvas_are_dropped() {
    let mut f = drawn(vec![priced("price", PRICED)]);
    show(&mut f.s, "price");
    for stop in ["add", "qty", "total"] { select(&mut f.s, stop); run(&mut f.s, CanvasCommand::Toggle); run(&mut f.s, CanvasCommand::Toggle); }
    // The text is there at once; the colours come from a worker, for a file that is not open, code in the drawing and titles.
    assert!(snippet(&f.s, "qty").is_some() && snippet(&f.s, "total").is_some_and(|s| s == (1, ["def total", "  @total * RATE", "end"].map(str::to_owned).to_vec())));
    settle(&mut f.s, |s| ["qty", "total", "add"].iter().all(|stop| colours(s, stop).iter().any(|l| !l.is_empty())) && !seen(s).title_spans(row(seen(s), "qty")).is_empty());
    assert!(colours(&f.s, "total")[0].iter().any(|(at, c)| (at.clone(), *c) == (0..3, Capture::Keyword)), "{:?}", colours(&f.s, "total"));
    assert!(seen(&f.s).title_spans(row(seen(&f.s), "done")).is_empty(), "words are no code");

    let price = id("price");
    let (before, was) = (colours(&f.s, "qty"), seen(&f.s).generation());
    let odd: std::collections::HashMap<u32, _> = (1..=6).map(|line| (line, vec![(0..1, Capture::Comment)])).collect();
    let stale = Completion::Canvas { of: price.clone(), painted: vec![(Text::File("orders.rb".into()), mark_of("what it was"), odd.clone())] };
    f.s.dispatch(stale);
    assert_eq!((colours(&f.s, "qty"), seen(&f.s).generation()), (before, was), "colours of the file as it was");
    // Those of the file as it is are taken, so the test above dropped them for what they were of.
    f.s.dispatch(Completion::Canvas { of: price.clone(), painted: vec![(Text::File("orders.rb".into()), mark_of(ORDERS), odd.clone())] });
    assert!(colours(&f.s, "qty").iter().all(|l| l.iter().all(|(_, c)| *c == Capture::Comment)) && seen(&f.s).generation() > was);
    // Drawn again, what was asked for the old drawing is not taken either.
    draw(&mut f, vec![priced("price", PRICED)]);
    f.s.dispatch(Completion::Canvas { of: id("another"), painted: vec![(Text::Title(0), mark_of("x"), odd)] });
    settle(&mut f.s, |s| colours(s, "add").iter().any(|l| !l.is_empty()));
}

#[test]
fn go_to_canvas_visits_every_one() {
    let mut f = cart();
    let go = |s: &mut Session, next: bool| { s.dispatch(Command::GoToCanvas { next }); front(s) };
    draw(&mut f, vec![priced("price", PRICED), way("add", "How add works", 1), way("sum", "The sum", 1)]);
    // From the code the one that is new, then the one used last; from there on each once, and round.
    assert_eq!(f.s.disabled(CommandId::GoToCanvas), None);
    assert_eq!(go(&mut f.s, false), "The sum");
    assert_eq!([0; 4].map(|_| go(&mut f.s, true)), [PRICED, "How add works", "The sum", PRICED]);
    back(&mut f.s, "cart.rb");
    assert_eq!(go(&mut f.s, false), PRICED);
    // Closed ones open again on the way, the last one first.
    let all: Vec<TabId> = f.s.state().tabs().iter().filter(|t| t.is_canvas()).map(Tab::id).collect();
    let last = f.s.state().tabs().iter().rfind(|t| t.is_canvas()).unwrap().title();
    for tab in all { f.s.dispatch(Command::CloseTab(tab)); }
    assert_eq!((tabs(&f.s), f.s.disabled(CommandId::GoToCanvas)), (vec!["cart.rb".to_owned()], None));
    assert_eq!(go(&mut f.s, false), last);
    let round: std::collections::BTreeSet<String> = [0; 3].map(|_| go(&mut f.s, true)).into();
    assert_eq!(round.len(), 3, "{round:?}");
}
