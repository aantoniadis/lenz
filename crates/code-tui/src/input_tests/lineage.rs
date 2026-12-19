//! A trace beside the code: the steps' values at their lines' ends and the pointer in the gutter, also over wrapped rows and
//! after edits, and the code a stop opens in the other pane. Its canvas is tested in `canvas.rs`. A scripted Agent answers; no
//! file changes.
use super::*;
use code_core::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
use code_core::session::{AgentsPaths, CommandId, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;

pub(super) fn lineage_app(dir: &Path) -> (App, std::path::PathBuf) { with_answer(dir, answer()) }

/// cart.rb with the caret on `count` in line 4, and an Agent that gives `answer`.
pub(super) fn with_answer(dir: &Path, answer: String) -> (App, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let mut a = app(dir);
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    a.session.set_lineage_env(Arc::new(ScriptedAgent { answers: vec![answer], ..Default::default() }), None);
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

/// Where Did This Come From? from the command palette, as typed, then the scripted answer.
fn ask(a: &mut App) {
    key(a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste("Where Did This Come From".into()));
    key(a, KeyCode::Enter, KeyModifiers::NONE);
    settle(a, |a| a.session.state().lineage().is_some_and(|v| v.graph.is_some()));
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
fn tui_lineage_tells_its_values_in_the_code_until_its_tab_closes() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    assert!(!draw_screen(&mut a, 120, 30).contains("e.g. "), "nothing shows before a question");
    ask(&mut a);
    unchanged(&mut a, &root);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.result_keys() && screen.contains("e.g. count = 3"), "{screen}");
    // The stop the user is on is pointed at in the gutter of its file.
    a.show_result();
    key(&mut a, KeyCode::Home, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    opened(&mut a, "orders.rb");
    let screen = draw_screen(&mut a, 120, 30);
    let tab = a.session.state().active().unwrap().id();
    assert_eq!(a.session.state().lineage_pointer(tab), Some(2));
    assert!(screen.chars().collect::<Vec<_>>().chunks(120).map(|r| r.iter().collect::<String>()).any(|r| r.contains('▶') && r.contains("qty = params[:qty]")), "the gutter pointer:\n{screen}");
    a.show_result();
    a.run(CommandId::Close);
    settle(&mut a, |a| a.session.state().loading().is_none());
    assert!(!draw_screen(&mut a, 120, 30).contains("e.g. "));
    unchanged(&mut a, &root);
}

/// Beside its code: a stop's file opens in the other pane, and a press on the canvas gives it the keys again.
#[test]
fn tui_lineage_stays_beside_the_code_it_opens_in_a_split_terminal() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = lineage_app(dir.path());
    ask(&mut a);
    a.dispatch(Command::Split(code_core::session::Split::Columns));
    settle(&mut a, |a| a.session.state().loading().is_none());
    draw(&mut a, 160, 40);
    let canvas = |a: &App| a.layout.canvases.first().cloned().expect("a canvas");
    assert_eq!((canvas(&a).pane, canvas(&a).area), (1, a.layout.panes[1].text));
    let first = canvas(&a).mark(0).unwrap();
    for _ in 0..2 { click(&mut a, first.x, first.y); draw(&mut a, 160, 40); }
    opened(&mut a, "orders.rb");
    let screen = draw_screen(&mut a, 160, 40);
    assert!(!a.result_keys() && a.session.state().focused_pane() == 0 && screen.contains("Stop 1 of 4") && screen.contains("qty = params[:qty]   e.g."), "{screen}");
    let next = canvas(&a).mark(1).unwrap();
    click(&mut a, next.x, next.y);
    assert!(a.result_keys() && a.session.state().canvas().is_some_and(|c| c.at() == 1));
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

