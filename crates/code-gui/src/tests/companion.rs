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
    let item = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.claude_button());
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
    assert!(f.view.read_with(&v, |r, _| r.activity_button().is_some()));
}

/// The agents' panel beside the Terminal panel: started from its own button, each with its own grid, keys and buttons.
#[gpui::test]
fn gui_the_agent_panel_stands_beside_the_terminal(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    let program = root.with_file_name("my-claude");
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.view.update(cx, |r, _| r.session.set_claude_program(program));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1200.0), px(700.0))); draw(&mut v);
    let bounds = |v: &VisualTestContext| f.view.read_with(v, |r, _| Panel::ALL.map(|p| r.terminal_layout(p).map(|l| l.bounds)));
    let keys = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let t = r.session().state().terminal(); t.focused().then(|| t.panel()) });
    let button = |v: &VisualTestContext, panel, id| f.view.read_with(v, |r, _| r.terminal_layout(panel).unwrap().buttons.iter().find(|b| b.1 == id).unwrap().0.center());

    // The status item opens it, empty, with the button that starts one; the keys stay in the file.
    let item = f.view.read_with(&v, |r, _| r.claude_button()).unwrap().0.center();
    v.simulate_click(item, Modifiers::default()); draw(&mut v);
    assert!(bounds(&v)[0].is_none() && bounds(&v)[1].unwrap().size.width == px(1200.0));
    assert_eq!(keys(&v), None);
    // With a shell beside it, its heading's buttons that are off do nothing to the shell.
    v.simulate_keystrokes("ctrl-alt-t"); draw(&mut v);
    v.simulate_click(button(&v, Panel::Agents, CommandId::CloseTerminal), Modifiers::default()); draw(&mut v);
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
    let fits = |r: &ReaderView| Panel::ALL.iter().all(|p| r.terminal_layout(*p).zip(r.session().state().terminal().view(*p).active().and_then(|t| t.frame()))
        .is_some_and(|(l, frame)| frame.columns == r.columns(f32::from(l.grid.size.width)) && frame.rows == (f32::from(l.grid.size.height) / line_h()) as usize));
    for _ in 0..200 { if f.view.read_with(&v, |r, _| fits(r)) { break; } std::thread::sleep(std::time::Duration::from_millis(10)); f.view.update(&mut v, |r, cx| r.poll(cx)); draw(&mut v); }
    assert!(f.view.read_with(&v, |r, _| fits(r)), "each program has the size of its own panel");
    let [shells, agents] = bounds(&v).map(Option::unwrap);
    assert_eq!((shells.left(), shells.right(), agents.right(), shells.top()), (px(0.0), agents.left(), px(1200.0), agents.top()));
    let names = f.view.read_with(&v, |r, _| Panel::ALL.map(|p| r.terminal_layout(p).unwrap().tabs.iter().map(|t| t.2.clone()).collect::<Vec<_>>()));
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
    settle(cx, &f, |r| r.session().state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains("hi")));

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

/// pi from its own button and from the menu of `+`; Claude Code, which is not installed, says so in both places.
#[gpui::test]
fn gui_pi_starts_from_its_button_and_from_the_menu(cx: &mut TestAppContext) {
    let (f, root) = project_with(cx, &[("cart.txt", "one\n")], "cart.txt");
    let (program, pid) = (root.with_file_name("my-pi"), root.with_file_name("pid"));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' $$ > '{0}.new'; mv '{0}.new' '{0}'\nexec cat\n", pid.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    f.view.update(cx, |r, _| r.session.set_pi_program(program));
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
    press(&mut v, point(px(90.0), px(toolbar_h() + line_h() * (row as f32 + 1.5))));
    choose(&mut v, CommandId::AskClaudeAboutEntry);
    assert_eq!(asked_about(&mut claude), Some(("tax.txt".into(), None, None)));
    assert_eq!(std::fs::read_to_string(root.join("cart.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().tabs().iter().all(|t| !r.session().state().tab_dirty(t.id()))));
}
