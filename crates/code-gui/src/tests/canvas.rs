//! Canvases through real keys, clicks and the wheel: a trace's and the ones an Agent draws in the chat. The way through one with
//! the arrows, the header and presses; one that lands while the user types; two beside each other; the ends of the scroll; a
//! dialog over it; narrow and tiny windows in both theme kinds. A scripted Agent answers; no file changes.
use super::*;
use super::chat::{chat_fixture_with, chat_project, control, draft, open_chat};
use super::lineage::{lineage_fixture, opened};
use crate::canvas::CanvasLayout;
use code_core::agent::canvas::chart::{Face, Plate, StopBox};
use code_core::agent::canvas::{CanvasId, Owner};
use code_core::agent::canvas::page::Hit;
use code_core::session::lineage_demo::LOCAL;
use code_core::session::{CanvasCommand, ChatCommand, ScriptedAgent};

pub(super) fn canvases(v: &mut VisualTestContext, f: &Fixture) -> Vec<CanvasLayout> {
    draw(v);
    f.view.update(v, |r, cx| r.canvas_layouts(cx))
}

/// The one canvas on screen.
pub(super) fn canvas(v: &mut VisualTestContext, f: &Fixture) -> CanvasLayout {
    let mut all = canvases(v, f);
    assert_eq!(all.len(), 1, "one pane shows a canvas");
    all.remove(0)
}

pub(super) fn press(v: &mut VisualTestContext, f: &Fixture, id: CommandId) {
    let at = canvas(v, f).button(id).unwrap_or_else(|| panic!("no {id:?} button")).center();
    v.simulate_click(at, Modifiers::default());
}

/// The middle of a stop's mark.
pub(super) fn mark(l: &CanvasLayout, row: usize) -> gpui::Point<Pixels> { l.place(l.chart.stops.iter().find(|s| s.row == row).unwrap().mark.area).center() }

fn texts(stop: &StopBox, face: Face) -> String { stop.pieces.iter().filter(|p| p.face == face).map(|p| p.text.as_str()).collect::<Vec<_>>().join("|") }

/// Where the user is, which stops are open and how many are hidden.
fn state(v: &VisualTestContext, f: &Fixture) -> (usize, Vec<usize>, usize) {
    f.view.read_with(v, |r, _| { let c = r.session().state().canvas().unwrap(); (c.at(), (0..c.rows()).filter(|row| c.is_open(*row)).collect(), c.hidden()) })
}

/// A drawing as `draw_canvas` takes it: a way of `notes` steps from Cart#add, and from its last one back to the second.
fn drawing(id: &str, title: &str, notes: usize) -> serde_json::Value {
    let mut nodes = vec![serde_json::json!({"id": "s0", "title": "Cart#add", "at": {"file": "cart.rb", "name": "Cart.add", "lines": [2, 5]}})];
    nodes.extend((1..=notes).map(|n| serde_json::json!({"id": format!("s{n}"), "kind": "step", "title": format!("Step {n}"), "text": format!("What step {n} does, in a few words.")})));
    let mut edges: Vec<_> = (1..=notes).map(|n| serde_json::json!({"from": format!("s{}", n - 1), "to": format!("s{n}")})).collect();
    if notes > 2 { edges.push(serde_json::json!({"from": format!("s{notes}"), "to": "s1", "label": "more items"})); }
    serde_json::json!({"id": id, "canvas": {"shape": "steps", "title": title, "nodes": nodes, "edges": edges}})
}

/// A chat whose Agent makes `draws` for each question, then answers it.
fn drawn_fixture(cx: &mut TestAppContext, draws: Vec<serde_json::Value>) -> (Fixture, std::path::PathBuf, std::sync::Arc<ScriptedAgent>) {
    let agent = std::sync::Arc::new(ScriptedAgent { answers: vec![serde_json::json!({"answer": "Look at the canvas.", "cites": []}).to_string()], draws: std::sync::Mutex::new(draws), ..Default::default() });
    let (f, root) = chat_fixture_with(cx, LOCAL, agent.clone());
    (f, root, agent)
}

fn ask(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture, text: &str) {
    open_chat(v, f);
    v.simulate_input(text);
    v.simulate_keystrokes("enter");
    settle(cx, f, |r| r.session().state().chat().is_some_and(|c| !c.canvases.is_empty() && c.running().is_none()));
}

/// A window with one canvas of `notes` steps in front, with the keys.
fn shown(cx: &mut TestAppContext, notes: usize) -> (Fixture, VisualTestContext, std::path::PathBuf) {
    let (f, root, _) = drawn_fixture(cx, vec![drawing("how-add", "How an item is added", notes)]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(800.0)));
    ask(cx, &mut v, &f, "Draw how add works");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.result_keys()));
    (f, v, root)
}

#[gpui::test]
fn gui_a_trace_from_before_a_restart_opens_from_its_card_and_takes_the_keys(cx: &mut TestAppContext) {
    use code_core::agent::chat::CardKind;
    let (f, _) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(ChatCommand::Open), cx));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    f.view.update(&mut v, |r, _| r.session.chat_flush_for_test());

    let view = cx.new(|cx| ReaderView::new(Session::new((f.make)(true)), None, cx));
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| view.clone())).unwrap();
    let f = Fixture { view, window: window.into(), ..f };
    let root = chat_project(cx, &f, LOCAL, std::sync::Arc::new(ScriptedAgent::default()));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(800.0)));
    open_chat(&mut v, &f);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(ChatCommand::List), cx));
    settle(cx, &f, |r| r.session().state().chats_read_for_test());
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| !r.session().state().chat_listed());
    let card = f.view.read_with(&v, |r, _| r.session().state().card_control_for_test(CardKind::Lineage));
    let at = control(&mut v, &f, card);
    v.simulate_click(at, Modifiers::default());
    let l = canvas(&mut v, &f);
    assert!(l.focused && f.view.read_with(&v, |r, _| r.result_keys()));
    assert_eq!((l.title(), l.said(), l.button(CommandId::RecordValues)), ("Where did count come from?".to_owned(), vec!["Stop 4 of 4".to_owned()], None));
    v.simulate_keystrokes("up");
    assert_eq!(state(&v, &f).0, 2);
    back(cx, &f, "cart.rb");
    super::chat::unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_trace_shows_as_a_canvas_and_steps_with_keys_and_mouse(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    assert!(canvases(&mut v, &f).is_empty(), "nothing shows before a question");
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    let l = canvas(&mut v, &f);
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && r.tab_hits.len() == 2 && r.crumb_hits.is_empty()), "a tab beside cart.rb's takes the keys");
    let pane = f.view.read_with(&v, |r, _| r.panes[0].text);
    assert!(l.bounds.origin == pane.origin && l.bounds.right() == pane.right() && l.bounds.bottom() >= pane.bottom(), "the whole pane: {:?} in {pane:?}", l.bounds);
    assert_eq!((l.title(), l.said(), l.focused), ("Where did count come from?".to_owned(), vec!["Stop 4 of 4".to_owned()], true));
    let told: Vec<_> = l.chart.stops.iter().map(|s| (texts(s, Face::Name), texts(s, Face::Value), texts(s, Face::Small))).collect();
    let stop = |name: &str, value: &str, small: &str| (name.to_owned(), value.to_owned(), small.to_owned());
    assert_eq!(told[..3], [stop("params[:qty]", "\"3\"", "e.g. |from the request · orders.rb:3"), stop("qty", "\"3\"", "e.g. |passed · cart.rb:2"), stop("count", "3", "e.g. |assigned · cart.rb:3")]);
    assert_eq!(l.chart.tracks.iter().map(|t| t.solid).collect::<Vec<_>>(), [true, true, false], "hollow where only the Agent says so");
    assert!(l.chart.stops[3].card.is_some() && l.chart.stops[3].plates.iter().any(|p| p.1 == Plate::Code), "the asked stop is open, with its code");
    assert_eq!(f.view.read_with(&v, |r, _| r.status_position().1), "", "no caret, no line");

    // Keys the canvas has no use for change nothing anywhere.
    v.simulate_keystrokes("x y backspace tab");
    assert_eq!(state(&v, &f), (3, vec![3], 0));
    // Down and Right step on, Up and Left back, Home and End go to the ends.
    for (key, at) in [("up", 2), ("left", 1), ("down", 2), ("right", 3), ("home", 0), ("end", 3), ("down", 3)] {
        v.simulate_keystrokes(key);
        assert_eq!(state(&v, &f).0, at, "{key}");
    }
    // Space closes and opens the stop; h hides it and a shows every stop again; the header says so and has the same.
    v.simulate_keystrokes("space");
    assert_eq!(state(&v, &f), (3, vec![], 0));
    v.simulate_keystrokes("space h");
    assert_eq!((state(&v, &f).2, canvas(&mut v, &f).said()), (1, vec!["Stop 3 of 4".to_owned(), "1 hidden".to_owned()]));
    press(&mut v, &f, CommandId::CanvasShowAll);
    assert_eq!((state(&v, &f).2, canvas(&mut v, &f).said()), (0, vec!["Stop 3 of 4".to_owned()]));
    for (id, at) in [(CommandId::CanvasBack, 1), (CommandId::CanvasNext, 2)] {
        press(&mut v, &f, id);
        assert_eq!(state(&v, &f).0, at, "{id:?}");
    }

    // The pointer over a stop turns to a hand; a press goes there, another one closes it, the next opens it again.
    let l = canvas(&mut v, &f);
    let at = mark(&l, 0);
    v.simulate_mouse_move(at, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::PointingHand));
    for open in [vec![0, 3], vec![3], vec![0, 3]] {
        v.simulate_click(at, Modifiers::default());
        assert_eq!(state(&v, &f), (0, open, 0));
        assert_eq!(mark(&canvas(&mut v, &f), 0), at, "it stays under the pointer");
    }
    // A second press on it at once opens its code, as Enter and Go to Code do; its stop stays open.
    v.simulate_event(MouseDownEvent { position: at, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    v.simulate_event(MouseDownEvent { position: at, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: 2, first_mouse: false });
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    assert_eq!(state(&v, &f), (0, vec![0, 3], 0));
    press(&mut v, &f, CommandId::OpenResultCode);
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);
    v.simulate_keystrokes("enter");
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);

    // Escape keeps the tab, as any other; closing it closes the trace.
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.result_keys()));
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| r.session().state().lineage().is_none() && !r.result_keys()));
    super::lineage::unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_canvas_lands_while_the_user_types_in_the_chat(cx: &mut TestAppContext) {
    let (f, root, agent) = drawn_fixture(cx, vec![drawing("how-add", "How an item is added", 3)]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1300.0), px(700.0)));
    let land = |cx: &mut TestAppContext, f: &Fixture, names: usize| settle(cx, f, move |r| r.session().state().chat().is_some_and(|c| c.canvases.len() == names));
    open_chat(&mut v, &f);
    agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    v.simulate_input("Draw how add works");
    v.simulate_keystrokes("enter");
    v.simulate_input("ab");
    land(cx, &f, 1);
    let l = canvas(&mut v, &f);
    assert_eq!((l.title(), l.focused), ("How an item is added".to_owned(), false), "it comes to the front, without the keys");
    v.simulate_input("cd h");
    assert_eq!((draft(&mut v, &f), state(&v, &f)), ("abcd h".to_owned(), (0, vec![0], 0)), "every letter is the composer's");
    // Its way back leads to the stop it names.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Canvas(CanvasCommand::Select(3)), cx));
    let l = canvas(&mut v, &f);
    let back = l.chart.stops[3].back[0];
    assert_eq!(back.1, 1);
    v.simulate_click(l.place(back.0).center(), Modifiers::default());
    assert_eq!(state(&v, &f).0, 1);
    agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    settle(cx, &f, |r| r.session().state().chat().is_some_and(|c| c.running().is_none()));

    // With the keys in the editor the file stays in front and the letters are its own.
    back_to_code(cx, &mut v, &f);
    f.view.update(&mut v, |r, _| r.enable_draft_input_for_test());
    agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    *agent.draws.lock().unwrap() = vec![drawing("other", "Another one", 2)];
    f.view.update(&mut v, |r, cx| { r.dispatch(Command::Chat(ChatCommand::Edit(lenz_content::field_edit::Command::SelectAll)), cx); r.dispatch(Command::Chat(ChatCommand::Edit(lenz_content::field_edit::Command::Insert("And another".into()))), cx); r.dispatch(Command::Chat(ChatCommand::Send), cx); });
    land(cx, &f, 2);
    draw(&mut v);
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| !r.chat_focus && !r.result_keys() && r.session().state().tabs().iter().any(|t| t.title() == "Another one")), "its tab waits behind the file");
    v.simulate_input("z");
    let text = f.view.read_with(&v, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    assert!(text.contains('z'), "{text}");
    v.simulate_keystrokes("ctrl-z");
    agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    settle(cx, &f, |r| r.session().state().chat().is_some_and(|c| c.running().is_none()));
    unchanged(cx, &f, &root);
}

/// No file changed, on disk or open.
fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    back(cx, f, "cart.rb");
    super::chat::unchanged(cx, f, root);
}

/// Shows cart.rb with the keys.
fn back_to_code(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture) {
    back(cx, f, "cart.rb");
    f.view.update(v, |r, cx| r.leave_panels(cx));
    draw(v);
}

#[gpui::test]
fn gui_two_panes_show_two_canvases(cx: &mut TestAppContext) {
    let (f, root, _) = drawn_fixture(cx, vec![drawing("how-add", "How an item is added", 12), drawing("how-pay", "How it is paid", 4)]);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1700.0), px(600.0)));
    ask(cx, &mut v, &f, "Draw both");
    let chat = f.view.read_with(&v, |r, _| r.session().state().chat().unwrap().id);
    let show = |v: &mut VisualTestContext, name: &str| f.view.update(v, |r, cx| r.dispatch(Command::ShowCanvas(CanvasId { owner: Owner::Chat(chat), name: name.into() }), cx));
    show(&mut v, "how-add");
    f.view.update(&mut v, |r, cx| { r.leave_panels(cx); r.dispatch(Command::Split(Split::Columns), cx); r.dispatch(Command::FocusPane(0), cx); });
    show(&mut v, "how-pay");
    let both = canvases(&mut v, &f);
    let titles = |all: &[CanvasLayout]| all.iter().map(|l| (l.pane, l.title(), l.focused)).collect::<Vec<_>>();
    assert_eq!(titles(&both), [(0, "How it is paid".to_owned(), true), (1, "How an item is added".to_owned(), false)]);
    assert!(both[0].bounds.right() <= both[1].bounds.left());
    // The wheel scrolls the one under it, which keeps its place while the other is worked with.
    let over = both[1].body.center();
    v.simulate_event(gpui::ScrollEvent { position: over, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-90.0))), ..Default::default() });
    assert_eq!(canvases(&mut v, &f).iter().map(|l| l.placed.scroll).collect::<Vec<_>>(), [0.0, 90.0]);
    v.simulate_keystrokes("down");
    assert_eq!(canvases(&mut v, &f).iter().map(|l| l.said()[0].clone()).collect::<Vec<_>>(), ["Stop 2 of 5", "Stop 1 of 13"]);
    // A press in the other one gives it the keys and does what it says there.
    let there = canvases(&mut v, &f).remove(1);
    let next = there.button(CommandId::CanvasNext).unwrap().center();
    v.simulate_click(next, Modifiers::default());
    let both = canvases(&mut v, &f);
    assert_eq!(titles(&both).iter().map(|t| t.2).collect::<Vec<_>>(), [false, true]);
    assert_eq!(both.iter().map(|l| l.said()[0].clone()).collect::<Vec<_>>(), ["Stop 2 of 5", "Stop 2 of 13"]);
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_the_wheel_stops_at_the_ends_of_a_canvas_after_a_resize(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, 20);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(ChatCommand::Close), cx));
    let wheel = |v: &mut VisualTestContext, f: &Fixture, delta: gpui::ScrollDelta| { let at = canvas(v, f).body.center(); for _ in 0..60 { v.simulate_event(gpui::ScrollEvent { position: at, delta, ..Default::default() }); } };
    let lines = |y: f32| gpui::ScrollDelta::Lines(gpui::point(0.0, y));
    for (w, h) in [(1400.0, 800.0), (560.0, 500.0), (900.0, 300.0)] {
        v.simulate_resize(size(px(w), px(h)));
        let l = canvas(&mut v, &f);
        assert!(l.placed.most > 0.0 && l.placed.scroll <= l.placed.most, "{w}x{h}: {} of {}", l.placed.scroll, l.placed.most);
        wheel(&mut v, &f, lines(-3.0));
        let l = canvas(&mut v, &f);
        assert_eq!(l.placed.scroll, l.placed.most, "{w}x{h}");
        let last = l.chart.stops.last().unwrap();
        assert!(l.place(last.mark.area).bottom() < l.body.bottom(), "{w}x{h}: the last stop is in sight");
        // Smaller, and back: the end stays the end.
        v.simulate_resize(size(px(w), px(h + 4000.0)));
        assert_eq!(canvas(&mut v, &f).placed.scroll, 0.0, "{w}: all of it shows");
        v.simulate_resize(size(px(w), px(h)));
        wheel(&mut v, &f, lines(3.0));
        assert_eq!(canvas(&mut v, &f).placed.scroll, 0.0, "{w}x{h}");
    }
    // A touchpad's small steps move it as they come; a page by key keeps the stop the user is on.
    let at = canvas(&mut v, &f).body.center();
    v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-3.0))), ..Default::default() });
    assert_eq!(canvas(&mut v, &f).placed.scroll, 3.0);
    v.simulate_keystrokes("pagedown");
    let l = canvas(&mut v, &f);
    assert!(l.placed.scroll > 100.0 && state(&v, &f).0 == 0, "{}", l.placed.scroll);
    // The stop a key goes to comes into sight, whole where the pane holds it.
    v.simulate_keystrokes("end");
    let l = canvas(&mut v, &f);
    let last = l.chart.stops.last().unwrap();
    assert!(l.place(last.mark.area).top() > l.body.top() && l.place(last.mark.area).bottom() < l.body.bottom());
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_modal_over_a_canvas_keeps_its_keys(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, 8);
    let before = state(&v, &f);
    let l = canvas(&mut v, &f);
    v.simulate_keystrokes("f10");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    v.simulate_keystrokes("down h space end");
    v.simulate_event(gpui::ScrollEvent { position: l.body.center(), delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() });
    assert_eq!((state(&v, &f), canvas(&mut v, &f).placed.scroll, f.view.read_with(&v, |r, _| r.modal.is_some())), (before.clone(), 0.0, true));
    v.simulate_mouse_move(mark(&l, 1), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.agent_hover), None);
    // A press beside the menu ends it and does nothing else.
    v.simulate_click(gpui::point(l.bounds.left() + px(3.0), l.bounds.bottom() - px(3.0)), Modifiers::default());
    assert_eq!((state(&v, &f), f.view.read_with(&v, |r, _| r.modal.is_none())), (before, true));
    v.simulate_keystrokes("h");
    assert_eq!(state(&v, &f).2, 1, "then the keys are the canvas's again");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_canvas_paints_nothing_while_nothing_moves(cx: &mut TestAppContext) {
    let (f, mut v, _) = shown(cx, 8);
    let frames = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = frames.clone();
    v.update(|_, cx| cx.observe(&f.view, move |_, _| count.set(count.get() + 1)).detach());
    let rest = |cx: &mut TestAppContext, f: &Fixture| for _ in 0..20 { cx.executor().advance_clock(std::time::Duration::from_millis(500)); cx.run_until_parked(); f.view.update(cx, |r, cx| r.poll(cx)); };
    rest(cx, &f);
    frames.set(0);
    rest(cx, &f);
    assert_eq!(frames.get(), 0, "ten seconds without a repaint");
    // The pointer moving within one stop repaints nothing either.
    let l = canvas(&mut v, &f);
    v.simulate_mouse_move(mark(&l, 2), None, Modifiers::default());
    frames.set(0);
    v.simulate_mouse_move(mark(&l, 2) + gpui::point(px(2.0), px(1.0)), None, Modifiers::default());
    assert_eq!(frames.get(), 0);
    v.simulate_keystrokes("down");
    assert!(frames.get() > 0);
}

/// What was laid out once is kept until something changes it.
#[gpui::test]
fn gui_a_canvas_is_laid_out_once_and_again_when_it_changes(cx: &mut TestAppContext) {
    let (f, mut v, _) = shown(cx, 20);
    let first = canvas(&mut v, &f).chart;
    let at = canvas(&mut v, &f).body.center();
    v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() });
    assert!(std::rc::Rc::ptr_eq(&first, &canvas(&mut v, &f).chart), "scrolling lays nothing out");
    v.simulate_keystrokes("down");
    let second = canvas(&mut v, &f).chart;
    assert!(!std::rc::Rc::ptr_eq(&first, &second));
    v.simulate_resize(size(px(1000.0), px(800.0)));
    assert!(!std::rc::Rc::ptr_eq(&second, &canvas(&mut v, &f).chart));
    // Nothing is kept of a canvas whose tab is closed.
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| r.canvases.is_empty()));
}

#[gpui::test]
fn gui_a_canvas_fits_narrow_and_tiny_windows_in_both_themes(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, 5);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Chat(ChatCommand::Close), cx));
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (180.0, 140.0), (60.0, 90.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            v.simulate_keystrokes("end up pagedown pageup home space space");
            for l in canvases(&mut v, &f) {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w) && l.body.bottom() <= l.bounds.bottom(), "{w}x{h}: {:?} {:?}", l.bounds, l.body);
                assert!(l.body.size.height >= l.bounds.size.height / 3.0, "{w}x{h}: the stops keep a part of the pane");
                assert!((0.0..=l.placed.most).contains(&l.placed.scroll), "{w}x{h}");
                for b in &l.buttons { assert!(b.0.left() >= l.bounds.left() && b.0.right() <= l.bounds.right() && b.0.bottom() <= l.body.top(), "{w}x{h}: {b:?}"); }
            }
        }
    }
    // Every press stays inside what is there.
    v.simulate_resize(size(px(420.0), px(420.0)));
    let l = canvas(&mut v, &f);
    assert!(matches!(l.hit(mark(&l, 0)), Some((_, Hit::Stop(0)))) && l.hit(gpui::point(l.bounds.right() + px(9.0), l.body.center().y)).is_none());
    unchanged(cx, &f, &root);
}
