//! Sketch through real keys, clicks, pastes and the wheel: its tab from the command menu with its Cases as chips,
//! `Other…` and its picker, the original beside the Sketch's lines with values and Origins, the editor's fades and
//! Origin lines, Compare side by side and unified in narrow windows, tiny windows in both theme kinds, scroll
//! clamping, Cancel and dismissal. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::sketch::{ChipState, FadeBy, Part, Pick, Status};
use code_core::session::sketch_demo::{express, pickup, LOCAL, ORDERS, SHIPPING};
use code_core::session::{AgentsPaths, ScriptedAgent, TestAgentsHost};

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

/// The chips as they read, each with whether it is the shown Case's.
fn chips(v: &mut VisualTestContext, f: &Fixture) -> Vec<(String, bool)> {
    f.view.update(v, |r, _| r.sketch_layout().unwrap().chips.iter().map(|(_, c, _)| (c.text(), c.state == ChipState::Shown)).collect())
}

/// Clicks the chip whose label is `label`.
fn press_chip(v: &mut VisualTestContext, f: &Fixture, label: &str) {
    draw(v);
    let at = f.view.update(v, |r, _| r.sketch_layout().unwrap().chips.iter().find(|(_, c, _)| c.label == label).map(|(b, ..)| b.center()).unwrap_or_else(|| panic!("no {label} chip")));
    v.simulate_click(at, Modifiers::default());
}

/// The picker that `Other…` opens over the panel.
fn open_picker(v: &mut VisualTestContext, f: &Fixture) {
    press_chip(v, f, "Other…");
    assert!(f.view.read_with(v, |r, _| matches!(r.modal, Some(Modal::CasePicker))), "Other… opens the picker");
    draw(v);
}

/// What stands over the columns, left then right.
fn heads(v: &mut VisualTestContext, f: &Fixture) -> Vec<String> {
    f.view.update(v, |r, _| r.sketch_layout().unwrap().heads.1.into_iter().flatten().flatten().map(|(text, _)| text).collect())
}

fn run_done(r: &ReaderView, run: usize) -> bool { r.session().state().sketch().and_then(|v| v.runs.get(run)).is_some_and(|r| r.status == Status::Done) }

fn selected(v: &mut VisualTestContext, f: &Fixture) -> Option<(usize, usize)> { f.view.read_with(v, |r, _| r.session().state().sketch().and_then(|s| s.selected)) }

fn text(parts: &[(String, Part)]) -> String { parts.iter().map(|(t, _)| t.as_str()).collect() }

/// The pane's shown rows, as the unified list writes them.
fn shown(v: &mut VisualTestContext, f: &Fixture) -> Vec<String> {
    f.view.update(v, |r, _| r.sketch_layout().map(|l| l.rows.iter().map(|(_, row)| text(&row.unified())).collect()).unwrap_or_default())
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
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_some() && r.agent_button().is_some()));
    assert!(f.view.read_with(&v, |r, _| !r.session().state().sketch_fades(tab).is_empty()));

    // The pane has the keys: F10 leaves it for the command menu, where the setting reads on.
    v.simulate_keystrokes("f10 escape");
    assert_eq!(f.view.read_with(&v, |r, _| r.modal_rows().len()), 0);
    choose_menu_row(&mut v, &f, "AI Features (on)");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.session().state().ai_on() && r.modal.is_none()));
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_none() && r.agent_button().is_none() && !r.result_keys() && r.session().state().tabs().len() == 1), "its tab and the status item are gone");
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
    assert!(f.view.update(&mut v, |r, _| r.session().state().ai_on() && r.sketch_layout().is_none()), "on again, nothing comes back by itself");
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
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_none()), "nothing shows before a Case");
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    // The method beside an empty Sketch, its Cases as chips and the keys on the first.
    assert_eq!(chips(&mut v, &f), [(":pickup · 1 caller".to_owned(), false), (":express · 2 callers".to_owned(), false), ("Other…".to_owned(), false), ("Compare".to_owned(), false)]);
    assert_eq!(heads(&mut v, &f), ["Original · 12 lines", "Sketch"]);
    let (title, lead, keys, first, notes) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.title.clone(), l.lead.clone().map(|(_, t)| t), l.chips.iter().position(|(_, _, keys)| *keys), l.lines.first().cloned().unwrap(), l.notes.clone())
    });
    assert_eq!((title.as_str(), lead.as_deref(), keys), ("Sketch of cost", Some("speed ="), Some(0)));
    assert!(first.number == 2 && first.text.contains("def cost") && notes[0].0.starts_with("Pick a Case above"), "{first:?} {notes:?}");
    // Other… opens the picker for a Case that is not proposed.
    open_picker(&mut v, &f);
    let (title, heading, labels, buttons) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        (l.title.clone(), l.heading.clone(), l.labels.clone(), l.buttons.iter().map(|(_, _, label, _)| *label).collect::<Vec<_>>())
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
    let (title, footer, badge) = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); (l.title.clone(), l.footer.clone().map(|(_, f)| f.text), l.badge.is_some()) });
    assert_eq!((title.as_str(), badge), ("cost for speed = :express", true), "what the panel is, is said beside its title");
    assert_eq!(heads(&mut v, &f), ["Original · faded lines do not run for :express", "Sketch · 3 lines · 4 of 12 faded"]);
    assert_eq!(footer.as_deref(), Some(code_core::agent::sketch::FADE_LEGEND));
    assert_eq!(chips(&mut v, &f)[1], (":express · 2 callers".to_owned(), true));
    let rows = shown(&mut v, &f);
    assert!(rows.iter().any(|r| r.contains("base = base * 2 + 5  = 21  ← L7–8")), "a line with its value and Origins: {rows:?}");
    // The Original column fades the same lines as the editor, with the same marks.
    let faded: Vec<_> = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().lines.into_iter().filter_map(|l| Some((l.number, l.fade?))).collect());
    assert!(faded.contains(&(5, FadeBy::Proven)) && faded.contains(&(9, FadeBy::Model)), "{faded:?}");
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
    draw(&mut v);
    let lit: Vec<u32> = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().lines.into_iter().filter(|l| l.lit).map(|l| l.number).collect());
    assert_eq!(lit, [7, 8]);
    let origins: Vec<usize> = painted(cx, &mut v, &f, "shipping.rb").into_iter().filter(|(_, _, o)| *o).map(|(l, ..)| l).collect();
    assert_eq!(origins, [6, 7]);
    v.simulate_keystrokes("end");
    assert_eq!(selected(&mut v, &f), Some((0, 2)));
    v.simulate_keystrokes("up");
    assert_eq!(selected(&mut v, &f), Some((0, 1)));
    draw(&mut v);
    let first = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); gpui::point(l.body.left() + px(30.0), l.body.top() + px(line_h() * 0.5)) });
    v.simulate_click(first, Modifiers::default());
    assert_eq!(selected(&mut v, &f), Some((0, 0)));

    // The pointer raises a chip and takes the hand; a chip that can do nothing yet stays flat.
    let chip = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().chips[0].0);
    v.simulate_mouse_move(chip.center(), None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| (r.agent_hover, r.pointer())), (Some(chip), Some(gpui::CursorStyle::PointingHand)));
    v.simulate_mouse_move(first, None, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.agent_hover), None);

    // Enter opens the selected line's code, and the command gives the Sketch the keys back. Escape keeps its tab, as
    // any other; closing the tab closes the Sketch.
    v.simulate_keystrokes("enter");
    settle(cx, &f, |v| v.session().state().loading().is_none() && v.session().state().current_source().is_some_and(|d| d.source().ends_with("shipping.rb")));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| !r.result_keys() && r.sketch_layout().is_none() && r.session().state().sketch().is_some()));
    choose_menu_command(&mut v, &f, CommandId::FocusAgentPanel);
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.result_keys() && r.sketch_layout().is_some()));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_some()));
    choose_menu_command(&mut v, &f, CommandId::Close);
    settle(cx, &f, |v| v.session().state().loading().is_none());
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.session().state().sketch().is_none() && r.sketch_layout().is_none() && !r.result_keys()));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [], "the fades go with the Sketch");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_compares_side_by_side_and_unified_in_narrow_windows(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    // A typed Case: Other…, pasted, then Enter.
    open_panel(cx, &mut v, &f, CommandId::SketchCase);
    open_picker(&mut v, &f);
    paste(&mut v, "speed = :express");
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    // c: the chips pick the second Case, without the first. Other… lists it too: a click picks :pickup and a second
    // click asks it.
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![pickup()]), None));
    v.simulate_keystrokes("c");
    draw(&mut v);
    assert_eq!(chips(&mut v, &f).into_iter().map(|(text, _)| text).collect::<Vec<_>>(), [":pickup · 1 caller", "Other…", "One Case"]);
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
    let (title, divider, first, body) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        let first = l.rows.first().map(|(_, row)| (row.left.as_ref().and_then(|c| c.value.clone()), row.right.as_ref().and_then(|c| c.value.clone())));
        (l.title.clone(), l.divider, first, l.body)
    });
    assert!(title.contains("cost: speed = :express vs speed = :pickup"), "{title}");
    let divider = divider.expect("side by side");
    // Each Case over its column; the footer counts the lines and says what each tint means.
    let over = heads(&mut v, &f);
    assert!(over.len() == 2 && over[0].starts_with("speed = :express: 3 lines") && over[1].starts_with("speed = :pickup: 2 lines"), "{over:?}");
    let footer = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().footer.map(|(_, f)| (f.text, f.tints.into_iter().map(|(_, t)| t).collect::<Vec<_>>())));
    assert_eq!(footer, Some(("1 shared · 3 differ".into(), vec!["only :express".into(), "only :pickup".into(), "same line, another value".into()])));
    assert_eq!(first, Some((Some("8".into()), Some("4".into()))), "both Cases' first line on one row");
    // A click on the right half selects the second Case's line; Left and Right switch sides.
    v.simulate_click(gpui::point(px(divider + 30.0), body.top() + px(line_h() * 0.5)), Modifiers::default());
    assert_eq!(selected(&mut v, &f), Some((1, 0)));
    v.simulate_keystrokes("left");
    assert_eq!(selected(&mut v, &f), Some((0, 0)));
    v.simulate_keystrokes("right");
    assert_eq!(selected(&mut v, &f), Some((1, 0)));
    v.simulate_keystrokes("end");
    assert_eq!(selected(&mut v, &f), Some((1, 1)), "the last row holds only the second Case's line");

    // Narrow: unified, `-` only the first Case, `+` only the second, both values on a shared line.
    v.simulate_resize(size(px(380.0), px(500.0)));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().divider.is_none()), "unified");
    let rows = shown(&mut v, &f);
    assert!(rows.iter().any(|r| r.starts_with("- base = base * 2 + 5")) && rows.iter().any(|r| r.starts_with("+ return 0")), "{rows:?}");
    assert!(rows.iter().any(|r| r.contains("= 8 → 4")), "{rows:?}");

    // One Case: the strip's last chip ends the Compare; a click on a Case then shows it instead.
    v.simulate_resize(size(px(1100.0), px(640.0)));
    press_chip(&mut v, &f, "One Case");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().sketch().map(|s| s.runs.len())), Some(1));
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![pickup()]), None));
    press_chip(&mut v, &f, ":pickup");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    assert_eq!(f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().title), "cost for speed = :pickup");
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
            f.view.update(&mut v, |r, _| if let Some(l) = r.sketch_layout() {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
                assert!(l.chips.iter().map(|c| c.0).chain(l.original).chain([l.body]).all(|b| b.bottom() <= l.bounds.bottom() + px(0.5) && b.right() <= l.bounds.right()), "{w}x{h}: inside the panel");
                assert!(l.start <= l.count.saturating_sub(l.visible), "{w}x{h}: scroll {} of {}", l.start, l.count);
            });
        }
    }
    // A short pane: the selection stays in view, the wheel stops at the last row and the first.
    v.simulate_resize(size(px(500.0), px(200.0)));
    draw(&mut v);
    v.simulate_keystrokes("down end");
    draw(&mut v);
    let (at, count, visible, start) = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); (l.body.center(), l.count, l.visible, l.start) });
    assert!(count > visible, "{count} rows, {visible} shown");
    let shown = f.view.read_with(&v, |r, _| r.session().state().sketch().and_then(|s| s.selected_row(&s.list()))).unwrap();
    assert!((start..start + visible).contains(&shown), "the selected row is shown");
    for _ in 0..10 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, -3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_scroll), count - visible);
    for _ in 0..10 { v.simulate_event(gpui::ScrollEvent { position: at, delta: gpui::ScrollDelta::Lines(gpui::point(0.0, 3.0)), ..Default::default() }); }
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_scroll), 0);
    // Dismissed at a tiny size by the menu's Close Sketch.
    v.simulate_resize(size(px(1.0), px(1.0)));
    draw(&mut v);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Sketch(code_core::session::SketchCommand::Close), cx));
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_none()));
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
    draw(&mut v);
    let (status, cancel) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.heads.1.clone(), l.buttons.iter().find(|(_, id, ..)| *id == CommandId::CancelSketch).map(|(b, ..)| b.center()).expect("Cancel"))
    });
    assert!(status[0][1].as_ref().is_some_and(|(s, _)| s == "Sketch · Asking local…"), "{status:?}");
    v.simulate_click(cancel, Modifiers::default());
    draw(&mut v);
    let (status, controls) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.heads.1.clone(), l.buttons.iter().map(|(_, id, ..)| *id).collect::<Vec<_>>())
    });
    assert!(status[0][1].as_ref().is_some_and(|(s, _)| s == "Sketch · Cancelled"), "{status:?}");
    assert!(!controls.contains(&CommandId::CancelSketch), "Cancel goes once nothing runs");
    unchanged(cx, &f, &root);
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
        (l.title.clone(), l.heading.clone(), l.labels.clone(), l.typed_label)
    });
    assert_eq!(title, "Sketch Order for State…");
    assert_eq!(heading, "Proposed from 3 writes read");
    assert_eq!(labels, ["status = :paid · 1 write", "status = :new · 1 write", "status = :shipped · 1 write"]);
    assert_eq!(typed_label, "Other State: ");
    v.simulate_keystrokes("escape");
    press_chip(&mut v, &f, ":paid");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    assert_eq!(f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().title), "Order for status = :paid");
    let rows = shown(&mut v, &f);
    assert!(rows.iter().any(|r| r.contains("@status = :shipped  = :shipped  ← L11–12")), "{rows:?}");
    let marks = painted(cx, &mut v, &f, "order.rb");
    assert!(marks.contains(&(13, Some('×'), false)), "the raise cannot run when paid: {marks:?}");

    // `n` in the panel goes to the shown state's chip; `c` compares with a second state, and again goes back to one.
    v.simulate_keystrokes("down n");
    let keyed = |v: &mut VisualTestContext| { draw(v); f.view.update(v, |r, _| r.sketch_layout().unwrap().chips.into_iter().find(|(_, _, keys)| *keys).map(|(_, c, _)| (c.label, c.pick))) };
    assert_eq!(keyed(&mut v), Some((":paid".into(), Pick::Case(0))));
    v.simulate_keystrokes("c");
    draw(&mut v);
    let lead = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().lead.map(|(_, t)| t));
    assert_eq!(lead.as_deref(), Some("status = :paid compared with"));
    assert_eq!(chips(&mut v, &f).into_iter().map(|(text, _)| text).collect::<Vec<_>>(), [":new · 1 write", ":shipped · 1 write", "Other…", "One State"]);
    v.simulate_keystrokes("c");
    assert_eq!(chips(&mut v, &f).len(), 5);
    choose_menu_command(&mut v, &f, CommandId::Close);
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    settle(cx, &f, |v| v.session().state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
