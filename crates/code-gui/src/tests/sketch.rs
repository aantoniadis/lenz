//! Sketch through real keys, clicks, pastes and the wheel: its tab from the command menu with its Cases as chips,
//! `Other…` and its picker, the method beside the lines that run with their values, what does not run folded, the editor's
//! fades and Origin lines, Compare, narrow and tiny windows in both theme kinds, scroll clamping, Cancel and dismissal. A scripted Agent answers; no file changes.
use super::*;
use crate::canvas::CanvasLayout;
use code_core::agent::canvas::chart::code::{Layer, Part};
use code_core::agent::canvas::chart::{Plate, Tone};
use code_core::agent::sketch::{ChipState, Pick, Status};
use code_core::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use code_core::session::{AgentsPaths, ScriptedAgent, SketchCommand, TestAgentsHost};

fn scripted(answers: Vec<String>) -> std::sync::Arc<ScriptedAgent> { std::sync::Arc::new(ScriptedAgent { answers, ..Default::default() }) }

/// A project with shipping.rb open, the caret inside `cost` and a local Agent answering `speed = :express`.
fn sketch_fixture(cx: &mut TestAppContext) -> (Fixture, std::path::PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("shipping.rb"), SHIPPING).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    let paths = AgentsPaths { agents: f.dir.path().join("config/lenz/agents.toml"), secrets: f.dir.path().join("config/lenz/secrets.toml") };
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, LOCAL).unwrap();
    let r = root.clone();
    cx.update(|cx| f.view.update(cx, |v, cx| {
        v.session.set_agents_env(paths, std::sync::Arc::new(TestAgentsHost::default()));
        v.session.set_sketch_env(scripted(vec![express(), pickup()]), None);
        v.dispatch(Command::OpenRoot(r.clone()), cx);
    }));
    settle(cx, &f, |v| v.session().state().project().is_some());
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(root.join("shipping.rb")), cx));
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("shipping.rb")));
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 3, column: Some(5) }), cx));
    settle(cx, &f, |v| v.session.disabled(CommandId::SketchCase).is_none());
    (f, root)
}

/// Opens the panel from the command menu and waits for its Cases: no dialog, and the keys are on its chips.
fn open_panel(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture, id: CommandId) {
    choose_menu_command(v, f, id);
    assert!(f.view.read_with(v, |r, _| r.modal.is_none() && r.result_keys()), "its tab opens and takes the keys");
    settle(cx, f, |r| r.session().state().sketch().is_some_and(|s| !s.cases.loading));
    draw(v);
}

/// The Sketch's page as its pane shows it.
fn page(v: &mut VisualTestContext, f: &Fixture) -> Option<CanvasLayout> {
    draw(v);
    f.view.update(v, |r, cx| r.canvas_layouts(cx).into_iter().find(|l| l.sketch.is_some()))
}

/// The middle of what shows of a control of the page, where a press on it lands.
fn spot(l: &CanvasLayout, wanted: impl Fn(&SketchCommand) -> bool) -> Option<gpui::Point<Pixels>> {
    let shown = l.sketch.as_ref()?;
    let found = shown.board.panes().into_iter().zip(shown.scrolls).find_map(|((_, p), scroll)| {
        let (a, _) = p.layer.hits.iter().find(|(_, c)| wanted(c))?;
        let (top, end) = ((a.y - scroll).max(0.), (a.y + a.h - scroll).min(p.area.h));
        (top < end).then(|| (a.x + a.w / 2., p.area.y + (top + end) / 2.))
    });
    let (x, y) = found.or_else(|| shown.board.still.hits.iter().find(|(_, c)| wanted(c)).map(|(a, _)| (a.x + a.w / 2., a.y + a.h / 2.)))?;
    Some(gpui::point(l.body.left() + px(x), l.body.top() + px(y)))
}

/// A part of the page as its rows read.
fn words(layer: &Layer) -> Vec<String> {
    let mut rows: Vec<(f32, Vec<(f32, String)>)> = Vec::new();
    for p in &layer.pieces {
        let piece = (p.area.x, p.text.trim().to_owned());
        match rows.iter_mut().find(|(y, _)| (*y - p.area.y).abs() < 8.) { Some((_, row)) => row.push(piece), None => rows.push((p.area.y, vec![piece])) }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, mut row)| { row.sort_by(|a, b| a.0.total_cmp(&b.0)); row.into_iter().map(|(_, t)| t).collect::<Vec<_>>().join(" ") }).collect()
}

/// What the cards hold, the code's and the list's, and what stands over, between and under them.
fn read(v: &mut VisualTestContext, f: &Fixture) -> [Vec<String>; 3] {
    let shown = page(v, f).unwrap().sketch.unwrap();
    [&shown.board.still, &shown.board.code.layer, &shown.board.runs.layer].map(words)
}

/// The chips as they read, each with whether it is the shown Case's; each of them is on the page.
fn chips(v: &mut VisualTestContext, f: &Fixture) -> Vec<(String, bool)> {
    let board = page(v, f).unwrap().sketch.unwrap().board;
    let strip = f.view.read_with(v, |r, _| r.session().state().sketch().unwrap().strip());
    let on: String = [words(&board.cases.layer), words(&board.still)].concat().join(" ");
    assert!(strip.chips.iter().all(|c| on.contains(&c.label)), "{on}");
    strip.chips.iter().map(|c| (c.text(), matches!(c.state, ChipState::Shown | ChipState::First))).collect()
}

/// Clicks the chip whose label is `label`.
fn press_chip(v: &mut VisualTestContext, f: &Fixture, label: &str) {
    let l = page(v, f).unwrap();
    let pick = f.view.read_with(v, |r, _| r.session().state().sketch().unwrap().strip().chips.into_iter().find(|c| c.label == label).map(|c| c.pick)).unwrap_or_else(|| panic!("no {label} chip"));
    v.simulate_click(spot(&l, |c| *c == SketchCommand::Pick(pick)).unwrap(), Modifiers::default());
}

/// The picker that `Other…` opens over the panel.
fn open_picker(v: &mut VisualTestContext, f: &Fixture) {
    press_chip(v, f, "Other…");
    assert!(f.view.read_with(v, |r, _| matches!(r.modal, Some(Modal::CasePicker))), "Other… opens the picker");
    draw(v);
}

fn run_done(r: &ReaderView, run: usize) -> bool { r.session().state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == Status::Done) }

fn selected(v: &mut VisualTestContext, f: &Fixture) -> Option<(usize, usize)> { f.view.read_with(v, |r, _| r.session().state().sketch().and_then(|s| s.selected)) }

/// The numbers of the lines of the code that are lit.
fn lit(v: &mut VisualTestContext, f: &Fixture) -> Vec<String> {
    let layer = &page(v, f).unwrap().sketch.unwrap().board.code.layer;
    let rows: Vec<_> = layer.plates.iter().filter(|(_, p)| *p == Plate::Lit).map(|(a, _)| *a).collect();
    layer.pieces.iter().filter(|p| p.tone == Tone::Number && rows.iter().any(|a| p.area.y >= a.y && p.area.y < a.y + a.h)).map(|p| p.text.trim().to_owned()).collect()
}

fn paste(v: &mut VisualTestContext, text: &str) {
    v.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into())));
    v.simulate_keystrokes("ctrl-v");
}

/// What the code of `name` shows of the Sketch, with its tab in front; the Sketch's comes back with the keys.
fn painted(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture, name: &'static str) -> Vec<(usize, Option<char>, bool)> {
    back(cx, f, name);
    for _ in 0..2 { draw(v); }
    let painted = f.view.read_with(v, |r, _| r.sketch_painted());
    choose_menu_command(v, f, CommandId::FocusAgentPanel);
    draw(v);
    assert!(f.view.read_with(v, |r, _| r.result_keys()));
    painted
}

fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    back(cx, f, "shipping.rb");
    assert_eq!(std::fs::read_to_string(root.join("shipping.rb")).unwrap(), SHIPPING);
    assert_eq!(std::fs::read_to_string(root.join("orders.rb")).unwrap(), ORDERS);
    let text = f.view.read_with(cx, |r, _| { let s = r.session().state().current_source().unwrap(); s.copy_range(0..s.len_bytes()).unwrap() });
    assert_eq!(text, SHIPPING, "the open document is unedited");
}

/// Runs the command menu's row whose label starts with `label` (a setting's row ends in its state).
fn choose_menu_row(v: &mut VisualTestContext, f: &Fixture, label: &str) {
    v.simulate_keystrokes("f10");
    let at = f.view.read_with(v, |r, _| r.modal_rows().iter().position(|row| row.0.starts_with(label)).unwrap_or_else(|| panic!("no {label} row")));
    for _ in 0..at { v.simulate_keystrokes("down"); }
    v.simulate_keystrokes("enter");
}

#[gpui::test]
fn gui_ai_features_off_takes_the_sketch_pane_its_marks_and_the_status_item_away(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("right enter");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    let tab = f.view.read_with(&v, |r, _| r.session().state().tabs().iter().find(|t| t.title() == "shipping.rb").unwrap().id());
    assert!(page(&mut v, &f).is_some() && f.view.read_with(&v, |r, _| r.agent_button().is_some()));
    assert!(f.view.read_with(&v, |r, _| !r.session().state().sketch_fades(tab).is_empty()));

    // The pane has the keys: F10 leaves it for the command menu, where the setting reads on.
    v.simulate_keystrokes("f10 escape");
    assert_eq!(f.view.read_with(&v, |r, _| r.modal_rows().len()), 0);
    choose_menu_row(&mut v, &f, "AI Features (on)");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.session().state().ai_on() && r.modal.is_none()));
    assert!(page(&mut v, &f).is_none() && f.view.read_with(&v, |r, _| r.agent_button().is_none() && !r.result_keys() && r.session().state().tabs().len() == 1), "its tab and the status item are gone");
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch_fades(tab).is_empty() && r.session().state().sketch_origins(tab).is_empty()));
    v.simulate_keystrokes("f10");
    let rows: Vec<String> = f.view.read_with(&v, |r, _| r.modal_rows().into_iter().map(|row| row.0).collect());
    assert!(rows.iter().any(|l| l == "AI Features (off)"), "{rows:?}");
    for id in CommandId::ALL.into_iter().filter(|id| id.is_ai()) {
        assert!(!rows.iter().any(|l| l.starts_with(id.label())), "{} is offered while AI is off", id.label());
    }
    v.simulate_keystrokes("escape");

    choose_menu_row(&mut v, &f, "AI Features (off)");
    draw(&mut v);
    assert!(page(&mut v, &f).is_none() && f.view.read_with(&v, |r, _| r.session().state().ai_on()), "on again, nothing comes back by itself");
    settle(cx, &f, |r| r.session.disabled(CommandId::SketchCase).is_none());
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    choose_menu_command(&mut v, &f, CommandId::Close);
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_picks_a_case_and_selects_lines_by_keys_and_clicks(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    assert!(page(&mut v, &f).is_none(), "nothing shows before a Case");
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    // The method beside a card that says what to do, its Cases as chips and the keys on the first.
    assert_eq!(chips(&mut v, &f), [(":pickup · 1 caller".to_owned(), false), (":express · 2 callers".to_owned(), false), ("Other…".to_owned(), false), ("Compare".to_owned(), false)]);
    let l = page(&mut v, &f).unwrap();
    assert_eq!(l.title.iter().map(|t| t.text.as_str()).collect::<String>(), "Sketch of cost");
    let cases = &l.sketch.as_ref().unwrap().board.cases.layer;
    assert!(words(cases)[0].starts_with("speed = :pickup 1 caller") && matches!(cases.plates[0], (a, Plate::Keys) if a == cases.plates[1].0), "{:?}", cases.plates);
    let [_, code, runs] = read(&mut v, &f);
    assert!(code[0] == "2 def cost(order, speed)" && runs[0].starts_with("Pick a Case above"), "{code:?} {runs:?}");
    // Other… opens the picker for a Case that is not proposed.
    open_picker(&mut v, &f);
    let (title, heading, labels, buttons) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        (l.title.clone(), l.heading.clone(), l.lines.iter().map(|l| l.1.clone()).collect::<Vec<_>>(), l.buttons.iter().map(|(_, _, label, _)| *label).collect::<Vec<_>>())
    });
    assert_eq!(title, "Sketch cost for Case…");
    assert_eq!(heading, "Proposed from 3 calls read");
    assert!(labels.iter().any(|l| l == "speed = :pickup · 1 caller") && labels.iter().any(|l| l == "speed = :express · 2 callers"), "{labels:?}");
    assert_eq!(buttons, ["Sketch", "Cancel"]);
    // Typing goes to the picker's field, never the document; Down wraps to :pickup, then :express, and Enter asks it.
    type_text(&mut v, "speed");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().case_picker().map(|p| p.typed.clone())), Some("speed".into()));
    v.simulate_keystrokes("down down enter");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.result_keys()), "the tab takes the keys");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    let l = page(&mut v, &f).unwrap();
    assert!(l.told.iter().any(|t| t.text.contains("the file is as it was")), "what the page is, is said under its title");
    assert_eq!(chips(&mut v, &f)[1], (":express · 2 callers".to_owned(), true));
    let [still, code, runs] = read(&mut v, &f);
    let all = still.join(" ");
    assert!(["cost shipping.rb", "What runs 3 lines · 4 of 12 do not run", "Runs for the Case", "Cannot run, proven by Lenz", "Left out, says the Agent"].iter().all(|part| all.contains(part)), "{all}");
    assert!(runs.iter().any(|r| r.starts_with("7 base = base * 2 + 5")), "a line with its value and where it comes from: {runs:?}");
    // The code marks the same lines as the editor, with the same marks; its colours are the file's.
    assert!(code.iter().any(|r| r.starts_with("5 ×")) && code.iter().any(|r| r.starts_with("9 ~")), "{code:?}");
    assert!(l.sketch.unwrap().board.code.layer.pieces.iter().any(|p| p.text.contains("def cost") && !p.spans.is_empty()));
    // The editor dims and marks faded lines: `return 0` cannot run, the Agent says the else does not.
    let marks = painted(cx, &mut v, &f, "shipping.rb");
    assert!(marks.contains(&(4, Some('×'), false)), "{marks:?}");
    assert!(marks.contains(&(8, Some('~'), false)), "{marks:?}");

    // Typing and pasting go to the pane, never into the document.
    v.simulate_keystrokes("x y");
    paste(&mut v, "must not reach the document");
    unchanged(cx, &f, &root);
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);

    // Down leaves the chips for the list, then selects the second line: its Origins are marked in the editor and lit
    // in the Original column; End then Up; a click on a row.
    v.simulate_keystrokes("down");
    assert_eq!(selected(&mut v, &f), Some((0, 0)));
    v.simulate_keystrokes("down");
    assert_eq!(selected(&mut v, &f), Some((0, 1)));
    assert_eq!(lit(&mut v, &f), ["7", "8"]);
    let origins: Vec<usize> = painted(cx, &mut v, &f, "shipping.rb").into_iter().filter(|(_, _, o)| *o).map(|(l, ..)| l).collect();
    assert_eq!(origins, [6, 7]);
    v.simulate_keystrokes("end");
    assert_eq!(selected(&mut v, &f), Some((0, 2)));
    v.simulate_keystrokes("up");
    assert_eq!(selected(&mut v, &f), Some((0, 1)));
    let l = page(&mut v, &f).unwrap();
    let first = spot(&l, |c| *c == SketchCommand::Select { run: 0, line: 0 }).unwrap();
    v.simulate_click(first, Modifiers::default());
    assert_eq!(selected(&mut v, &f), Some((0, 0)));

    // The pointer raises what a press does something to, and takes the hand; what can do nothing yet stays flat.
    let chip = spot(&l, |c| *c == SketchCommand::Pick(Pick::Case(0))).unwrap();
    v.simulate_mouse_move(chip, None, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.agent_hover.is_some_and(|b| b.contains(&chip)) && r.pointer() == Some(gpui::CursorStyle::PointingHand)));
    v.simulate_mouse_move(gpui::point(l.body.left() + px(2.0), l.body.bottom() - px(2.0)), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.agent_hover), None);

    // Enter opens the selected line's code, and the command gives the Sketch the keys back. Escape keeps its tab, as
    // any other; closing the tab closes the Sketch.
    v.simulate_keystrokes("enter");
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("shipping.rb")));
    draw(&mut v);
    assert!(page(&mut v, &f).is_none() && f.view.read_with(&v, |r, _| !r.result_keys() && r.session().state().sketch().is_some()));
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    draw(&mut v);
    assert!(page(&mut v, &f).is_some() && f.view.read_with(&v, |r, _| r.result_keys()));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_some()));
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |v| v.session().state().loading().is_none());
    draw(&mut v);
    assert!(page(&mut v, &f).is_none() && f.view.read_with(&v, |r, _| r.session().state().sketch().is_none() && !r.result_keys()));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [], "the fades go with the Sketch");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_compares_two_cases_in_one_list_at_any_width(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    // A typed Case: Other…, pasted, then Enter.
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    open_picker(&mut v, &f);
    paste(&mut v, "speed = :express");
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    // c: the chips pick the second Case, and the first stays the first of them. Other… lists it too: a click picks :pickup and a second
    // click asks it.
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![pickup()]), None));
    v.simulate_keystrokes("c");
    draw(&mut v);
    assert_eq!(chips(&mut v, &f).into_iter().map(|(text, _)| text).collect::<Vec<_>>(), [":express", ":pickup · 1 caller", "Other…", "One Case"]);
    open_picker(&mut v, &f);
    let (title, buttons, row, typed) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        let row = l.rows.iter().find(|(_, i)| i.is_some()).map(|(b, _)| b.center()).expect("a proposal row");
        let typed = l.rows.iter().find(|(_, i)| i.is_none()).map(|(b, _)| b.center()).expect("the typed row");
        (l.title.clone(), l.buttons.iter().map(|(_, _, label, _)| *label).collect::<Vec<_>>(), row, typed)
    });
    assert_eq!(title, "Compare cost with Case…");
    assert_eq!(buttons, ["Compare", "Cancel"]);
    v.simulate_click(typed, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().case_picker().map(|p| p.selected)), Some(1), "a click on the typed row focuses it");
    v.simulate_click(row, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()), "the first click selects");
    v.simulate_click(row, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()), "a click on the selected row asks it");
    settle(cx, &f, |r| run_done(r, 1));

    draw(&mut v);
    // Both are chips in their lines' colours, and what differs is said on its line.
    assert_eq!(chips(&mut v, &f)[..2], [(":express".to_owned(), true), (":pickup · 1 caller".to_owned(), true)]);
    let [still, _, runs] = read(&mut v, &f);
    assert!(still.join(" ").contains("What runs 1 shared · 3 differ") && still.join(" ").contains("Both Cases stop here"), "{still:?}");
    assert!(runs[..2].join(" ").contains("e.g. 8 e.g. 4"), "both values of the first line: {runs:?}");
    assert!(runs.iter().any(|r| r.contains("only :express")) && runs.iter().any(|r| r.contains("only :pickup")), "{runs:?}");
    let l = page(&mut v, &f).unwrap();
    let layer = &l.sketch.as_ref().unwrap().board.runs.layer;
    assert!(layer.marks[0].area.w > layer.marks[1].area.w && layer.rails.iter().any(|r| r.hue == 0) && layer.rails.iter().any(|r| r.hue == 1), "two lines, and one stop for both");
    // A click on the second Case's line or its value selects its line; Left and Right switch sides.
    v.simulate_click(spot(&l, |c| *c == SketchCommand::Select { run: 1, line: 0 }).unwrap(), Modifiers::default());
    assert_eq!(selected(&mut v, &f), Some((1, 0)));
    v.simulate_keystrokes("left");
    assert_eq!(selected(&mut v, &f), Some((0, 0)));
    v.simulate_keystrokes("right");
    assert_eq!(selected(&mut v, &f), Some((1, 0)));
    v.simulate_keystrokes("end");
    assert_eq!(selected(&mut v, &f), Some((1, 1)), "the last row holds only the second Case's line");

    // Narrow: the list alone, with the same words, and the code of the line the user is on under it.
    v.simulate_resize(size(px(640.0), px(500.0)));
    let board = page(&mut v, &f).unwrap().sketch.unwrap().board;
    assert!(board.code.area.h == 0.0 && board.runs.layer.plates.iter().any(|(_, p)| *p == Plate::Code), "{:?}", board.code.area);
    assert!(words(&board.runs.layer).join(" ").contains("only :pickup"));

    // One Case: the strip's last chip ends the Compare; a click on a Case then shows it instead.
    v.simulate_resize(size(px(1100.0), px(640.0)));
    press_chip(&mut v, &f, "One Case");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().sketch().map(|s| s.runs.len())), Some(1));
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![pickup()]), None));
    press_chip(&mut v, &f, ":pickup");
    settle(cx, &f, |r| run_done(r, 0));
    assert!(chips(&mut v, &f).contains(&(":pickup · 1 caller".to_owned(), true)));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_pane_and_picker_fit_tiny_windows_in_both_themes_and_clamp_their_scroll(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    // The picker at tiny sizes: inside the window, dismissed by Escape, which leaves the panel behind it.
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    open_picker(&mut v, &f);
    for (w, h) in [(180.0, 90.0), (1.0, 1.0), (320.0, 200.0), (60.0, 40.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        f.view.update(&mut v, |r, _| if let Some(l) = r.picker_layout() {
            assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
            assert!(l.rows.iter().map(|(b, _)| *b).chain(l.buttons.iter().map(|(b, ..)| *b)).all(|b| b.bottom() <= l.bounds.bottom() + px(0.5)), "{w}x{h}: rows inside the box");
        });
    }
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().case_picker().is_none() && r.session().state().sketch().is_some()));
    // The pane in both themes: End then Up at every size keeps the scroll within the rows.
    v.simulate_resize(size(px(1100.0), px(640.0)));
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("right enter");
    settle(cx, &f, |r| run_done(r, 0));
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (180.0, 140.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            v.simulate_keystrokes("down end up");
            draw(&mut v);
            if let Some(l) = page(&mut v, &f) {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
                let shown = l.sketch.unwrap();
                let [wide, high] = [l.body.size.width, l.body.size.height].map(f32::from);
                for ((part, p), scroll) in shown.board.panes().into_iter().zip(shown.scrolls) {
                    assert!(p.area.x + p.area.w <= wide.max(1.) + 0.5 && p.area.y + p.area.h <= high.max(1.) + 0.5, "{w}x{h}: {part:?} {:?} in {wide}x{high}", p.area);
                    assert!(scroll >= 0. && scroll <= (p.high - p.area.h).max(0.), "{w}x{h}: {part:?} scrolled {scroll} of {}", p.high);
                }
            }
        }
    }
    // A short pane: the selection stays in view, the wheel stops at the last row and the first.
    v.simulate_resize(size(px(500.0), px(200.0)));
    draw(&mut v);
    v.simulate_keystrokes("down end");
    draw(&mut v);
    let l = page(&mut v, &f).unwrap();
    let shown = l.sketch.as_ref().unwrap();
    let runs = &shown.board.runs;
    assert!(runs.high > runs.area.h && runs.area.h > 20., "{} in {}", runs.high, runs.area.h);
    let [top, end] = runs.at.unwrap();
    assert!(end > shown.scrolls[2] && top < shown.scrolls[2] + runs.area.h, "the selected row is shown");
    let at = gpui::point(l.body.left() + px(runs.area.x + runs.area.w / 2.), l.body.top() + px(runs.area.y + runs.area.h / 2.));
    assert_eq!(l.part(at), Some(Part::Runs));
    let (most, scrolled) = (runs.high - runs.area.h, |v: &mut VisualTestContext| page(v, &f).unwrap().sketch.unwrap().scrolls[2]);
    for _ in 0..30 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() }); }
    assert_eq!(scrolled(&mut v), most);
    for _ in 0..30 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() }); }
    assert_eq!(scrolled(&mut v), 0.);
    // Dismissed at a tiny size by the menu's Close Sketch.
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Close), cx));
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    v.simulate_resize(size(px(1100.0), px(640.0)));
    assert!(page(&mut v, &f).is_none());
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_cancels_from_the_header_while_the_agent_works(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let agent = scripted(vec![express()]);
    agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    f.view.update(cx, |r, _| r.session.set_sketch_env(agent, None));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(600.0)));
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| matches!(s.runs.first().map(|r| &r.status), Some(Status::Asking { .. }))));
    let l = page(&mut v, &f).unwrap();
    let shown = l.sketch.as_ref().unwrap();
    assert!(words(&shown.board.runs.layer).join(" ").contains("Asking local") && shown.board.live.is_some(), "{:?}", words(&shown.board.runs.layer));
    v.simulate_click(l.button(CommandId::CancelSketch).expect("Cancel").center(), Modifiers::default());
    let l = page(&mut v, &f).unwrap();
    let [still, _, runs] = read(&mut v, &f);
    assert!([still, runs].concat().join(" ").contains("Cancelled"));
    assert!(l.button(CommandId::CancelSketch).is_none() && l.sketch.unwrap().board.live.is_none(), "Cancel goes once nothing runs");
    unchanged(cx, &f, &root);
}

/// A method of 180 lines whose Cases are two long ones, with the caret in it.
fn pricing_fixture(cx: &mut TestAppContext) -> Fixture {
    use code_core::session::sketch_demo::{CHECKOUT, PRICING};
    let (f, root) = sketch_fixture(cx);
    std::fs::write(root.join("pricing.ts"), PRICING).unwrap();
    std::fs::write(root.join("checkout.ts"), CHECKOUT).unwrap();
    f.view.update(cx, |v, cx| v.dispatch(Command::Open(root.join("pricing.ts")), cx));
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("pricing.ts")));
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 12, column: Some(5) }), cx));
    settle(cx, &f, |v| v.session.disabled(CommandId::SketchCase).is_none());
    f
}

#[gpui::test]
fn gui_sketch_opens_and_closes_what_does_not_run_by_key_press_and_command(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{priced, GOLD};
    let f = pricing_fixture(cx);
    f.view.update(cx, |r, _| r.session.set_sketch_env(scripted(vec![priced(GOLD)]), None));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1440.0), px(900.0)));
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    let stretches = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.session().state().sketch().unwrap().stretches().iter().map(|k| (k.lines.start, k.open)).collect::<Vec<_>>());
    let before = stretches(&mut v);
    assert!(before.iter().any(|k| k.1) && before.iter().any(|k| !k.1), "{before:?}");
    let click = |v: &mut VisualTestContext, line: Option<u32>| {
        let l = page(v, &f).unwrap();
        v.simulate_click(spot(&l, |c| *c == SketchCommand::Fold(line)).unwrap_or_else(|| panic!("no fold {line:?} on the page")), Modifiers::default());
    };
    // The row of one turns that one, and back. The first are beside the line that comes from line 66.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(SketchCommand::Select { run: 0, line: 15 }), cx));
    let l = page(&mut v, &f).unwrap();
    let one = before.iter().position(|k| spot(&l, |c| *c == SketchCommand::Fold(Some(k.0))).is_some()).expect("a stretch on the page");
    click(&mut v, Some(before[one].0));
    let turned: Vec<usize> = stretches(&mut v).iter().zip(&before).enumerate().filter(|(_, (now, was))| now != was).map(|(i, _)| i).collect();
    assert_eq!(turned, [one]);
    click(&mut v, Some(before[one].0));
    assert_eq!(stretches(&mut v), before);
    // The key, the control over the method and the command turn all: closed while any is open, else open.
    let all = |v: &mut VisualTestContext, open: bool| stretches(v).iter().all(|k| k.1 == open);
    v.simulate_keystrokes("f");
    assert!(all(&mut v, false));
    let words = read(&mut v, &f).concat().join("\n");
    assert!(words.contains("Show All Lines") && words.contains("left out, says the Agent"), "{words}");
    click(&mut v, None);
    assert!(all(&mut v, true));
    choose_menu_command(&mut v, &f, CommandId::SketchFold);
    assert!(all(&mut v, false));
}

#[gpui::test]
fn gui_sketch_picker_shows_a_long_case_whole_and_a_press_on_any_of_its_rows_picks_it(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{priced, SILVER};
    let f = pricing_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(700.0), px(700.0)));
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    open_picker(&mut v, &f);
    let (lines, last) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        assert!(l.lines.iter().all(|(_, text)| text.chars().count() as f32 * r.char_w <= l.bounds.size.width.as_f32()), "{:?}", l.lines);
        (l.lines.clone(), l.rows.iter().rfind(|(_, i)| *i == Some(1)).unwrap().0.center())
    });
    let whole = |i: usize| lines.iter().filter(|l| l.0 == i).map(|l| l.1.trim()).collect::<Vec<_>>().join(" ");
    assert!(whole(0).contains("tier is gold") && whole(1).contains("tier is silver") && lines.iter().filter(|l| l.0 == 1).count() > 1, "{lines:#?}");
    v.simulate_click(last, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().case_picker().map(|p| p.selected)), Some(1));
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![priced(SILVER)]), None));
    draw(&mut v);
    v.simulate_click(last, Modifiers::default());
    settle(cx, &f, |r| run_done(r, 0));
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().sketch().unwrap().runs[0].case.value.clone()), SILVER);
}

#[gpui::test]
fn gui_sketch_class_proposes_states_and_its_pane_asks_another_state_or_compares(cx: &mut TestAppContext) {
    use code_core::session::sketch_demo::{order_paid, ORDER};
    let (f, root) = sketch_fixture(cx);
    std::fs::write(root.join("order.rb"), ORDER).unwrap();
    f.view.update(cx, |v, cx| {
        v.session.set_sketch_env(scripted(vec![order_paid()]), None);
        v.dispatch(Command::Open(root.join("order.rb")), cx);
    });
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("order.rb")));
    f.view.update(cx, |v, cx| v.dispatch(Command::GoToLine(lenz_content::goto::LineColumn { line: 7, column: Some(5) }), cx));
    settle(cx, &f, |v| v.session.disabled(CommandId::SketchClass).is_none());
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(1000.0)));
    open_panel(cx, &mut v, &f, CommandId::SketchClass);
    assert_eq!(chips(&mut v, &f).into_iter().map(|(text, _)| text).collect::<Vec<_>>(), [":paid · 1 write", ":new · 1 write", ":shipped · 1 write", "Other…", "Compare"]);
    open_picker(&mut v, &f);
    let (title, heading, labels, typed_label) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        (l.title.clone(), l.heading.clone(), l.lines.iter().map(|l| l.1.clone()).collect::<Vec<_>>(), l.typed_label)
    });
    assert_eq!(title, "Sketch Order for State…");
    assert_eq!(heading, "Proposed from 3 writes read");
    assert_eq!(labels, ["status = :paid · 1 write", "status = :new · 1 write", "status = :shipped · 1 write"]);
    assert_eq!(typed_label, "Other State: ");
    v.simulate_keystrokes("escape");
    press_chip(&mut v, &f, ":paid");
    settle(cx, &f, |r| run_done(r, 0));
    assert!(chips(&mut v, &f).contains(&(":paid · 1 write".to_owned(), true)));
    let [_, _, rows] = read(&mut v, &f);
    assert!(rows.join(" ").contains("11 @status = :shipped e.g. :shipped"), "{rows:?}");
    let marks = painted(cx, &mut v, &f, "order.rb");
    assert!(marks.contains(&(13, Some('×'), false)), "the raise cannot run when paid: {marks:?}");

    // `n` in the panel goes to the shown state's chip; `c` compares with a second state, and again goes back to one.
    v.simulate_keystrokes("down n");
    let keyed = |v: &mut VisualTestContext| { draw(v); f.view.read_with(v, |r, _| { let s = r.session().state().sketch().unwrap(); s.strip().chips.into_iter().nth(s.chip?).map(|c| (c.label, c.pick)) }) };
    assert_eq!(keyed(&mut v), Some((":paid".into(), Pick::Case(0))));
    v.simulate_keystrokes("c");
    assert_eq!(chips(&mut v, &f), [(":paid".to_owned(), true), (":new · 1 write".to_owned(), false), (":shipped · 1 write".to_owned(), false), ("Other…".to_owned(), false), ("One State".to_owned(), false)]);
    v.simulate_keystrokes("c");
    assert_eq!(chips(&mut v, &f).len(), 5);
    choose_menu_command(&mut v, &f, CommandId::Close);
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    settle(cx, &f, |v| v.session().state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
