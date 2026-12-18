//! Sketch through the terminal's real keys, pastes, clicks and the wheel: the Case picker from the command palette,
//! the panel's lines with values and Origins, the editor's fades and Origin highlight, Compare side by side and
//! unified, tiny terminals, scroll clamping, Cancel and dismissal. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::sketch::{Status, FADE_LEGEND};
use code_core::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use code_core::session::{AgentsPaths, CommandId, ScriptedAgent, TestAgentsHost};
use lenz_content::goto::LineColumn;

fn scripted(answers: Vec<String>) -> Arc<ScriptedAgent> { Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// A project with shipping.rb open, the caret inside `cost` and a local Agent answering `speed = :express`.
fn sketch_app(dir: &Path) -> (App, std::path::PathBuf) {
    let root = dir.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let mut a = app(dir);
    let paths = AgentsPaths { agents: dir.join("config/lenz/agents.toml"), secrets: dir.join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    a.session.set_agents_env(paths, Arc::new(TestAgentsHost::default()));
    a.session.set_sketch_env(scripted(vec![express(), pickup()]), None);
    a.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut a, |a| a.session.state().project().is_some());
    a.dispatch(Command::OpenRetained(root.join("shipping.rb")));
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with("shipping.rb")));
    a.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut a, |a| a.session.disabled(CommandId::SketchCase).is_none());
    (a, root)
}

/// A command from the palette, as typed.
fn palette(a: &mut App, label: &str) {
    key(a, KeyCode::F(10), KeyModifiers::NONE);
    a.handle(Event::Paste(label.into()));
    key(a, KeyCode::Enter, KeyModifiers::NONE);
}

/// Opens the picker from the palette and waits for its proposals.
fn open_picker(a: &mut App, label: &str) {
    palette(a, label);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker), "the picker opens");
    settle(a, |a| a.session.state().case_picker().is_some_and(|p| !p.loading));
}

fn run_done(a: &App, run: usize) -> bool { a.session.state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == Status::Done) }

fn selected(a: &App) -> Option<(usize, usize)> { a.session.state().sketch().and_then(|v| v.selected) }

fn control(a: &App, id: CommandId) -> ratatui::layout::Rect {
    a.layout.controls.iter().find(|(c, _)| *c == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {id:?} control"))
}

fn rows(screen: &str, width: usize) -> Vec<String> { screen.chars().collect::<Vec<_>>().chunks(width).map(|r| r.iter().collect()).collect() }

fn unchanged(a: &mut App, root: &Path) {
    settle(a, |a| a.session.state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("shipping.rb")).unwrap(), SHIPPING);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let d = a.session.state().current_source().expect("a document is open");
    assert_eq!(d.copy_range(0..d.len_bytes()).unwrap(), SHIPPING, "the open document is unedited");
}

#[test]
fn tui_ai_features_off_takes_the_sketch_panel_its_marks_and_the_status_item_away() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    open_picker(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    let tab = a.session.state().active().unwrap().id();
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("AI: local") && screen.contains(FADE_LEGEND), "{screen}");
    assert!(!a.session.state().sketch_fades(tab).is_empty());

    // The panel has the keys: F10 leaves it for the palette, where the setting reads on.
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    palette(&mut a, "AI Features");
    assert!(!a.session.state().ai_on());
    assert!(a.modal.is_none() && a.session.state().sketch().is_none() && a.session.state().sketch_fades(tab).is_empty());
    let screen = draw_screen(&mut a, 120, 30);
    for gone in ["AI:", FADE_LEGEND, "Sketch", "cost for speed"] { assert!(!screen.contains(gone), "{gone} still shows: {screen}"); }
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    let labels: Vec<String> = a.choices().into_iter().map(|c| c.label).collect();
    assert!(labels.iter().any(|l| l.ends_with("○ AI Features")), "{labels:?}");
    for id in CommandId::ALL.into_iter().filter(|id| id.is_ai()) {
        assert!(!labels.iter().any(|l| l.ends_with(id.label())), "{} is offered while AI is off", id.label());
    }
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    // A typed AI command finds nothing to run.
    palette(&mut a, "Sketch for Case");
    assert!(a.session.state().case_picker().is_none() && a.session.state().sketch().is_none());
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);

    palette(&mut a, "AI Features");
    assert!(a.session.state().ai_on() && a.session.state().sketch().is_none(), "on again, nothing comes back by itself");
    open_picker(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_picks_a_case_and_selects_lines_by_keys_and_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    open_picker(&mut a, "Sketch for Case");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Sketch cost for Case…") && screen.contains("Proposed from 3 calls read"), "{screen}");
    assert!(screen.contains("speed = :pickup · 1 caller") && screen.contains("speed = :express · 2 callers"), "{screen}");
    assert!(screen.contains("Other Case:") && screen.contains("[Sketch]") && screen.contains("[Cancel]"), "{screen}");
    // Typing goes to the picker's field, never the document; Down picks :express and Enter asks it.
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    a.handle(Event::Paste("speed".into()));
    assert_eq!(a.session.state().case_picker().map(|p| p.typed.as_str()), Some("speed"));
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none() && a.sketch_focus, "the panel takes the keys");
    settle(&mut a, |a| run_done(a, 0));
    let screen = draw_screen(&mut a, 120, 30);
    if std::env::var_os("LENZ_SHOW").is_some() { for r in rows(&screen, 120) { eprintln!("{r}"); } }
    assert!(screen.contains("cost for speed = :express") && screen.contains("3 lines · 4 of 12 faded"), "{screen}");
    assert!(screen.contains(FADE_LEGEND), "{screen}");
    assert!(screen.contains("base = base * 2 + 5  = 21  ← 7–8"), "a line with its value and Origins:\n{screen}");
    // The editor dims and marks faded lines: `return 0` cannot run, the Agent says the else does not.
    let pane = a.layout.panes.first().map(|g| g.text).unwrap();
    let shown = rows(&screen, 120);
    assert!(shown.iter().skip(pane.y as usize).any(|r| r.contains('×') && r.contains("return 0")), "{screen}");
    assert!(shown.iter().skip(pane.y as usize).any(|r| r.contains('~') && r.contains("else")), "{screen}");

    // Typing and pasting go to the panel, never into the document.
    for c in ['x', 'y'] { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    a.handle(Event::Paste("must not reach the document".into()));
    unchanged(&mut a, &root);

    // Down selects the second line: its Origins are highlighted in the editor; End then Up; a click on a row.
    let tab = a.session.state().active().unwrap().id();
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    assert_eq!(a.session.state().sketch_origins(tab), std::iter::once(6..=7).collect::<Vec<_>>());
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 2)));
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    draw(&mut a, 120, 30);
    let list = a.layout.sketch_list;
    click(&mut a, list.x + 4, list.y);
    assert_eq!(selected(&a), Some((0, 0)));

    // A click in the editor leaves the panel; Escape there does not close it; Escape in the panel does.
    let pane = a.layout.panes.first().map(|g| g.text).unwrap();
    click(&mut a, pane.x + 2, pane.y);
    assert!(!a.sketch_focus);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().sketch().is_some());
    draw(&mut a, 120, 30);
    let list = a.layout.sketch_list;
    click(&mut a, list.x + 2, list.y + 1);
    assert!(a.sketch_focus);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().sketch().is_none(), "Escape in the panel closes the Sketch");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.sketch_focus && !screen.contains("cost for speed") && !screen.contains('×'), "{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_compare_side_by_side_and_unified_in_narrow_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    // A typed Case: the typed row, pasted, then Enter.
    open_picker(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    a.handle(Event::Paste("speed = :express".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    // c: Compare Cases…, whose typed row starts from the subject; a click picks :pickup and a second click asks it.
    a.session.set_sketch_env(scripted(vec![pickup()]), None);
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker));
    settle(&mut a, |a| a.session.state().case_picker().is_some_and(|p| !p.loading));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Compare cost with Case…") && screen.contains("[Compare]") && screen.contains("speed = "), "{screen}");
    let (row, _) = a.layout.picker_rows.first().copied().expect("a proposal row");
    let (typed, _) = a.layout.picker_rows.iter().copied().find(|(_, i)| i.is_none()).expect("the typed row");
    click(&mut a, typed.x + 2, typed.y);
    assert_eq!(a.session.state().case_picker().map(|p| p.selected), Some(1), "a click on the typed row focuses it");
    click(&mut a, row.x + 2, row.y);
    assert!(a.modal.is_some(), "the first click selects");
    click(&mut a, row.x + 2, row.y);
    assert!(a.modal.is_none(), "a click on the selected row asks it");
    settle(&mut a, |a| run_done(a, 1));

    let screen = draw_screen(&mut a, 120, 30);
    if std::env::var_os("LENZ_SHOW").is_some() { for r in rows(&screen, 120) { eprintln!("{r}"); } }
    assert!(screen.contains("cost: speed = :express vs speed = :pickup"), "{screen}");
    let divider = a.layout.sketch_divider.expect("side by side");
    let list = a.layout.sketch_list;
    let first = &rows(&screen, 120)[list.y as usize];
    assert!(first.contains("= 8") && first.contains("= 4") && first.contains('│'), "both Cases' first line on one row:\n{screen}");
    // A click on the right half selects the second Case's line; Left and Right switch sides.
    click(&mut a, divider + 4, list.y);
    assert_eq!(selected(&a), Some((1, 0)));
    key(&mut a, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 0)));
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((1, 0)));
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((1, 1)), "the last row holds only the second Case's line");

    // Narrow: unified, `-` only the first Case, `+` only the second, both values on a shared line.
    let screen = draw_screen(&mut a, 60, 24);
    assert!(a.layout.sketch_divider.is_none(), "unified");
    assert!(screen.contains("- base = base * 2 + 5") && screen.contains("+ return 0") && screen.contains("= 8 → 4"), "{screen}");

    // One Case: the header's control ends the Compare.
    draw(&mut a, 120, 30);
    let one = control(&a, CommandId::SketchEndCompare);
    click(&mut a, one.x + 1, one.y);
    assert_eq!(a.session.state().sketch().map(|v| v.runs.len()), Some(1));
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_panel_and_picker_clamp_and_survive_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    // The picker at tiny sizes: drawn without panics, dismissed by Escape.
    open_picker(&mut a, "Sketch for Case");
    for (w, h) in [(20, 6), (1, 1), (8, 3), (0, 0), (40, 8)] {
        draw(&mut a, w, h);
        assert!(a.layout.modal.bottom() <= h && a.layout.modal.right() <= w);
    }
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    assert!(a.modal.is_none() && a.session.state().case_picker().is_none());
    // The panel: End then Up at every size keeps the scroll within the rows.
    open_picker(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    for (w, h) in [(20, 6), (1, 1), (40, 10), (8, 3), (0, 0), (120, 30)] {
        draw(&mut a, w, h);
        assert!(a.layout.sketch.bottom() <= h && a.layout.sketch.right() <= w);
        key(&mut a, KeyCode::End, KeyModifiers::NONE);
        key(&mut a, KeyCode::Up, KeyModifiers::NONE);
        draw(&mut a, w, h);
        let count = a.session.state().sketch().map_or(0, |v| v.list().len());
        assert!(a.sketch_scroll <= count.saturating_sub(a.layout.sketch_list.height as usize), "{w}x{h}: scroll {}", a.sketch_scroll);
    }
    // A short panel shows one row: the selection stays in view, the wheel stops at the last row.
    draw(&mut a, 60, 14);
    let list = a.layout.sketch_list;
    assert!(list.height >= 1 && list.height < 3, "{list:?}");
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    draw(&mut a, 60, 14);
    let shown = a.session.state().sketch().and_then(|v| v.selected_row(&v.list())).unwrap();
    assert!((a.sketch_scroll..a.sketch_scroll + list.height as usize).contains(&shown), "the selected row is shown");
    let count = a.session.state().sketch().map_or(0, |v| v.list().len());
    for _ in 0..10 { a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: list.x + 1, row: list.y, modifiers: KeyModifiers::NONE })); }
    assert_eq!(a.sketch_scroll, count - list.height as usize);
    for _ in 0..10 { a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::ScrollUp, column: list.x + 1, row: list.y, modifiers: KeyModifiers::NONE })); }
    assert_eq!(a.sketch_scroll, 0);
    // Dismissed at a tiny size, by the menu's Close Sketch.
    draw(&mut a, 8, 3);
    palette(&mut a, "Close Sketch");
    assert!(a.session.state().sketch().is_none());
    draw(&mut a, 120, 30);
    assert!(a.layout.sketch.is_empty());
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_cancel_from_the_header_while_the_agent_works() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    let agent = scripted(vec![express()]);
    agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    a.session.set_sketch_env(agent, None);
    open_picker(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().sketch().is_some_and(|v| matches!(v.runs[0].status, Status::Asking { .. })));
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Asking local…"), "{screen}");
    let cancel = control(&a, CommandId::CancelSketch);
    click(&mut a, cancel.x + 1, cancel.y);
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Cancelled"), "{screen}");
    assert!(!a.layout.controls.iter().any(|(id, _)| *id == CommandId::CancelSketch), "Cancel goes once nothing runs");
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_class_proposes_states_and_its_panel_asks_another_state_or_compares() {
    use code_core::session::sketch_demo::{order_paid, ORDER};
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    std::fs::write(root.join("order.rb"), ORDER).unwrap();
    a.session.set_sketch_env(scripted(vec![order_paid()]), None);
    a.dispatch(Command::OpenRetained(root.join("order.rb")));
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with("order.rb")));
    a.dispatch(Command::GoToLine(LineColumn { line: 7, column: Some(5) }));
    settle(&mut a, |a| a.session.disabled(CommandId::SketchClass).is_none());
    open_picker(&mut a, "Sketch Class for State");
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Sketch Order for State…") && screen.contains("Proposed from 3 writes read"), "{screen}");
    assert!(screen.contains("status = :paid · 1 write") && screen.contains("status = :shipped · 1 write"), "{screen}");
    assert!(screen.contains("Other State:"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Order for status = :paid") && screen.contains("@status = :shipped  = :shipped  ← 11–12"), "{screen}");
    assert!(screen.contains("State…"), "the header asks another state:\n{screen}");
    let pane = a.layout.panes.first().map(|g| g.text).unwrap();
    assert!(rows(&screen, 120).iter().skip(pane.y as usize).any(|r| r.contains('×') && r.contains("raise 'not paid'")), "{screen}");
    a.layout.controls.iter().find(|(c, _)| *c == CommandId::SketchClass).expect("a State… control");

    // `n` in the panel asks another state of the class; `c` compares with a second state.
    key(&mut a, KeyCode::Char('n'), KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().case_picker().is_some_and(|p| !p.loading));
    assert!(draw_screen(&mut a, 120, 30).contains("Sketch Order for State…"));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none() && a.session.state().sketch().is_some());
    a.sketch_focus = true;
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().case_picker().is_some_and(|p| !p.loading));
    assert!(draw_screen(&mut a, 120, 30).contains("Compare Order with State…"));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    a.sketch_focus = true;
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().sketch().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
