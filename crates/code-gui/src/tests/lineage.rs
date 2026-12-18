//! Lineage through real keys, clicks and the wheel: asked from the command menu, the diagram's boxes and its Verified
//! and Claimed wires, Replay's controls, the gutter pointer and the value chips, narrow and tiny windows in both theme
//! kinds, and dismissal. A scripted Agent answers; no file changes.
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
    settle(cx, f, |v| v.session().state().loading().is_none());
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
fn gui_lineage_asks_from_the_menu_draws_the_diagram_and_replays_by_keys_and_clicks(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.lineage_layout().is_none()), "nothing shows before a question");
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.lineage_focus), "the pane takes the keys");
    let l = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert_eq!(l.title, "Where did count come from?");
    assert_eq!(l.plan.status, Some(("Step 4 of 4".into(), false)), "the asked value is selected");
    assert_eq!(l.plan.crumb.map(|(_, c)| c).as_deref(), Some("came from: params[:qty] → qty → count → count"));
    assert_eq!(l.narration.map(|(_, n)| (n.badge, n.name, n.rows)), Some((Badge::Claimed, "count".into(), vec!["Doubled into the total.".into()])));
    let boxes: Vec<_> = l.cards.iter().map(|c| (c.node, c.name.clone(), c.bounds)).collect();
    assert_eq!(l.cards.iter().map(|c| (c.what.as_deref().unwrap(), c.name.as_str(), c.value.as_ref().unwrap().0.as_str())).collect::<Vec<_>>(),
        [("source · request", "params[:qty]", "\"3\""), ("transform", "qty", "\"3\""), ("transform", "count", "3"), ("you asked here", "count", "3")]);
    assert_eq!(l.wires.iter().map(|w| (w.verified, w.label)).collect::<Vec<_>>(), [(true, Some("passed")), (true, Some("assigned")), (false, Some("renamed"))], "a wire per edge, named, dashed unless Lenz confirms it");
    assert!(boxes.windows(2).all(|w| w[0].2.left() < w[1].2.left()), "the values flow left to right: {boxes:?}");
    for (_, _, b) in &boxes { assert!(b.top() >= l.body.top() && b.bottom() <= l.body.bottom(), "{b:?} in {:?}", l.body); }
    // The value chips at the ends of cart.rb's lines.
    let (chips, pointer) = f.view.read_with(&v, |r, _| r.lineage_painted());
    assert_eq!(chips.iter().map(|(line, text, _)| (*line, text.as_str())).collect::<Vec<_>>(),
        vec![(1, "e.g. qty = \"3\""), (2, "e.g. count = 3"), (3, "e.g. count = 3")]);
    // The asked step's line is lit, with the pointer, in the diagram too; its chip is told from the lit row.
    assert_eq!(pointer, Some((0, 3)));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [(3, None, true)]);
    assert!(chips[0].2 == chips[1].2 && chips[1].2 != chips[2].2, "{chips:?}");

    // Typing goes to the pane, never into the document.
    v.simulate_keystrokes("x y");
    unchanged(cx, &f, &root);

    // The pointer over a card raises it; a click on the origin's opens orders.rb at its line.
    let origin = boxes.iter().find(|(n, ..)| *n == 0).map(|(_, _, b)| b.center()).unwrap();
    v.simulate_mouse_move(origin, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| (r.agent_hover, r.pointer())), (Some(boxes[0].2), Some(gpui::CursorStyle::PointingHand)));
    v.simulate_click(origin, Modifiers::default());
    opened(cx, &f, "orders.rb");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().lineage().and_then(|l| l.selected)), Some(0));
    // Right steps in the diagram too, and the cards stay where they are.
    v.simulate_keystrokes("right");
    opened(cx, &f, "cart.rb");
    draw(&mut v);
    let now = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert_eq!(now.plan.status, Some(("Step 2 of 4".into(), false)));
    assert_eq!(now.cards.iter().map(|c| c.bounds).collect::<Vec<_>>(), boxes.iter().map(|b| b.2).collect::<Vec<_>>());
    v.simulate_keystrokes("left");
    opened(cx, &f, "orders.rb");

    // r: Replay, the pointer in the gutter, the list of steps; Down, End then Up, Right and Left.
    v.simulate_keystrokes("r");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().lineage().map(|l| l.view)), Some(View::Replay));
    opened(cx, &f, "orders.rb");
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted().1), Some((0, 2)), "the pointer at line 3");
    let said = |parts: &[(String, Part)]| parts.iter().map(|(t, _)| t.as_str()).collect::<String>();
    let l = f.view.update(&mut v, |r, _| r.lineage_layout().unwrap());
    assert!(said(&l.rows[0].parts).starts_with("▶  1. params[:qty]  \"3\"") && !l.rows[0].recedes && l.rows[1].recedes);
    assert_eq!(l.plan.status, Some(("Step 1 of 4".into(), false)));
    assert_eq!(l.ledger.iter().map(|e| said(&e.parts())).collect::<Vec<_>>(), ["▸ params[:qty]  \"3\"  source · request"], "the values so far");
    v.simulate_keystrokes("down");
    opened(cx, &f, "cart.rb");
    assert_eq!(step(&mut v, &f), Some(1));
    v.simulate_keystrokes("end");
    assert_eq!(step(&mut v, &f), Some(3));
    v.simulate_keystrokes("up");
    assert_eq!(step(&mut v, &f), Some(2));
    v.simulate_keystrokes("right");
    assert_eq!(step(&mut v, &f), Some(3));
    v.simulate_keystrokes("left");
    assert_eq!(step(&mut v, &f), Some(2));
    draw(&mut v);
    let first = button(&mut v, &f, CommandId::LineageFirst);
    v.simulate_click(first, Modifiers::default());
    opened(cx, &f, "orders.rb");
    assert_eq!(step(&mut v, &f), Some(0));
    draw(&mut v);
    let next = button(&mut v, &f, CommandId::LineageNext);
    v.simulate_click(next, Modifiers::default());
    assert_eq!(step(&mut v, &f), Some(1));
    draw(&mut v);
    let row = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); gpui::point(l.body.left() + px(20.0), l.body.top() + px(line_h() * 3.5)) });
    v.simulate_click(row, Modifiers::default());
    assert_eq!(step(&mut v, &f), Some(3), "the fourth row");
    // A value so far leads to the step that gave it.
    let value = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); assert_eq!(l.ledger.len(), 3, "count is one value"); gpui::point(px(l.divider.unwrap() + 30.0), l.body.top() + px(line_h() * 1.5)) });
    v.simulate_click(value, Modifiers::default());
    assert_eq!(step(&mut v, &f), Some(1));
    draw(&mut v);
    let diagram = button(&mut v, &f, CommandId::LineageReplay);
    v.simulate_click(diagram, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().lineage().map(|l| l.view)), Some(View::Diagram));

    // Escape in the pane closes the Lineage; the chips and the pane go.
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.session().state().lineage().is_none() && r.lineage_layout().is_none() && !r.lineage_focus));
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted()), (vec![], None));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_lineage_pane_fits_narrow_and_tiny_windows_in_both_themes_and_clamps_its_scroll(cx: &mut TestAppContext) {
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
            v.simulate_keystrokes("end up");
            draw(&mut v);
            f.view.update(&mut v, |r, _| if let Some(l) = r.lineage_layout() {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
                assert!(l.start <= l.count.saturating_sub(l.visible), "{w}x{h}: scroll {} of {}", l.start, l.count);
                if w < 500.0 { assert!(l.cards.is_empty(), "a narrow window shows the tree, not the diagram"); }
                assert!(f32::from(l.body.bottom()) <= h && l.body.size.height >= px(line_h() * 0.9), "{w}x{h}: the body keeps a row");
            });
        }
    }
    // A short pane: the wheel stops at the last row and the first.
    v.simulate_resize(size(px(300.0), px(330.0)));
    draw(&mut v);
    let (at, count, visible) = f.view.update(&mut v, |r, _| { let l = r.lineage_layout().unwrap(); (l.body.center(), l.count, l.visible) });
    assert!(count > visible, "{count} rows, {visible} shown");
    for _ in 0..10 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_scroll), count - visible);
    for _ in 0..10 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_scroll), 0);
    // Dismissed at a tiny size by the menu's Close Lineage.
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Lineage(code_core::session::LineageCommand::Close), cx));
    assert!(f.view.read_with(&v, |r, _| r.session().state().lineage().is_none()));
    unchanged(cx, &f, &root);
}
