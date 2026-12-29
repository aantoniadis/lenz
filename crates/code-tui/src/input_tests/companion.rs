//! A Claude Code in the terminal panel, played by a stand-in over the real port: its item in the status line, and what the user
//! asks it about by the key and from both menus. No file changes.
use super::*;
use code_core::session::{ClaudeFolders, ClaudeStatus, StandInClaude};
use code_core::terminal::{Panel, Side};
use ratatui::layout::Rect;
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

/// The agents' panel at the bottom, as the user left it.
fn at_the_bottom(a: &mut App) {
    let layout = code_core::session::Layout { agent_side: Some(Side::Bottom), ..a.session.state().layout() };
    a.dispatch(Command::SetLayout(layout));
}

/// A stand-in for an agent's program, which repeats what it is told.
fn program(root: &Path, name: &str) -> PathBuf {
    let program = root.with_file_name(name);
    std::fs::write(&program, "#!/bin/sh\nexec cat\n").unwrap();
    std::fs::set_permissions(&program, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    program
}

#[test]
fn the_claude_item_says_how_it_stands_and_goes_to_the_terminal() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, _) = project_with(d.path(), &[("cart.txt", "one\n")], "cart.txt");
    at_the_bottom(&mut a);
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
    a.session.set_claude_program(program(&root, "my-claude"));
    at_the_bottom(&mut a);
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
    a.open_navigation(code_core::navigation::Scope::Actions);
    draw(&mut a, 140, 30);
    click(&mut a, start.x + 2, start.y);
    assert!(a.session.state().terminal().view(Panel::Agents).active().is_none(), "a dialog keeps the click");
    a.modal = None;
    draw(&mut a, 140, 30);
    click(&mut a, start.x + 2, start.y);
    key(&mut a, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    // The shells and the agents (the Run panel has no program here).
    const PANELS: [Panel; 2] = [Panel::Shells, Panel::Agents];
    let fits = |a: &App| PANELS.iter().all(|p| a.session.state().terminal().view(*p).active().and_then(|t| t.frame())
        .is_some_and(|f| (f.columns, f.rows) == (a.layout.panel(*p).cells.width as usize, a.layout.panel(*p).cells.height as usize)));
    settle(&mut a, |a| PANELS.iter().all(|p| a.session.state().terminal().view(*p).active().is_some_and(|t| t.running() && t.frame().is_some())));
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

/// The agents' panel at the right, at the left and back at the bottom: the files, the toolbar and the status bar get the rest.
#[test]
fn the_agent_panel_stands_at_the_side_it_is_moved_to() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = project_with(d.path(), &[("cart.txt", "one\ntwo\nthree\nfour\n")], "cart.txt");
    a.session.set_claude_program(program(&root, "my-claude"));
    let keys = |a: &App| { let t = a.session.state().terminal(); t.focused().then(|| t.panel()) };
    let heading = |a: &App, id| a.layout.controls.iter().find(|(c, r)| *c == id && r.y == a.layout.agents.area.y && a.layout.agents.area.contains((r.x, r.y).into())).unwrap().1;
    let mouse = |a: &mut App, kind, x, y| a.handle(Event::Mouse(MouseEvent { kind, column: x, row: y, modifiers: KeyModifiers::NONE }));
    let drag = |a: &mut App, from: (u16, u16), to: (u16, u16)| {
        mouse(a, MouseEventKind::Down(MouseButton::Left), from.0, from.1);
        mouse(a, MouseEventKind::Drag(MouseButton::Left), to.0, to.1);
        draw(a, 150, 30);
        mouse(a, MouseEventKind::Up(MouseButton::Left), to.0, to.1);
        draw(a, 150, 30);
    };
    let fits = |a: &App| Panel::ALL.iter().all(|p| a.session.state().terminal().view(*p).active().and_then(|t| t.frame())
        .is_none_or(|f| (f.columns, f.rows) == (a.layout.panel(*p).cells.width as usize, a.layout.panel(*p).cells.height as usize)));
    // What is not the panel's: all of it within the other columns, and its own buttons still where they are pressed.
    let rest = |a: &App, from: u16, to: u16| {
        let g = &a.layout;
        assert_eq!((g.tree.x, g.panes[0].tab_bar.right(), g.app_menu.x, g.command_menus.last().unwrap().right() + 1), (from, to, from, to));
        assert!(g.controls.iter().all(|(_, r)| g.agents.area.contains((r.x, r.y).into()) || (from..to).contains(&r.x) && r.right() <= to));
    };

    // At the right at first, a third of the width and the whole height; the file reaches the status bar.
    a.run(CommandId::StartClaudeCode);
    settle(&mut a, |a| a.session.state().terminal().view(Panel::Agents).active().is_some_and(|t| t.running() && t.frame().is_some()));
    let before = { draw(&mut a, 150, 30); a.layout.agents.area };
    assert_eq!(before, Rect::new(100, 0, 50, 30));
    rest(&a, 0, 99);
    assert_eq!((a.layout.reading.bottom(), a.layout.terminal.area), (29, Rect::default()));
    assert!(a.session.disabled(CommandId::TallerTerminal).is_some());
    settle(&mut a, fits);

    // The Terminal panel has the bottom for itself, and its heading drags only its own height.
    key(&mut a, KeyCode::Char('t'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    settle(&mut a, |a| a.session.state().terminal().view(Panel::Shells).active().is_some_and(|t| t.running() && t.frame().is_some()));
    draw(&mut a, 150, 30);
    let shells = a.layout.terminal.area;
    assert_eq!((shells.x, shells.right(), shells.bottom(), a.layout.agents.area), (0, 99, 29, before));
    a.run(CommandId::TallerTerminal);
    draw(&mut a, 150, 30);
    assert!(a.layout.terminal.area.height > shells.height && a.layout.terminal.area.height < shells.height + 4 && a.layout.agents.area == before);
    settle(&mut a, fits);

    // The button of its heading opens the three places; left is one of them.
    let button = heading(&a, CommandId::MoveAgentPanel);
    click(&mut a, button.x + 1, button.y);
    let screen = draw_screen(&mut a, 150, 30);
    assert!(matches!(a.modal.as_ref().map(|m| &m.kind), Some(Prompt::Context { entries, .. }) if *entries == a.session.agent_side_menu()) && screen.contains("Move Agent Panel Left"), "{screen}");
    // A dialog keeps the clicks from the panel behind it.
    let cells = a.layout.agents.cells;
    assert_eq!(keys(&a), Some(Panel::Agents));
    a.modal = None;
    a.run(CommandId::FocusEditor);
    a.open_navigation(code_core::navigation::Scope::Actions);
    draw(&mut a, 150, 30);
    click(&mut a, cells.right() - 1, cells.bottom() - 1);
    assert_eq!(keys(&a), None);
    a.modal = None;
    a.run(CommandId::AgentPanelLeft);
    draw(&mut a, 150, 30);
    assert_eq!(a.layout.agents.area, Rect::new(0, 0, 50, 30));
    assert_eq!((a.layout.terminal.area.x, a.layout.terminal.area.right()), (51, 150));
    rest(&a, 51, 150);

    // There, the explorer's edge, the text, the menu and the wheel are where they are drawn.
    let tree = a.layout.tree;
    drag(&mut a, (tree.right() - 1, tree.y + 1), (tree.right() + 3, tree.y + 1));
    assert_eq!((a.layout.tree.width, a.session.state().layout().agent_side), (tree.width + 4, Some(Side::Left)));
    a.run(CommandId::WidenExplorer);
    draw(&mut a, 150, 30);
    assert_eq!(a.layout.tree.width, tree.width + 6);
    let text = a.layout.panes[0].text;
    click(&mut a, text.x + 1, text.y + 2);
    assert_eq!((keys(&a), a.session.status_position()), (None, "3:2".into()));
    let menu = a.layout.app_menu;
    click(&mut a, menu.x + 2, menu.y);
    draw(&mut a, 150, 30);
    assert!(a.layout.modal_rows.x >= menu.x && a.layout.modal_rows.x < menu.right());
    a.modal = None;
    let (top, cells) = (a.tree_top, a.layout.agents.cells);
    for _ in 0..3 { mouse(&mut a, MouseEventKind::ScrollDown, cells.x + 2, cells.y + 3); }
    assert_eq!((a.tree_top, keys(&a)), (top, None));
    click(&mut a, cells.x + 2, cells.y + 3);
    for c in ['h', 'i'] { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    assert_eq!(keys(&a), Some(Panel::Agents));
    settle(&mut a, |a| a.session.state().terminal().view(Panel::Agents).active().and_then(|t| t.frame()).is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains("hi")));

    // Its edge drags, as far as both parts keep room; a press that moves nothing remembers nothing.
    for (to, width) in [(60, 60), (3, 30), (149, 110), (45, 45)] {
        let edge = a.layout.agents.area.right();
        drag(&mut a, (edge, 12), (to, 12));
        assert_eq!((a.layout.agents.area.width, a.layout.tree.x), (width, width + 1), "to {to}");
    }
    settle(&mut a, fits);
    a.run(CommandId::AgentPanelRight);
    draw(&mut a, 150, 30);
    assert_eq!(a.layout.agents.area, Rect::new(105, 0, 45, 30));
    drag(&mut a, (104, 12), (94, 12));
    assert_eq!(a.layout.agents.area, Rect::new(95, 0, 55, 30));
    a.run(CommandId::NarrowAgentPanel);
    draw(&mut a, 150, 30);
    assert_eq!(a.layout.agents.area.width, 51);
    // A dialog that opens while the edge is held ends the drag.
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), 98, 12);
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), 80, 12);
    a.open_navigation(code_core::navigation::Scope::Actions);
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), 80, 12);
    a.modal = None;
    draw(&mut a, 150, 30);
    assert_eq!(a.layout.agents.area.width, 51);

    // Too narrow for a side: the bottom, where the one used last shows. A window made smaller while the edge is held too.
    mouse(&mut a, MouseEventKind::Down(MouseButton::Left), 98, 12);
    draw(&mut a, 90, 30);
    mouse(&mut a, MouseEventKind::Drag(MouseButton::Left), 40, 12);
    mouse(&mut a, MouseEventKind::Up(MouseButton::Left), 40, 12);
    draw(&mut a, 90, 30);
    assert_eq!((a.layout.agents.area.width, a.layout.agents.area.bottom(), a.layout.terminal.area.width), (90, 29, 0));
    assert_eq!(a.layout.tree.x, 0);
    for side in [CommandId::AgentPanelLeft, CommandId::AgentPanelRight] {
        a.run(side);
        for (w, h) in [(150, 5), (150, 2), (150, 1), (101, 4), (100, 30), (20, 6), (8, 3), (1, 1), (150, 30)] { draw(&mut a, w, h); }
        assert_eq!(a.layout.agents.area.height, 30);
    }
    a.run(CommandId::AgentPanelBottom);
    draw(&mut a, 150, 30);
    let (shells, agents) = (a.layout.terminal.area, a.layout.agents.area);
    assert_eq!((shells.x, shells.right() + 1, agents.right(), shells.y, shells.height, agents.bottom()), (0, agents.x, 150, agents.y, agents.height, 29));
    rest(&a, 0, 150);
    settle(&mut a, fits);
    a.run(CommandId::AgentPanelLeft);
    a.dispatch(Command::SetAiFeatures(false));
    draw(&mut a, 150, 30);
    assert_eq!((a.layout.agents.area, a.layout.tree.x, a.layout.terminal.area.width), (Rect::default(), 0, 150));
    assert_eq!(std::fs::read(root.join("cart.txt")).unwrap(), b"one\ntwo\nthree\nfour\n");
}

/// At its narrowest the panel's heading still names the agent in front, and why one cannot start stands below its button.
#[test]
fn the_narrowest_agent_panel_can_be_read() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = project_with(d.path(), &[("cart.txt", "one\n")], "cart.txt");
    let pi = program(&root, "my-pi");
    a.session.set_pi_program(pi);
    let layout = code_core::session::Layout { agent_permille: Some(1), ..a.session.state().layout() };
    a.dispatch(Command::SetLayout(layout));
    a.run(CommandId::ShowAgentPanel);
    let part = |a: &mut App, height: u16| {
        let screen: Vec<char> = draw_screen(a, 150, height).chars().collect();
        let of = a.layout.agents.area;
        assert_eq!((of.width, of.height), (30, height));
        (of.y..of.bottom()).map(|y| screen[y as usize * 150 + of.x as usize..][..30].iter().collect::<String>()).collect::<Vec<_>>()
    };
    let rows = part(&mut a, 30);
    let pi = rows.iter().position(|row| row.contains("[ π pi ")).unwrap();
    assert!(rows[1].contains("[ ✻ Claude Code ]") && pi > 2);
    assert!(rows[2..pi].iter().map(|row| row.trim()).collect::<Vec<_>>().join(" ").starts_with("Claude Code was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json"), "{rows:?}");
    assert!(part(&mut a, 3)[2].contains("[ π pi "), "each agent keeps its button in a low window");
    let button = { draw(&mut a, 150, 30); a.layout.controls.iter().find(|(c, r)| *c == CommandId::StartPi && a.layout.agents.area.contains((r.x, r.y).into())).unwrap().1 };
    click(&mut a, button.x + 2, button.y);
    for _ in 0..2 { a.run(CommandId::StartPi); }
    assert!(part(&mut a, 30)[0].contains(" pi 3"), "{:?}", part(&mut a, 30)[0]);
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
    at_the_bottom(&mut a);
    a.run(CommandId::ShowAgentPanel);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("[ ✻ Claude Code ] Claude Code was not found. Install it, or quit Lenz and add its folder to \"path\" in settings.json") && screen.contains("[ π pi          ]  "), "{screen}");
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
