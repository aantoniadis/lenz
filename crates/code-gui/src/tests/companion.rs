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
    settle(cx, f, |r| r.session().claude_status() == Some(ClaudeStatus::Ready));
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
    assert!(status == ClaudeStatus::Ready && f.view.read_with(&v, |r, _| r.modal.is_none()), "it connects without a question");

    // A click goes to the terminal; in a narrow window the item makes room before any other.
    v.simulate_click(point(button.left() + px(2.0), button.top() + px(2.0)), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.session().state().terminal().focused()));
    v.simulate_resize(size(px(320.0), px(400.0)));
    draw(&mut v);
    assert_eq!(item(&mut v), None);
    assert!(f.view.read_with(&v, |r, _| r.activity_button().is_some()));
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
