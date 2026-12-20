//! A Claude Code in the terminal panel, played by a stand-in over the real port: its item in the status line, and what the user
//! asks it about by the key and from both menus. No file changes.
use super::*;
use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
use code_core::terminal::Panel;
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
    settle(a, |a| a.session.claude_status() == Some(ClaudeStatus::Ready("Claude")));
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
        assert_eq!(at.is_some(), screen.contains(&label), "{screen}");
        at
    };
    assert!(item(&mut a, 120).is_some());
    let _claude = connects(&mut a);
    assert!(a.modal.is_none(), "it connects without a question");

    // A click goes to the agents' panel; in a narrow terminal the item makes room before any other.
    let rect = item(&mut a, 80).unwrap();
    click(&mut a, rect.x + 1, rect.y);
    assert!(a.session.state().terminal().view(Panel::Agents).shown());
    for (width, shown) in [(100, true), (40, false)] { assert_eq!(item(&mut a, width).is_some(), shown, "{width}"); }
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); }
}

/// The agents' panel beside the Terminal panel: started from its own button, each with its own grid, keys and buttons.
#[test]
fn the_agent_panel_stands_beside_the_terminal() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = project_with(d.path(), &[("cart.txt", "one\n")], "cart.txt");
    let program = root.with_file_name("my-claude");
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    a.session.set_claude_program(program);
    let keys = |a: &App| { let t = a.session.state().terminal(); t.focused().then(|| t.panel()) };
    let control = |a: &App, panel, id| a.layout.controls.iter().find(|(c, r)| *c == id && a.layout.panel(panel).area.contains((r.x, r.y).into())).unwrap().1;

    // The status item opens it, empty, with the button that starts one; the keys stay in the file.
    draw(&mut a, 140, 30);
    let item = a.layout.controls.iter().rfind(|(c, _)| *c == CommandId::FocusAgent).unwrap().1;
    click(&mut a, item.x, item.y);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("[ ✻ Claude Code ]") && screen.contains("[ π pi          ]"), "{screen}");
    assert_eq!((keys(&a), a.layout.terminal.area.width, a.layout.agents.area.width), (None, 0, 140));
    // With a shell beside it, its heading's buttons that are off do nothing to the shell.
    key(&mut a, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    draw(&mut a, 140, 30);
    let close = control(&a, Panel::Agents, CommandId::CloseTerminal);
    click(&mut a, close.x + 1, close.y);
    assert!(a.modal.is_none() && a.session.state().terminal().view(Panel::Shells).tabs().count() == 1);
    draw(&mut a, 140, 30);
    let start = a.layout.controls.iter().find(|(c, r)| *c == CommandId::StartClaudeCode && r.y == a.layout.agents.cells.y).unwrap().1;
    a.prompt(Prompt::Commands);
    draw(&mut a, 140, 30);
    click(&mut a, start.x + 2, start.y);
    assert!(a.session.state().terminal().view(Panel::Agents).active().is_none(), "a dialog keeps the click");
    a.modal = None;
    draw(&mut a, 140, 30);
    click(&mut a, start.x + 2, start.y);
    key(&mut a, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    let fits = |a: &App| Panel::ALL.iter().all(|p| a.session.state().terminal().view(*p).active().and_then(|t| t.frame())
        .is_some_and(|f| (f.columns, f.rows) == (a.layout.panel(*p).cells.width as usize, a.layout.panel(*p).cells.height as usize)));
    settle(&mut a, |a| Panel::ALL.iter().all(|p| a.session.state().terminal().view(*p).active().is_some_and(|t| t.running() && t.frame().is_some())));
    draw(&mut a, 140, 30);
    settle(&mut a, fits);
    let (shells, agents) = (a.layout.terminal.area, a.layout.agents.area);
    assert_eq!((shells.x, shells.right() + 1, agents.right(), shells.y, shells.height), (0, agents.x, 140, agents.y, agents.height));
    let screen = draw_screen(&mut a, 140, 30);
    let part = |from: u16, width: u16| screen.chars().skip(shells.y as usize * 140 + from as usize).take(width as usize).collect::<String>();
    let headings = (part(0, shells.width), part(agents.x, agents.width));
    assert!(headings.0.contains(" Terminal 1 ") && headings.1.starts_with(" Claude Code ") && !headings.0.contains("Claude"), "{headings:?}");

    // The pointer over the agent leaves the keys in the shell; a click takes them there.
    let at = (a.layout.agents.cells.x + 3, a.layout.agents.cells.y + 2);
    assert_eq!(keys(&a), Some(Panel::Shells));
    for kind in [MouseEventKind::Moved, MouseEventKind::ScrollUp] { a.handle(Event::Mouse(MouseEvent { kind, column: at.0, row: at.1, modifiers: KeyModifiers::SHIFT })); }
    assert_eq!(keys(&a), Some(Panel::Shells));
    click(&mut a, at.0, at.1);
    assert_eq!(keys(&a), Some(Panel::Agents));
    for c in ['h', 'i'] { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    settle(&mut a, |a| a.session.state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains("hi")));

    // The free space of either heading drags the height of both.
    let (y, height) = (agents.y, agents.height);
    let free = a.layout.agents.tabs[0].1.right() + 2;
    for (kind, row) in [(MouseEventKind::Down(MouseButton::Left), y), (MouseEventKind::Drag(MouseButton::Left), y - 4), (MouseEventKind::Up(MouseButton::Left), y - 4)] {
        a.handle(Event::Mouse(MouseEvent { kind, column: free, row, modifiers: KeyModifiers::NONE }));
    }
    draw(&mut a, 140, 30);
    assert_eq!((a.layout.agents.area.height, a.layout.terminal.area.height), (height + 4, height + 4));

    // A narrow terminal shows the one used last; a wide one shows both again.
    draw(&mut a, 80, 30);
    assert_eq!((a.layout.terminal.area.width, a.layout.agents.area.width), (0, 80));
    key(&mut a, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    draw(&mut a, 80, 30);
    assert_eq!((a.layout.terminal.area.width, a.layout.agents.area.width), (80, 0));
    for (w, h) in [(140, 5), (140, 3), (20, 6), (8, 3), (1, 1), (140, 30)] { draw(&mut a, w, h); }
    assert!(!a.layout.terminal.area.is_empty() && !a.layout.agents.area.is_empty());

    // A heading's button is for its own panel, whoever has the keys.
    assert_eq!(keys(&a), Some(Panel::Shells));
    let stop = control(&a, Panel::Agents, CommandId::StopTerminal);
    click(&mut a, stop.x + 1, stop.y);
    assert!(a.session.state().terminal().prompt().unwrap().text.starts_with("Claude Code in "));
    press(&mut a, KeyCode::Esc);
    draw(&mut a, 140, 30);
    let hide = control(&a, Panel::Shells, CommandId::ShowTerminal);
    click(&mut a, hide.x + 1, hide.y);
    draw(&mut a, 140, 30);
    assert_eq!((a.layout.terminal.area.width, a.layout.agents.area.width), (0, 140));

    // Without AI Features there is no such panel: the agent goes on in the Terminal panel.
    a.dispatch(Command::SetAiFeatures(false));
    draw(&mut a, 140, 30);
    assert_eq!((a.layout.terminal.area.width, a.layout.agents.area.width), (140, 0));
    assert_eq!(a.session.state().terminal().active().unwrap().label(), "Claude Code");
    assert_eq!(std::fs::read(root.join("cart.txt")).unwrap(), b"one\n");
}

/// pi from its own button and from the menu of `+`; Claude Code, which is not installed, says so in both places.
#[test]
fn pi_starts_from_its_button_and_from_the_menu() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = project_with(d.path(), &[("cart.txt", "one\n")], "cart.txt");
    let (program, pid) = (root.with_file_name("my-pi"), root.with_file_name("pid"));
    std::fs::write(&program, format!("#!/bin/sh\nprintf '%s' $$ > '{0}.new'; mv '{0}.new' '{0}'\nexec cat\n", pid.display())).unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    a.session.set_pi_program(program);
    a.run(CommandId::ShowAgentPanel);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("[ ✻ Claude Code ] Claude Code was not found. Install it, or start it in a terminal of Lenz") && screen.contains("[ π pi          ]  "), "{screen}");
    let button = |a: &App, id| a.layout.controls.iter().find(|(c, r)| *c == id && a.layout.agents.area.contains((r.x, r.y).into())).unwrap().1;
    let claude = button(&a, CommandId::StartClaudeCode);
    click(&mut a, claude.x + 2, claude.y);
    assert!(a.session.state().terminal().tabs().is_empty() && a.session.status_message().starts_with("Claude Code was not found"));
    let pi = button(&a, CommandId::StartPi);
    click(&mut a, pi.x + 2, pi.y);
    settle(&mut a, |a| pid.exists() && a.session.state().terminal().tabs().first().is_some_and(|t| t.running()));
    let _pi = StandInClaude::start_pi(&a.session.claude_env_for_test(), std::fs::read_to_string(&pid).unwrap().parse().unwrap(), ("inkling", "localhost")).unwrap();
    settle(&mut a, |a| a.session.state().terminal().tabs()[0].title() == "pi · inkling");
    assert!(draw_screen(&mut a, 140, 30).contains(" pi · inkling "));

    // The menu of `+`, by the pointer and the keys; the agent behind it hears none of them.
    let plus = button(&a, CommandId::StartAgent);
    click(&mut a, plus.x + 1, plus.y);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Context { entries, .. }) if *entries == a.session.agent_menu()) && screen.contains("✻ Claude Code") && screen.contains("π pi"), "{screen}");
    press(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none() && a.session.state().terminal().tabs().len() == 1);
    click(&mut a, plus.x + 1, plus.y);
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    assert_eq!(a.session.state().terminal().tabs().iter().map(|t| t.label()).collect::<Vec<_>>(), ["pi", "pi 2"]);
    for (w, h) in [(20, 6), (8, 3), (1, 1)] { draw_screen(&mut a, w, h); a.run(CommandId::StartAgent); draw_screen(&mut a, w, h); a.modal = None; }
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
