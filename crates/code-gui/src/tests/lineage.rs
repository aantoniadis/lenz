//! Lineage through real keys, clicks and the wheel: asked from the command menu into a tab of its own, the cards and
//! their Verified and Claimed wires, the code above them, Replay's controls, the gutter pointer and the value chips in
//! the code, narrow and tiny windows in both theme kinds, splits and dismissal. A scripted Agent answers; no file
//! changes.
use super::*;
use code_core::agent::lineage::panel::Badge;
use code_core::agent::lineage::View;
use code_core::agent::sketch::Part;
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};

fn lineage_fixture(cx: &mut TestAppContext) -> (Fixture, std::path::PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_lineage_env(std::sync::Arc::new(ScriptedAgent { answers: vec![answer()], ..Default::default() }), None);
        v.dispatch(Command::OpenRoot(r.clone()), cx);
    }));
    // What Lenz confirms of an answer depends on the symbol index: asked before it is complete, less is Verified.
    settle(cx, &f, |v| v.session().state().project().is_some() && v.session().state().index_coverage().indexed == 2);
    let cart = root.join("cart.rb");
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(cart), cx));
    opened(cx, &f, "cart.rb");
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 4, column: Some(14) }), cx));
    (f, root)
}

fn opened(cx: &mut TestAppContext, f: &Fixture, name: &str) {
    let name = name.to_owned();
    settle(cx, f, move |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with(&name)));
}

fn step(v: &mut VisualTestContext, f: &Fixture) -> Option<usize> { f.view.read_with(v, |r, _| r.session().state().lineage().map(|l| l.step)) }

fn button(v: &mut VisualTestContext, f: &Fixture, id: CommandId) -> gpui::Point<Pixels> {
    f.view.update(v, |r, _| r.lineage_layout().and_then(|l| l.buttons.iter().find(|(_, c, ..)| *c == id).map(|(b, ..)| b.center())))
        .unwrap_or_else(|| panic!("no {id:?} button"))
}

fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    // A step's file takes the place of a tab that is only a preview, as Go to Definition's does: open it again.
    let cart = root.join("cart.rb");
    f.view.update(cx, |r, cx| r.dispatch(Command::Open(cart), cx));
    opened(cx, f, "cart.rb");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let text = f.view.read_with(cx, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    assert!(text == CART || text == ORDERS, "the open document is unedited: {text:?}");
}

#[gpui::test]
fn gui_lineage_lights_every_row_of_its_steps_line_and_follows_edits(cx: &mut TestAppContext) {
    let (f, _) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    back(cx, &f, "cart.rb");
    // The lit rows' lines and the chips' lines, as painted.
    let painted = |v: &mut VisualTestContext| {
        for _ in 0..2 { draw(v); }
        f.view.read_with(v, |r, _| (r.sketch_painted().iter().map(|(line, ..)| *line).collect::<Vec<_>>(), r.lineage_painted().0.iter().map(|(line, ..)| *line).collect::<Vec<_>>()))
    };
    assert_eq!(painted(&mut v), (vec![3], vec![1, 2, 3]));
    // A line typed above moves them.
    f.view.update(&mut v, |r, cx| {
        let (tab, expected) = { let s = r.session().state(); (s.active().unwrap().id(), s.current_source().unwrap().key()) };
        r.dispatch(Command::Edit { tab, expected, edits: vec![code_core::text::TextEdit { range: 0..0, text: "# a cart\n".into() }], kind: code_core::text::EditKind::Typing }, cx);
    });
    assert_eq!(painted(&mut v), (vec![4], vec![2, 3, 4]));
    // Wrapped, every row of the line is lit.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetSoftWrap(true), cx));
    v.simulate_resize(size(px(230.0), px(700.0)));
    let (lit, _) = painted(&mut v);
    assert!(lit.len() > 1 && lit.iter().all(|line| *line == 4), "{lit:?}");
    // Off, nothing is left in the code.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetAiFeatures(false), cx));
    assert_eq!(painted(&mut v), (vec![], vec![]));
}

#[gpui::test]
fn gui_lineage_asks_from_the_menu_into_a_tab_of_cards_and_replays_by_keys_and_clicks(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.lineage_layout().is_none()), "nothing shows before a question");
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && r.tab_hits.len() == 2 && r.crumb_hits.is_empty()), "a tab beside cart.rb's takes the keys");
    let l = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    let pane = f.view.read_with(&v, |r, _| r.panes[0].text);
    assert!(l.bounds.origin == pane.origin && l.bounds.right() == pane.right() && l.bounds.bottom() >= pane.bottom(), "the whole pane: {:?} in {pane:?}", l.bounds);
    assert_eq!(l.title, "Where did count come from?");
    assert_eq!(l.plan.status, Some(("Step 4 of 4".into(), false)), "the asked value is selected");
    assert_eq!(l.plan.crumb.as_ref().map(|(_, c)| c.as_str()), Some("came from: params[:qty] → qty → count → count"));
    assert_eq!(l.narration.as_ref().map(|(_, n)| (n.badge, n.name.as_str(), n.rows.clone())), Some((Badge::Claimed, "count", vec!["Doubled into the total.".into()])));
    let strip = l.strip.as_ref().unwrap();
    assert_eq!((strip.place.as_str(), strip.rows.iter().filter(|r| r.2).map(|r| (r.0, r.1.trim())).collect::<Vec<_>>()), ("cart.rb:4", vec![(4, "@total = count * 2")]));
    assert_eq!(l.chart.cards.iter().map(|c| (c.what.as_str(), c.place.as_str(), c.name.concat(), c.value.concat())).collect::<Vec<_>>(), [
        ("source · request", "orders.rb:3", "params[:qty]".into(), "\"3\"".into()), ("transform", "cart.rb:2", "qty".into(), "\"3\"".into()),
        ("transform", "cart.rb:3", "count".into(), "3".into()), ("you asked here · claimed", "cart.rb:4", "count".into(), "3".to_owned())]);
    assert_eq!(l.chart.wires.iter().map(|w| (w.verified, w.label)).collect::<Vec<_>>(), [(true, "passed"), (true, "assigned"), (false, "renamed")], "a wire per edge, named, dashed unless Lenz confirms it");
    assert!(l.cards.windows(2).all(|w| w[0].bottom() < w[1].top()), "the value goes down: {:?}", l.cards);
    for b in &l.cards { assert!(b.top() >= l.body.top() && b.bottom() <= l.body.bottom() && b.left() >= l.body.left() && b.right() <= l.body.right(), "{b:?} in {:?}", l.body); }
    assert_eq!(f.view.read_with(&v, |r, _| r.status_position().1), "", "no caret, no line");

    // Keys the tab has no use for change nothing anywhere.
    v.simulate_keystrokes("x y backspace tab enter");
    opened(cx, &f, "cart.rb");
    unchanged(cx, &f, &root);
    // The value chips at the ends of cart.rb's lines; the asked one is lit, with the pointer.
    for _ in 0..2 { draw(&mut v); }
    let (chips, pointer) = f.view.read_with(&v, |r, _| r.lineage_painted());
    assert_eq!(chips.iter().map(|(line, text, _)| (*line, text.as_str())).collect::<Vec<_>>(), vec![(1, "e.g. qty = \"3\""), (2, "e.g. count = 3"), (3, "e.g. count = 3")]);
    assert_eq!(pointer, Some((0, 3)));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [(3, None, true)]);
    assert!(chips[0].2 == chips[1].2 && chips[1].2 != chips[2].2, "{chips:?}");
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.result_keys()), "and back by the command");

    // The pointer over a card raises it; a click selects its step and shows its code above, a second press opens it.
    let origin = l.cards[0].center();
    v.simulate_mouse_move(origin, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| (r.agent_hover, r.pointer())), (Some(l.cards[0]), Some(gpui::CursorStyle::PointingHand)));
    v.simulate_click(origin, Modifiers::default());
    draw(&mut v);
    let now = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert_eq!((now.selected, now.strip.as_ref().map(|s| s.place.as_str()), now.plan.status.clone()), (Some(0), Some("orders.rb:3"), Some(("Step 1 of 4".into(), false))));
    assert_eq!(now.cards, l.cards, "the cards stay where they are");
    // Down and Right step, Up and Left step back, End and Home go to the ends.
    for (key, at) in [("down", 1), ("right", 2), ("up", 1), ("left", 0), ("end", 3), ("home", 0)] {
        v.simulate_keystrokes(key);
        assert_eq!(step(&mut v, &f), Some(at), "{key}");
    }
    let press = |v: &mut VisualTestContext, count: usize| v.simulate_event(MouseDownEvent { position: origin, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: count, first_mouse: false });
    press(&mut v, 1);
    press(&mut v, 2);
    opened(cx, &f, "orders.rb");
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);
    // So does a click on the code above the cards.
    let code = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap().strip.unwrap().bounds.center());
    v.simulate_click(code, Modifiers::default());
    opened(cx, &f, "orders.rb");
    f.view.update(&mut v, |r, cx| r.show_result(cx));
    draw(&mut v);

    // r: Replay, the list of steps beside the values so far; Down, End then Up, Right and Left.
    v.simulate_keystrokes("r");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().lineage().map(|l| l.view)), Some(View::Replay));
    draw(&mut v);
    let said = |parts: &[(String, Part)]| parts.iter().map(|(t, _)| t.as_str()).collect::<String>();
    let l = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert!(said(&l.rows[0].parts).starts_with("▶  1. params[:qty]  \"3\"") && !l.rows[0].recedes && l.rows[1].recedes);
    assert_eq!(l.plan.status, Some(("Step 1 of 4".into(), false)));
    let ledger = |l: &crate::lineage::LineageLayout| l.ledger.iter().map(|e| (e.node, e.selected, said(&e.parts).split_whitespace().collect::<Vec<_>>().join(" "))).collect::<Vec<_>>();
    assert_eq!(ledger(&l), [(0, true, "▸ params[:qty] \"3\" source · request".to_owned())], "the values so far");
    for (key, at) in [("down", 1), ("end", 3), ("up", 2), ("right", 3), ("left", 2)] {
        v.simulate_keystrokes(key);
        assert_eq!(step(&mut v, &f), Some(at), "{key}");
    }
    for (id, at) in [(CommandId::LineageFirst, 0), (CommandId::LineageNext, 1)] {
        draw(&mut v);
        let at_button = button(&mut v, &f, id);
        v.simulate_click(at_button, Modifiers::default());
        assert_eq!(step(&mut v, &f), Some(at), "{id:?}");
    }
    draw(&mut v);
    let row = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); gpui::point(l.body.left() + px(20.0), l.body.top() + px(line_h() * 3.5)) });
    v.simulate_click(row, Modifiers::default());
    assert_eq!(step(&mut v, &f), Some(3), "the fourth row");
    // A value so far leads to the step that gave it.
    let value = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); assert_eq!(l.ledger.len(), 3, "count is one value"); gpui::point(px(l.divider.unwrap() + 30.0), l.body.top() + px(line_h() * 1.5)) });
    v.simulate_click(value, Modifiers::default());
    assert_eq!(step(&mut v, &f), Some(1));
    draw(&mut v);
    let cards = button(&mut v, &f, CommandId::LineageReplay);
    v.simulate_click(cards, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().lineage().map(|l| l.view)), Some(View::Diagram));

    // Escape keeps the tab, as any other; closing it closes the Lineage, and the chips go.
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.result_keys()));
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.session().state().lineage().is_none() && r.lineage_layout().is_none() && !r.result_keys()));
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted()), (vec![], None));
    unchanged(cx, &f, &root);
}

/// Beside its code: the step's file opens in the other pane, and a press in either gives it the keys.
#[gpui::test]
fn gui_lineage_stays_beside_the_code_it_opens_in_a_split_window(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1300.0), px(800.0)));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Split(Split::Columns), cx));
    settle(cx, &f, |r| r.session().state().loading().is_none());
    draw(&mut v);
    let l = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert!(f.view.read_with(&v, |r, _| r.session().state().result_pane() == Some(1) && l.bounds.left() >= px(r.split_at)), "{:?}", l.bounds);
    v.simulate_click(l.cards[0].center(), Modifiers::default());
    v.simulate_keystrokes("enter");
    opened(cx, &f, "orders.rb");
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| !r.result_keys() && r.session().state().focused_pane() == 0 && r.lineage_layout().is_some_and(|l| !l.focused)), "the code has the keys, the cards still show");
    // Its line is lit beside the result, with the pointer.
    for _ in 0..2 { draw(&mut v); }
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted().1), Some((0, 2)));
    v.simulate_click(l.cards[1].center(), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && r.session().state().lineage().unwrap().selected == Some(1)));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_lineage_tab_fits_narrow_and_tiny_windows_in_both_themes_and_clamps_its_scroll(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (180.0, 140.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            v.simulate_keystrokes("end up r pagedown pageup r");
            draw(&mut v);
            f.view.update(&mut v, |r, _| if let Some(l) = r.lineage_layout() {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
                assert!(l.start <= l.count.saturating_sub(l.visible), "{w}x{h}: scroll {} of {}", l.start, l.count);
                assert!(l.body.bottom() <= l.bounds.bottom() && l.body.size.height >= px(line_h() * 0.9), "{w}x{h}: the body keeps a row");
                // The selected card is in view, whole where the body holds it.
                if let Some(card) = l.chart.cards.iter().position(|c| Some(c.node) == l.selected).map(|i| l.cards[i]) {
                    assert!(card.top() < l.body.bottom() && card.bottom() > l.body.top(), "{w}x{h}: {card:?} in {:?}", l.body);
                }
            });
        }
    }
    // A short window: the wheel stops at the last card and the first, and a touchpad's small steps add up.
    v.simulate_resize(size(px(700.0), px(330.0)));
    draw(&mut v);
    let (at, count, visible) = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); (l.body.center(), l.count, l.visible) });
    assert!(count > visible, "{count} half rows, {visible} shown");
    let wheel = |v: &mut VisualTestContext, delta: gpui::ScrollDelta| for _ in 0..10 { v.simulate_event(gpui::ScrollEvent { position: at, delta, ..Default::default() }); };
    let scroll = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.lineage_scroll);
    wheel(&mut v, gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)));
    assert_eq!(scroll(&v), count - visible);
    wheel(&mut v, gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)));
    assert_eq!(scroll(&v), 0);
    wheel(&mut v, gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-line_h() / 4.0))));
    assert_eq!(scroll(&v), 5);
    // Dismissed at a tiny size by the menu's Close Lineage.
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Lineage(code_core::session::LineageCommand::Close), cx));
    assert!(f.view.read_with(&v, |r, _| r.session().state().lineage().is_none() && r.session().state().result_tab().is_none()));
    unchanged(cx, &f, &root);
}
