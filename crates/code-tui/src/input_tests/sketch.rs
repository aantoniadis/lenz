//! Sketch through the terminal's real keys, pastes, clicks and the wheel: its tab from the command palette with its
//! Cases as chips, `Other…` and its picker, the original beside the Sketch's lines with values and Origins, the
//! editor's fades and Origin highlight, Compare side by side and unified, tiny terminals, scroll clamping, Cancel and
//! dismissal. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::sketch::{Pick, SketchView, Status, FADE_LEGEND};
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

/// Opens the panel from the palette and waits for its Cases: no dialog, and the keys are on its chips.
fn open_panel(a: &mut App, label: &str) {
    palette(a, label);
    assert!(a.modal.is_none() && a.result_keys(), "its tab opens and takes the keys");
    settle(a, |a| a.session.state().sketch().is_some_and(|v| !v.cases.loading));
    draw(a, 120, 30);
}

/// Clicks the chip that picks `pick`.
fn press_chip(a: &mut App, pick: Pick) {
    let (rect, _) = a.layout.sketch_chips.iter().find(|(_, p)| *p == pick).copied().unwrap_or_else(|| panic!("no {pick:?} chip"));
    click(a, rect.x + 1, rect.y);
}

/// The picker that `Other…` opens over the panel.
fn open_picker(a: &mut App) {
    press_chip(a, Pick::Other);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker), "Other… opens the picker");
}

fn keys(a: &mut App, codes: &[KeyCode]) { for code in codes { key(a, *code, KeyModifiers::NONE); } }

/// The panel's text is readable in a dark and a light theme.
fn shot(a: &mut App, width: u16, height: u16, name: &str) { super::chat::shot_of(a, width, height, name, |a| a.layout.sketch); }

fn run_done(a: &App, run: usize) -> bool { a.session.state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == Status::Done) }

fn selected(a: &App) -> Option<(usize, usize)> { a.session.state().sketch().and_then(|v| v.selected) }

fn control(a: &App, id: CommandId) -> ratatui::layout::Rect {
    a.layout.controls.iter().find(|(c, _)| *c == id).map(|(_, r)| *r).unwrap_or_else(|| panic!("no {id:?} control"))
}

fn rows(screen: &str, width: usize) -> Vec<String> { screen.chars().collect::<Vec<_>>().chunks(width).map(|r| r.iter().collect()).collect() }

/// The screen with the code of `name` in front; the Sketch's tab comes back with the keys.
fn code(a: &mut App, name: &str) -> String {
    back(a, name);
    let screen = draw_screen(a, 120, 30);
    palette(a, "Go to Lineage or Sketch");
    draw(a, 120, 30);
    assert!(a.result_keys());
    screen
}

fn unchanged(a: &mut App, root: &Path) {
    back(a, "shipping.rb");
    assert_eq!(std::fs::read_to_string(root.join("shipping.rb")).unwrap(), SHIPPING);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let d = a.session.state().current_source().expect("a document is open");
    assert_eq!(d.copy_range(0..d.len_bytes()).unwrap(), SHIPPING, "the open document is unedited");
}

#[test]
fn tui_ai_features_off_takes_the_sketch_panel_its_marks_and_the_status_item_away() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    open_panel(&mut a, "Sketch for Case");
    keys(&mut a, &[KeyCode::Right, KeyCode::Enter]);
    settle(&mut a, |a| run_done(a, 0));
    let tab = a.session.state().tabs().iter().find(|t| t.title() == "shipping.rb").unwrap().id();
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("AI: local") && screen.contains(FADE_LEGEND), "{screen}");
    assert!(!a.session.state().sketch_fades(tab).is_empty());

    // The tab has the keys: F10 leaves it for the palette, where the setting reads on.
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
    settle(&mut a, |a| a.session.disabled(CommandId::SketchCase).is_none());
    open_panel(&mut a, "Sketch for Case");
    a.run(CommandId::Close);
    assert!(a.session.state().sketch().is_none());
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_picks_a_case_and_selects_lines_by_keys_and_clicks() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    open_panel(&mut a, "Sketch for Case");
    // The method beside an empty Sketch, its Cases as chips and the keys on the first.
    let screen = draw_screen(&mut a, 120, 30);
    for said in ["Sketch of cost", SketchView::BADGE, "speed =", " :pickup · 1 caller ", " :express · 2 callers ", "Other…", "Compare", "Original · 12 lines", "Pick a Case above", "def cost"] {
        assert!(screen.contains(said), "{said} is missing:\n{screen}");
    }
    assert_eq!(a.session.state().sketch().and_then(|v| v.chip), Some(0));
    shot(&mut a, 120, 30, "sketch-chooser");
    // Other… opens the picker for a Case that is not proposed.
    open_picker(&mut a);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Sketch cost for Case…") && screen.contains("Proposed from 3 calls read"), "{screen}");
    assert!(screen.contains("speed = :pickup · 1 caller") && screen.contains("speed = :express · 2 callers"), "{screen}");
    assert!(screen.contains("Other Case:") && screen.contains("[Sketch]") && screen.contains("[Cancel]"), "{screen}");
    // Typing goes to the picker's field, never the document; Down wraps to :pickup, then :express, and Enter asks it.
    a.handle(Event::Paste("speed".into()));
    assert_eq!(a.session.state().case_picker().map(|p| p.typed.as_str()), Some("speed"));
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none() && a.result_keys(), "the tab takes the keys");
    settle(&mut a, |a| run_done(a, 0));
    let screen = draw_screen(&mut a, 120, 30);
    if std::env::var_os("LENZ_SHOW").is_some() { for r in rows(&screen, 120) { eprintln!("{r}"); } }
    assert!(screen.contains("cost for speed = :express") && screen.contains("3 lines · 4 of 12 faded"), "{screen}");
    assert!(screen.contains(FADE_LEGEND) && screen.contains("[:express · 2 callers]"), "the shown Case is marked without color:\n{screen}");
    let line = rows(&screen, 120).into_iter().find(|r| r.contains("base = base * 2 + 5  = 21")).unwrap_or_else(|| panic!("a line with its value:\n{screen}"));
    assert!(line.trim_end().ends_with("← L7–8"), "its Origins end at the right edge: {line}");
    // The Original column fades the same lines as the editor, with the same marks.
    let original = a.layout.sketch_original;
    let beside: Vec<String> = rows(&screen, 120)[original.y as usize..original.bottom() as usize].iter().map(|r| r.chars().skip(original.x as usize).take(original.width as usize).collect()).collect();
    assert!(beside.iter().any(|r| r.contains(" 5 × ") && r.contains("return 0")) && beside.iter().any(|r| r.contains(" 9 ~ ") && r.contains("else")), "{beside:#?}");
    // The editor dims and marks faded lines: `return 0` cannot run, the Agent says the else does not.
    let screen = code(&mut a, "shipping.rb");
    let shown = rows(&screen, 120);
    assert!(shown.iter().any(|r| r.contains('×') && r.contains("return 0")), "{screen}");
    assert!(shown.iter().any(|r| r.contains('~') && r.contains("else")), "{screen}");

    // Typing and pasting go nowhere, least of all into the document.
    for c in ['x', 'y'] { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    a.handle(Event::Paste("must not reach the document".into()));
    unchanged(&mut a, &root);
    let tab = a.session.state().active().unwrap().id();
    palette(&mut a, "Go to Lineage or Sketch");

    // Down leaves the chips for the list, then selects the second line: its Origins are highlighted in the editor and
    // lit in the Original column; End then Up; a click on a row.
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 0)));
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    shot(&mut a, 120, 30, "sketch-line");
    assert!(a.session.state().sketch_original(0, 12).unwrap().iter().filter(|l| l.lit).map(|l| l.number).eq([7, 8]));
    assert_eq!(a.session.state().sketch_origins(tab), std::iter::once(6..=7).collect::<Vec<_>>());
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 2)));
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    draw(&mut a, 120, 30);
    let list = a.layout.sketch_list;
    click(&mut a, list.x + 4, list.y);
    assert_eq!(selected(&a), Some((0, 0)));

    // A click on the selected line opens its code, and Enter too; the command gives the Sketch the keys back.
    draw(&mut a, 120, 30);
    click(&mut a, list.x + 4, list.y);
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some());
    assert!(!a.result_keys());
    palette(&mut a, "Go to Lineage or Sketch");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(!a.result_keys());
    palette(&mut a, "Go to Lineage or Sketch");
    // Tab goes on to the explorer, and a click comes back. Escape keeps the tab; closing it ends the Sketch.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert!(!a.result_keys());
    draw(&mut a, 120, 30);
    let list = a.layout.sketch_list;
    click(&mut a, list.x + 2, list.y + 1);
    assert!(a.result_keys() && selected(&a) == Some((0, 1)));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().sketch().is_some());
    a.run(CommandId::Close);
    assert!(a.session.state().sketch().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.result_keys() && !screen.contains("cost for speed") && !screen.contains('×'), "{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_compare_side_by_side_and_unified_in_narrow_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    // A typed Case: Other…, pasted, then Enter.
    open_panel(&mut a, "Sketch for Case");
    open_picker(&mut a);
    a.handle(Event::Paste("speed = :express".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    // c: the chips pick the second Case, without the first. Other… lists it too, its typed row started from the
    // subject: a click picks :pickup and a second click asks it.
    a.session.set_sketch_env(scripted(vec![pickup()]), None);
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("speed = :express compared with") && screen.contains("One Case") && a.layout.sketch_chips.len() == 3, "{screen}");
    open_picker(&mut a);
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
    for said in ["speed = :express: 3 lines", "speed = :pickup: 2 lines", "1 shared · 3 differ", " only :express ", " only :pickup ", "same line, another value"] {
        assert!(screen.contains(said), "{said} is missing:\n{screen}");
    }
    assert!(screen.contains("- base = base * 2 + 5") && screen.contains("+ return 0"), "a line only one Case has is marked, not only tinted:\n{screen}");
    shot(&mut a, 120, 30, "sketch-compare");
    draw(&mut a, 120, 30);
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

    shot(&mut a, 120, 30, "sketch-compare-line");
    shot(&mut a, 60, 24, "sketch-compare-narrow");
    // Narrow: unified, `-` only the first Case, `+` only the second, both values on a shared line.
    let screen = draw_screen(&mut a, 60, 24);
    assert!(a.layout.sketch_divider.is_none(), "unified");
    assert!(screen.contains("- base = base * 2 + 5") && screen.contains("+ return 0") && screen.contains("= 8 → 4"), "{screen}");

    // One Case: the strip's last chip ends the Compare; a click on a Case then shows it instead.
    draw(&mut a, 120, 30);
    press_chip(&mut a, Pick::Compare);
    assert_eq!(a.session.state().sketch().map(|v| v.runs.len()), Some(1));
    a.session.set_sketch_env(scripted(vec![pickup()]), None);
    draw(&mut a, 120, 30);
    press_chip(&mut a, Pick::Case(0));
    settle(&mut a, |a| run_done(a, 0));
    assert!(draw_screen(&mut a, 120, 30).contains("cost for speed = :pickup"));
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_tab_and_picker_clamp_and_survive_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    // The picker at tiny sizes: drawn without panics, dismissed by Escape, which leaves the panel behind it.
    open_panel(&mut a, "Sketch for Case");
    open_picker(&mut a);
    for (w, h) in [(20, 6), (1, 1), (8, 3), (0, 0), (40, 8)] {
        draw(&mut a, w, h);
        assert!(a.layout.modal.bottom() <= h && a.layout.modal.right() <= w);
    }
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    assert!(a.modal.is_none() && a.session.state().case_picker().is_none() && a.session.state().sketch().is_some());
    // The panel: End then Up at every size keeps the scroll within the rows.
    open_panel(&mut a, "Sketch for Case");
    keys(&mut a, &[KeyCode::Right, KeyCode::Enter]);
    settle(&mut a, |a| run_done(a, 0));
    for (w, h) in [(20, 6), (1, 1), (40, 10), (8, 3), (0, 0), (120, 30)] {
        draw(&mut a, w, h);
        assert!(a.layout.sketch.bottom() <= h && a.layout.sketch.right() <= w);
        let inside = a.layout.sketch;
        assert!(a.layout.sketch_chips.iter().map(|(r, _)| *r).chain([a.layout.sketch_list, a.layout.sketch_original]).filter(|r| !r.is_empty()).all(|r| r.intersection(inside) == r), "{w}x{h}: inside the panel");
        keys(&mut a, &[KeyCode::Down, KeyCode::End, KeyCode::Up]);
        draw(&mut a, w, h);
        let count = a.session.state().sketch().map_or(0, |v| v.list().len());
        assert!(a.sketch_scroll <= count.saturating_sub(a.layout.sketch_list.height as usize), "{w}x{h}: scroll {}", a.sketch_scroll);
    }
    // A short terminal shows one or two rows: the selection stays in view, the wheel stops at the last row.
    draw(&mut a, 60, 8);
    let list = a.layout.sketch_list;
    assert!(list.height >= 1 && list.height < 3, "{list:?}");
    keys(&mut a, &[KeyCode::Down, KeyCode::End]);
    draw(&mut a, 60, 8);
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
    open_panel(&mut a, "Sketch for Case");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| a.session.state().sketch().is_some_and(|v| matches!(v.runs.first().map(|r| &r.status), Some(Status::Asking { .. }))));
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Asking local…") && a.agent_light.is_some(), "a light moves over it:\n{screen}");
    let cancel = control(&a, CommandId::CancelSketch);
    click(&mut a, cancel.x + 1, cancel.y);
    let screen = draw_screen(&mut a, 100, 24);
    assert!(screen.contains("Cancelled"), "{screen}");
    shot(&mut a, 100, 24, "sketch-cancelled");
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
    open_panel(&mut a, "Sketch Class for State");
    open_picker(&mut a);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Sketch Order for State…") && screen.contains("Proposed from 3 writes read"), "{screen}");
    assert!(screen.contains("status = :paid · 1 write") && screen.contains("status = :shipped · 1 write"), "{screen}");
    assert!(screen.contains("Other State:"), "{screen}");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    press_chip(&mut a, Pick::Case(0));
    settle(&mut a, |a| run_done(a, 0));
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("Order for status = :paid") && rows(&screen, 120).iter().any(|r| r.contains("@status = :shipped  = :shipped") && r.trim_end().ends_with("← L11–12")), "{screen}");
    let screen = code(&mut a, "order.rb");
    assert!(rows(&screen, 120).iter().any(|r| r.contains('×') && r.contains("raise 'not paid'")), "{screen}");

    // `n` in the panel goes to the shown state's chip; `c` compares with a second state, and again goes back to one.
    keys(&mut a, &[KeyCode::Down, KeyCode::Char('n')]);
    assert_eq!(a.session.state().sketch().and_then(|v| v.chip), Some(0));
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("status = :paid compared with") && screen.contains("One State") && a.layout.sketch_chips.len() == 4, "{screen}");
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    assert_eq!(a.layout.sketch_chips.len(), 5);
    a.run(CommandId::Close);
    assert!(a.session.state().sketch().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
