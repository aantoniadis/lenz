//! A canvas of a change that is planned, through the session: the code as it is, and how it will be. The switch between them,
//! what the files show meanwhile, and that a saved canvas has both.
use super::canvas::{cart, colours, draw, edit, here, on, run, save_as, seen, select, show};
use super::companion::{until, F};
use super::*;
use crate::agent::canvas::{CanvasId, CanvasView, Here, Step};
use crate::session::canvas_demo::{checkout, split};
use crate::session::{CanvasCommand, ClaudeStatus, WalkCommand};
use crate::terminal::Command as T;
use lenz_agent::canvas::Change;
use serde_json::{json, Value};

const NEXT: CanvasCommand = CanvasCommand::NextState;

/// The project with that canvas in front.
fn planned() -> F {
    let mut f = cart();
    draw(&mut f, vec![split()]);
    show(&mut f.s, "split");
    f
}

fn stops(v: &CanvasView) -> Vec<(&str, Change)> { (0..v.rows()).map(|row| (v.node(row).unwrap().id.as_str(), v.stop(row).unwrap().change)).collect() }
fn open_ones(s: &Session) -> Vec<&str> { let v = seen(s); (0..v.rows()).filter(|row| v.is_open(*row)).map(|row| v.node(row).unwrap().id.as_str()).collect() }

#[test]
fn a_canvas_has_a_switch_for_its_states() {
    use Change::{Changes, Leaves, New, Same};
    let mut f = planned();
    let v = seen(&f.s);
    assert_eq!((v.states(), v.state(), v.planned()), (vec!["Now".to_owned(), "After".to_owned()], 0, false), "the code as it is comes first");
    assert_eq!(stops(v), [("create", Same), ("add", Same), ("total", Leaves)]);
    run(&mut f.s, NEXT);
    let v = seen(&f.s);
    assert_eq!((v.state(), v.planned()), (1, true));
    assert_eq!(stops(v), [("create", Same), ("add", Changes), ("price", New)]);
    assert_eq!((v.node(1).unwrap().text.as_deref(), &v.marks().planned), (Some("Only counts."), &vec![false, true]));
    assert!(!v.marks().solid[1], "nothing confirms what is not written");
    run(&mut f.s, NEXT);
    assert_eq!(seen(&f.s).state(), 0);
    run(&mut f.s, CanvasCommand::State(1));
    let before = seen(&f.s).generation();
    assert!(!run(&mut f.s, CanvasCommand::State(1)).repaint && !run(&mut f.s, CanvasCommand::State(7)).repaint);
    assert_eq!((seen(&f.s).state(), seen(&f.s).generation()), (1, before));
}

#[test]
fn a_switch_keeps_the_stop_and_what_is_open() {
    let mut f = planned();
    // `create` opened by hand, the user on `total`, which the plan takes away, and closed it.
    select(&mut f.s, "create");
    for _ in 0..2 { run(&mut f.s, CanvasCommand::Toggle); }
    select(&mut f.s, "total");
    run(&mut f.s, CanvasCommand::Toggle);
    let now = |s: &Session| (on(s).to_owned(), open_ones(s).join(" "));
    assert_eq!(now(&f.s), ("total".into(), "create".into()));
    run(&mut f.s, NEXT);
    assert_eq!(now(&f.s), ("add".into(), "create add".into()), "the nearest stop that is there too");
    run(&mut f.s, NEXT);
    assert_eq!(now(&f.s), ("total".into(), "create".into()), "a look at the other state changes nothing");

    // A step in the other state is a step.
    run(&mut f.s, NEXT);
    run(&mut f.s, CanvasCommand::Step(Step::Next));
    for _ in 0..2 { run(&mut f.s, CanvasCommand::Toggle); }
    assert_eq!(now(&f.s), ("price".into(), "create price".into()));
    run(&mut f.s, NEXT);
    assert_eq!(now(&f.s).0, "add");
    run(&mut f.s, NEXT);
    assert_eq!(now(&f.s), ("price".into(), "create price".into()));

    // Hidden stays hidden, and all at once means those of the other state too.
    run(&mut f.s, CanvasCommand::Hide);
    run(&mut f.s, NEXT);
    assert_eq!(seen(&f.s).hides(), None);
    run(&mut f.s, NEXT);
    assert_eq!(seen(&f.s).hides().as_deref(), Some("1 hidden"));
    run(&mut f.s, NEXT);
    run(&mut f.s, CanvasCommand::Step(Step::Back));
    run(&mut f.s, CanvasCommand::ShowAll);
    run(&mut f.s, CanvasCommand::ExpandAll);
    run(&mut f.s, NEXT);
    assert_eq!((seen(&f.s).hides(), seen(&f.s).expand_label()), (None, "Collapse All"));
    run(&mut f.s, CanvasCommand::ExpandAll);
    run(&mut f.s, NEXT);
    assert_eq!(open_ones(&f.s).len(), 0);
}

#[test]
fn a_planned_state_marks_no_file() {
    let mut f = planned();
    let chips = |s: &Session| seen(s).chips("cart.rb").len();
    assert_eq!((chips(&f.s), f.s.disabled(CommandId::ShowInFiles)), (2, None));
    run(&mut f.s, NEXT);
    assert_eq!((chips(&f.s), f.s.disabled(CommandId::ShowInFiles)), (0, Some("The planned code is in no file yet")));
    assert_eq!(seen(&f.s).told("cart.rb", 4), None);
    // What is there leads to its code, what is not says so.
    select(&mut f.s, "add");
    assert_eq!(f.s.disabled(CommandId::OpenCanvasCode), None);
    select(&mut f.s, "price");
    assert_eq!(f.s.disabled(CommandId::OpenCanvasCode), Some("This code is not written yet"));

    // A Walkthrough is of the code as it is: the switch leaves it for the canvas.
    run(&mut f.s, NEXT);
    f.s.dispatch(Command::Walk(WalkCommand::ShowInFiles));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().walk_head(0).is_some());
    run(&mut f.s, NEXT);
    assert!(f.s.state().canvas_active() && f.s.state().walk_head(0).is_none() && seen(&f.s).planned());
}

#[test]
fn a_walkthrough_beside_its_canvas_ends_with_the_switch() {
    let mut f = planned();
    f.s.dispatch(Command::Split(Split::Columns));
    show(&mut f.s, "split");
    f.s.dispatch(Command::Walk(WalkCommand::ShowInFiles));
    settle(&mut f.s, |s| s.state().loading().is_none());
    let walks = |s: &Session| (0..2).any(|pane| s.state().walk_head(pane).is_some());
    assert!(walks(&f.s));
    show(&mut f.s, "split");
    assert!(walks(&f.s));
    run(&mut f.s, NEXT);
    assert!(!walks(&f.s));
}

#[test]
fn animations_are_a_setting_of_the_app_that_has_them() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let (id, set) = (CommandId::Animations, |s: &mut Session, on: bool| { s.dispatch(Command::SetAnimations(on)); });
    assert!(s.state().hidden(id), "without AI Features nothing moves");
    s.state.settings.ai_features = true;
    assert_eq!((id.group(), s.disabled(id), s.state().animations()), (crate::actions::CommandGroup::Appearance, Some("The terminal has no animations"), false));
    s.can_animate();
    assert_eq!((s.disabled(id), s.state().animations(), s.actions().iter().find(|a| a.id == id).and_then(|a| a.on)), (None, true, Some(true)), "on until it is turned off");
    assert_eq!(s.action(id), crate::actions::CatalogAction::Command(Command::SetAnimations(false)));
    set(&mut s, false);
    assert!(!s.state().animations());
    let saved = d.path().join("state/lenz-code/settings.json");
    settle(&mut s, |_| std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("\"animations\": false") || text.contains("\"animations\":false")));
    drop(s);
    let mut again = session(d.path());
    again.can_animate();
    assert!(!again.state().animations());
}

#[test]
fn canvases_show_as_lines_until_sheet_is_chosen() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(d.path());
    let id = CommandId::CanvasSheet;
    assert!(s.state().hidden(id), "without AI Features there are no canvases");
    s.state.settings.ai_features = true;
    let on = |s: &Session| s.actions().iter().find(|a| a.id == id).and_then(|a| a.on);
    assert_eq!((id.label(), id.group(), s.disabled(id), s.state().canvas_sheet(), on(&s)), ("Show Canvases as Sheet", crate::actions::CommandGroup::Appearance, None, false, Some(false)));
    assert_eq!(s.action(id), crate::actions::CatalogAction::Command(Command::SetCanvasSheet(true)));
    s.dispatch(Command::SetCanvasSheet(true));
    assert_eq!((s.state().canvas_sheet(), on(&s)), (true, Some(true)));
    let saved = d.path().join("state/lenz-code/settings.json");
    settle(&mut s, |_| std::fs::read_to_string(&saved).is_ok_and(|text| text.contains("\"canvas_sheet\": true") || text.contains("\"canvas_sheet\":true")));
    drop(s);
    let mut again = session(d.path());
    assert!(again.state().canvas_sheet(), "kept");
    again.dispatch(Command::SetCanvasSheet(false));
    assert!(!again.state().canvas_sheet());
}

/// The checkout's map as it is now, and nothing planned.
fn plain_map() -> serde_json::Value {
    let mut plain = checkout();
    plain["id"] = json!("plain");
    plain["canvas"].as_object_mut().unwrap().remove("states");
    for part in ["nodes", "edges"] {
        let all = plain["canvas"][part].as_array_mut().unwrap();
        all.retain(|one| one["states"][0] != "after");
        for one in all { let one = one.as_object_mut().unwrap(); one.remove("states"); one.remove("in"); }
    }
    plain
}

#[test]
fn a_map_opens_as_a_canvas_and_stays_where_the_user_walks_it() {
    let mut f = cart();
    f.s.dispatch(Command::Terminal(T::New));
    until(&mut f.s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    let (said, refused) = f.shows(checkout());
    assert!(!refused && said.starts_with("Shown in Lenz: 10 stops in 2 files, in the states Now and After; the user sees Now first."), "{said}");
    assert_eq!(f.s.state.messages.last().map(|m| &**m), Some("Claude shows \"Splitting Orders#create\": 10 stops, Now and After"));

    // Without a plan too: side by side is the point of it.
    let plain = plain_map();
    let (said, refused) = f.shows(plain.clone());
    assert!(!refused && said.starts_with("Shown in Lenz: 10 stops in 2 files."), "{said}");
    let opened = |s: &Session| s.state().canvas_active() && s.state().canvas_view(&CanvasId("plain".into())).is_some() && s.state().walk_head(0).is_none() && s.state().terminal().focused();
    assert!(opened(&f.s) && seen(&f.s).canvas().title == "Splitting Orders#create" && seen(&f.s).states().is_empty());
    // Who walks it in the files goes on there when it is drawn again.
    f.s.dispatch(Command::Walk(WalkCommand::ShowInFiles));
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().walk_head(0).is_some());
    f.shows(plain);
    assert!(f.s.state().walk_head(0).is_some());
}

#[test]
fn a_plan_opens_as_a_canvas_and_the_terminal_keeps_its_keys() {
    let mut f = cart();
    f.s.dispatch(Command::Terminal(T::New));
    until(&mut f.s, |s| s.state().terminal().active().is_some_and(|t| t.running()));
    let (said, refused) = f.shows(split());
    assert!(!refused && said.starts_with("Shown in Lenz: 3 steps in 2 files, in the states Now and After; the user sees Now first."), "{said}");
    assert!(f.s.state().canvas_active() && f.s.state().terminal().focused() && f.s.state().walk_head(0).is_none());
    assert_eq!(f.s.state.messages.last().map(|m| &**m), Some("Claude shows \"Split Cart#add\": 3 steps, Now and After"));

    // The same for one that had no states when its Walkthrough opened.
    let plain = |id: &str| { let mut d = split(); d["id"] = json!(id); let c = d["canvas"].as_object_mut().unwrap(); c.remove("states"); c["nodes"].as_array_mut().unwrap().truncate(2); c["nodes"][1].as_object_mut().unwrap().remove("in"); c["edges"].as_array_mut().unwrap().truncate(1); d };
    f.shows(plain("other"));
    settle(&mut f.s, |s| s.state().walk_head(0).is_some());
    let mut other = split();
    other["id"] = json!("other");
    f.shows(other);
    assert!(f.s.state().canvas_active() && f.s.state().terminal().focused() && f.s.state().walk_head(0).is_none());
}

#[test]
fn a_plan_waits_for_one_who_types() {
    let mut f = cart();
    f.s.enable_text_input_for_test();
    let _claude = f.claude(7);
    f.shows(split());
    assert!(!f.s.state().canvas_active());
    assert_eq!((f.s.claude_status(), f.s.claude_click()), (Some(ClaudeStatus::NewCanvas("Claude")), Some(CommandId::GoToCanvas)));
    f.s.dispatch(Command::GoToCanvas { next: false });
    assert_eq!((f.s.state().canvas_active(), seen(&f.s).state()), (true, 0));
}

#[test]
fn a_map_waits_for_one_who_types_as_a_canvas() {
    let mut f = cart();
    f.s.enable_text_input_for_test();
    let _claude = f.claude(7);
    f.shows(plain_map());
    assert!(!f.s.state().canvas_active());
    assert_eq!((f.s.claude_status(), f.s.claude_click()), (Some(ClaudeStatus::NewCanvas("Claude")), Some(CommandId::GoToCanvas)));
}

#[test]
fn drawn_again_the_user_stays_where_there_is_such_a_state() {
    let mut f = planned();
    run(&mut f.s, NEXT);
    select(&mut f.s, "price");
    let mut more = split();
    more["canvas"]["nodes"][3]["title"] = json!("Cart#cost");
    draw(&mut f, vec![more.clone()]);
    assert_eq!((seen(&f.s).state(), on(&f.s), seen(&f.s).title(2)), (1, "price", "Cart#cost".into()));
    // The state has another name, then there is none.
    more["canvas"]["states"][1] = json!({"id": "later"});
    let text = more.to_string().replace("\"after\"", "\"later\"");
    draw(&mut f, vec![serde_json::from_str(&text).unwrap()]);
    assert_eq!((seen(&f.s).state(), seen(&f.s).states()), (0, vec!["Now".to_owned(), "later".to_owned()]));
    run(&mut f.s, NEXT);
    let mut plain = split();
    let canvas = plain["canvas"].as_object_mut().unwrap();
    canvas.remove("states");
    canvas["nodes"] = json!([{"id": "create", "title": "Orders#create"}]);
    canvas["edges"] = json!([]);
    draw(&mut f, vec![plain]);
    assert_eq!((seen(&f.s).state(), seen(&f.s).states().len(), seen(&f.s).rows()), (0, 0, 1));
    assert_eq!(f.s.disabled(CommandId::CanvasSwitchState), Some("This canvas shows the code only as it is"));
}

#[test]
fn save_as_writes_every_state() {
    let mut f = planned();
    run(&mut f.s, NEXT);
    let path = f.root("shop").join("split.canvas.json");
    save_as(&mut f, path.clone());
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let ids: Vec<&str> = saved["nodes"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap()).collect();
    assert_eq!((ids, saved["states"].as_array().unwrap().len()), (vec!["create", "add", "total", "price"], 2));
    // It opens with its switch, on the code as it is.
    f.s.dispatch(Command::Open(path.clone()));
    settle(&mut f.s, |s| s.state().active().and_then(Tab::canvas_id).is_some_and(|id| id.file().is_some()));
    assert_eq!((seen(&f.s).states().len(), seen(&f.s).state()), (2, 0));
}

#[test]
fn an_edit_is_seen_in_both_states() {
    let mut f = planned();
    let there = |s: &Session| { let v = seen(s); (0..v.rows()).find(|r| v.node(*r).unwrap().id == "create").and_then(|r| v.place(r)).map(|(_, first, last)| (first, last)) };
    let root = f.root("shop");
    open(&mut f.s, Command::Open(root.join("orders.rb")), "orders.rb");
    edit(&mut f.s, "class Orders\n", "# one\n# two\nclass Orders\n");
    edit(&mut f.s, "qty = params[:qty]", "qty = params.fetch(:qty)");
    show(&mut f.s, "split");
    for state in [0, 1, 0, 1] {
        assert_eq!((seen(&f.s).state(), here(&f.s, "create"), there(&f.s)), (state, Here::Changed, Some((4, 7))), "where it was when it changed");
        run(&mut f.s, NEXT);
    }
    // A change while the other state shows.
    open(&mut f.s, Command::Open(root.join("cart.rb")), "cart.rb");
    edit(&mut f.s, "class Cart\n", "# a\nclass Cart\n");
    show(&mut f.s, "split");
    run(&mut f.s, NEXT);
    assert_eq!(here(&f.s, "add"), Here::Moved(3, 6));
    run(&mut f.s, NEXT);
    assert_eq!(here(&f.s, "total"), Here::Moved(5, 5));
}

#[test]
fn a_switch_back_has_its_colours_at_once() {
    let mut f = planned();
    select(&mut f.s, "add");
    settle(&mut f.s, |s| colours(s, "add").iter().any(|line| !line.is_empty()));
    run(&mut f.s, NEXT);
    settle(&mut f.s, |s| colours(s, "add").iter().any(|line| !line.is_empty()));
    // Both its lines and the new ones.
    let v = seen(&f.s);
    let of: Vec<_> = v.snippets().iter().filter(|c| v.node(c.row).unwrap().id == "add").map(|c| (c.drawn, c.first, c.lines[1].as_str())).collect();
    assert_eq!(of, [(false, 2, "  count = qty.to_i"), (true, 1, "  price(qty.to_i)")]);
    for _ in 0..4 {
        run(&mut f.s, NEXT);
        assert!(colours(&f.s, "add").iter().any(|line| !line.is_empty()));
    }
}

#[test]
fn the_switch_says_when_it_is_off() {
    let mut f = cart();
    let off = |s: &Session| s.disabled(CommandId::CanvasSwitchState);
    assert_eq!(off(&f.s), Some("Open a canvas first"));
    draw(&mut f, vec![split()]);
    show(&mut f.s, "split");
    assert_eq!(off(&f.s), None);
    let key = lenz_content::field_edit::Key { name: "s", ..Default::default() };
    assert_eq!(f.s.canvas_key(&key), Some(Command::Canvas(NEXT)));
    assert_eq!(f.s.action(CommandId::CanvasSwitchState), crate::actions::CatalogAction::Command(Command::Canvas(NEXT)));
    assert!(CommandId::CanvasSwitchState.is_ai());
}
