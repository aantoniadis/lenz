//! A Claude Code in the terminal panel, played by a stand-in over the real port: its item in the status line, and what the user
//! asks it about by the key and from both menus. No file changes.
use super::*;
use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
use serde_json::Value;
use std::path::PathBuf;

/// `files` in a project with `open` in front and AI Features on: nothing is connected yet.
fn project_with(dir: &Path, files: &[(&str, &str)], open: &str) -> (App, PathBuf) {
    let dir = dir.canonicalize().unwrap();
    let (root, runtime) = (dir.join("shop"), dir.join("run"));
    for dir in [&root, &runtime] { std::fs::create_dir_all(dir).unwrap(); }
    for (name, text) in files { std::fs::write(root.join(name), text).unwrap(); }
    let mut a = app(&dir);
    a.session.set_claude_folders(ClaudeFolders { claude: None, runtime });
    a.dispatch(Command::OpenRoot(root.clone()));
    a.dispatch(Command::OpenRetained(root.join(open)));
    opened(&mut a, open);
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| !p.refreshing() && files.iter().all(|(name, _)| p.rows().iter().any(|r| &*r.name == *name))));
    (a, root)
}

fn connects(a: &mut App) -> StandInClaude {
    let claude = StandInClaude::start(&a.session.claude_env_for_test(), 7).unwrap();
    settle(a, |a| a.session.claude_status() == Some(ClaudeStatus::Ready));
    claude
}

/// The same with a Claude Code connected.
pub(super) fn with_claude(dir: &Path, files: &[(&str, &str)], open: &str) -> (App, PathBuf, StandInClaude) {
    let (mut a, root) = project_with(dir, files, open);
    let claude = connects(&mut a);
    (a, root, claude)
}

/// What Claude draws, while the app goes on working.
pub(super) fn shows(a: &mut App, claude: &mut StandInClaude, canvas: &Value) {
    let (said, refused) = std::thread::scope(|threads| {
        let showing = threads.spawn(|| claude.show(canvas).unwrap());
        settle(a, |_| showing.is_finished());
        showing.join().unwrap()
    });
    assert!(!refused, "{said}");
}

pub(super) fn opened(a: &mut App, name: &str) {
    settle(a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with(name)));
}

fn press(a: &mut App, code: KeyCode) { key(a, code, KeyModifiers::NONE); }

#[test]
fn the_claude_item_says_how_it_stands_and_goes_to_the_terminal() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, _) = project_with(d.path(), &[("cart.txt", "one\n")], "cart.txt");
    let item = |a: &mut App, width| {
        let screen = draw_screen(a, width, 26);
        let label = a.session.claude_status().unwrap().label();
        let at = a.session.claude_click().and_then(|id| a.layout.controls.iter().rfind(|(c, _)| *c == id).map(|(_, r)| *r));
        assert_eq!(at.is_some(), screen.contains(label), "{screen}");
        at
    };
    assert!(item(&mut a, 120).is_some());
    let _claude = connects(&mut a);
    assert!(a.modal.is_none(), "it connects without a question");

    // A click goes to the terminal; in a narrow one the item makes room before any other.
    let rect = item(&mut a, 80).unwrap();
    click(&mut a, rect.x + 1, rect.y);
    assert!(a.session.state().terminal().focused());
    for (width, shown) in [(100, true), (40, false)] { assert_eq!(item(&mut a, width).is_some(), shown, "{width}"); }
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); }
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

#[test]
fn ask_claude_by_the_key_and_from_both_menus() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root, mut claude) = with_claude(d.path(), &[("cart.txt", "one\ntwo\nthree\nfour\n"), ("tax.txt", "rate\n")], "cart.txt");
    draw_screen(&mut a, 110, 30);

    let text = a.layout.panes[0].text;
    click(&mut a, text.x, text.y + 1);
    key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
    let ask = |a: &mut App| { key(a, KeyCode::Char('A'), KeyModifiers::ALT | KeyModifiers::SHIFT); draw_screen(a, 110, 30); };
    ask(&mut a);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(1))));
    key(&mut a, KeyCode::Down, KeyModifiers::SHIFT);
    key(&mut a, KeyCode::End, KeyModifiers::SHIFT);
    ask(&mut a);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The editor's menu, for the lines that are selected where it opens.
    let choose = |a: &mut App, id: CommandId| {
        let at = a.choices().iter().position(|c| c.label == id.label()).unwrap();
        for _ in 0..at { press(a, KeyCode::Down); }
        press(a, KeyCode::Enter);
        draw_screen(a, 110, 30);
    };
    mouse(&mut a, MouseButton::Right, text.x, text.y + 2);
    choose(&mut a, CommandId::AskClaudeAboutThis);
    assert_eq!(asked_about(&mut claude), Some(("cart.txt".into(), Some(1), Some(3))));

    // The explorer's, for the entry under the pointer and not the file in the editor.
    if a.layout.tree.width == 0 { a.run(CommandId::ToggleExplorer); draw_screen(&mut a, 110, 30); }
    let (row, area) = (a.session.state().tree_rows().position(|r| &*r.path == "tax.txt").unwrap() - a.tree_top, a.layout.tree);
    mouse(&mut a, MouseButton::Right, area.x + 1, area.y + row as u16);
    choose(&mut a, CommandId::AskClaudeAboutEntry);
    assert_eq!(asked_about(&mut claude), Some(("tax.txt".into(), None, None)));
    assert_eq!(std::fs::read_to_string(root.join("cart.txt")).unwrap(), "one\ntwo\nthree\nfour\n");
    assert!(a.modal.is_none() && a.session.state().tabs().iter().all(|t| !a.session.state().tab_dirty(t.id())));
}
