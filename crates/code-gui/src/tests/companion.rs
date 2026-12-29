//! A Claude Code in the window's terminal, played by a stand-in over the real port: its item in the status bar, and what the
//! user asks it about by the key and from both menus. No file changes.
use super::*;
use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
use serde_json::Value;
use std::path::PathBuf;

/// `files` in a project with `open` in front and AI Features on: nothing is connected yet.
fn project_with(cx: &mut TestAppContext, files: &[(&str, &str)], open: &'static str) -> (Fixture, PathBuf) {
    let f = fixture(cx, None);
    let dir = f.dir.path().canonicalize().unwrap();
    let (root, runtime) = (dir.join("shop"), dir.join("run"));
    for dir in [&root, &runtime] { std::fs::create_dir_all(dir).unwrap(); }
    for (name, text) in files { std::fs::write(root.join(name), text).unwrap(); }
    let (opened, file) = (root.clone(), root.join(open));
    cx.update(|cx| f.view.update(cx, |r, cx| {
        r.session.set_claude_folders(ClaudeFolders { claude: None, runtime });
        r.dispatch(Command::OpenRoot(opened), cx);
        r.dispatch(Command::OpenRetained(file), cx);
    }));
    settle(cx, &f, active_is(open));
    settle(cx, &f, scanned);
    (f, root)
}

fn connects(cx: &mut TestAppContext, f: &Fixture) -> StandInClaude {
    let claude = StandInClaude::start(&f.view.read_with(cx, |r, _| r.session().claude_env_for_test()), 7).unwrap();
    settle(cx, f, |r| r.session().claude_status() == Some(ClaudeStatus::Ready("Claude")));
    claude
}

/// The same with a Claude Code connected.
pub(super) fn with_claude(cx: &mut TestAppContext, files: &[(&str, &str)], open: &'static str) -> (Fixture, PathBuf, StandInClaude) {
    let (f, root) = project_with(cx, files, open);
    let claude = connects(cx, &f);
    (f, root, claude)
}

/// A program that waits for what it is given, to start in the place of an installed agent.
fn program(root: &std::path::Path, name: &str) -> PathBuf {
    let program = root.with_file_name(name);
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    program
}

/// The agents' panel where the Terminal panel is.
fn at_the_bottom(cx: &mut TestAppContext, f: &Fixture) {
    f.view.update(cx, |r, cx| r.dispatch(Command::SetLayout(code_core::session::Layout { agent_side: Some(Side::Bottom), ..r.session.state().layout() }), cx));
}

/// Draws until `done`, as what the terminals' programs do arrives.
#[track_caller]
fn draw_until(v: &mut VisualTestContext, f: &Fixture, done: impl Fn(&ReaderView) -> bool) {
    for _ in 0..1000 {
        v.run_until_parked();
        f.view.update(v, |r, cx| r.poll(cx));
        draw(v);
        if f.view.read_with(v, |r, _| done(r)) { return; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("timed out: {}", f.view.read_with(v, |r, _| r.status()));
}

/// Each program has the size of its own panel.
fn fits(r: &ReaderView) -> bool {
    Panel::ALL.iter().all(|p| r.session().state().terminal().view(*p).active().is_none_or(|t| t.frame().zip(r.terminal_layout(*p))
        .is_some_and(|(frame, l)| frame.columns == r.columns(f32::from(l.grid.size.width)) && frame.rows == (f32::from(l.grid.size.height) / line_h()) as usize)))
}

fn agent_says(r: &ReaderView, text: &str) -> bool {
    r.session().state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains(text))
}

/// What Claude draws, while the window goes on working.
pub(super) fn shows(cx: &mut TestAppContext, f: &Fixture, claude: &mut StandInClaude, canvas: &Value) {
    let (said, refused) = std::thread::scope(|threads| {
        let showing = threads.spawn(|| claude.show(canvas).unwrap());
        settle(cx, f, |_| showing.is_finished());
        showing.join().unwrap()
    });
    assert!(!refused, "{said}");
}

#[gpui::test]
fn gui_the_claude_item_says_how_it_stands_and_goes_to_the_terminal(cx: &mut TestAppContext) {
    let (f, _) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(500.0)));
    draw(&mut v);
    let item = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.status_item(frame::Slot::Claude).map(|(b, _)| (b, r.session().claude_status().unwrap())));
    assert_eq!(item(&mut v).map(|(_, status)| status), Some(ClaudeStatus::NotConnected));
    let _claude = connects(&mut v, &f);
    v.simulate_resize(size(px(700.0), px(500.0)));
    draw(&mut v);
    let (button, status) = item(&mut v).unwrap();
    assert!(status == ClaudeStatus::Ready("Claude") && f.view.read_with(&v, |r, _| r.modal.is_none()), "it connects without a question");

    // A click goes to the agents' panel; in a narrow window the item makes room before any other.
    v.simulate_click(point(button.left() + px(2.0), button.top() + px(2.0)), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().view(Panel::Agents).shown()));
    v.simulate_resize(size(px(320.0), px(400.0)));
    draw(&mut v);
    assert_eq!(item(&mut v), None);
    assert!(f.view.read_with(&v, |r, _| r.status_item(frame::Slot::Terminal).is_some()));
}

/// The agents' panel beside the Terminal panel: started from its own button, each with its own grid, keys and buttons.
#[gpui::test]
fn gui_the_agent_panel_stands_beside_the_terminal(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    f.view.update(cx, |r, _| r.session.set_claude_program(program(&root, "my-claude")));
    at_the_bottom(cx, &f);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    let bounds = |v: &VisualTestContext| f.view.read_with(v, |r, _| [Panel::Shells, Panel::Agents].map(|p| r.terminal_layout(p).map(|l| l.bounds)));
    let keys = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let t = r.session().state().terminal(); t.focused().then(|| t.panel()) });
    let button = |v: &VisualTestContext, panel, id| f.view.read_with(v, |r, _| r.terminal_layout(panel).unwrap().buttons.iter().find(|b| b.1 == id).unwrap().0.center());

    // The status item opens it, empty, with the button that starts one; the keys stay in the file.
    let item = f.view.read_with(&v, |r, _| r.status_item(frame::Slot::Claude)).unwrap().0.center();
    v.simulate_click(item, Modifiers::default()); draw(&mut v);
    assert!(bounds(&v)[0].is_none() && bounds(&v)[1].unwrap().size.width == px(1200.0));
    assert_eq!(keys(&v), None);
    // With a shell beside it, its heading's buttons that are off do nothing to the shell.
    v.simulate_keystrokes("ctrl-alt-t"); draw(&mut v);
    v.simulate_click(button(&v, Panel::Agents, CommandId::StopTerminal), Modifiers::default()); draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().terminal().view(Panel::Shells).tabs().count() == 1));
    let start = f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Agents).unwrap().start[0]);
    assert_eq!(start.1, CommandId::StartClaudeCode);
    v.simulate_mouse_move(start.0.center(), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.terminal_ui.hot), Some(CommandId::StartClaudeCode));
    f.view.update(&mut v, |r, _| r.modal = Some(Modal::Commands { at: 0 }));
    v.simulate_click(start.0.center(), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().view(Panel::Agents).active().is_none()), "a dialog keeps the click");
    f.view.update(&mut v, |r, _| r.modal = None);
    v.simulate_click(start.0.center(), Modifiers::default());
    v.simulate_keystrokes("ctrl-alt-t"); draw(&mut v);
    draw_until(&mut v, &f, |r| [Panel::Shells, Panel::Agents].iter().all(|p| r.session().state().terminal().view(*p).active().is_some()) && fits(r));
    let [shells, agents] = bounds(&v).map(Option::unwrap);
    assert_eq!((shells.left(), shells.right(), agents.right(), shells.top()), (px(0.0), agents.left(), px(1200.0), agents.top()));
    let names = f.view.read_with(&v, |r, _| [Panel::Shells, Panel::Agents].map(|p| r.terminal_layout(p).unwrap().tabs.iter().map(|t| t.2.clone()).collect::<Vec<_>>()));
    assert_eq!(names, [vec!["Terminal 1".to_owned()], vec!["Claude Code".to_owned()]]);

    // The pointer over the agent leaves the keys in the shell; a click takes them there.
    assert_eq!(keys(&v), Some(Panel::Shells));
    v.simulate_mouse_move(agents.center(), None, Modifiers::default());
    v.simulate_event(ScrollEvent { position: agents.center(), delta: ScrollDelta::Lines(point(0.0, 2.0)), ..Default::default() });
    assert_eq!(keys(&v), Some(Panel::Shells));
    v.simulate_click(agents.center(), Modifiers::default());
    assert_eq!(keys(&v), Some(Panel::Agents));
    v.simulate_keystrokes("h i");
    drop(v);
    settle(cx, &f, |r| agent_says(r, "hi"));

    // A narrow window shows the one used last; a wide one shows both again.
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(500.0), px(700.0))); draw(&mut v);
    assert!(bounds(&v)[0].is_none() && bounds(&v)[1].unwrap().size.width == px(500.0));
    v.simulate_keystrokes("ctrl-alt-t"); draw(&mut v);
    assert!(bounds(&v)[0].is_some() && bounds(&v)[1].is_none());
    for (w, h) in [(180.0, 140.0), (1.0, 1.0), (1200.0, 700.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
    assert!(bounds(&v).iter().all(Option::is_some));

    // A heading's button is for its own panel, whoever has the keys.
    v.simulate_click(button(&v, Panel::Agents, CommandId::StopTerminal), Modifiers::default()); draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().prompt().unwrap().text.starts_with("Claude Code in ")));
    v.simulate_keystrokes("escape");
    v.simulate_click(button(&v, Panel::Shells, CommandId::ShowTerminal), Modifiers::default()); draw(&mut v);
    assert!(bounds(&v)[0].is_none() && bounds(&v)[1].unwrap().size.width == px(1200.0));

    // Without AI Features there is no such panel: the agent goes on in the Terminal panel.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetAiFeatures(false), cx)); draw(&mut v);
    assert!(bounds(&v)[0].is_some() && bounds(&v)[1].is_none());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().active().unwrap().label() == "Claude Code" && super::terminal::source_text(r) == "one\n"));
}

/// The agents' panel at the right, at the left and back at the bottom: the files, their bars and the Terminal panel get the rest.
#[gpui::test]
fn gui_the_agent_panel_stands_at_the_side_it_is_moved_to(cx: &mut TestAppContext) {
    use gpui::InputEvent;
    let many: Vec<String> = (0..60).map(|n| format!("item{n:02}.txt")).collect();
    let files: Vec<(&str, &str)> = std::iter::once(("cart.txt", "one\ntwo\nthree\nfour\n")).chain(many.iter().map(|name| (name.as_str(), "x\n"))).collect();
    let (f, root) = project_with(cx, &files, "cart.txt");
    f.view.update(cx, |r, _| r.session.set_claude_program(program(&root, "my-claude")));
    let mut v = visual(cx, &f);
    let (w, h) = (1500.0, 700.0);
    v.simulate_resize(size(px(w), px(h))); draw(&mut v);
    let run = |v: &mut VisualTestContext, id| { f.view.update_in(v, |r, window, cx| r.run(id, window, cx)); draw(v); };
    // Everything here is in the window's own coordinates, as the pointer is.
    let bounds = |v: &VisualTestContext, p| f.view.read_with(v, |r, _| r.terminal_layout(p).map(|l| r.global(l.bounds)));
    let grid = |v: &VisualTestContext, p| f.view.read_with(v, |r, _| r.global(r.terminal_layout(p).unwrap().grid));
    let text = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.global(r.panes[0].text));
    let button = |v: &VisualTestContext, id| f.view.read_with(v, |r, _| r.global(r.terminal_layout(Panel::Agents).unwrap().buttons.iter().find(|b| b.1 == id).unwrap().0).center());
    let keys = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let t = r.session().state().terminal(); t.focused().then(|| t.panel()) });
    let columns = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.columns(f32::from(r.terminal_layout(Panel::Agents).unwrap().grid.size.width)));
    let saved = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.session().state().layout());

    // At the right at first, a third of the width and the whole height; the file reaches the status bar.
    run(&mut v, CommandId::StartClaudeCode);
    draw_until(&mut v, &f, |r| r.session().state().terminal().view(Panel::Agents).active().is_some_and(|t| t.frame().is_some()) && fits(r));
    let window = f.view.read_with(&v, |r, _| r.columns(w));
    let before = bounds(&v, Panel::Agents).unwrap();
    assert_eq!((before.top(), before.right(), before.bottom(), columns(&v)), (px(0.0), px(w), px(h), window / 3));
    let files = |r: &ReaderView| (r.width, r.body_bottom(), r.terminal_height());
    assert_eq!(f.view.read_with(&v, |r, _| files(r)), (f32::from(before.left()), h - f.view.read_with(&v, |r, _| r.status_h()), 0.0));
    assert!(f.view.read_with(&v, |r, _| r.session().disabled(CommandId::TallerTerminal).is_some()));

    // Its heading is as high as the toolbar beside it.
    assert!(f.view.read_with(&v, |r, _| { let l = r.terminal_layout(Panel::Agents).unwrap(); f32::from(l.grid.top()) == toolbar_h() && l.buttons.iter().all(|b| f32::from(b.0.bottom()) == toolbar_h()) }));

    // The Terminal panel has the bottom for itself, and its edge drags only its own height.
    v.simulate_keystrokes("ctrl-alt-t");
    draw_until(&mut v, &f, |r| r.session().state().terminal().view(Panel::Shells).active().is_some_and(|t| t.frame().is_some()) && fits(r));
    let shells = bounds(&v, Panel::Shells).unwrap();
    assert_eq!((shells.left(), shells.right(), bounds(&v, Panel::Agents)), (px(0.0), before.left(), Some(before)));
    drag(&mut v, (300.0, f32::from(shells.top()) + 1.0), (300.0, f32::from(shells.top()) - 80.0));
    assert!(bounds(&v, Panel::Shells).unwrap().size.height > shells.size.height && bounds(&v, Panel::Agents) == Some(before));
    assert_eq!(saved(&v).agent_side, None);

    // The button of its heading opens the three places under it, inside the window; left is one of them.
    let at = button(&v, CommandId::MoveAgentPanel);
    v.simulate_click(at, Modifiers::default()); draw(&mut v);
    let (menu, row) = f.view.read_with(&v, |r, _| (r.global(r.context_bounds().unwrap()), r.context_row_y("Move Agent Panel Left").unwrap()));
    assert!(menu.left() >= px(0.0) && menu.right() <= px(w) && menu.left() > before.left() && (menu.right() - at.x).abs() < px(40.0), "{menu:?} for {at:?}");
    assert!(f.view.read_with(&v, |r, _| matches!(&r.modal, Some(Modal::Context { entries, .. }) if *entries == r.session().agent_side_menu())));
    // The menu keeps a click from the panel behind it.
    assert_eq!(keys(&v), Some(Panel::Agents));
    run(&mut v, CommandId::FocusEditor);
    f.view.update(&mut v, |r, _| r.modal = Some(Modal::Commands { at: 0 })); draw(&mut v);
    v.simulate_click(before.bottom_right() - point(px(20.0), px(20.0)), Modifiers::default()); draw(&mut v);
    assert!(keys(&v).is_none() && f.view.read_with(&v, |r, _| r.modal.is_none()));
    v.simulate_click(at, Modifiers::default()); draw(&mut v);
    v.simulate_click(point(menu.center().x, px(row + 3.0)), Modifiers::default());
    draw_until(&mut v, &f, fits);
    let left = bounds(&v, Panel::Agents).unwrap();
    assert_eq!((left.left(), left.top(), left.size), (px(0.0), px(0.0), before.size));
    let shells = bounds(&v, Panel::Shells).unwrap();
    assert_eq!((shells.left(), shells.right()), (left.right(), px(w)));
    // The Terminal panel's edge ends where its panel does: at its height the agent's cells are cells.
    v.simulate_mouse_down(point(px(60.0), shells.top() + px(1.0)), MouseButton::Left, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.drag.is_none()));
    v.simulate_mouse_up(point(px(60.0), shells.top() + px(1.0)), MouseButton::Left, Modifiers::default());

    // There, the text, the explorer's edge, the menu button and the wheel are where they are drawn.
    let of = text(&v);
    assert!(of.left() > left.right() && of.right() <= px(w));
    let gutter = f.view.read_with(&v, |r, _| r.panes[0].gutter());
    v.simulate_click(point(of.left() + px(gutter + 5.0), of.top() + px(line_h() * 2.5)), Modifiers::default()); draw(&mut v);
    assert_eq!((keys(&v), f.view.read_with(&v, |r, _| r.session().status_position())), (None, "3:1".into()));
    // A letter and its undo: the input method asks about the caret after typing.
    f.view.update(&mut v, |r, _| r.enable_draft_input_for_test());
    v.simulate_keystrokes("z ctrl-z"); draw(&mut v);
    let caret = ime_handler(&f, &mut v).bounds_for_range(8..8).unwrap();
    assert!(of.contains(&caret.origin) && caret.left() > left.right(), "{caret:?}");
    let sidebar = f.view.read_with(&v, |r, _| r.sidebar_w);
    let edge = f32::from(left.right()) + sidebar;
    drag(&mut v, (edge, 200.0), (edge + 40.0, 200.0));
    assert_eq!((f.view.read_with(&v, |r, _| r.sidebar_w), saved(&v).agent_side), (sidebar + 40.0, Some(Side::Left)));
    let scroll = |v: &mut VisualTestContext, position| { v.simulate_event(ScrollEvent { position, delta: ScrollDelta::Lines(point(0.0, -3.0)), ..Default::default() }); draw(v); f.view.read_with(v, |r, _| r.tree_scroll) };
    assert_eq!(scroll(&mut v, point(px(60.0), px(200.0))), 0);
    assert!(scroll(&mut v, point(left.right() + px(60.0), px(200.0))) > 0);
    let menu = f.view.read_with(&v, |r, _| r.global(r.app_menu_button()));
    assert!(menu.left() >= left.right());
    v.simulate_click(menu.center(), Modifiers::default()); draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::AppMenu { .. }))));
    v.simulate_keystrokes("escape");

    // Keys, the input method's place and a dropped file go to the agent there.
    let cells = grid(&v, Panel::Agents);
    v.simulate_click(cells.center(), Modifiers::default());
    v.simulate_keystrokes("h i");
    draw_until(&mut v, &f, |r| agent_says(r, "hi"));
    let caret = ime_handler(&f, &mut v).bounds_for_range(0..0).unwrap();
    assert!(cells.contains(&caret.origin) && caret.left() > cells.left(), "{caret:?}");
    run(&mut v, CommandId::FocusEditor);
    let (file, at) = (root.join("item07.txt"), cells.center());
    v.update(|window, cx| {
        window.dispatch_event(gpui::FileDropEvent::Entered { position: at, paths: gpui::ExternalPaths([file].into_iter().collect()) }.to_platform_input(), cx);
        window.dispatch_event(gpui::FileDropEvent::Submit { position: at }.to_platform_input(), cx);
    });
    draw_until(&mut v, &f, |r| agent_says(r, "item07.txt"));
    assert_eq!(keys(&v), Some(Panel::Agents));

    // Its edge drags, as far as both parts keep room; a press that moves nothing remembers nothing.
    let edge = |v: &VisualTestContext| f32::from(bounds(v, Panel::Agents).unwrap().right()) - 2.0;
    let share = saved(&v).agent_permille;
    let (x, char_w) = (edge(&v), f.view.read_with(&v, |r, _| r.char_w));
    v.simulate_mouse_move(point(px(x), px(300.0)), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::ResizeLeftRight));
    v.simulate_click(point(px(x), px(300.0)), Modifiers::default()); draw(&mut v);
    assert_eq!((saved(&v).agent_permille, share), (None, None));
    for (to, wanted) in [(x + 10.0 * char_w, window / 3 + 10), (2.0, 30), (w - 1.0, window - 40), (50.0 * char_w, 50)] {
        let from = edge(&v);
        drag(&mut v, (from, 300.0), (to, 300.0));
        assert!(columns(&v).abs_diff(wanted) <= 1, "to {to}: {} for {wanted}", columns(&v));
    }
    assert!(saved(&v).agent_permille.is_some() && f.view.read_with(&v, |r, _| r.drag.is_none() && r.agent_drag.is_none()));
    draw_until(&mut v, &f, fits);
    let kept = columns(&v);
    run(&mut v, CommandId::AgentPanelRight);
    let right = bounds(&v, Panel::Agents).unwrap();
    assert_eq!((columns(&v), right.right()), (kept, px(w)));
    drag(&mut v, (f32::from(right.left()) + 2.0, 300.0), (f32::from(right.left()) + 2.0 - 10.0 * char_w, 300.0));
    assert_eq!(columns(&v), kept + 10);
    run(&mut v, CommandId::NarrowAgentPanel);
    assert_eq!(columns(&v), kept + 6);
    // A dialog that opens while the edge is held ends the drag.
    let from = f32::from(bounds(&v, Panel::Agents).unwrap().left()) + 2.0;
    let hold = |v: &mut VisualTestContext, to: f32| {
        v.simulate_mouse_down(point(px(from), px(300.0)), MouseButton::Left, Modifiers::default());
        v.simulate_mouse_move(point(px(to), px(300.0)), MouseButton::Left, Modifiers::default());
    };
    hold(&mut v, from - 100.0);
    f.view.update(&mut v, |r, _| r.modal = Some(Modal::Commands { at: 0 }));
    v.simulate_mouse_move(point(px(from - 120.0), px(300.0)), MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(point(px(from - 120.0), px(300.0)), MouseButton::Left, Modifiers::default());
    f.view.update(&mut v, |r, _| r.modal = None); draw(&mut v);
    assert_eq!(columns(&v), kept + 6);

    // Too narrow for a side: the bottom, where the one used last shows. A window made smaller while the edge is held too.
    hold(&mut v, from - 100.0);
    let narrow = 90.0 * char_w;
    v.simulate_resize(size(px(narrow), px(h))); draw(&mut v);
    v.simulate_mouse_move(point(px(200.0), px(300.0)), MouseButton::Left, Modifiers::default());
    v.simulate_mouse_up(point(px(200.0), px(300.0)), MouseButton::Left, Modifiers::default()); draw(&mut v);
    let low = bounds(&v, Panel::Agents).unwrap();
    assert!((low.left(), low.right()) == (px(0.0), px(narrow)) && low.top() > px(100.0) && bounds(&v, Panel::Shells).is_none(), "{low:?}");
    for side in [CommandId::AgentPanelLeft, CommandId::AgentPanelRight] {
        run(&mut v, side);
        for (w, h) in [(w, 60.0), (w, 20.0), (w, 1.0), (101.0 * char_w, 80.0), (180.0, 140.0), (1.0, 1.0), (w, h)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
        assert_eq!((bounds(&v, Panel::Agents).unwrap().size.height, columns(&v)), (px(h), kept + 6));
    }
    run(&mut v, CommandId::AgentPanelBottom);
    let (shells, agents) = (bounds(&v, Panel::Shells).unwrap(), bounds(&v, Panel::Agents).unwrap());
    assert_eq!((shells.left(), shells.right(), agents.right(), shells.top(), shells.bottom()), (px(0.0), agents.left(), px(w), agents.top(), agents.bottom()));
    draw_until(&mut v, &f, fits);
    run(&mut v, CommandId::AgentPanelLeft);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetAiFeatures(false), cx)); draw(&mut v);
    assert_eq!((bounds(&v, Panel::Agents), bounds(&v, Panel::Shells).unwrap().size.width, f.view.read_with(&v, |r, _| r.width)), (None, px(w), w));
    assert_eq!(std::fs::read_to_string(root.join("cart.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
}

/// Two projects side by side in one window, with the panel at the left of one and at the right of the other: each within its own
/// column, and a click goes where it is painted.
#[gpui::test]
fn gui_the_agent_panel_stands_in_its_own_project(cx: &mut TestAppContext) {
    let f = fixture_setup(cx, Some(("alpha.txt", b"one\ntwo\nthree\n")), &[], true);
    settle(cx, &f, active_is("alpha.txt"));
    let host = f.window.downcast::<ProjectsWindow>().unwrap();
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(2600.0), px(600.0))); draw(&mut v);
    choose_menu_command(&mut v, &f, CommandId::NewProjectTab);
    cx.run_until_parked();
    let mut v = VisualTestContext::from_window(f.window, cx); draw(&mut v);
    let views = host.update(&mut v, |h, _, _| h.views().to_vec()).unwrap();
    let toggle = v.debug_bounds("project-layout").unwrap();
    v.simulate_click(toggle.center(), Modifiers::default()); draw(&mut v);
    for (at, (view, side)) in views.iter().zip([CommandId::AgentPanelLeft, CommandId::AgentPanelRight]).enumerate() {
        let runtime = f.dir.path().join(format!("run{at}"));
        std::fs::create_dir_all(&runtime).unwrap();
        view.update_in(&mut v, |r, window, cx| {
            r.session.set_claude_folders(ClaudeFolders { claude: None, runtime });
            r.dispatch(Command::SetAiFeatures(true), cx);
            for id in [CommandId::ShowAgentPanel, side] { r.run(id, window, cx); }
        });
        draw(&mut v);
    }
    let columns = host.update(&mut v, |h, _, _| h.columns.clone()).unwrap();
    let panel = |v: &VisualTestContext, at: usize| views[at].read_with(v, |r, _| r.terminal_layout(Panel::Agents).map(|l| r.global(l.bounds)));
    let [left, right] = [0, 1].map(|at| panel(&v, at).unwrap());
    assert_eq!((left.origin, left.bottom(), right.origin.y, right.bottom_right()), (columns[0].1.origin, columns[0].1.bottom(), columns[1].1.top(), columns[1].1.bottom_right()));
    assert!(left.right() < columns[0].1.right() && right.left() > columns[1].1.left());

    let text = views[0].read_with(&v, |r, _| r.global(r.panes[0].text).origin + point(px(r.panes[0].gutter() + 5.0), px(line_h() * 1.5)));
    v.simulate_click(text, Modifiers::default()); draw(&mut v);
    assert_eq!(views[0].read_with(&v, |r, _| r.session().status_position()), "2:1");
    let hide = views[1].read_with(&v, |r, _| r.global(r.terminal_layout(Panel::Agents).unwrap().buttons.iter().find(|b| b.1 == CommandId::ShowAgentPanel).unwrap().0).center());
    v.simulate_click(hide, Modifiers::default()); draw(&mut v);
    assert_eq!((panel(&v, 0), panel(&v, 1)), (Some(left), None));
}

/// A name lit as a link goes out when the pointer leaves it for the panel beside the text.
#[gpui::test]
fn gui_a_link_does_not_stay_lit_behind_the_agent_panel(cx: &mut TestAppContext) {
    let (f, _) = project_with(cx, &[("cart.rs", "fn cart() {}\n")], "cart.rs");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    f.view.update_in(&mut v, |r, window, cx| r.run(CommandId::ShowAgentPanel, window, cx)); draw(&mut v);
    // Lit as a language server's answer lights it.
    f.view.update(&mut v, |r, _| r.link = Some((0, 3..7)));
    let panel = f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Agents).unwrap().bounds.center());
    v.simulate_mouse_move(panel, None, Modifiers::control());
    assert!(f.view.read_with(&v, |r, _| r.link.is_none()));
}

/// The buttons of the heading say what they do under the pointer, and at the left they take a press up to the panel's edge, which
/// drags only below them.
#[gpui::test]
fn gui_the_heading_of_the_agent_panel_names_its_buttons(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    f.view.update(cx, |r, _| r.session.set_claude_program(program(&root, "my-claude")));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    let run = |v: &mut VisualTestContext, id| { f.view.update_in(v, |r, window, cx| r.run(id, window, cx)); draw(v); };
    run(&mut v, CommandId::AgentPanelLeft);
    let buttons = f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Agents).unwrap().buttons.iter().map(|b| (r.global(b.0), b.1)).collect::<Vec<_>>());
    let tip = |v: &mut VisualTestContext, at| { v.simulate_mouse_move(at, None, Modifiers::default()); draw(v); f.view.read_with(v, |r, _| r.run_tooltip()) };
    for (b, id) in &buttons {
        let said = tip(&mut v, b.center()).unwrap();
        assert!(said.starts_with(id.label()), "{said}");
        assert_eq!(f.view.read_with(&v, |r, _| r.session().panel_disabled(Panel::Agents, *id)).is_some(), said.contains(" — "), "{said}");
    }
    assert_eq!(tip(&mut v, point(px(60.0), px(300.0))), None);
    // Nothing of it stays once a button is pressed, or while a dialog is open.
    let hide = buttons.iter().find(|b| b.1 == CommandId::ShowAgentPanel).unwrap().0;
    assert!(tip(&mut v, hide.center()).is_some());
    f.view.update(&mut v, |r, _| r.modal = Some(Modal::Commands { at: 0 })); draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.run_tooltip()), None);
    f.view.update(&mut v, |r, _| r.modal = None); draw(&mut v);
    v.simulate_click(point(hide.right() - px(1.0), hide.center().y), Modifiers::default()); draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Agents).is_none() && r.drag.is_none() && r.run_tooltip().is_none()));
}

/// The panel's side and the width dragged there are the next window's too.
#[gpui::test]
fn gui_the_agent_panel_stands_where_it_stood_after_a_restart(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    let place = |v: &mut VisualTestContext, f: &Fixture, opens| {
        v.simulate_resize(size(px(1500.0), px(700.0)));
        f.view.update_in(v, |r, window, cx| r.run(opens, window, cx)); draw(v);
        f.view.read_with(v, |r, _| r.global(r.terminal_layout(Panel::Agents).unwrap().bounds))
    };
    let mut v = visual(cx, &f);
    let first = place(&mut v, &f, CommandId::AgentPanelLeft);
    let edge = f32::from(first.right()) - 2.0;
    drag(&mut v, (edge, 300.0), (edge + 150.0, 300.0));
    let dragged = f.view.read_with(&v, |r, _| r.global(r.terminal_layout(Panel::Agents).unwrap().bounds));
    assert!((dragged.size.width - first.size.width - px(150.0)).abs() <= px(8.0) && dragged.left() == px(0.0));
    // The width is saved in the background: a session started before that finds the old one.
    let share = f.view.read_with(&v, |r, _| r.session().state().layout().agent_permille).unwrap();
    let settings = (f.make)(true).settings;
    let saved = || serde_json::from_slice::<Value>(&std::fs::read(&settings).ok()?).ok()?["layout"]["agent_permille"].as_u64();
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while saved() != Some(share.into()) {
        assert!(std::time::Instant::now() < until, "saved: {:?}, not {share}", saved());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }

    let view = cx.new(|cx| {
        let mut session = Session::new((f.make)(true));
        session.set_claude_folders(ClaudeFolders { claude: None, runtime: root.with_file_name("run") });
        ReaderView::new(session, None, cx)
    });
    let window = lenz_gpui::testing::window(cx, &view);
    let again = Fixture { view, window: window.into(), ..f };
    let mut v = visual(cx, &again);
    assert_eq!(place(&mut v, &again, CommandId::ShowAgentPanel), dragged);
}

/// At its narrowest the panel's heading still names the agent in front, and why one cannot start stands below its button.
#[gpui::test]
fn gui_the_narrowest_agent_panel_can_be_read(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    f.view.update(cx, |r, _| r.session.set_pi_program(program(&root, "my-pi")));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    let run = |v: &mut VisualTestContext, id| { f.view.update_in(v, |r, window, cx| r.run(id, window, cx)); draw(v); };
    // Over the whole width the reason stands beside its button.
    run(&mut v, CommandId::AgentPanelBottom);
    f.view.read_with(&v, |r, _| {
        let l = r.terminal_layout(Panel::Agents).unwrap();
        let [(at, line)] = &l.reasons[..] else { panic!("{:?}", l.reasons) };
        assert!(Some(line.as_str()) == r.session().disabled(CommandId::StartClaudeCode) && at.x > l.start[0].0.right() && at.y > l.start[0].0.top() && at.y < l.start[0].0.bottom());
    });
    run(&mut v, CommandId::AgentPanelRight);
    let x = f.view.read_with(&v, |r, _| f32::from(r.terminal_layout(Panel::Agents).unwrap().bounds.left()) + 2.0);
    drag(&mut v, (x, 300.0), (1190.0, 300.0));
    f.view.read_with(&v, |r, _| {
        let (l, why) = (r.terminal_layout(Panel::Agents).unwrap(), r.session().disabled(CommandId::StartClaudeCode).unwrap());
        assert_eq!(r.columns(f32::from(l.grid.size.width)), 30);
        assert!(l.reasons.len() > 1 && l.reasons.iter().map(|(_, line)| line.trim()).collect::<Vec<_>>().join(" ") == why, "{:?}", l.reasons);
        // Each line inside the panel, below its own button and above the next.
        let [claude, pi] = [0, 1].map(|at| l.start[at].0);
        for (at, line) in &l.reasons {
            assert!(at.x > l.grid.left() && at.x + px(line.chars().count() as f32 * r.char_w) <= l.grid.right() && at.y >= claude.bottom() && at.y + px(line_h()) <= pi.top(), "{line} at {at:?}");
        }
        assert!(pi.right() <= l.grid.right());
    });
    run(&mut v, CommandId::StartPi);
    f.view.read_with(&v, |r, _| {
        let l = r.terminal_layout(Panel::Agents).unwrap();
        // Plex Sans sets the name 74 px wide; the tests' text system measures it wider.
        let first = l.buttons.iter().map(|(b, ..)| f32::from(b.left())).fold(f32::MAX, f32::min);
        assert!(first - f32::from(l.bounds.left()) >= 94.0, "a tab named Claude Code fits: {first}");
        assert!(l.buttons.len() == 7 && l.buttons.iter().all(|(b, ..)| f32::from(b.size.width) >= 2.0 * r.char_w));
    });
    // Lower than what it says: no line outside it.
    for (w, h) in [(1200.0, 70.0), (1200.0, 30.0), (1200.0, 1.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
}

/// pi from its own button and from the menu of `+`; Claude Code, which is not installed, says so in both places.
#[gpui::test]
fn gui_pi_starts_from_its_button_and_from_the_menu(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    let (program, pid) = (root.with_file_name("my-pi"), root.with_file_name("pid"));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' $$ > '{0}.new'; mv '{0}.new' '{0}'\nexec cat\n", pid.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.view.update(cx, |r, _| r.session.set_pi_program(program));
    at_the_bottom(cx, &f);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    f.view.update_in(&mut v, |r, window, cx| r.run(CommandId::ShowAgentPanel, window, cx)); draw(&mut v);
    let names = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.terminal_layout(Panel::Agents).unwrap().tabs.iter().map(|t| t.2.clone()).collect::<Vec<_>>());
    let [claude, pi] = f.view.read_with(&v, |r, _| { let l = r.terminal_layout(Panel::Agents).unwrap(); [0, 1].map(|at| l.start[at]) });
    assert_eq!((claude.1, pi.1), (CommandId::StartClaudeCode, CommandId::StartPi));
    assert!(!claude.0.intersects(&pi.0) && claude.0.size == pi.0.size);
    assert!(f.view.read_with(&v, |r, _| ["claude-code", "pi-dev"].iter().all(|logo| r.logos.contains_key(logo))));
    v.simulate_click(claude.0.center(), Modifiers::default()); draw(&mut v);
    let why = f.view.read_with(&v, |r, _| r.session().status_message().to_owned());
    assert!(names(&v).is_empty() && why.starts_with("Claude Code was not found"), "{why}");
    v.simulate_click(pi.0.center(), Modifiers::default()); draw(&mut v);
    assert!(names(&v)[0].starts_with("pi"), "{:?}", names(&v));

    for _ in 0..500 { if pid.exists() && f.view.read_with(&v, |r, _| r.session().state().terminal().tabs()[0].running()) { break; } std::thread::sleep(std::time::Duration::from_millis(10)); f.view.update(&mut v, |r, cx| r.poll(cx)); }
    let env = f.view.read_with(&v, |r, _| r.session().claude_env_for_test());
    let _pi = StandInClaude::start_pi(&env, std::fs::read_to_string(&pid).unwrap().parse().unwrap(), ("inkling", "localhost")).unwrap();
    for _ in 0..500 { if names(&v) == ["pi · inkling"] { break; } std::thread::sleep(std::time::Duration::from_millis(10)); f.view.update(&mut v, |r, cx| r.poll(cx)); }
    assert_eq!(names(&v), ["pi · inkling"]);
    draw(&mut v);

    // The menu of `+`, by the pointer and the keys; the agent behind it hears none of them.
    let plus = f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Agents).unwrap().buttons.iter().find(|b| b.1 == CommandId::StartAgent).unwrap().0);
    v.simulate_click(plus.center(), Modifiers::default()); draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| matches!(&r.modal, Some(Modal::Context { entries, .. }) if *entries == r.session().agent_menu())));
    v.simulate_keystrokes("escape"); draw(&mut v);
    assert!(names(&v).len() == 1 && f.view.read_with(&v, |r, _| r.modal.is_none()));
    v.simulate_click(plus.center(), Modifiers::default());
    v.simulate_keystrokes("down enter"); draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().terminal().tabs().iter().map(|t| t.label().to_owned()).collect::<Vec<_>>()), ["pi", "pi 2"]);
    for (w, h) in [(180.0, 140.0), (1.0, 1.0)] {
        v.simulate_resize(size(px(w), px(h)));
        f.view.update_in(&mut v, |r, window, cx| r.run(CommandId::StartAgent, window, cx)); draw(&mut v);
    }
}

/// The place in the next question Lenz puts into Claude's prompt: the file's name and its lines, from 0.
pub(super) fn asked_about(claude: &mut StandInClaude) -> Option<(String, Option<u64>, Option<u64>)> {
    loop {
        let note = claude.told(std::time::Duration::from_millis(900))?;
        if note["method"] != "at_mentioned" { continue; }
        let of = &note["params"];
        return Some((of["filePath"].as_str().unwrap().rsplit('/').next().unwrap().to_owned(), of["lineStart"].as_u64(), of["lineEnd"].as_u64()));
    }
}

#[gpui::test]
fn gui_ask_claude_by_the_key_and_from_both_menus(cx: &mut TestAppContext) {
    let (f, root, mut claude) = with_claude(cx, &[("cart.txt", "one\ntwo\nthree\nfour\n"), ("tax.txt", "rate\n")], "cart.txt");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(700.0)));
    draw(&mut v);

    let text = f.view.read_with(&v, |r, _| r.panes[0].text);
    v.simulate_click(point(text.left() + px(4.0), text.top() + px(line_h() * 1.5)), Modifiers::default());
    v.simulate_keystrokes("shift-down alt-shift-a");
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(1))));
    v.simulate_keystrokes("shift-down shift-end alt-shift-a");
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The editor's menu, for the lines that are selected where it opens.
    let press = |v: &mut VisualTestContext, position| v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Right, position, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    let choose = |v: &mut VisualTestContext, id: CommandId| {
        let at = f.view.read_with(v, |r, _| r.modal_rows().iter().filter(|row| row.0 != "—").position(|row| row.0 == id.label()).unwrap());
        for _ in 0..at { v.simulate_keystrokes("down"); }
        v.simulate_keystrokes("enter");
    };
    press(&mut v, point(text.left() + px(4.0), text.top() + px(line_h() * 2.5)));
    choose(&mut v, CommandId::AskClaudeAboutThis);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The explorer's, for the entry under the pointer and not the file in the editor.
    let row = f.view.read_with(&v, |r, _| r.session.state().tree_rows().position(|row| &*row.path == "tax.txt").unwrap() - r.tree_scroll);
    press(&mut v, point(px(90.0), px(body_top() + tree_h() * (row as f32 + 0.5))));
    choose(&mut v, CommandId::AskClaudeAboutEntry);
    assert_eq!(asked_about(&mut claude), Some(("tax.txt".into(), None, None)));
    assert_eq!(std::fs::read_to_string(root.join("cart.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().tabs().iter().all(|t| !r.session().state().tab_dirty(t.id()))));
}
