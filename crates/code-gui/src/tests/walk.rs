//! The Walkthrough in the files, by real keys, presses and the wheel: its steps over two files, with the keys in the file and in
//! the terminal; its notes beside the code and over it; a press in the code with everything open; every step at each width and
//! font size. A stand-in for Claude Code draws it over the real port; no file changes.
use super::*;
use super::companion::{asked_about, shows, with_claude};
use crate::walk::{Card, WalkLayout, size_for_test};
use code_core::agent::canvas::Step;
use code_core::agent_marks::When;
use code_core::session::{ClaudeStatus, StandInClaude, VimMode, WalkCommand};
use serde_json::{json, Value};
use std::rc::Rc;

const NEXT: WalkCommand = WalkCommand::Step(Step::Next);
const BACK: WalkCommand = WalkCommand::Step(Step::Back);

const CHECKOUT: &str = "\
def checkout(cart):
    if not cart.items:
        return None
    total = price(cart.items)
    paid = charge(cart.card, total)
    save(cart, paid)
    return paid

def save(cart, paid):
    cart.paid = paid
    ORDERS.append(cart)
";
const PRICING: &str = "RATE = 2\n\ndef price(items):\n    return len(items) * RATE\n";
const TITLE: &str = "How checkout works";

/// Steps as `(title, text, file, line)`, each leading to the next.
fn steps(of: &[(String, &str, &str, u32)]) -> Value {
    let nodes: Vec<Value> = of.iter().enumerate().map(|(n, (title, text, file, line))| json!({ "id": format!("s{n}"), "title": title, "text": text, "at": { "file": file, "lines": [line, line] } })).collect();
    let edges: Vec<Value> = (1..of.len()).map(|n| json!({ "from": format!("s{}", n - 1), "to": format!("s{n}") })).collect();
    json!({ "id": "steps", "canvas": { "shape": "steps", "title": TITLE, "nodes": nodes, "edges": edges } })
}

/// Five steps, of which the third is in the other file, and an end.
fn checkout(text: &str) -> Value {
    let mut drawn = steps(&[("An empty cart leaves here", 2), ("The cart is priced", 4), ("Each item costs the rate", 0), ("The card is charged", 5), ("The order is saved", 10)]
        .map(|(title, line)| (title.to_owned(), text, if line == 0 { "pricing.py" } else { "checkout.py" }, if line == 0 { 4 } else { line })));
    let canvas = &mut drawn["canvas"];
    canvas["nodes"].as_array_mut().unwrap().push(json!({ "id": "none", "kind": "note", "title": "Nothing is bought", "at": { "file": "checkout.py", "lines": [3, 3] } }));
    canvas["edges"].as_array_mut().unwrap().push(json!({ "from": "s0", "to": "none" }));
    drawn
}

struct Shop { f: Fixture, root: std::path::PathBuf, claude: StandInClaude }

impl Shop {
    fn unchanged(&self) {
        for (name, text) in [("checkout.py", CHECKOUT), ("pricing.py", PRICING)] { assert_eq!(std::fs::read_to_string(self.root.join(name)).unwrap(), text); }
    }
}

/// `shop` with the canvas Claude drew and `checkout.py` in front.
fn drawn(cx: &mut TestAppContext, canvas: Value) -> (Shop, VisualTestContext) {
    let (f, root, mut claude) = with_claude(cx, &[("checkout.py", CHECKOUT), ("pricing.py", PRICING), ("long.py", &long())], "checkout.py");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    draw(&mut v);
    shows(&mut v, &f, &mut claude, &canvas);
    (Shop { f, root, claude }, v)
}

/// The same, with the canvas in the files.
fn shop(cx: &mut TestAppContext, canvas: Value) -> (Shop, VisualTestContext) {
    let (shop, mut v) = drawn(cx, canvas);
    run(&mut v, &shop.f, CommandId::ShowInFiles);
    settle(&mut v, &shop.f, active_is("checkout.py"));
    (shop, v)
}

/// Sixty functions of four lines, each with a line of 120 letters.
fn long() -> String { (0..60).map(|n| format!("def step_{n:02}(cart):\n    cart.note = \"{}\"\n    return cart\n\n", "word ".repeat(21))).collect() }

fn run(v: &mut VisualTestContext, f: &Fixture, id: CommandId) { v.update(|w, cx| f.view.update(cx, |r, cx| r.run(id, w, cx))); }

fn on(v: &mut VisualTestContext, f: &Fixture) -> Option<Rc<WalkLayout>> { draw(v); f.view.read_with(v, |r, _| r.walk.clone()) }

fn walk(v: &mut VisualTestContext, f: &Fixture) -> Rc<WalkLayout> { on(v, f).expect("a Walkthrough is drawn") }

fn card(l: &WalkLayout) -> &Card { l.card.as_ref().expect("a note is open") }

fn click(v: &mut VisualTestContext, at: gpui::Point<Pixels>) { v.simulate_click(at, Modifiers::default()); }

fn press(v: &mut VisualTestContext, f: &Fixture, does: WalkCommand) {
    let at = walk(v, f).button(does).unwrap_or_else(|| panic!("no button for {does:?}")).at.center();
    click(v, at);
}

fn wheel(v: &mut VisualTestContext, position: gpui::Point<Pixels>, rows: f32) { v.simulate_event(ScrollEvent { position, delta: ScrollDelta::Pixels(point(px(0.0), px(-line_h() * rows))), ..Default::default() }); }

/// The step the user is on as its circle says, the marks of the file, and the line the caret is on, from 1.
fn state(v: &mut VisualTestContext, f: &Fixture) -> (Option<String>, Vec<String>, usize) {
    let l = walk(v, f);
    let now = l.stops.iter().find(|s| s.when == When::Now).map(|s| s.label.clone());
    (now, l.stops.iter().map(|s| s.label.clone()).collect(), caret_line(v, f))
}

fn caret_line(v: &VisualTestContext, f: &Fixture) -> usize {
    f.view.read_with(v, |r, _| { let s = r.session().state(); s.view(s.active().unwrap().id()).unwrap().snapshot().line_of(s.selection().unwrap().head) + 1 })
}

fn counted(v: &VisualTestContext, f: &Fixture) -> String { f.view.read_with(v, |r, _| r.session().state().walk_head(r.session().state().focused_pane()).unwrap().counted) }

/// Letter `col` of the pane's row `row` (both from 0), as the numbers and the rail leave it.
fn letter(v: &VisualTestContext, f: &Fixture, row: usize, col: f32) -> gpui::Point<Pixels> {
    f.view.read_with(v, |r, _| { let text = r.panes[0].text; point(text.left() + px(num_w() + 40.0 * font_size() / 14.0 + 8.0 + col * r.char_w), text.top() + px(line_h() * (row as f32 + 0.5))) })
}

fn head(v: &VisualTestContext, f: &Fixture) -> usize { f.view.read_with(v, |r, _| r.session().state().selection().unwrap().head) }

fn labels(of: &[&str]) -> Vec<String> { of.iter().map(|s| s.to_string()).collect() }

/// Where a pane's parts are: its text, its rows, the columns beside it and the scrollbar.
fn geometry(v: &mut VisualTestContext, f: &Fixture) -> Vec<[f32; 13]> {
    draw(v);
    f.view.read_with(v, |r, _| r.panes.iter().map(|g| {
        let (t, b) = (g.text, g.bar_strip);
        [f32::from(t.left()), f32::from(t.top()), f32::from(t.size.width), f32::from(t.size.height), g.rows as f32, g.ann + g.run + g.hier, g.rail, g.notes, g.head, r.pane_metrics(g.pane).num_w - num_w(), f32::from(b.left()), f32::from(b.top()), f32::from(b.size.width)]
    }).collect())
}

/// The numbers are those of a window without the Walkthrough's code.
#[gpui::test]
fn gui_nothing_moves_without_a_walkthrough(cx: &mut TestAppContext) {
    let f = fixture(cx, None);
    let root = project(f.dir.path(), &["checkout.py", "pricing.py"]);
    let file = root.join("checkout.py");
    cx.update(|cx| f.view.update(cx, |r, cx| { r.dispatch(Command::OpenRoot(root), cx); r.dispatch(Command::OpenRetained(file), cx); }));
    settle(cx, &f, active_is("checkout.py"));
    settle(cx, &f, scanned);
    let mut v = visual(cx, &f);
    let pane = |x: f32, w: f32, h: f32, rows: f32| [x, 98.0, w, h, rows, 0.0, 0.0, 0.0, 0.0, 0.0, x + w, 98.0, 12.0];
    for ((w, h), is) in [((260.0, 400.0), pane(0.0, 248.0, 260.0, 13.0)), ((900.0, 640.0), pane(280.0, 608.0, 500.0, 25.0)), ((1440.0, 900.0), pane(280.0, 1148.0, 760.0, 38.0))] {
        v.simulate_resize(size(px(w), px(h)));
        assert_eq!(geometry(&mut v, &f), [is], "{w}x{h}");
    }
    choose_menu_command(&mut v, &f, CommandId::SplitRight);
    assert_eq!(geometry(&mut v, &f), [pane(280.0, 568.0, 760.0, 38.0), pane(861.0, 567.0, 760.0, 38.0)]);
}

#[gpui::test]
fn gui_next_walks_through_both_files(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    let here = labels(&["1", "2", "4", "5"]);
    assert_eq!(state(&mut v, f), (Some("1".into()), here.clone(), 2));
    let l = walk(&mut v, f);
    assert_eq!((l.title(), counted(&v, f)), (TITLE.to_owned(), "Step 1 of 5".to_owned()));
    assert_eq!([BACK, NEXT, WalkCommand::ShowAsCanvas, WalkCommand::Close].map(|does| l.button(does).unwrap().on), [false, true, true, true]);
    let count = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.tree_lines(0).iter().map(|line| (line.name.clone(), line.steps)).collect::<Vec<_>>());
    assert_eq!(count(&v), [("checkout.py".to_owned(), 4), ("long.py".to_owned(), 0), ("pricing.py".to_owned(), 1)]);

    // With the keys in the file, and by its button.
    v.simulate_keystrokes("alt-shift-n");
    assert_eq!(state(&mut v, f), (Some("2".into()), here.clone(), 4));
    press(&mut v, f, NEXT);
    settle(&mut v, f, active_is("pricing.py"));
    assert_eq!((state(&mut v, f), counted(&v, f)), ((Some("3".into()), labels(&["3"]), 4), "Step 3 of 5".to_owned()));

    // With the keys in the terminal: they stay there, whether a key or the pointer goes on.
    v.simulate_keystrokes("ctrl-alt-t");
    settle(&mut v, f, |r| r.session().state().terminal().active().is_some_and(|t| t.running()));
    let typing = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.session().state().terminal().focused());
    assert!(typing(&v));
    v.simulate_keystrokes("alt-shift-n");
    settle(&mut v, f, active_is("checkout.py"));
    assert_eq!((state(&mut v, f), typing(&v)), ((Some("4".into()), here.clone(), 5), true));
    press(&mut v, f, NEXT);
    assert_eq!((state(&mut v, f), typing(&v)), ((Some("5".into()), here.clone(), 10), true));
    assert!(!walk(&mut v, f).button(NEXT).unwrap().on);
    press(&mut v, f, NEXT);
    press(&mut v, f, BACK);
    assert_eq!((state(&mut v, f), typing(&v)), ((Some("4".into()), here, 5), true));

    press(&mut v, f, WalkCommand::ShowAsCanvas);
    assert!(on(&mut v, f).is_none() && f.view.read_with(&v, |r, _| r.session().state().canvas_active()));
    run(&mut v, f, CommandId::ShowInFiles);
    settle(&mut v, f, active_is("checkout.py"));
    press(&mut v, f, WalkCommand::Close);
    assert!(on(&mut v, f).is_none());
    assert!(count(&v).iter().all(|(_, steps)| *steps == 0));
    shop.unchanged();
}

#[gpui::test]
fn gui_the_buttons_take_the_keys_in_order(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    let focused = |v: &mut VisualTestContext| walk(v, f).focused;
    run(&mut v, f, CommandId::FocusBreadcrumbs);
    assert_eq!(focused(&mut v), None);
    // Previous has nowhere to go yet.
    for does in [NEXT, WalkCommand::ShowAsCanvas, WalkCommand::Close, WalkCommand::Ask, WalkCommand::Ask] { v.simulate_keystrokes("tab"); assert_eq!(focused(&mut v), Some(does)); }
    v.simulate_keystrokes("shift-tab left left enter");
    assert_eq!((focused(&mut v), counted(&v, f)), (Some(NEXT), "Step 2 of 5".into()));
    v.simulate_keystrokes("left space");
    assert_eq!((focused(&mut v), counted(&v, f)), (Some(BACK), "Step 1 of 5".into()));
    // Into the other file and on.
    v.simulate_keystrokes("right enter enter");
    settle(&mut v, f, active_is("pricing.py"));
    assert_eq!(focused(&mut v), Some(NEXT));
    v.simulate_keystrokes("enter");
    settle(&mut v, f, active_is("checkout.py"));
    assert_eq!((focused(&mut v), counted(&v, f)), (Some(NEXT), "Step 4 of 5".into()));
    v.simulate_keystrokes("escape down");
    assert_eq!((focused(&mut v), caret_line(&v, f)), (None, 6));
    // Back over the first one the breadcrumbs have them again; after Close the text does.
    run(&mut v, f, CommandId::FocusBreadcrumbs);
    v.simulate_keystrokes("tab shift-tab");
    assert_eq!((focused(&mut v), f.view.read_with(&v, |r, _| r.crumb_focus.is_some())), (None, true));
    v.simulate_keystrokes("tab tab tab tab enter");
    assert!(on(&mut v, f).is_none());
    v.simulate_keystrokes("down");
    assert_eq!(caret_line(&v, f), 7);
    shop.unchanged();
}

#[gpui::test]
fn gui_a_click_on_a_note_opens_it(cx: &mut TestAppContext) {
    let (mut shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    let l = walk(&mut v, f);
    assert_eq!(l.notes.iter().map(|n| n.title.as_str()).collect::<Vec<_>>(), ["The cart is priced", "The card is charged", "The order is saved"]);
    assert_eq!((card(&l).title(), card(&l).text(), card(&l).over), ("An empty cart leaves here".into(), "What happens here.".into(), false));
    // Beside the code, not over it; each one apart from the next.
    let text = f.view.read_with(&v, |r, _| r.panes[0].text);
    let column: Vec<Bounds<Pixels>> = std::iter::once(card(&l).at).chain(l.notes.iter().map(|n| n.at)).collect();
    assert!(column.iter().all(|b| b.left() >= text.right()) && column.windows(2).all(|w| w[0].bottom() <= w[1].top()), "{column:?} beside {text:?}");

    click(&mut v, l.notes[2].at.center());
    assert_eq!(state(&mut v, f).0.as_deref(), Some("5"));
    assert_eq!(card(&walk(&mut v, f)).title(), "The order is saved");
    // A step's circle.
    let at = walk(&mut v, f).stops[1].at.center();
    click(&mut v, at);
    assert_eq!((state(&mut v, f).0.as_deref(), caret_line(&v, f)), (Some("2"), 4));
    // The column takes no press for the text, and no drag.
    let (before, l) = (head(&v, f), walk(&mut v, f));
    let empty = point(card(&l).at.center().x, text.bottom() - px(8.0));
    v.simulate_event(MouseDownEvent { position: empty, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    let to = letter(&v, f, 7, 0.0);
    v.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    assert_eq!((head(&v, f), f.view.read_with(&v, |r, _| r.session().state().selection().unwrap().range().is_empty())), (before, true));

    // The button after a line leads into the other file.
    let at = walk(&mut v, f).jumps[0].at.center();
    click(&mut v, at);
    settle(&mut v, f, active_is("pricing.py"));
    assert_eq!(state(&mut v, f).0.as_deref(), Some("3"));
    press(&mut v, f, WalkCommand::Ask);
    shop.unchanged();
    assert_eq!(asked_about(&mut shop.claude), Some(("pricing.py".into(), Some(3), Some(3))));
}

#[gpui::test]
fn gui_the_caret_lands_where_it_is_clicked(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    let byte = |line: usize, col: usize| CHECKOUT.split_inclusive('\n').take(line).map(str::len).sum::<usize>() + col;
    draw(&mut v);
    for (line, col) in [(0, 4), (3, 12), (4, 33), (9, 4), (10, 20)] {
        let at = letter(&v, f, line, col as f32 + 0.2);
        click(&mut v, at);
        assert_eq!(head(&v, f), byte(line, col), "line {line}, letter {col}");
        draw(&mut v);
    }
    // Neither the numbers nor the rail are text.
    let text = f.view.read_with(&v, |r, _| r.panes[0].text);
    v.simulate_mouse_move(point(text.left() + px(num_w() + 20.0), text.top() + px(line_h() * 7.5)), None, Modifiers::default());
    assert_ne!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::IBeam));
    let at = letter(&v, f, 7, 3.0);
    v.simulate_mouse_move(at, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::IBeam));
    // A fold mark stays beside the code. Closed, its line has the steps of what it hides.
    settle(&mut v, f, |r| !r.fold_marks_drawn.is_empty() || { let s = r.session().state(); s.view(s.active().unwrap().id()).is_some_and(|v| v.folds().is_some()) });
    draw(&mut v);
    let mark = point(letter(&v, f, 0, 0.0).x - px(8.0 + fold_w() / 2.0), text.top() + px(line_h() / 2.0));
    click(&mut v, mark);
    assert_eq!(state(&mut v, f).1, labels(&["1·2·4", "5"]));
    let at = walk(&mut v, f).stops[0].at.center();
    click(&mut v, at);
    assert_eq!((state(&mut v, f).1, caret_line(&v, f)), (labels(&["1", "2", "4", "5"]), 2));
    shop.unchanged();
}

/// A click on a letter of any row of a wrapped line puts the caret before it.
#[gpui::test]
fn gui_the_caret_lands_on_wrapped_rows(cx: &mut TestAppContext) {
    let (shop, mut v) = drawn(cx, steps(&[("Near the top".into(), "Here.", "long.py", 6), ("Further down".into(), "There.", "long.py", 10)]));
    let f = &shop.f;
    run(&mut v, f, CommandId::ShowInFiles);
    settle(&mut v, f, active_is("long.py"));
    v.simulate_resize(size(px(900.0), px(780.0)));
    run(&mut v, f, CommandId::SoftWrap);
    v.simulate_keystrokes("escape");
    assert!(walk(&mut v, f).card.is_none());
    let rows = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.visible_rows());
    let wrapped: Vec<(usize, usize)> = rows(&v).iter().enumerate().filter(|(_, r)| r.number == 0 && r.text.len() > 12).map(|(i, r)| (i, r.text.len())).collect();
    assert!(wrapped.len() > 4, "{wrapped:?}");
    for (row, len) in wrapped {
        for col in [5, len - 2] {
            let at = letter(&v, f, row, col as f32 + 0.2);
            click(&mut v, at);
            draw(&mut v);
            assert_eq!(rows(&v)[row].caret, Some(col), "row {row}, letter {col}");
        }
    }
    shop.unchanged();
}

/// A short window that wraps its lines: the header, the rail and the notes take room as the first step opens, which stays on
/// the screen all the same.
#[gpui::test]
fn gui_the_first_step_is_on_the_screen(cx: &mut TestAppContext) {
    for (w, h) in [(1440.0, 330.0), (900.0, 330.0), (480.0, 330.0), (480.0, 250.0)] {
        for line in [2, 118, 238] {
            let (shop, mut v) = drawn(cx, steps(&[("Far away".into(), "Here.", "long.py", line)]));
            let f = &shop.f;
            run(&mut v, f, CommandId::SoftWrap);
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            run(&mut v, f, CommandId::ShowInFiles);
            settle(&mut v, f, active_is("long.py"));
            let l = walk(&mut v, f);
            let text = f.view.read_with(&v, |r, _| r.panes[0].text);
            let now = l.stops.iter().find(|s| s.when == When::Now).unwrap_or_else(|| panic!("{w}x{h}, line {line}: no step"));
            assert!(now.at.top() >= text.top() && now.at.bottom() <= text.bottom(), "{w}x{h}, line {line}: {:?} in {text:?}", now.at);
        }
    }
}

#[gpui::test]
fn gui_the_claude_item_opens_what_arrived(cx: &mut TestAppContext) {
    let (shop, mut v) = drawn(cx, checkout("What happens here."));
    let f = &shop.f;
    v.simulate_resize(size(px(760.0), px(500.0)));
    assert!(on(&mut v, f).is_none(), "nothing opens over the user's work");
    let (button, status) = f.view.read_with(&v, |r, _| r.status_item(frame::Slot::Claude).map(|(b, _)| (b, r.session().claude_status().unwrap()))).expect("it keeps its place longer, as the question does");
    assert_eq!(status, ClaudeStatus::NewWalkthrough("Claude"));
    click(&mut v, button.center());
    settle(&mut v, f, active_is("checkout.py"));
    assert!(on(&mut v, f).is_some() && f.view.read_with(&v, |r, _| r.session().claude_status()) == Some(ClaudeStatus::Ready("Claude")));
}

#[gpui::test]
fn gui_vim_has_escape_before_the_card(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    v.simulate_resize(size(px(760.0), px(700.0)));
    v.update(|_, cx| f.view.update(cx, |r, cx| r.dispatch(Command::SetVimEnabled(true), cx)));
    let mut after = |keys: &str| { v.simulate_keystrokes(keys); (f.view.read_with(&v, |r, _| r.session().state().vim_mode()), walk(&mut v, f).card.is_some()) };
    assert_eq!(after("i"), (VimMode::Insert, true));
    assert_eq!(after("escape"), (VimMode::Normal, true), "it leaves the insert mode");
    assert_eq!(after("v"), (VimMode::Visual, true));
    assert_eq!(after("escape"), (VimMode::Normal, true));
    assert_eq!(after("d escape"), (VimMode::Normal, true), "it drops a half-typed command");
    assert_eq!(after("escape"), (VimMode::Normal, false), "with nothing left to do for Vim it closes the note");
    assert_eq!(std::fs::read_to_string(shop.root.join("checkout.py")).unwrap(), CHECKOUT);
}

#[gpui::test]
fn gui_escape_closes_the_card_first(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    v.simulate_resize(size(px(760.0), px(700.0)));
    let l = walk(&mut v, f);
    let (text, at) = (f.view.read_with(&v, |r, _| r.panes[0].text), card(&l).at);
    assert!(card(&l).over && l.notes.is_empty());
    assert!(at.left() >= text.left() && at.right() <= text.right() && at.top() >= l.stops[0].at.bottom(), "{at:?} under its line");
    // A press on it is its own, and the pointer is not over text.
    let before = head(&v, f);
    let inside = point(at.right() - px(6.0), at.top() + px(6.0));
    v.simulate_mouse_move(inside, None, Modifiers::default());
    assert_ne!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::IBeam));
    click(&mut v, inside);
    assert_eq!(head(&v, f), before);

    v.simulate_keystrokes("shift-right shift-right");
    let selected = |v: &VisualTestContext| f.view.read_with(v, |r, _| !r.session().state().selection().unwrap().range().is_empty());
    assert!(selected(&v) && walk(&mut v, f).card.is_some());
    v.simulate_keystrokes("escape");
    assert!(selected(&v) && walk(&mut v, f).card.is_none());
    // The step's circle opens it again, and a press beside it closes it and goes where it was made.
    let at = walk(&mut v, f).stops[0].at.center();
    click(&mut v, at);
    assert!(walk(&mut v, f).card.is_some());
    let at = letter(&v, f, 0, 4.2);
    click(&mut v, at);
    assert_eq!((head(&v, f), walk(&mut v, f).card.is_none()), (4, true));

    // In the terminal Escape belongs to its program.
    let at = walk(&mut v, f).stops[0].at.center();
    click(&mut v, at);
    v.simulate_keystrokes("ctrl-alt-t");
    settle(&mut v, f, |r| r.session().state().terminal().active().is_some_and(|t| t.running()));
    v.simulate_keystrokes("escape");
    assert!(walk(&mut v, f).card.is_some());
    // Beside the code it stays, whatever Escape does there.
    run(&mut v, f, CommandId::ShowTerminal);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    draw(&mut v);
    v.simulate_keystrokes("escape");
    assert!(!card(&walk(&mut v, f)).over);
    shop.unchanged();
}

/// The button to another file stands after its line, at the pane's edge over a line that goes on, and not at all where it would hide
/// most of it: Next leads there too. A closed note is level with its line, also beside that of the line before.
#[gpui::test]
fn gui_what_stands_beside_a_line_leaves_it_readable(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, checkout("What happens here."));
    let f = &shop.f;
    for (w, at_end, shown) in [(1440.0, true, true), (640.0, false, true), (420.0, false, false)] {
        v.simulate_resize(size(px(w), px(700.0)));
        let l = walk(&mut v, f);
        let (text, end) = (f.view.read_with(&v, |r, _| r.panes[0].text), letter(&v, f, 3, 29.0).x);
        assert_eq!(l.jumps.len(), usize::from(shown), "{w}");
        let Some(jump) = l.jumps.first() else { continue };
        assert!(jump.at.right() <= text.right() && (jump.at.left() > end) == at_end, "{w}: {:?} after {end:?} in {text:?}", jump.at);
        assert!(jump.at.left() > letter(&v, f, 3, 12.0).x, "{w}: half of its line shows");
    }
    v.simulate_resize(size(px(1440.0), px(900.0)));
    let l = walk(&mut v, f);
    click(&mut v, l.notes[2].at.center());
    let l = walk(&mut v, f);
    for (n, row) in [(0, 1), (1, 3), (2, 4)] { assert!((l.notes[n].at.center().y - letter(&v, f, row, 0.0).y).abs() < px(0.6), "note {n} beside row {row}: {:?}", l.notes[n].at); }
}

#[gpui::test]
fn gui_a_long_note_scrolls_to_its_end(cx: &mut TestAppContext) {
    let note = format!("{}the end", "word ".repeat(400));
    let (shop, mut v) = shop(cx, checkout(&note));
    let f = &shop.f;
    let top = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.session().state().active().unwrap().top_line());
    for (w, h) in [(1440.0, 420.0), (760.0, 420.0), (300.0, 420.0)] {
        v.simulate_resize(size(px(w), px(h)));
        let l = walk(&mut v, f);
        let text = f.view.read_with(&v, |r, _| r.panes[0].text);
        let c = card(&l);
        assert!(c.at.top() >= text.top() && c.at.bottom() <= text.bottom(), "{w}: {:?} in {text:?}", c.at);
        assert!(c.most > 0.0 && c.scroll == 0.0 && c.text().ends_with("the end"), "{w}");
        let (over, was) = (c.body.center(), top(&v));
        for _ in 0..60 { wheel(&mut v, over, 3.0); }
        let l = walk(&mut v, f);
        let c = card(&l);
        assert_eq!((c.scroll, top(&v)), (c.most, was), "{w}");
        let last = c.row(c.rows() - 1);
        assert!(last.top() >= c.body.top() && last.bottom() <= c.body.bottom() + px(0.5), "{w}: the last row {last:?} in {:?}", c.body);
        assert!(l.button(WalkCommand::Ask).is_some_and(|b| c.at.contains(&b.at.center())), "{w}");
        // In a higher window less is left to scroll.
        v.simulate_resize(size(px(w), px(900.0)));
        let l = walk(&mut v, f);
        assert!(card(&l).scroll <= card(&l).most, "{w}");
        wheel(&mut v, card(&l).body.center(), -500.0);
        assert_eq!(card(&walk(&mut v, f)).scroll, 0.0);
    }
    v.simulate_resize(size(px(1440.0), px(420.0)));
    // By the keys from the breadcrumbs, and with them on a button.
    run(&mut v, f, CommandId::FocusBreadcrumbs);
    for buttons in [false, true] {
        if buttons { v.simulate_keystrokes("tab"); }
        v.simulate_keystrokes("pagedown");
        let one = card(&walk(&mut v, f)).scroll;
        assert!(one > 0.0, "{buttons}");
        for _ in 0..60 { v.simulate_keystrokes("pagedown"); }
        let l = walk(&mut v, f);
        assert_eq!(card(&l).scroll, card(&l).most, "{buttons}");
        for _ in 0..60 { v.simulate_keystrokes("pageup"); }
        assert_eq!(card(&walk(&mut v, f)).scroll, 0.0, "{buttons}");
    }
    v.simulate_keystrokes("escape");
    // The next step's note starts at its top.
    let at = card(&walk(&mut v, f)).body.center();
    wheel(&mut v, at, 5.0);
    assert!(card(&walk(&mut v, f)).scroll > 0.0);
    press(&mut v, f, NEXT);
    assert_eq!(card(&walk(&mut v, f)).scroll, 0.0);
    shop.unchanged();
}

/// Every step shows its circle beside its line, with all that belongs to it inside the pane, whatever the width, the split and
/// the font size.
#[gpui::test]
fn gui_wide_and_narrow_panes_show_every_step(cx: &mut TestAppContext) {
    for font in [10.0, 13.0, 22.0] {
        size_for_test(Some(font));
        let (shop, mut v) = shop(cx, checkout("What happens here, and why it has to come before the next one."));
        let f = &shop.f;
        for split in [false, true] {
            if split { run(&mut v, f, CommandId::SplitRight); }
            for (w, h) in [(260.0, 620.0), (480.0, 620.0), (900.0, 620.0), (1440.0, 900.0), (900.0, if font == 22.0 { 380.0 } else { 300.0 })] {
                v.simulate_resize(size(px(w), px(h)));
                draw(&mut v);
                // Shown again, a canvas is at the step it was left at.
                run(&mut v, f, CommandId::ShowInFiles);
                for _ in 1..5 { run(&mut v, f, CommandId::CanvasBack); }
                for step in ["1", "2", "3", "4", "5"] {
                    if step != "1" { run(&mut v, f, CommandId::CanvasNext); }
                    settle(&mut v, f, |r| r.session().state().loading().is_none() && r.session().state().current_source().is_some());
                    let about = format!("font {font}, {w}x{h}, split {split}, step {step}");
                    let l = walk(&mut v, f);
                    let g = f.view.read_with(&v, |r, _| *r.panes.iter().find(|g| g.pane == l.pane).unwrap());
                    let pane = Bounds::from_corners(point(px(g.bar.0), g.text.top() - px(g.head)), point(px(g.bar.1), g.text.bottom()));
                    let inside = |b: Bounds<Pixels>, of: Bounds<Pixels>| b.left() >= of.left() - px(0.5) && b.right() <= of.right() + px(0.5) && b.top() >= of.top() - px(0.5) && b.bottom() <= of.bottom() + px(0.5);
                    let now = l.stops.iter().find(|s| s.when == When::Now).unwrap_or_else(|| panic!("{about}: not there"));
                    assert_eq!(now.label, step, "{about}");
                    assert!(inside(now.at, g.text) && now.at.right() <= g.text.left() + px(g.gutter()), "{about}: {:?} in {:?}", now.at, g.text);
                    let strip = Bounds { size: size(pane.size.width, px(g.head)), ..pane };
                    let mut end = strip.left();
                    for b in l.buttons.iter() { assert!(inside(b.at, strip) && b.at.left() >= end, "{about}: {:?} in {strip:?}", b.at); end = b.at.right(); }
                    assert_eq!(g.head > 0.0, l.button(NEXT).is_some(), "{about}");
                    assert!(g.head > 0.0 || h < 620.0 || font == 22.0, "{about}: no header");
                    if let Some(c) = &l.card { assert!(inside(c.at, pane), "{about}: {:?} in {pane:?}", c.at); }
                    for at in l.notes.iter().map(|n| n.at) { assert!(inside(at, pane) && at.left() >= g.text.right(), "{about}: {at:?}"); }
                }
                run(&mut v, f, CommandId::CloseWalkthrough);
            }
        }
        shop.unchanged();
    }
}

/// Awkward ones: two steps on one line, one that goes up, forty in a file.
#[gpui::test]
fn gui_many_steps_keep_apart(cx: &mut TestAppContext) {
    let lines: Vec<u32> = (0..40).map(|n| match n { 3 => 2, 7 => 10, n => 2 + 4 * n }).collect();
    let named: Vec<(String, &str, &str, u32)> = lines.iter().enumerate().map(|(n, line)| (format!("Step {} does a thing with a name that is too long for the column it stands in, whatever its width", n + 1), "Why.", "long.py", *line)).collect();
    let (shop, mut v) = drawn(cx, steps(&named));
    let f = &shop.f;
    run(&mut v, f, CommandId::ShowInFiles);
    settle(&mut v, f, active_is("long.py"));
    for n in 1..=40 {
        let l = walk(&mut v, f);
        let now: Vec<&str> = l.stops.iter().filter(|s| s.when == When::Now).map(|s| s.label.as_str()).collect();
        assert_eq!(now, [match n { 1 | 4 => "1·4".to_owned(), 3 | 8 => "3·8".to_owned(), n => n.to_string() }], "step {n}");
        let mut column: Vec<Bounds<Pixels>> = std::iter::once(card(&l).at).chain(l.notes.iter().map(|n| n.at)).collect();
        column.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
        assert!(column.windows(2).all(|w| w[0].bottom() <= w[1].top()), "step {n}: {column:?}");
        let rail = f.view.read_with(&v, |r, _| { let g = r.panes[0]; (g.text.left() + px(num_w() - fold_w()), g.text.left() + px(g.gutter())) });
        assert!(l.stops.iter().all(|s| s.at.left() >= rail.0 && s.at.right() <= rail.1), "step {n}");
        run(&mut v, f, CommandId::CanvasNext);
    }
    shop.unchanged();
}

/// What a frame of a file costs, still and while the wheel turns, without a Walkthrough and with twelve of its steps on the
/// screen. Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support walk_frames_perf -- --ignored
/// --nocapture`.
#[gpui::test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn gui_walk_frames_perf(cx: &mut TestAppContext) {
    let (shop, mut v) = drawn(cx, steps(&(0..12).map(|n| (format!("Step {n} of the way"), "What happens here, in a sentence of a usual length.", "long.py", 4 * n + 1)).collect::<Vec<_>>()));
    let f = &shop.f;
    v.simulate_resize(size(px(1440.0), px(1200.0)));
    let path = shop.root.join("long.py");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::OpenRetained(path), cx));
    settle(&mut v, f, active_is("long.py"));
    let timed = |v: &mut VisualTestContext, turns: bool| {
        let at = f.view.read_with(v, |r, _| r.panes[0].text.center());
        let mut ms: Vec<f64> = (0..300).map(|n| {
            let started = std::time::Instant::now();
            if turns { wheel(v, at, if n / 30 % 2 == 0 { 3.0 } else { -3.0 }); }
            draw(v);
            started.elapsed().as_secs_f64() * 1e3
        }).collect();
        ms.sort_by(f64::total_cmp);
        [ms[150], ms[285]]
    };
    let bare = [timed(&mut v, false), timed(&mut v, true)];
    run(&mut v, f, CommandId::ShowInFiles);
    assert_eq!(walk(&mut v, f).stops.len(), 12);
    let walked = [timed(&mut v, false), timed(&mut v, true)];
    if std::env::var_os("LENZ_PERF_JSON").is_some() {
        println!("{}", json!({ "schema": 1, "probe": "gui_walk_frames", "window": "1440x1200", "draws": 300, "steps": 12, "frame_ms": { "without": bare[0], "with": walked[0] }, "scroll_frame_ms": { "without": bare[1], "with": walked[1] } }));
    }
}

/// `checkout` whose second step has an example, and the fourth a value from a run.
fn valued() -> Value {
    let mut drawn = checkout("What happens here.");
    let nodes = drawn["canvas"]["nodes"].as_array_mut().unwrap();
    for (node, title, value) in [(1, "total", "18.00"), (3, "paid", "True")] { (nodes[node]["title"], nodes[node]["value"]) = (json!(title), json!(value)); }
    nodes[3]["from_run"] = json!(true);
    drawn
}

/// The buttons to other files follow a value, which is cut for them, and lie over none of it.
#[gpui::test]
fn gui_a_value_leaves_room_for_the_buttons_after_it(cx: &mut TestAppContext) {
    let mut canvas = valued();
    canvas["canvas"]["nodes"][1]["value"] = json!("[4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0, 4.5, 12.0]");
    let (shop, mut v) = shop(cx, canvas);
    let f = &shop.f;
    for w in [1440.0, 1100.0, 900.0] {
        v.simulate_resize(size(px(w), px(700.0)));
        let l = walk(&mut v, f);
        let (chip, text) = f.view.read_with(&v, |r, _| (r.value_hits.iter().find(|(_, _, l)| *l == 3).unwrap().0, r.panes[0].text));
        let jump = l.jumps.first().unwrap_or_else(|| panic!("{w}: no button"));
        assert!(chip.right() <= jump.at.left() && jump.at.right() <= text.right(), "{w}: {chip:?} and {:?} in {text:?}", jump.at);
    }
}

/// A press on a value opens all of it, laid out, and the next one closes it; so do Escape and a press elsewhere.
#[gpui::test]
fn gui_a_value_opens_in_full(cx: &mut TestAppContext) {
    let mut canvas = valued();
    canvas["canvas"]["nodes"][1]["value"] = json!(r#"[{"sku": "tea", "price": 4.5}, {"sku": "cup", "price": 12}]"#);
    let (shop, mut v) = shop(cx, canvas);
    let f = &shop.f;
    let told = |v: &mut VisualTestContext| { draw(v); f.view.read_with(v, |r, _| r.session().state().documentation().map(|d| d.preview.doc.text.trim_end().to_owned()).filter(|_| r.doc_popup_bounds().is_some())) };
    let items = "For example\ntotal = [\n  {\"sku\": \"tea\", \"price\": 4.5},\n  {\"sku\": \"cup\", \"price\": 12}\n]";
    let chip = |v: &mut VisualTestContext, line: usize| { draw(v); f.view.read_with(v, |r, _| r.value_hits.iter().find(|(_, _, l)| *l == line).unwrap_or_else(|| panic!("no value on line {}", line + 1)).0) };
    let opens = |v: &mut VisualTestContext, at: gpui::Point<Pixels>| { click(v, at); settle(v, f, |r| r.session().state().documentation().is_some()); };
    let (total, caret) = (chip(&mut v, 3), head(&v, f));
    v.simulate_mouse_move(total.center(), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::PointingHand));
    opens(&mut v, total.center());
    assert_eq!((told(&mut v).as_deref(), head(&v, f)), (Some(items), caret), "the caret stays");
    let popup = f.view.read_with(&v, |r, _| r.doc_popup_bounds().unwrap());
    assert!(popup.top() >= total.bottom() && popup.right() <= px(1440.0), "under its line, in the window: {popup:?}");
    click(&mut v, total.center());
    assert_eq!(told(&mut v), None);
    // Another value takes its place; Escape closes it and leaves the Walkthrough's note.
    let paid = chip(&mut v, 4).center();
    opens(&mut v, paid);
    assert_eq!(told(&mut v).as_deref(), Some("In a run, the agent says\npaid = True"));
    click(&mut v, total.center());
    settle(&mut v, f, |r| r.session().state().documentation().is_some_and(|d| d.preview.doc.text.contains("total")));
    // What the popup covers is not under the pointer: no hand for a value there.
    draw(&mut v);
    let popup = f.view.read_with(&v, |r, _| r.doc_popup_bounds().unwrap());
    assert!(popup.contains(&paid));
    v.simulate_mouse_move(paid, None, Modifiers::default());
    assert!(!f.view.read_with(&v, |r, _| r.value_hover));
    // With Shift the press is the selection's, as everywhere past the end of a line.
    v.simulate_click(total.center(), Modifiers::shift());
    assert_eq!(told(&mut v), None);
    assert_ne!(head(&v, f), caret);
    opens(&mut v, total.center());
    let open = walk(&mut v, f).card.is_some();
    v.simulate_keystrokes("escape");
    assert_eq!((told(&mut v), walk(&mut v, f).card.is_some()), (None, open));
    opens(&mut v, total.center());
    let at = letter(&v, f, 8, 6.0);
    click(&mut v, at);
    assert_eq!((told(&mut v), caret_line(&v, f)), (None, 9), "a press elsewhere closes it and goes on");
    // The command menu has it for the caret's line; a dialog keeps every press from the code.
    f.view.read_with(&v, |r, _| assert_eq!(r.session().disabled(CommandId::ShowValue), Some("No value on this line")));
    let at = letter(&v, f, 3, 6.0);
    click(&mut v, at);
    run(&mut v, f, CommandId::ShowValue);
    settle(&mut v, f, |r| r.session().state().documentation().is_some());
    assert_eq!(told(&mut v).as_deref(), Some(items));
    v.simulate_keystrokes("escape");
    v.simulate_keystrokes("ctrl-shift-a");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), None);
    click(&mut v, total.center());
    f.view.update(&mut v, |r, cx| r.poll(cx));
    assert_eq!(told(&mut v), None);
    v.simulate_keystrokes("escape");
    // At every width a value is pressed where it is drawn, beside the code.
    for w in (300..1400).step_by(100) {
        v.simulate_resize(size(px(w as f32), px(700.0)));
        draw(&mut v);
        f.view.read_with(&v, |r, _| for (b, pane, _) in &r.value_hits { let text = r.panes[*pane as usize].text; assert!(b.left() >= text.left() && b.right() <= text.right() && b.size.width > px(0.0), "{w}: {b:?} in {text:?}"); });
    }
    shop.unchanged();
}

/// The line pinned at the top of the pane keeps its value, and a press there opens it as it does below.
#[gpui::test]
fn gui_a_value_opens_on_a_sticky_line(cx: &mut TestAppContext) {
    let mut canvas = steps(&[("The cart comes in".into(), "Here.", "checkout.py", 1), ("The card is charged".into(), "There.", "checkout.py", 5)]);
    (canvas["canvas"]["nodes"][0]["title"], canvas["canvas"]["nodes"][0]["value"]) = (json!("cart"), json!("3"));
    let (shop, mut v) = shop(cx, canvas);
    let f = &shop.f;
    v.simulate_resize(size(px(1440.0), px(320.0)));
    draw(&mut v);
    let pinned = |v: &mut VisualTestContext| { draw(v); f.view.read_with(v, |r, _| r.sticky_hits.iter().find(|h| h.2 == 0).and_then(|h| Some((h.0, r.value_hits.iter().find(|(b, ..)| h.0.contains(&b.center()))?.0)))) };
    let text = f.view.read_with(&v, |r, _| r.panes[0].text.center());
    for _ in 0..8 { if pinned(&mut v).is_some() { break; } wheel(&mut v, text, 1.0); }
    let (_, chip) = pinned(&mut v).expect("the line is pinned, with its value");
    let caret = head(&v, f);
    click(&mut v, chip.center());
    settle(&mut v, f, |r| r.session().state().documentation().is_some());
    assert_eq!(head(&v, f), caret, "it goes nowhere");
    click(&mut v, chip.center());
    assert!(f.view.read_with(&v, |r, _| r.session().state().documentation().is_none()));
    shop.unchanged();
}

#[gpui::test]
fn gui_a_value_from_a_run_says_so(cx: &mut TestAppContext) {
    let (shop, mut v) = shop(cx, valued());
    let f = &shop.f;
    let chips = |v: &mut VisualTestContext| { draw(v); f.view.read_with(v, |r, _| r.painted_inline.iter().filter_map(|(_, a)| Some((a.text.clone(), a.chip?.1))).collect::<Vec<_>>()) };
    assert_eq!(chips(&mut v), [("e.g. total = 18.00".to_owned(), 5), ("in a run: paid = True".to_owned(), 10)]);
    // Cut anywhere, the words before the value keep their own colour, so that they are not taken for it.
    let mut cut = false;
    for w in (300..1000).step_by(12) {
        v.simulate_resize(size(px(w as f32), px(700.0)));
        for (text, lead) in chips(&mut v).into_iter().filter(|(text, _)| text.starts_with("in")) {
            assert_eq!(lead, text.len().min(if text.starts_with("in a run: ") { 10 } else { usize::MAX }), "{w}: {text:?}");
            cut |= !text.starts_with("in a run: ");
        }
    }
    assert!(cut, "one width cut it inside its lead");
    shop.unchanged();
}
