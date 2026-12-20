//! Sketch through the terminal's real keys, pastes, clicks and the wheel: its tab from the command palette with its
//! Cases as chips, `Other…` and its picker, the method beside the lines that run with their values, what does not run
//! folded, the editor's fades and Origin highlight, Compare, narrow and tiny terminals, scroll clamping, Cancel and dismissal. A scripted Agent answers; no file changes.
use super::*;
use crate::render::canvas::CanvasGeometry;
use code_core::agent::canvas::chart::code::Part;
use code_core::agent::canvas::chart::{Plate, Tone};
use code_core::agent::sketch::{ChipState, Pick, SketchView, Status};
use code_core::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use code_core::session::{AgentsPaths, CommandId, ScriptedAgent, SketchCommand, TestAgentsHost};
use lenz_content::goto::LineColumn;

/// Of the page's last row.
const LEGEND: &str = "× Cannot run, proven by Lenz";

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

/// The Sketch's page as its pane shows it.
fn page(a: &App) -> Option<&CanvasGeometry> { a.layout.canvases.iter().find(|c| c.sketch.is_some()) }

/// The cells that show of a control of the page.
fn spot(a: &App, wanted: impl Fn(&SketchCommand) -> bool) -> Option<ratatui::layout::Rect> {
    let c = page(a)?;
    let shown = c.sketch.as_ref()?;
    let layers = shown.board.panes().into_iter().map(|(part, p)| (Some(part), &p.layer)).chain([(None, &shown.board.still)]);
    layers.flat_map(|(part, layer)| layer.hits.iter().map(move |hit| (part, hit))).filter(|(_, (_, command))| wanted(command)).map(|(part, (area, _))| shown.place(c.body, part, area)).find(|r| !r.is_empty())
}

/// Clicks the first cell of a control of the page.
fn press(a: &mut App, command: SketchCommand) {
    let at = spot(a, |c| *c == command).unwrap_or_else(|| panic!("no {command:?} on the page"));
    click(a, at.x, at.y);
}

fn press_chip(a: &mut App, pick: Pick) { press(a, SketchCommand::Pick(pick)); }

/// How many chips the page has.
fn chips(a: &App) -> usize { let b = &page(a).unwrap().sketch.as_ref().unwrap().board; [&b.cases.layer, &b.still].iter().flat_map(|l| &l.plates).filter(|(_, p)| matches!(p, Plate::Case(_) | Plate::Other)).count() }

/// The picker that `Other…` opens over the panel.
fn open_picker(a: &mut App) {
    press_chip(a, Pick::Other);
    assert!(a.modal.as_ref().is_some_and(|m| m.kind == Prompt::CasePicker), "Other… opens the picker");
}

fn keys(a: &mut App, codes: &[KeyCode]) { for code in codes { key(a, *code, KeyModifiers::NONE); } }

/// The panel's text is readable in a dark and a light theme.
fn shot(a: &mut App, width: u16, height: u16, name: &str) { super::chat::shot_of(a, width, height, name, |a| page(a).unwrap().area); }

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
    palette(a, "Go to Canvas or Sketch");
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
    assert!(screen.contains("AI: local") && screen.contains(LEGEND), "{screen}");
    assert!(!a.session.state().sketch_fades(tab).is_empty());

    // The tab has the keys: F10 leaves it for the palette, where the setting reads on.
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    palette(&mut a, "AI Features");
    assert!(!a.session.state().ai_on());
    assert!(a.modal.is_none() && a.session.state().sketch().is_none() && a.session.state().sketch_fades(tab).is_empty());
    let screen = draw_screen(&mut a, 120, 30);
    for gone in ["AI:", LEGEND, "Sketch", "What runs"] { assert!(!screen.contains(gone), "{gone} still shows: {screen}"); }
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
    for said in ["Sketch of cost", SketchView::ASIDE, "speed =", "[:pickup 1 caller]", "[:express 2 callers]", "[Other…]", "[Compare]", "cost  shipping.rb", "What runs", "Pick a Case above", "def cost"] {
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
    assert!(screen.contains("What runs") && screen.contains("3 lines · 4 of 12 do not run"), "{screen}");
    assert!(screen.contains(LEGEND) && screen.contains("[━━ :express 2 callers]"), "the shown Case is marked, not only coloured:\n{screen}");
    let shown = rows(&screen, 120);
    assert!(shown.iter().any(|r| r.contains("  7  base = base * 2 + 5  e.g. 21")), "a line with its value and where it comes from:\n{screen}");
    // The code marks the same lines as the editor, with the same marks; its colours are the file's.
    assert!(shown.iter().any(|r| r.contains(" 5×") && r.contains("return 0")) && shown.iter().any(|r| r.contains(" 9~") && r.contains("else")), "{screen}");
    assert!(page(&a).unwrap().sketch.as_ref().unwrap().board.code.layer.pieces.iter().any(|p| p.text.contains("def cost") && !p.spans.is_empty()));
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
    palette(&mut a, "Go to Canvas or Sketch");

    // Down leaves the chips for the list, then selects the second line: its Origins are highlighted in the editor and
    // lit in the code; End then Up; a click on a row.
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 0)));
    key(&mut a, KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    shot(&mut a, 120, 30, "sketch-line");
    let layer = &page(&a).unwrap().sketch.as_ref().unwrap().board.code.layer;
    let lit: Vec<&str> = layer.pieces.iter().filter(|p| p.tone == Tone::Number && layer.plates.iter().any(|(at, plate)| *plate == Plate::Lit && at.y == p.area.y)).map(|p| p.text.trim()).collect();
    assert_eq!(lit, ["7", "8"]);
    assert_eq!(a.session.state().sketch_origins(tab), std::iter::once(6..=7).collect::<Vec<_>>());
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 2)));
    key(&mut a, KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 1)));
    draw(&mut a, 120, 30);
    press(&mut a, SketchCommand::Select { run: 0, line: 0 });
    assert_eq!(selected(&a), Some((0, 0)));

    // A second press at once opens the line's code, and Enter too; the command gives the Sketch the keys back.
    draw(&mut a, 120, 30);
    let at = spot(&a, |c| *c == SketchCommand::Select { run: 0, line: 0 }).unwrap();
    click(&mut a, at.x, at.y);
    click(&mut a, at.x, at.y);
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some());
    assert!(!a.result_keys());
    palette(&mut a, "Go to Canvas or Sketch");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(!a.result_keys());
    palette(&mut a, "Go to Canvas or Sketch");
    // Tab goes on to the explorer, and a click comes back. Escape keeps the tab; closing it ends the Sketch.
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    assert!(!a.result_keys());
    draw(&mut a, 120, 30);
    press(&mut a, SketchCommand::Select { run: 0, line: 1 });
    assert!(a.result_keys() && selected(&a) == Some((0, 1)));
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.session.state().sketch().is_some());
    a.run(CommandId::Close);
    assert!(a.session.state().sketch().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    let screen = draw_screen(&mut a, 120, 30);
    assert!(!a.result_keys() && !screen.contains("What runs") && !screen.contains('×'), "{screen}");
    unchanged(&mut a, &root);
}

#[test]
fn tui_sketch_opens_and_closes_what_does_not_run_by_key_press_and_command() {
    use code_core::session::sketch_demo::GOLD;
    let dir = tempfile::tempdir().unwrap();
    let mut a = long_app(dir.path(), GOLD);
    press_chip(&mut a, Pick::Case(0));
    settle(&mut a, |a| run_done(a, 0));
    draw(&mut a, 160, 48);
    let stretches = |a: &App| a.session.state().sketch().unwrap().stretches().iter().map(|k| (k.lines.start, k.open)).collect::<Vec<_>>();
    let before = stretches(&a);
    assert!(before.iter().any(|k| k.1) && before.iter().any(|k| !k.1), "{before:?}");
    // The row of one turns that one, and back. The first are beside the line that comes from line 66.
    a.dispatch(Command::Sketch(SketchCommand::Select { run: 0, line: 15 }));
    draw(&mut a, 160, 48);
    let one = before.iter().position(|k| spot(&a, |c| *c == SketchCommand::Fold(Some(k.0))).is_some()).expect("a stretch on screen");
    press(&mut a, SketchCommand::Fold(Some(before[one].0)));
    let turned: Vec<usize> = stretches(&a).iter().zip(&before).enumerate().filter(|(_, (now, was))| now != was).map(|(i, _)| i).collect();
    assert_eq!(turned, [one]);
    draw(&mut a, 160, 48);
    press(&mut a, SketchCommand::Fold(Some(before[one].0)));
    assert_eq!(stretches(&a), before);
    // The key, the control over the method and the command turn all: closed while any is open, else open.
    let all = |a: &App, open: bool| stretches(a).iter().all(|k| k.1 == open);
    key(&mut a, KeyCode::Char('f'), KeyModifiers::NONE);
    assert!(all(&a, false));
    let screen = draw_screen(&mut a, 160, 48);
    assert!(screen.contains("Show All Lines") && screen.contains("left out, says the Agent"), "{screen}");
    press(&mut a, SketchCommand::Fold(None));
    assert!(all(&a, true));
    palette(&mut a, "Hide / Show Left Out Lines");
    assert!(all(&a, false));
}

#[test]
fn tui_sketch_compares_two_cases_in_one_list_at_any_width() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = sketch_app(dir.path());
    // A typed Case: Other…, pasted, then Enter.
    open_panel(&mut a, "Sketch for Case");
    open_picker(&mut a);
    a.handle(Event::Paste("speed = :express".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| run_done(a, 0));
    // c: the chips pick the second Case, and the first stays the first of them. Other… lists it too, its typed row started from the
    // subject: a click picks :pickup and a second click asks it.
    a.session.set_sketch_env(scripted(vec![pickup()]), None);
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("[━━ :express]") && screen.contains("[One Case]") && chips(&a) == 4, "{screen}");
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
    // Both are chips in their lines' colours, and what differs is said on its line.
    for said in ["[━━ :express]", "[━━ :pickup 1 caller]", "What runs  1 shared · 3 differ", "Both Cases stop here", "e.g. 8", "e.g. 4", "only :express", "only :pickup", "○━○"] {
        assert!(screen.contains(said), "{said} is missing:\n{screen}");
    }
    shot(&mut a, 120, 30, "sketch-compare");
    draw(&mut a, 120, 30);
    // A click on the second Case's line selects its line; Left and Right switch sides.
    press(&mut a, SketchCommand::Select { run: 1, line: 0 });
    assert_eq!(selected(&a), Some((1, 0)));
    key(&mut a, KeyCode::Left, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((0, 0)));
    key(&mut a, KeyCode::Right, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((1, 0)));
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    assert_eq!(selected(&a), Some((1, 1)), "the last row holds only the second Case's line");

    shot(&mut a, 120, 30, "sketch-compare-line");
    shot(&mut a, 60, 24, "sketch-compare-narrow");
    // Narrow: the list alone, with the same words, and the code of the line the user is on under it.
    let screen = draw_screen(&mut a, 60, 24);
    let board = page(&a).unwrap().sketch.as_ref().unwrap().board.clone();
    assert!(board.code.area.h == 0. && board.runs.layer.plates.iter().any(|(_, p)| *p == Plate::Code), "{screen}");
    assert!(screen.contains("only :pickup") && screen.contains("return 0"), "{screen}");

    // One Case: the strip's last chip ends the Compare; a click on a Case then shows it instead.
    draw(&mut a, 120, 30);
    press_chip(&mut a, Pick::Compare);
    assert_eq!(a.session.state().sketch().map(|v| v.runs.len()), Some(1));
    a.session.set_sketch_env(scripted(vec![pickup()]), None);
    draw(&mut a, 120, 30);
    press_chip(&mut a, Pick::Case(0));
    settle(&mut a, |a| run_done(a, 0));
    assert!(draw_screen(&mut a, 120, 30).contains("[━━ :pickup 1 caller]"));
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
        keys(&mut a, &[KeyCode::Down, KeyCode::End, KeyCode::Up]);
        draw(&mut a, w, h);
        let Some(c) = page(&a) else { continue };
        assert!(c.area.bottom() <= h && c.area.right() <= w && c.body.intersection(c.area) == c.body);
        let shown = c.sketch.as_ref().unwrap();
        for ((part, p), scroll) in shown.board.panes().into_iter().zip(shown.scrolls) {
            assert!(p.area.x + p.area.w <= f32::from(c.body.width).max(1.) && p.area.y + p.area.h <= f32::from(c.body.height).max(1.), "{w}x{h}: {part:?} {:?} in {:?}", p.area, c.body);
            assert!(scroll >= 0. && scroll <= (p.high - p.area.h).max(0.), "{w}x{h}: {part:?} scrolled {scroll}");
        }
    }
    // A short terminal shows a few rows of the list alone: the selection stays in view, the wheel stops at the ends.
    draw(&mut a, 60, 9);
    keys(&mut a, &[KeyCode::Down, KeyCode::End]);
    draw(&mut a, 60, 9);
    let c = page(&a).unwrap().clone();
    let shown = c.sketch.as_ref().unwrap();
    let (runs, scroll) = (&shown.board.runs, shown.scrolls[2]);
    assert!(runs.area.h >= 1. && runs.high > runs.area.h, "{:?} of {}", runs.area, runs.high);
    let [top, end] = runs.at.unwrap();
    assert!(end > scroll && top < scroll + runs.area.h, "the selected row is shown");
    let at = shown.place(c.body, None, &runs.area);
    assert_eq!(shown.part(c.body, at.as_position()), Part::Runs);
    let mut wheel = |kind| { for _ in 0..20 { a.handle(Event::Mouse(MouseEvent { kind, column: at.x + 1, row: at.y, modifiers: KeyModifiers::NONE })); } draw(&mut a, 60, 9); page(&a).unwrap().sketch.as_ref().unwrap().scrolls[2] };
    assert_eq!(wheel(MouseEventKind::ScrollDown), runs.high - runs.area.h);
    assert_eq!(wheel(MouseEventKind::ScrollUp), 0.);
    // Dismissed at a tiny size, by the menu's Close Sketch.
    draw(&mut a, 8, 3);
    palette(&mut a, "Close Sketch");
    assert!(a.session.state().sketch().is_none());
    draw(&mut a, 120, 30);
    assert!(page(&a).is_none());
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
    assert!(screen.contains("Cancelled") && screen.contains("Choose its Case again to ask once more."), "{screen}");
    shot(&mut a, 100, 24, "sketch-cancelled");
    assert!(!a.layout.controls.iter().any(|(id, _)| *id == CommandId::CancelSketch), "Cancel goes once nothing runs");
    unchanged(&mut a, &root);
}

/// The Cases of a method of 180 lines on screen, two of them long; asked, they are answered as `rule`.
fn long_app(dir: &Path, rule: &str) -> App {
    use code_core::session::sketch_demo::{priced, CHECKOUT, PRICING};
    let (mut a, root) = sketch_app(dir);
    std::fs::write(root.join("pricing.ts"), PRICING).unwrap();
    std::fs::write(root.join("checkout.ts"), CHECKOUT).unwrap();
    a.session.set_sketch_env(scripted(vec![priced(rule)]), None);
    a.dispatch(Command::OpenRetained(root.join("pricing.ts")));
    settle(&mut a, |a| a.session.state().loading().is_none() && a.session.state().current_source().is_some_and(|d| d.source().ends_with("pricing.ts")));
    a.dispatch(Command::GoToLine(LineColumn { line: 12, column: Some(5) }));
    // Before the index knows the two new files the command is on too: the caret may be in a function without a name.
    settle(&mut a, |a| a.session.state().index_coverage().indexed == 4 && a.session.disabled(CommandId::SketchCase).is_none());
    open_panel(&mut a, "Sketch for Case");
    a
}

/// A frame of a long Sketch, still and from line to line, where each is laid out anew.
/// Run with `cargo test --release -p code-tui --features gui-test tui_sketch_perf -- --ignored --nocapture`.
#[test]
#[ignore = "release-mode performance probe; prints its medians"]
fn tui_sketch_perf() {
    use code_core::session::sketch_demo::GOLD;
    let dir = tempfile::tempdir().unwrap();
    let mut a = long_app(dir.path(), GOLD);
    press_chip(&mut a, Pick::Case(0));
    settle(&mut a, |a| run_done(a, 0));
    let timed = |a: &mut App, each: &mut dyn FnMut(&mut App, usize)| {
        let mut ms: Vec<f64> = (0..400).map(|n| { let at = std::time::Instant::now(); each(a, n); draw(a, 160, 48); at.elapsed().as_secs_f64() * 1e3 }).collect();
        ms.sort_by(f64::total_cmp);
        (ms[200], ms[380])
    };
    let still = timed(&mut a, &mut |_, _| {});
    let step = timed(&mut a, &mut |a, n| a.dispatch(Command::Sketch(SketchCommand::Select { run: 0, line: n % 25 })));
    back(&mut a, "pricing.ts");
    let file = timed(&mut a, &mut |_, _| {});
    eprintln!("a Sketch of 180 lines, 160x48 (median, p95 ms): frame {still:.3?}, a step and its frame {step:.3?}; its file's frame {file:.3?}");
}

#[test]
fn tui_sketch_picker_shows_a_long_case_whole_and_a_press_on_any_of_its_rows_picks_it() {
    use code_core::session::sketch_demo::SILVER;
    let dir = tempfile::tempdir().unwrap();
    let mut a = long_app(dir.path(), SILVER);
    open_picker(&mut a);
    let screen = rows(&draw_screen(&mut a, 80, 24), 80);
    let of = |a: &App, i: usize| a.layout.picker_rows.iter().filter(|(_, at)| *at == Some(i)).map(|(r, _)| *r).collect::<Vec<_>>();
    let whole = |i: usize| of(&a, i).iter().map(|r| screen[r.y as usize].chars().skip(r.x as usize).take(r.width as usize).collect::<String>().trim().to_owned()).collect::<Vec<_>>().join(" ");
    assert!(whole(0).contains("tier is gold") && whole(1).contains("tier is silver") && whole(1).ends_with("1 caller"), "{screen:#?}");
    // The second row of a name stands for it as the first does: one press picks it, the next asks it.
    let last = *of(&a, 1).last().unwrap();
    assert!(of(&a, 1).len() > 1);
    click(&mut a, last.x + 3, last.y);
    assert_eq!(a.session.state().case_picker().map(|p| p.selected), Some(1));
    // Where not all fits, the list scrolls to the one the keys are on.
    draw(&mut a, 60, 10);
    assert!(!of(&a, 1).is_empty(), "{:?}", a.layout.picker_rows);
    draw(&mut a, 80, 24);
    click(&mut a, last.x + 3, last.y);
    settle(&mut a, |a| run_done(a, 0));
    assert_eq!(a.session.state().sketch().unwrap().runs[0].case.value, SILVER);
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
    if std::env::var_os("LENZ_SHOW").is_some() { for r in rows(&screen, 120) { eprintln!("{r}"); } }
    assert!(screen.contains("[━━ :paid 1 write]") && rows(&screen, 120).iter().any(|r| r.contains(" 11  @status = :shipped")), "{screen}");
    let screen = code(&mut a, "order.rb");
    assert!(rows(&screen, 120).iter().any(|r| r.contains('×') && r.contains("raise 'not paid'")), "{screen}");

    // `n` in the panel goes to the shown state's chip; `c` compares with a second state, and again goes back to one.
    keys(&mut a, &[KeyCode::Down, KeyCode::Char('n')]);
    assert_eq!(a.session.state().sketch().and_then(|v| v.chip), Some(0));
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    let screen = draw_screen(&mut a, 120, 30);
    assert!(screen.contains("[━━ :paid]") && screen.contains("[One State]") && chips(&a) == 5 && a.session.state().sketch().unwrap().strip().chips[0].state == ChipState::First, "{screen}");
    key(&mut a, KeyCode::Char('c'), KeyModifiers::NONE);
    draw(&mut a, 120, 30);
    assert_eq!(chips(&a), 5);
    a.run(CommandId::Close);
    assert!(a.session.state().sketch().is_none());
    settle(&mut a, |a| a.session.state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
