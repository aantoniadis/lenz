//! A trace and the code: what it lights and says at the ends of the lines, the code it opens beside it, and how it goes before
//! there is an answer. Its canvas is in [`super::canvas`]. A scripted Agent answers; no file changes.
use super::*;
use super::canvas::{canvas, canvases, mark, press};
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};

pub(super) fn lineage_fixture(cx: &mut TestAppContext) -> (Fixture, std::path::PathBuf) {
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

pub(super) fn opened(cx: &mut TestAppContext, f: &Fixture, name: &str) {
    let name = name.to_owned();
    settle(cx, f, move |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with(&name)));
}

pub(super) fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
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
fn gui_a_trace_lights_every_row_of_its_stops_line_and_follows_edits(cx: &mut TestAppContext) {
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

/// What a trace leaves in the code: the value chips at the ends of the lines, and the line of the stop the user is on.
#[gpui::test]
fn gui_a_trace_marks_the_lines_of_its_stops_until_its_tab_closes(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(900.0)));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    back(cx, &f, "cart.rb");
    for _ in 0..2 { draw(&mut v); }
    let (chips, pointer) = f.view.read_with(&v, |r, _| r.lineage_painted());
    assert_eq!(chips.iter().map(|(line, text, _)| (*line, text.as_str())).collect::<Vec<_>>(), vec![(1, "e.g. qty = \"3\""), (2, "e.g. count = 3"), (3, "e.g. count = 3")]);
    assert_eq!(pointer, Some((0, 3)));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [(3, None, true)]);
    assert!(chips[0].2 == chips[1].2 && chips[1].2 != chips[2].2, "the asked one is lit: {chips:?}");
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.result_keys()), "and back by the command");
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |r| r.session().state().loading().is_none());
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted()), (vec![], None));
    unchanged(cx, &f, &root);
}

/// Beside its code: the step's file opens in the other pane, and a press in either gives it the keys.
#[gpui::test]
fn gui_a_trace_stays_beside_the_code_it_opens_in_a_split_window(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1300.0), px(800.0)));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| l.graph.is_some()));
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Split(Split::Columns), cx));
    settle(cx, &f, |r| r.session().state().loading().is_none());
    draw(&mut v);
    let l = canvas(&mut v, &f);
    assert!(f.view.read_with(&v, |r, _| r.session().state().shown(1).is_some_and(|t| t.is_result()) && l.bounds.left() >= px(r.split_at)), "{:?}", l.bounds);
    v.simulate_click(mark(&l, 0), Modifiers::default());
    v.simulate_keystrokes("enter");
    opened(cx, &f, "orders.rb");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.result_keys() && r.session().state().focused_pane() == 0) && !canvas(&mut v, &f).focused, "the code has the keys, the canvas still shows");
    // Its line is lit beside the result, with the pointer.
    for _ in 0..2 { draw(&mut v); }
    assert_eq!(f.view.read_with(&v, |r, _| r.lineage_painted().1), Some((0, 2)));
    let at = mark(&canvas(&mut v, &f), 1);
    v.simulate_click(at, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.result_keys() && r.session().state().canvas().unwrap().at() == 1));
    unchanged(cx, &f, &root);
}

/// Before its answer the tab says what the Agent does, with Cancel; afterwards why there is none. It fits any window.
#[gpui::test]
fn gui_a_trace_tells_how_it_goes_and_why_it_ended_in_both_themes(cx: &mut TestAppContext) {
    let (f, root) = lineage_fixture(cx);
    let agent = std::sync::Arc::new(ScriptedAgent { answers: vec![answer()], hold: std::sync::atomic::AtomicBool::new(true), ..Default::default() });
    f.view.update(cx, |r, _| r.session.set_lineage_env(agent.clone(), None));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(600.0)));
    choose_menu_command(&mut v, &f, CommandId::LineageCameFrom);
    settle(cx, &f, |r| r.session().state().lineage().is_some_and(|l| matches!(l.status, code_core::agent::lineage::Status::Asking { .. })));
    let l = canvas(&mut v, &f);
    assert_eq!((l.title(), l.said()), ("Where did count come from?".to_owned(), vec![]));
    assert!(l.told().first().is_some_and(|t| t.contains("local")) && l.told().get(1).is_some_and(|t| t.ends_with(" s")), "{:?}", l.told());
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(420.0, 420.0), (180.0, 140.0), (1.0, 1.0), (1000.0, 600.0)] {
            v.simulate_resize(size(px(w), px(h)));
            for l in canvases(&mut v, &f) { assert!(l.bounds.bottom() <= px(h) && l.body.bottom() <= l.bounds.bottom() && l.body.size.height >= l.bounds.size.height / 3.0, "{w}x{h}: {:?} {:?}", l.bounds, l.body); }
        }
    }
    press(&mut v, &f, CommandId::CancelLineage);
    agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    let l = canvas(&mut v, &f);
    assert_eq!((l.told().first().map(String::as_str), l.button(CommandId::CancelLineage)), (Some("Cancelled"), None));
    unchanged(cx, &f, &root);
}
