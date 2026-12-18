//! Lineage through the terminal's real keys, pastes, clicks and the wheel: asked from the command palette into a tab
//! of its own, the code around a step and the tree, Replay's controls, the gutter pointer and end-of-line values in the
//! code, tiny terminals, scroll clamping and dismissal. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::lineage::View;
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, CommandId, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;

fn lineage_app(dir: &Path) -> (App, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let mut a = app(dir);
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    a.session.set_lineage_env(Arc::new(ScriptedAgent { answers: vec![answer()], ..Default::default() }), None);
    a.dispatch(Command::OpenRoot(root.clone()));
    // What Lenz confirms of an answer depends on the symbol index: asked before it is complete, less is Verified.
    settle(&mut a, |a| a.session.state().project().is_some() && a.session.state().index_coverage().indexed == 2);
    a.dispatch(Command::OpenRetained(root.join("cart.rb")));
    opened(&mut a, "cart.rb");
    a.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    (a, root)
}

fn opened(a: &mut App, name: &str) {
    settle(a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with(name)));
}

fn step(a: &App) -> Option<usize> { a.session.state().lineage().map(|v| v.step) }

/// Where Did This Come From? from the command palette, as typed, then the scripted answer.
fn ask(a: &mut App) {
    key(a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("Where Did This Come From".into()));
    key(a, KeyCode::Enter, KeyModifiers::NONE);
    settle(a, |a| a.session.state().lineage().is_some_and(|v| v.graph.is_some()));
}

fn control(a: &App, id: CommandId) -> ratatui::layout::Rect {
    a.layout.controls.iter().find(|(c, _)| *c == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {id:?} control"))
}

fn unchanged(a: &mut App, root: &Path) {
    back(a, "cart.rb");
    assert_eq!(std::fs::read_to_string(root.join("cart.rb")).unwrap(), CART);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let d = a.session.state().current_source().unwrap_or_else(|| panic!("no document: active {:?} loading {:?}", a.session.state().active().map(|t| t.source().to_path_buf()), a.session.state().loading()));
    let text = d.copy_range(0..d.len_bytes()).unwrap();
    assert!(text == CART || text == ORDERS, "the open document is unedited: {text:?}");
}

#[test]
fn tui_lineage_asks_from_the_palette_and_replays_by_keys_and_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!screen.contains("Lineage") && !screen.contains("came from"), "nothing shows before a question:\n{screen}");
    ask(&mut a);
    assert!(a.result_keys(), "its tab takes the keys");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Where did count come from?"), "{screen}");
    assert!(screen.contains("came from: params[:qty] → qty → count → count"), "the breadcrumb:\n{screen}");
    assert!(screen.contains("count  3  you asked here · claimed") && screen.contains("└┄ count  3  renamed · transform"), "the tree from the asked value, a claimed hand-off dashed:\n{screen}");
    assert!(screen.contains("└─ qty  \"3\"  assigned · transform  "), "a verified one solid:\n{screen}");
    assert!(screen.contains("Step 4 of 4") && screen.contains(" Claimed  count  Doubled into the total."), "what happens at the asked step:\n{screen}");
    assert!(screen.contains("── Verified by Lenz   ┄┄ Claimed by the Agent   Enter opens the code · r replays"), "{screen}");
    assert!(screen.contains(" cart.rb:4 ") && screen.contains(" 4  ") && screen.contains("@total = count * 2"), "the code around the step:\n{screen}");
    assert!(!screen.contains("Loading") && !screen.contains("Line 1"), "{screen}");
    // Right and Left step in the tree too.
    key(&mut a, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!((step(&a), a.session.state().lineage().map(|v| v.view)), (Some(2), Some(View::Diagram)));
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(3));
    if std::env::var_os("LENZ_SHOW").is_some() { for r in screen.chars().collect::<Vec<_>>().chunks(120) { eprintln!("{}", r.iter().collect::<String>()); } }

    // Typing and pasting go nowhere, least of all into the document, which shows the values at its lines' ends.
    for c in ['x', 'y'] { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    a.handle(Event::Paste("must not reach the document".into()));
    unchanged(&mut a, &root);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.result_keys() && screen.contains("e.g. count = 3") && !screen.contains("came from"), "{screen}");
    a.run(CommandId::FocusAgentPanel);

    // r: Replay from the origin.
    key(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    assert_eq!(a.session.state().lineage().map(|v| v.view), Some(View::Replay));
    let screen = draw_screen(&mut a, 120, 30);
    if std::env::var_os("LENZ_SHOW").is_some() { for r in screen.chars().collect::<Vec<_>>().chunks(120) { eprintln!("{}", r.iter().collect::<String>()); } }
    assert!(screen.contains("Step 1 of 4"), "{screen}");
    assert!(screen.contains("▶  1. params[:qty]  \"3\""), "the current step in the list:\n{screen}");
    assert!(screen.contains("Values so far") && screen.contains("▸ params[:qty]  \"3\""), "its value beside the steps:\n{screen}");
    // Enter opens its code, with the pointer at line 3; the command goes back.
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    opened(&mut a, "orders.rb");
    let screen = draw_screen(&mut a, 120, 30);
    let tab = a.session.state().active().unwrap().id();
    assert_eq!(a.session.state().lineage_pointer(tab), Some(2));
    let rows: Vec<String> = screen.chars().collect::<Vec<_>>().chunks(120).map(|r| r.iter().collect()).collect();
    assert!(rows.iter().any(|r| r.contains('▶') && r.contains("qty = params[:qty]")), "the gutter pointer:\n{screen}");
    a.run(CommandId::FocusAgentPanel);
    assert!(a.result_keys());

    // Down, End then Up, Right and Left move Replay.
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(1));
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(3));
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(2));
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(3));
    key(&mut a, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(step(&a), Some(2));

    // The header's controls and the list's rows by clicks.
    draw(&mut a, 120, 30);
    let first = control(&a, CommandId::LineageFirst);
    click(&mut a, first.x + 1, first.y);
    assert_eq!(step(&a), Some(0));
    draw(&mut a, 120, 30);
    let next = control(&a, CommandId::LineageNext);
    click(&mut a, next.x + 1, next.y);
    assert_eq!(step(&a), Some(1));
    draw(&mut a, 120, 30);
    let row = a.layout.lineage_rows.iter().find(|(_, node)| *node == 3).unwrap().0;
    click(&mut a, row.x + 4, row.y);
    assert_eq!(step(&a), Some(3), "the fourth step's row");
    draw(&mut a, 120, 30);
    assert_eq!(a.layout.lineage_values.iter().map(|(_, node)| *node).collect::<Vec<_>>(), [0, 1, 3], "count is one value, from its last step");
    let value = a.layout.lineage_values[1].0;
    click(&mut a, value.x + 4, value.y);
    assert_eq!(step(&a), Some(1), "a value so far leads to the step that gave it");
    draw(&mut a, 120, 30);
    let tree = control(&a, CommandId::LineageReplay);
    click(&mut a, tree.x + 1, tree.y);
    assert_eq!(a.session.state().lineage().map(|v| v.view), Some(View::Diagram));

    // A click on the selected step opens its code, and so does one on the code above the steps.
    for code in [false, true] {
        draw(&mut a, 120, 30);
        let node = a.session.state().lineage().unwrap().selected.unwrap();
        let at = if code { a.layout.lineage_code } else { a.layout.lineage_rows.iter().find(|(_, n)| *n == node).unwrap().0 };
        click(&mut a, at.x + 2, at.y);
        opened(&mut a, "cart.rb");
        assert!(!a.result_keys() && a.session.state().lineage().is_some());
        a.run(CommandId::FocusAgentPanel);
    }
    // The explorer takes the keys by Tab and a press gives them back; Escape keeps the tab; closing it ends it.
    draw(&mut a, 120, 30);
    let list = a.layout.lineage_list;
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert!(!a.result_keys());
    click(&mut a, list.x + 2, list.bottom() - 1);
    assert!(a.result_keys());
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().lineage().is_some(), "Escape keeps the tab, as any other");
    a.run(CommandId::Close);
    assert!(a.session.state().lineage().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.result_keys() && !screen.contains("came from") && !screen.contains("e.g. "), "{screen}");
    unchanged(&mut a, &root);
}

/// Beside its code: the step's file opens in the other pane, and a press in the result gives it the keys again.
#[test]
fn tui_lineage_stays_beside_the_code_it_opens_in_a_split_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    ask(&mut a);
    a.dispatch(Command::Split(code_core::session::Split::Columns));
    settle(&mut a, |a| a.session.state().loading().is_none());
    draw(&mut a, 160, 40);
    assert_eq!((a.session.state().result_pane(), a.layout.lineage), (Some(1), a.layout.panes[1].text));
    let origin = a.layout.lineage_rows.iter().find(|(_, n)| *n == 0).unwrap().0;
    for _ in 0..2 { click(&mut a, origin.x + 2, origin.y); }
    opened(&mut a, "orders.rb");
    let screen = draw_screen(&mut a, 160, 40);
    assert!(!a.result_keys() && a.session.state().focused_pane() == 0 && screen.contains("came from") && screen.contains("qty = params[:qty]   e.g."), "{screen}");
    let total = a.layout.lineage_rows.iter().find(|(_, n)| *n == 3).unwrap().0;
    click(&mut a, total.x + 2, total.y);
    assert!(a.result_keys() && step(&a) == Some(3));
    unchanged(&mut a, &root);
}

#[test]
fn tui_lineage_tab_clamps_its_scroll_and_survives_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    ask(&mut a);
    for (w, h) in [(20, 6), (1, 1), (40, 10), (8, 3), (0, 0), (120, 30)] {
        draw(&mut a, w, h);
        assert!(a.layout.lineage.bottom() <= h && a.layout.lineage.right() <= w);
        assert!(a.layout.lineage.is_empty() || !a.layout.lineage_list.is_empty(), "{w}x{h}: the list keeps a row");
        key(&mut a, KeyCode::End, KeyModifiers::NONE);
        key(&mut a, KeyCode::Up, KeyModifiers::NONE);
        draw(&mut a, w, h);
        assert!(a.layout.lineage.is_empty() || a.lineage_scroll <= a.layout.lineage_count.saturating_sub(a.layout.lineage_list.height as usize), "{w}x{h}: scroll {}", a.lineage_scroll);
    }
    // A short terminal shows few rows: the selection stays in view, the wheel stops at the last row.
    draw(&mut a, 60, 9);
    let list = a.layout.lineage_list;
    assert!(list.height >= 1 && list.height < 4, "{list:?}");
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    draw(&mut a, 60, 9);
    let rows = a.layout.lineage_count;
    let selected = a.session.state().lineage().and_then(|v| v.selected_row(&v.rows())).unwrap();
    assert!((a.lineage_scroll..a.lineage_scroll + list.height as usize).contains(&selected), "the selected row is shown");
    for _ in 0..10 { a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: list.x + 1, row: list.y, modifiers: KeyModifiers::NONE })); }
    assert_eq!(a.lineage_scroll, rows - list.height as usize);
    for _ in 0..10 { a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollUp, column: list.x + 1, row: list.y, modifiers: KeyModifiers::NONE })); }
    assert_eq!(a.lineage_scroll, 0);
    // Dismissed at a tiny size, by the menu's Close Lineage.
    draw(&mut a, 8, 3);
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("Close Lineage".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.session.state().lineage().is_none());
    draw(&mut a, 120, 30);
    assert!(a.layout.lineage.is_empty());
    unchanged(&mut a, &root);
}

#[test]
fn tui_lineage_cancel_from_the_header_while_the_agent_works() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    let agent = Arc::new(ScriptedAgent { answers: vec![answer()], ..Default::default() });
    agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    a.session.set_lineage_env(agent, None);
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("Where Did This Come From".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().lineage().is_some_and(|v| matches!(v.status, code_core::agent::lineage::Status::Asking { .. })));
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Asking local…") && a.agent_light.is_some(), "a light moves over it:\n{screen}");
    let cancel = control(&a, CommandId::CancelLineage);
    click(&mut a, cancel.x + 1, cancel.y);
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Cancelled") && a.agent_light.is_none(), "{screen}");
    assert!(!a.layout.controls.iter().any(|(id, _)| *id == CommandId::CancelLineage), "Cancel goes once nothing runs");
    unchanged(&mut a, &root);
}

#[test]
fn tui_lineage_lights_every_row_of_its_steps_line_and_follows_edits() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = lineage_app(dir.path());
    a.dispatch(Command::SetSoftWrap(true));
    ask(&mut a);
    back(&mut a, "cart.rb");
    let tab = a.session.state().active().unwrap().id();
    // Each row of the text: its line, whether its gutter and its text are lit, and the colours of its chip.
    let rows = |a: &mut App, width: u16| {
        let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, 30)).unwrap();
        // The first frame tells the core the width it wraps at.
        for _ in 0..2 { terminal.draw(|f| a.draw(f)).unwrap(); }
        let marks = a.session.state().agent_marks(tab);
        let ground = crate::render::color(marks.ground);
        let (buffer, pane) = (terminal.backend().buffer().clone(), &a.layout.panes[0]);
        pane.rows.iter().map(|&(y, line, _)| {
            let chip = marks.chip(line).is_some_and(|c| (pane.text.x..pane.text.right()).any(|x| buffer[(x, y)].bg == crate::render::color(c.fill) && buffer[(x, y)].fg == crate::render::color(c.fg)));
            (line, buffer[(pane.text.x - 2, y)].bg == ground && buffer[(pane.text.x, y)].bg == ground, chip)
        }).collect::<Vec<_>>()
    };
    assert_eq!(rows(&mut a, 120)[..5], [(0, false, false), (1, false, true), (2, false, true), (3, true, true), (4, false, false)]);
    // Wrapped, each row of the line is lit; its chip is on the last one where that has room.
    let wrapped = rows(&mut a, 24);
    assert!(wrapped.iter().filter(|(line, ..)| *line == 3).count() > 1, "{wrapped:?}");
    assert!(wrapped.iter().all(|(line, lit, _)| *lit == (*line == 3)), "{wrapped:?}");
    // A line typed above moves them; closed, nothing is left.
    let source = a.session.state().current_source().unwrap().key();
    a.dispatch(Command::Edit { tab, expected: source, edits: vec![code_core::text::TextEdit { range: 0..0, text: "# a cart\n".into() }], kind: code_core::text::EditKind::Typing });
    assert_eq!(rows(&mut a, 120)[..5], [(1, false, false), (2, false, true), (3, false, true), (4, true, true), (5, false, false)], "the text on screen stays where it was");
    a.dispatch(Command::Lineage(code_core::session::LineageCommand::Close));
    assert!(rows(&mut a, 120).iter().all(|(_, lit, chip)| !lit && !chip));
}

#[test]
fn tui_lineage_is_readable_in_a_dark_and_a_light_theme() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = lineage_app(dir.path());
    let shot = |a: &mut App, width, height, name: &str| super::chat::shot_of(a, width, height, name, |a| a.layout.lineage);
    ask(&mut a);
    shot(&mut a, 120, 30, "lineage-tree");
    key(&mut a, KeyCode::Char('r'), KeyModifiers::NONE);
    for _ in 0..2 { key(&mut a, KeyCode::Right, KeyModifiers::NONE); }
    shot(&mut a, 120, 30, "lineage-replay");
    shot(&mut a, 64, 24, "lineage-replay-narrow");
    // Without the keys the selected row keeps its place, in the quieter colour.
    a.focus = Focus::Tree;
    shot(&mut a, 120, 30, "lineage-replay-unfocused");
}
