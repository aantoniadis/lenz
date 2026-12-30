//! Canvases through real keys, clicks and the wheel: the way through one with the arrows, the header and presses; one that lands
//! while the user types; two beside each other; the ends of the scroll; a dialog over it; narrow and tiny windows in both theme
//! kinds. A stand-in for Claude Code draws them over the real port; no file changes.
use super::*;
use super::companion::{shows, with_claude};
use crate::canvas::CanvasLayout;
use code_core::agent::canvas::chart::{Face, Plate, Sign, StopBox, Sure};
use code_core::agent::canvas::CanvasId;
use code_core::agent::canvas::page::Hit;
use code_core::session::canvas_demo::{checkout, split, total, way, CART, ORDERS};
use code_core::session::{CanvasCommand, StandInClaude};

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

/// cart.rb in front, orders.rb beside it, both indexed: what Lenz confirms of a canvas depends on it.
fn cart(cx: &mut TestAppContext) -> (Fixture, std::path::PathBuf, StandInClaude) {
    let all = with_claude(cx, &[("cart.rb", CART), ("orders.rb", ORDERS)], "cart.rb");
    settle(cx, &all.0, |r| r.session().state().index_coverage().indexed == 2);
    all
}

/// A window with one canvas in front, with the keys.
fn shown(cx: &mut TestAppContext, canvas: serde_json::Value) -> (Fixture, VisualTestContext, std::path::PathBuf) {
    let (f, root, mut claude) = cart(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1400.0), px(800.0)));
    shows(&mut v, &f, &mut claude, &canvas);
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.result_keys()));
    (f, v, root)
}

/// A window with a canvas of `notes` steps.
fn steps(cx: &mut TestAppContext, notes: usize) -> (Fixture, VisualTestContext, std::path::PathBuf) { shown(cx, way("how-add", "How an item is added", notes)) }

/// Until `name` is in front; a step's file takes the place of a tab that is only a preview, so ask for it by its path.
fn opened(cx: &mut TestAppContext, f: &Fixture, name: &'static str) { settle(cx, f, active_is(name)); }

/// No file changed, on disk or open.
fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    let cart = root.join("cart.rb");
    f.view.update(cx, |r, cx| r.dispatch(Command::Open(cart), cx));
    opened(cx, f, "cart.rb");
    assert_eq!([("cart.rb", CART), ("orders.rb", ORDERS)].map(|(name, text)| std::fs::read_to_string(root.join(name)).unwrap() == text), [true; 2]);
    let text = f.view.read_with(cx, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    assert_eq!(text, CART, "the open document is unedited");
}

#[gpui::test]
fn gui_a_canvas_steps_with_keys_and_mouse(cx: &mut TestAppContext) {
    let (f, root, mut claude) = cart(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    assert!(canvases(&mut v, &f).is_empty(), "nothing shows before Claude draws");
    shows(&mut v, &f, &mut claude, &total());
    choose_menu_command(&mut v, &f, CommandId::GoToCanvas);
    let l = canvas(&mut v, &f);
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && r.tab_hits.len() == 2 && r.crumb_hits.is_empty()), "a tab beside cart.rb's takes the keys");
    let pane = f.view.read_with(&v, |r, _| r.panes[0].text);
    assert!(l.bounds.origin == pane.origin && l.bounds.right() == pane.right() && l.bounds.bottom() >= pane.bottom(), "the whole pane: {:?} in {pane:?}", l.bounds);
    assert_eq!((l.title(), l.said(), l.focused), ("How the total comes to be".to_owned(), vec!["Stop 4 of 4".to_owned()], true));
    let told: Vec<_> = l.chart.stops.iter().map(|s| (texts(s, Face::Name), texts(s, Face::Value), texts(s, Face::Small))).collect();
    let stop = |name: &str, value: &str, small: &str| (name.to_owned(), value.to_owned(), small.to_owned());
    assert_eq!(told[..3], [stop("params[:qty]", "\"3\"", "1|e.g. |starts here · orders.rb:3"), stop("qty", "\"3\"", "2|e.g. |passed · cart.rb:2"), stop("count", "3", "3|e.g. |assigned · cart.rb:3")]);
    assert_eq!(l.chart.tracks.iter().map(|t| t.sure).collect::<Vec<_>>(), [Sure::Said, Sure::Confirmed, Sure::Runs], "solid where the project says it: `params[:qty]` is no name that line 4 passes on; \
thin within one function");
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

    // Expand All opens every stop and Collapse All closes them, as E does; the stop the user is on stays in its place.
    v.simulate_resize(size(px(1100.0), px(500.0)));
    let place = |v: &mut VisualTestContext| mark(&canvas(v, &f), 2);
    let before = place(&mut v);
    press(&mut v, &f, CommandId::CanvasExpandAll);
    assert_eq!((state(&v, &f), place(&mut v)), ((2, vec![0, 1, 2, 3], 0), before));
    let l = canvas(&mut v, &f);
    assert!(l.chart.stops.iter().all(|s| s.plates.iter().any(|p| p.1 == Plate::Code)), "each with its code");
    press(&mut v, &f, CommandId::CanvasExpandAll);
    assert_eq!(state(&v, &f), (2, vec![], 0));
    v.simulate_keystrokes("e e space end");
    assert_eq!(state(&v, &f), (3, vec![2, 3], 0));
    v.simulate_keystrokes("space space up space");
    v.simulate_resize(size(px(1100.0), px(900.0)));

    // Show in Files, or F, goes back to the code with the Walkthrough over it, at the same step.
    for back in ["press", "f"] {
        if back == "f" { v.simulate_keystrokes("f"); } else { press(&mut v, &f, CommandId::ShowInFiles); }
        opened(cx, &f, "cart.rb");
        assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| r.session().state().walk_head(0).is_some_and(|h| h.counted == "Step 3 of 4")), "{back}");
        choose_menu_command(&mut v, &f, CommandId::ShowAsCanvas);
        assert_eq!(state(&v, &f).0, 2);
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
    press(&mut v, &f, CommandId::OpenCanvasCode);
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);
    v.simulate_keystrokes("enter");
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);

    // Escape keeps the tab, as any other; Close closes it.
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.result_keys()));
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| !r.result_keys() && r.session().state().tabs().iter().all(|t| !t.is_canvas())));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_canvas_lands_while_the_user_types_in_the_editor(cx: &mut TestAppContext) {
    let (f, root, mut claude) = cart(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1300.0), px(700.0)));
    f.view.update(&mut v, |r, _| r.enable_draft_input_for_test());
    draw(&mut v);
    let text = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    v.simulate_input("a");
    shows(&mut v, &f, &mut claude, &way("how-add", "How an item is added", 3));
    v.simulate_input("h");
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| !r.result_keys()), "the file stays in front");
    assert_eq!(text(&v), format!("ah{CART}"), "every letter is the editor's");
    // Letters typed more than half a second apart, as on a busy computer, are two steps to undo.
    v.simulate_keystrokes("ctrl-z ctrl-z");
    settle(&mut v, &f, |r| r.session().state().tabs().iter().all(|t| !r.session().state().tab_dirty(t.id())));

    // Asked for, it comes to the front with the keys; its way back leads to the stop it names.
    f.view.update(&mut v, |r, cx| { r.show_result(cx); r.dispatch(Command::Canvas(CanvasCommand::Select(3)), cx); });
    let l = canvas(&mut v, &f);
    assert_eq!((l.title(), l.focused), ("How an item is added".to_owned(), true));
    let back = l.chart.stops[3].back[0];
    assert_eq!(back.1, 1);
    v.simulate_click(l.place(back.0).center(), Modifiers::default());
    assert_eq!(state(&v, &f).0, 1);
    // Drawn again while the user is on it, it changes in its place and they stay where they are.
    shows(&mut v, &f, &mut claude, &way("how-add", "How an item is added now", 4));
    let l = canvas(&mut v, &f);
    assert_eq!((l.title(), l.focused, state(&v, &f).0), ("How an item is added now".to_owned(), true, 1));
    unchanged(cx, &f, &root);
}

/// Save As writes the canvas, its file opens as a canvas again, and that one goes to its text and back.
#[gpui::test]
fn gui_a_canvas_is_saved_and_opened_from_its_file(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, total());
    let name = "how-the-total-comes-to-be.canvas.json";
    assert!(canvas(&mut v, &f).button(CommandId::ShowInSource).is_none(), "it has no file yet");
    for (over, keys) in [("the button", ""), ("the key", "ctrl-s")] {
        if keys.is_empty() { press(&mut v, &f, CommandId::SaveAs); } else { v.simulate_keystrokes(keys); }
        draw(&mut v);
        f.view.read_with(&v, |r, _| assert!(matches!(&r.modal, Some(Modal::SaveAs { input, .. }) if *input == root.join(name).display().to_string()), "{over}"));
        v.simulate_keystrokes("escape");
    }
    // The canvas's own keys are letters in the field.
    let before = state(&v, &f);
    press(&mut v, &f, CommandId::SaveAs);
    v.simulate_keystrokes("end e f h l a space");
    f.view.read_with(&v, |r, _| assert!(matches!(&r.modal, Some(Modal::SaveAs { input, .. }) if *input == format!("{}efhla ", root.join(name).display()))));
    v.simulate_keystrokes("escape");
    assert_eq!((state(&v, &f), canvases(&mut v, &f).len()), (before, 1));
    press(&mut v, &f, CommandId::SaveAs);
    v.simulate_keystrokes("enter");
    let said = format!("Saved the canvas as {name}");
    settle(cx, &f, |r| r.session().state().notices().contains(&said));

    // A second time it asks; Escape leaves the file.
    let saved = std::fs::read(root.join(name)).unwrap();
    press(&mut v, &f, CommandId::SaveAs);
    v.simulate_keystrokes("enter");
    draw(&mut v);
    f.view.read_with(&v, |r, _| assert!(matches!(r.modal, Some(Modal::StatusDetails { kind: Details::Replace, .. }))));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().save_as_prompt().is_none()));

    let path = root.join(name);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Open(path), cx));
    settle(cx, &f, |r| r.session().state().canvas_in(0).is_some_and(|c| c.file));
    press(&mut v, &f, CommandId::ShowInSource);
    opened(cx, &f, name);
    assert!(canvases(&mut v, &f).is_empty() && f.view.read_with(&v, |r, _| r.session().context_menu().contains(&MenuEntry::Command(CommandId::ShowAsCanvas))));
    choose_menu_command(&mut v, &f, CommandId::ShowAsCanvas);
    settle(cx, &f, |r| r.session().state().canvas_in(0).is_some_and(|c| c.file));
    assert_eq!(std::fs::read(root.join(name)).unwrap(), saved);
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_two_panes_show_two_canvases(cx: &mut TestAppContext) {
    let (f, root, mut claude) = cart(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1700.0), px(600.0)));
    for canvas in [way("how-add", "How an item is added", 12), way("how-pay", "How it is paid", 4)] { shows(&mut v, &f, &mut claude, &canvas); }
    let show = |v: &mut VisualTestContext, name: &str| f.view.update(v, |r, cx| r.dispatch(Command::ShowCanvas(CanvasId(name.into())), cx));
    // Both have a tab: one that is new opens where a canvas shows.
    for name in ["how-pay", "how-add"] { show(&mut v, name); }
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
    let (f, mut v, root) = steps(cx, 20);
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
    assert!(l.placed.scroll > f32::from(l.body.size.height) / 2.0 && state(&v, &f).0 == 0, "{}", l.placed.scroll);
    // The stop a key goes to comes into sight, whole where the pane holds it.
    v.simulate_keystrokes("end");
    let l = canvas(&mut v, &f);
    let last = l.chart.stops.last().unwrap();
    assert!(l.place(last.mark.area).top() > l.body.top() && l.place(last.mark.area).bottom() < l.body.bottom());
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_modal_over_a_canvas_keeps_its_keys(cx: &mut TestAppContext) {
    let (f, mut v, root) = steps(cx, 8);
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
    let (f, mut v, _) = steps(cx, 8);
    let frames = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = frames.clone();
    v.update(|_, cx| cx.observe(&f.view, move |_, _| count.set(count.get() + 1)).detach());
    let rest = |cx: &mut TestAppContext, f: &Fixture| for _ in 0..20 { cx.executor().advance_clock(std::time::Duration::from_millis(500)); cx.run_until_parked(); f.view.update(cx, |r, cx| r.poll(cx)); };
    // The clock is simulated: on a busy machine a worker's last result may still come in meanwhile, and is painted once.
    assert!((0..5).any(|_| { frames.set(0); rest(cx, &f); frames.get() == 0 }), "never ten seconds without a repaint");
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
    let (f, mut v, _) = steps(cx, 20);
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
    let (f, mut v, root) = steps(cx, 5);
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

#[gpui::test]
fn gui_the_key_stays_at_the_foot_of_the_pane(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, total());
    v.simulate_resize(size(px(1100.0), px(680.0)));
    v.simulate_keystrokes("e end");
    let l = canvas(&mut v, &f);
    assert!(l.placed.most > 0.0 && l.chart.key.iter().any(|k| k.sign == Sign::Here) && l.chart.key.iter().any(|k| k.sign == Sign::Track(Sure::Confirmed)), "{:?}", l.chart.key);
    assert_eq!((l.body.bottom(), l.placed.key), (l.bounds.bottom() - px(l.chart.key_high), l.placed.high), "the stops end where it starts");
    for wheel in [2000.0, -2000.0] {
        v.simulate_event(ScrollEvent { position: l.body.center(), delta: ScrollDelta::Pixels(point(px(0.0), px(wheel))), ..Default::default() });
        assert_eq!(canvas(&mut v, &f).placed.key, l.placed.key, "it does not scroll");
    }
    // A press on it goes nowhere, though a stop would lie there.
    let before = state(&v, &f);
    for k in &l.chart.key { v.simulate_click(point(l.bounds.left() + px(k.at.x + 4.0), l.body.bottom() + px(k.text.area.y + 4.0)), Modifiers::default()); }
    assert_eq!(state(&v, &f), before);
    // A low pane gives all its room to the stops; the key comes after the last one.
    v.simulate_resize(size(px(1100.0), px(330.0)));
    let position = canvas(&mut v, &f).body.center();
    v.simulate_event(ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.0), px(-9000.0))), ..Default::default() });
    let l = canvas(&mut v, &f);
    assert!(l.body.bottom() == l.bounds.bottom() && l.placed.key >= 0.0 && l.placed.key + l.chart.key_high <= l.placed.high, "{:?}", l.placed);
    unchanged(&mut v, &f, &root);
}

#[gpui::test]
fn gui_the_switch_shows_the_code_as_it_will_be(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, split());
    v.simulate_resize(size(px(1100.0), px(900.0)));
    let names = |l: &CanvasLayout| l.states.iter().map(|s| (s.1.clone(), s.2)).collect::<Vec<_>>();
    let is = |on: usize| ["Now", "After"].iter().enumerate().map(|(n, name)| ((*name).to_owned(), n == on)).collect::<Vec<_>>();
    let tags = |l: &CanvasLayout| l.chart.stops.iter().map(|s| texts(s, Face::Tag)).collect::<Vec<_>>();
    let press = |v: &mut VisualTestContext, n: usize| { let at = canvas(v, &f).states[n].0.center(); v.simulate_click(at, Modifiers::default()); };
    let l = canvas(&mut v, &f);
    assert_eq!((names(&l), tags(&l)), (is(0), vec!["".into(), "".into(), "Goes away".into()]));
    assert!(l.states[0].0.right() == l.states[1].0.left() && l.states.iter().all(|s| l.buttons.iter().all(|b| !b.0.intersects(&s.0))), "one control, apart from the others");
    // By a press and by S, there and back; a press on the one that shows does nothing.
    v.simulate_keystrokes("down");
    press(&mut v, 1);
    let l = canvas(&mut v, &f);
    assert_eq!((names(&l), tags(&l), state(&v, &f).0), (is(1), vec!["".into(), "Changes".into(), "New".into()], 1));
    assert_eq!(l.chart.tracks.last().map(|t| t.sure), Some(Sure::Planned));
    let open: Vec<_> = l.chart.stops[1].pieces.iter().filter(|p| p.text == "Not written yet").collect();
    assert!(open.len() == 1 && l.chart.stops[1].plates.iter().filter(|p| p.1 == Plate::Code).count() == 2, "its code and the new one");
    let chart = l.chart.clone();
    press(&mut v, 1);
    assert!(std::rc::Rc::ptr_eq(&chart, &canvas(&mut v, &f).chart));
    v.simulate_keystrokes("s");
    assert_eq!(names(&canvas(&mut v, &f)), is(0));
    v.simulate_keystrokes("s s s");
    assert_eq!(names(&canvas(&mut v, &f)), is(1));
    choose_menu_command(&mut v, &f, CommandId::CanvasSwitchState);
    assert_eq!(names(&canvas(&mut v, &f)), is(0));
    // In narrow and tiny windows it is the last of the header to go, in both themes.
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(900.0, 600.0), (420.0, 420.0), (200.0, 420.0), (120.0, 300.0), (60.0, 90.0), (1.0, 1.0)] {
            v.simulate_resize(size(px(w), px(h)));
            v.simulate_keystrokes("s");
            for l in canvases(&mut v, &f) {
                for s in &l.states { assert!(s.0.left() >= l.bounds.left() && s.0.right() <= l.bounds.right() + px(0.1) && s.0.bottom() <= l.body.top(), "{w}x{h}: {:?} in {:?}", s.0, l.bounds); }
                assert!(l.states.len() == 2 || w < 200.0, "{w}x{h}");
            }
        }
    }
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_switch_moves_the_stops_and_ends_as_a_still_canvas(cx: &mut TestAppContext) {
    // The frame that was asked for, if any: whether it asks for another, and how far the canvas is on its way.
    let next = |v: &mut VisualTestContext| v.update(|window, cx| window.simulate_next_frame(cx)) > 0;
    let frame = |v: &mut VisualTestContext, f: &Fixture| { next(v); let l = canvas(v, f); (next(v), l.moving.map(|m| m.done())) };
    let after = |cx: &mut TestAppContext, ms: u64| cx.executor().advance_clock(std::time::Duration::from_millis(ms));
    for (drawing, moves) in [(split(), false), (checkout(), true)] {
        let (f, mut v, root) = shown(cx, drawing);
        v.simulate_resize(size(px(900.0), px(700.0)));
        frame(&mut v, &f);
        assert_eq!(frame(&mut v, &f), (false, None), "still before");
        v.simulate_keystrokes("down s");
        let (asks, done) = frame(&mut v, &f);
        assert!(asks && done == Some(0.0), "{done:?}");
        after(cx, 60);
        let first = canvas(&mut v, &f);
        let (asks, done) = frame(&mut v, &f);
        assert!(asks && done.is_some_and(|d| (0.3..0.4).contains(&d)), "{done:?}");
        after(cx, 60);
        // A stop in both comes nearer to its place, one that is new is in it from the start.
        let second = canvas(&mut v, &f);
        let far = |l: &CanvasLayout| (0..l.chart.stops.len() + l.chart.cards.len()).map(|n| l.moving.as_ref().unwrap().from(n)).collect::<Vec<_>>();
        let (a, b) = (far(&first), far(&second));
        assert!(a.iter().any(Option::is_some) && a.iter().any(Option::is_none) && a.len() == b.len());
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.is_some(), b.is_some());
            if let (Some(a), Some(b)) = (a, b) { assert!(b.0.abs() <= a.0.abs() && b.1.abs() <= a.1.abs() && (b.0 != a.0 || a.0 == 0.0) && (b.1 != a.1 || a.1 == 0.0), "{a:?} {b:?}"); }
        }
        // In the split, what is in both stays: only the stop under the open one changes, and it is not in both.
        assert_eq!(a.iter().flatten().any(|a| *a != (0.0, 0.0)), moves, "something moves: {a:?}");
        // The end is the still canvas, and no frame comes after it.
        after(cx, 61);
        assert_eq!(frame(&mut v, &f), (false, None));
        assert_eq!(frame(&mut v, &f), (false, None));

        // Another input ends it at once: a key, the wheel, a press, which goes where the stop will be.
        for end in 0..3 {
            v.simulate_keystrokes("s");
            assert!(frame(&mut v, &f).0);
            let l = canvas(&mut v, &f);
            match end {
                0 => v.simulate_keystrokes("down"),
                1 => v.simulate_event(gpui::ScrollEvent { position: l.body.center(), delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-5.0))), ..Default::default() }),
                _ => { let at = l.place(l.chart.stops[0].mark.area).center(); v.simulate_click(at - gpui::point(px(l.chart.stops[0].side.map_or(0.0, |_| l.placed.across)), px(0.0)), Modifiers::default()); assert_eq!(state(&v, &f).0, l.chart.stops[0].row); }
            }
            assert_eq!(frame(&mut v, &f), (false, None), "{end}");
        }
        // A new switch starts from where the last one led to.
        v.simulate_keystrokes("s");
        frame(&mut v, &f);
        after(cx, 100);
        v.simulate_keystrokes("s");
        assert_eq!(frame(&mut v, &f), (true, Some(0.0)));

        // Off, the switch is one frame. The setting is in View, Editor Appearance.
        after(cx, 200);
        assert_eq!(frame(&mut v, &f), (false, None));
        let menu = f.view.read_with(&v, |r, _| r.app_menu_button().center());
        v.simulate_click(menu, Modifiers::default());
        for (label, open) in [("View ›", "enter"), ("Editor Appearance ›", "right")] {
            let at = f.view.read_with(&v, |r, _| r.modal_rows().iter().position(|(l, _)| l == label)).unwrap_or_else(|| panic!("no {label}"));
            v.simulate_keystrokes("home");
            v.press_times("down", at);
            v.simulate_keystrokes(open);
        }
        let rows = f.view.read_with(&v, |r, _| r.modal_rows());
        let at = rows.iter().position(|(l, _)| l.starts_with("Animations")).unwrap_or_else(|| panic!("{rows:?}"));
        assert_eq!(rows[at], ("Animations (on)".to_owned(), None));
        v.simulate_keystrokes("home");
        v.press_times("down", at);
        v.simulate_keystrokes("enter");
        assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && !r.session().state().animations()));
        v.simulate_keystrokes("s");
        assert_eq!(frame(&mut v, &f), (false, None));
        // On again, what the user turned to meanwhile does not move: only a switch does.
        f.view.update_in(&mut v, |r, w, cx| r.run(CommandId::Animations, w, cx));
        assert_eq!(frame(&mut v, &f), (false, None));
        v.simulate_keystrokes("home end space");
        v.simulate_resize(size(px(700.0), px(500.0)));
        assert_eq!(frame(&mut v, &f), (false, None));
        unchanged(cx, &f, &root);
    }
}

#[gpui::test]
fn gui_a_map_is_walked_pressed_and_scrolled_to_both_sides(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, checkout());
    let on = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let c = r.session().state().canvas().unwrap(); c.node(c.at()).unwrap().id.clone() });
    let row = |v: &VisualTestContext, id: &str| f.view.read_with(v, |r, _| { let c = r.session().state().canvas().unwrap(); (0..c.rows()).find(|row| c.node(*row).unwrap().id == id).unwrap() });
    // A stop's mark where it shows: the map may be scrolled.
    let spot = |v: &mut VisualTestContext, id: &str| { let row = row(v, id); let l = canvas(v, &f); mark(&l, row) - point(px(l.placed.across), px(0.0)) };
    let l = canvas(&mut v, &f);
    assert_eq!((l.title(), l.said(), l.chart.routes.len(), l.placed.most_across), ("Splitting Orders#create".to_owned(), vec!["Stop 1 of 10".to_owned()], 9, 0.0));
    assert!(l.chart.tracks.is_empty() && l.chart.stops.iter().all(|s| s.side.is_some()) && l.chart.cards.len() == 1);

    // With the arrows from stop to stop; a press on one goes there, and one on a way it names goes on to that.
    v.simulate_keystrokes("right down");
    assert_eq!(on(&v), "check");
    v.simulate_keystrokes("left");
    assert_eq!(on(&v), "create");
    let l = canvas(&mut v, &f);
    assert!(l.chart.cards[0].plates.iter().any(|p| p.1 == Plate::Code), "its code stands under the map");
    press(&mut v, &f, CommandId::OpenCanvasCode);
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    let charge = spot(&mut v, "charge");
    v.simulate_click(charge, Modifiers::default());
    assert_eq!(on(&v), "charge");
    let l = canvas(&mut v, &f);
    let (way, to) = *l.chart.cards[0].back.last().unwrap();
    v.simulate_click(l.place(way).center(), Modifiers::default());
    assert_eq!((on(&v), state(&v, &f).0), ("stripe".to_owned(), to));
    // A press on the one the user is on closes what stands under the map, and another opens it again; nothing on it moves.
    for cards in [0, 1] {
        let stripe = spot(&mut v, "stripe");
        v.simulate_click(stripe, Modifiers::default());
        assert_eq!((canvas(&mut v, &f).chart.cards.len(), spot(&mut v, "stripe")), (cards, stripe));
    }

    // In a narrow pane the wheel goes sideways too, to both ends and not past them; what is said stays in its place.
    v.simulate_resize(size(px(520.0), px(800.0)));
    v.simulate_keystrokes("home");
    let l = canvas(&mut v, &f);
    assert!(l.placed.across == 0.0 && l.placed.most_across > 300.0, "{:?}", l.placed);
    let wheel = |v: &mut VisualTestContext, delta: ScrollDelta| { let position = canvas(v, &f).body.center(); v.simulate_event(ScrollEvent { position, delta, ..Default::default() }); };
    wheel(&mut v, ScrollDelta::Pixels(point(px(-70.0), px(0.0))));
    assert_eq!(canvas(&mut v, &f).placed.across, 70.0);
    for (lines, end) in [(-60.0, l.placed.most_across), (60.0, 0.0)] {
        wheel(&mut v, ScrollDelta::Lines(point(lines, 0.0)));
        assert_eq!(canvas(&mut v, &f).placed.across, end);
    }
    wheel(&mut v, ScrollDelta::Lines(point(-60.0, 0.0)));
    let (orders, at) = (spot(&mut v, "orders"), canvas(&mut v, &f).body);
    assert!(at.contains(&orders), "{orders:?} in {at:?}");
    v.simulate_mouse_move(orders, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::PointingHand));
    v.simulate_click(orders, Modifiers::default());
    assert_eq!(on(&v), "orders");
    // Every stop the keys go to comes into sight.
    for _ in 0..9 {
        v.simulate_keystrokes("up");
        let (id, at) = (on(&v), canvas(&mut v, &f).body);
        assert!(at.contains(&spot(&mut v, &id)), "{id}");
    }

    // The switch shows the plan on the same stop, with what is new told by its ways and its tags.
    v.simulate_resize(size(px(1400.0), px(900.0)));
    v.simulate_keystrokes("home down s");
    let l = canvas(&mut v, &f);
    assert_eq!((on(&v), l.placed.scroll, l.chart.routes.iter().filter(|r| r.sure == Sure::Planned).count()), ("create".to_owned(), 0.0, 9));
    let planned: Vec<_> = l.chart.cards[0].lines.iter().filter(|r| r.sure == Sure::Planned).collect();
    assert!(planned.len() == 2 && planned.iter().all(|r| crate::canvas::holes(r.points[1].0 - r.points[0].0, 7.0).count() > 0), "also in the list: {planned:?}");
    assert!(l.chart.key.iter().any(|k| k.text.text == "Receipt"));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_a_map_fits_any_window_in_both_themes(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, checkout());
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1900.0, 900.0), (840.0, 500.0), (420.0, 420.0), (180.0, 140.0), (60.0, 90.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            v.simulate_keystrokes("end up e pagedown pageup s e home h a space s");
            for delta in [(-9000.0, -9000.0), (9000.0, 9000.0), (-35.0, -20.0)] {
                for l in canvases(&mut v, &f) { v.simulate_event(ScrollEvent { position: l.body.center(), delta: ScrollDelta::Pixels(point(px(delta.0), px(delta.1))), ..Default::default() }); }
                for l in canvases(&mut v, &f) {
                    assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w) && l.body.bottom() <= l.bounds.bottom(), "{w}x{h}: {:?} {:?}", l.bounds, l.body);
                    assert!((0.0..=l.placed.most).contains(&l.placed.scroll) && (0.0..=l.placed.most_across).contains(&l.placed.across), "{w}x{h}: {:?}", l.placed);
                }
            }
        }
    }
    unchanged(cx, &f, &root);
}

#[test]
fn a_planned_track_has_whole_holes_and_the_rest_at_its_ends() {
    for (long, wide) in [(22.0, 8.0), (90.0, 8.0), (3.0, 8.0), (700.0, 5.0)] {
        let all: Vec<_> = crate::canvas::holes(long, wide).collect();
        assert!(all.iter().all(|(from, hole)| *from >= wide * 0.4 && from + hole <= long - wide * 0.4), "{long}: {all:?}");
        assert!(all.windows(2).all(|w| w[0].0 + w[0].1 < w[1].0), "{long}: {all:?}");
        if let (Some(first), Some(last)) = (all.first(), all.last()) { assert!((first.0 - (long - last.0 - last.1)).abs() < 0.01, "{long}: {all:?}"); }
        assert_eq!(all.is_empty(), long < 10.0);
    }
}

/// The switch between the looks: each part's name and whether it shows.
fn looks(l: &CanvasLayout) -> Vec<(&'static str, bool)> { l.looks.iter().map(|s| (s.1, s.2)).collect() }
fn sheet_on(v: &VisualTestContext, f: &Fixture) -> bool { f.view.read_with(v, |r, _| r.session().state().canvas_sheet()) }
fn look(v: &mut VisualTestContext, f: &Fixture, name: &str) {
    let at = canvas(v, f).looks.iter().find(|s| s.1 == name).unwrap_or_else(|| panic!("no {name}")).0.center();
    v.simulate_click(at, Modifiers::default());
}

#[gpui::test]
fn gui_sheet_by_its_switch(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, total());
    v.simulate_resize(size(px(1100.0), px(700.0)));
    let l = canvas(&mut v, &f);
    assert_eq!(looks(&l), [("Lines", true), ("Sheet", false)]);
    assert!(!l.chart.sheet && l.button(CommandId::CanvasExpandAll).is_some());
    assert!(l.looks.iter().all(|s| s.0.bottom() <= l.body.top() && l.buttons.iter().all(|b| !b.0.intersects(&s.0))), "one control, apart from the others");
    look(&mut v, &f, "Lines");
    assert!(!sheet_on(&v, &f), "a press on the one that shows does nothing");
    look(&mut v, &f, "Sheet");
    let l = canvas(&mut v, &f);
    assert!(sheet_on(&v, &f) && l.chart.sheet && l.chart.page.is_some());
    assert_eq!(looks(&l), [("Lines", false), ("Sheet", true)]);
    assert!(l.button(CommandId::CanvasExpandAll).is_none(), "every stop shows whole");
    // A press on another stop goes there; one on the stop the user is on neither closes nor opens it.
    let at = state(&v, &f).0;
    let in_sight = |s: &&StopBox| { let g = l.place(l.chart.ground(s)); g.top() >= l.body.top() && g.top() + px(10.0) < l.body.bottom() };
    let other = l.chart.stops.iter().filter(in_sight).find(|s| s.row != at).expect("another stop in sight");
    let ground = l.place(l.chart.ground(other));
    v.simulate_click(point(ground.left() + px(6.0), ground.top() + px(4.0)), Modifiers::default());
    let went = state(&v, &f);
    assert_eq!(went.0, other.row);
    cx.executor().advance_clock(std::time::Duration::from_secs(2));
    // Where it is now that the page follows it.
    let now = canvas(&mut v, &f);
    let ground = now.place(now.chart.ground(now.chart.stops.iter().find(|s| s.row == other.row).unwrap()));
    v.simulate_click(point(ground.left() + px(6.0), ground.top() + px(4.0)), Modifiers::default());
    assert_eq!(state(&v, &f), went);
    look(&mut v, &f, "Lines");
    let l = canvas(&mut v, &f);
    assert!(!sheet_on(&v, &f) && !l.chart.sheet && l.chart.page.is_none());
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sheet_switches_states_at_once(cx: &mut TestAppContext) {
    let next = |v: &mut VisualTestContext| v.update(|window, cx| window.simulate_next_frame(cx)) > 0;
    let (f, mut v, root) = shown(cx, split());
    v.simulate_resize(size(px(900.0), px(700.0)));
    assert!(f.view.read_with(&v, |r, _| r.session().state().animations()), "with Animations on");
    look(&mut v, &f, "Sheet");
    next(&mut v);
    let at = canvas(&mut v, &f).states[1].0.center();
    v.simulate_click(at, Modifiers::default());
    next(&mut v);
    let l = canvas(&mut v, &f);
    assert!(l.chart.sheet && l.states[1].2 && l.moving.is_none(), "it shows the other state at once");
    assert!(!next(&mut v), "and asks for no frame");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sheet_in_a_narrow_pane(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, total());
    look(&mut v, &f, "Sheet");
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(320.0, 600.0), (120.0, 200.0), (1.0, 1.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            v.simulate_keystrokes("end up pagedown pageup home space");
            for l in canvases(&mut v, &f) {
                assert!(l.chart.sheet && (0.0..=l.placed.most).contains(&l.placed.scroll), "{w}x{h}");
                if w < 300.0 { continue; }
                let wide = f32::from(l.bounds.size.width);
                for s in &l.chart.stops { for a in s.pieces.iter().map(|p| p.area).chain(s.plates.iter().map(|p| p.0)).chain(l.chart.boxes.iter().copied()) { assert!(a.x >= 0.0 && a.x + a.w <= wide + 0.5, "{w}x{h}: {a:?} past {wide}"); } }
            }
        }
    }
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sheet_from_the_menu(cx: &mut TestAppContext) {
    let (f, mut v, root) = shown(cx, total());
    let row = |v: &mut VisualTestContext| {
        v.simulate_keystrokes("f10");
        let rows = f.view.read_with(v, |r, _| r.modal_rows());
        let at = rows.iter().position(|(l, _)| l.starts_with("Show Canvases as Sheet")).unwrap_or_else(|| panic!("{rows:?}"));
        (at, rows[at].0.clone())
    };
    let (at, label) = row(&mut v);
    assert_eq!(label, "Show Canvases as Sheet (off)");
    v.press_times("down", at);
    v.simulate_keystrokes("enter");
    assert!(sheet_on(&v, &f) && canvas(&mut v, &f).chart.sheet);
    assert_eq!(row(&mut v).1, "Show Canvases as Sheet (on)");
    v.simulate_keystrokes("escape");
    unchanged(cx, &f, &root);
}
