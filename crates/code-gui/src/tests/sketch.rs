//! Sketch through real keys, clicks, pastes and the wheel: the Case picker from the command menu, the pane's lines
//! with values and Origins, the editor's fades and Origin lines, Compare side by side and unified in narrow windows,
//! tiny windows in both theme kinds, scroll clamping, Cancel and dismissal. A scripted Agent answers; no file changes.
use super::*;
use code_core::agent::sketch::{Part, Status};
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

/// Opens the picker from the command menu and waits for its proposals.
fn open_picker(cx: &mut TestAppContext, v: &mut VisualTestContext, f: &Fixture, id: CommandId) {
    choose_menu_command(v, f, id);
    assert!(f.view.read_with(v, |r, _| matches!(r.modal, Some(Modal::CasePicker))), "the picker opens");
    settle(cx, f, |r| r.session().state().case_picker().is_some_and(|p| !p.loading));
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

fn unchanged(cx: &mut TestAppContext, f: &Fixture, root: &Path) {
    settle(cx, f, |v| v.session().state().loading().is_none());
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
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    draw(&mut v);
    v.simulate_keystrokes("up down down enter");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    let tab = f.view.read_with(&v, |r, _| r.session().state().active().unwrap().id());
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_some() && r.agent_button().is_some()));
    assert!(f.view.read_with(&v, |r, _| !r.session().state().sketch_fades(tab).is_empty()));

    // The pane has the keys: F10 leaves it for the command menu, where the setting reads on.
    v.simulate_keystrokes("f10 escape");
    assert_eq!(f.view.read_with(&v, |r, _| r.modal_rows().len()), 0);
    choose_menu_row(&mut v, &f, "AI Features (on)");
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| !r.session().state().ai_on() && r.modal.is_none()));
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_none() && r.agent_button().is_none() && !r.sketch_focus), "the pane and the status item are gone");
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
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("escape");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_picks_a_case_and_selects_lines_by_keys_and_clicks(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.sketch_layout().is_none()), "nothing shows before a Case");
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    draw(&mut v);
    let (title, heading, labels, buttons) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        (l.title.clone(), l.heading.clone(), l.labels.clone(), l.buttons.iter().map(|(_, _, label, _)| *label).collect::<Vec<_>>())
    });
    assert_eq!(title, "Sketch cost for Case…");
    assert_eq!(heading, "Proposed from 3 calls read");
    assert!(labels.iter().any(|l| l == "speed = :pickup · 1 caller") && labels.iter().any(|l| l == "speed = :express · 2 callers"), "{labels:?}");
    assert_eq!(buttons, ["Sketch", "Cancel"]);
    // Typing goes to the picker's field, never the document; Down picks :express and Enter asks it.
    v.simulate_keystrokes("up");
    type_text(&mut v, "speed");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().case_picker().map(|p| p.typed.clone())), Some("speed".into()));
    v.simulate_keystrokes("down down enter");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.sketch_focus), "the pane takes the keys");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    let (title, status, legend) = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); (l.title.clone(), l.status.clone(), l.legend) });
    assert!(title.contains("cost for speed = :express"), "{title}");
    assert!(status.first().is_some_and(|(s, failed)| s.contains("3 lines · 4 of 12 faded") && !failed), "{status:?}");
    assert!(legend, "the fade legend shows");
    let rows = shown(&mut v, &f);
    assert!(rows.iter().any(|r| r.contains("base = base * 2 + 5  = 21  ← 7–8")), "a line with its value and Origins: {rows:?}");
    // The editor dims and marks faded lines: `return 0` cannot run, the Agent says the else does not.
    let painted = f.view.read_with(&v, |r, _| r.sketch_painted());
    assert!(painted.contains(&(4, Some('×'), false)), "{painted:?}");
    assert!(painted.contains(&(8, Some('~'), false)), "{painted:?}");

    // Typing and pasting go to the pane, never into the document.
    v.simulate_keystrokes("x y");
    paste(&mut v, "must not reach the document");
    unchanged(cx, &f, &root);

    // Down selects the second line and its Origins are marked in the editor; End then Up; a click on a row.
    v.simulate_keystrokes("down");
    assert_eq!(selected(&mut v, &f), Some((0, 1)));
    draw(&mut v);
    let origins: Vec<usize> = f.view.read_with(&v, |r, _| r.sketch_painted().into_iter().filter(|(_, _, o)| *o).map(|(l, ..)| l).collect());
    assert_eq!(origins, [6, 7]);
    v.simulate_keystrokes("end");
    assert_eq!(selected(&mut v, &f), Some((0, 2)));
    v.simulate_keystrokes("up");
    assert_eq!(selected(&mut v, &f), Some((0, 1)));
    draw(&mut v);
    let first = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); gpui::point(l.body.left() + px(30.0), l.body.top() + px(line_h() * 0.5)) });
    v.simulate_click(first, Modifiers::default());
    assert_eq!(selected(&mut v, &f), Some((0, 0)));

    // Tab leaves the pane; Escape in the editor keeps the Sketch; a click on the pane and Escape close it.
    v.simulate_keystrokes("tab");
    assert!(!f.view.read_with(&v, |r, _| r.sketch_focus));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_some()));
    draw(&mut v);
    let row = f.view.update(&mut v, |r, _| { let l = r.sketch_layout().unwrap(); gpui::point(l.body.left() + px(30.0), l.body.top() + px(line_h() * 1.5)) });
    v.simulate_click(row, Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.sketch_focus));
    v.simulate_keystrokes("escape");
    draw(&mut v);
    assert!(f.view.update(&mut v, |r, _| r.session().state().sketch().is_none() && r.sketch_layout().is_none() && !r.sketch_focus));
    assert_eq!(f.view.read_with(&v, |r, _| r.sketch_painted()), [], "the fades go with the Sketch");
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_compares_side_by_side_and_unified_in_narrow_windows(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    // A typed Case: the typed row, pasted, then Enter.
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("up");
    paste(&mut v, "speed = :express");
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    // c: Compare Cases…; a click picks :pickup and a second click asks it.
    f.view.update(&mut v, |r, _| r.session.set_sketch_env(scripted(vec![pickup()]), None));
    v.simulate_keystrokes("c");
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::CasePicker))));
    settle(cx, &f, |r| r.session().state().case_picker().is_some_and(|p| !p.loading));
    draw(&mut v);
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

    // One Case: the header's control ends the Compare.
    v.simulate_resize(size(px(1100.0), px(640.0)));
    draw(&mut v);
    let one = f.view.update(&mut v, |r, _| r.sketch_layout().unwrap().buttons.iter().find(|(_, id, ..)| *id == CommandId::SketchEndCompare).map(|(b, ..)| b.center()).expect("One Case"));
    v.simulate_click(one, Modifiers::default());
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().sketch().map(|s| s.runs.len())), Some(1));
    unchanged(cx, &f, &root);
}

#[gpui::test]
fn gui_sketch_pane_and_picker_fit_tiny_windows_in_both_themes_and_clamp_their_scroll(cx: &mut TestAppContext) {
    let (f, root) = sketch_fixture(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1100.0), px(640.0)));
    // The picker at tiny sizes: inside the window, dismissed by Escape.
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    for (w, h) in [(180.0, 90.0), (1.0, 1.0), (320.0, 200.0), (60.0, 40.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        f.view.update(&mut v, |r, _| if let Some(l) = r.picker_layout() {
            assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
            assert!(l.rows.iter().map(|(b, _)| *b).chain(l.buttons.iter().map(|(b, ..)| *b)).all(|b| b.bottom() <= l.bounds.bottom() + px(0.5)), "{w}x{h}: rows inside the box");
        });
    }
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().case_picker().is_none()));
    // The pane in both themes: End then Up at every size keeps the scroll within the rows.
    v.simulate_resize(size(px(1100.0), px(640.0)));
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    for theme in ["darcula", "github-light"] {
        f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id(theme).unwrap())), cx));
        for (w, h) in [(1100.0, 640.0), (420.0, 420.0), (180.0, 140.0), (1.0, 1.0), (900.0, 500.0)] {
            v.simulate_resize(size(px(w), px(h)));
            draw(&mut v);
            v.simulate_keystrokes("end up");
            draw(&mut v);
            f.view.update(&mut v, |r, _| if let Some(l) = r.sketch_layout() {
                assert!(l.bounds.bottom() <= px(h) && l.bounds.right() <= px(w), "{w}x{h}: {:?}", l.bounds);
                assert!(l.start <= l.count.saturating_sub(l.visible), "{w}x{h}: scroll {} of {}", l.start, l.count);
            });
        }
    }
    // A short pane: the selection stays in view, the wheel stops at the last row and the first.
    v.simulate_resize(size(px(500.0), px(260.0)));
    draw(&mut v);
    v.simulate_keystrokes("end");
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
    open_picker(cx, &mut v, &f, CommandId::SketchCase);
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| r.session().state().sketch().is_some_and(|s| matches!(s.runs[0].status, Status::Asking { .. })));
    draw(&mut v);
    let (status, cancel) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.status.clone(), l.buttons.iter().find(|(_, id, ..)| *id == CommandId::CancelSketch).map(|(b, ..)| b.center()).expect("Cancel"))
    });
    assert!(status.first().is_some_and(|(s, _)| s.contains("Asking local…")), "{status:?}");
    v.simulate_click(cancel, Modifiers::default());
    draw(&mut v);
    let (status, controls) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.status.clone(), l.buttons.iter().map(|(_, id, ..)| *id).collect::<Vec<_>>())
    });
    assert!(status.first().is_some_and(|(s, _)| s.contains("Cancelled")), "{status:?}");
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
    v.simulate_resize(size(px(1100.0), px(640.0)));
    open_picker(cx, &mut v, &f, CommandId::SketchClass);
    draw(&mut v);
    let (title, heading, labels, typed_label) = f.view.update(&mut v, |r, _| {
        let l = r.picker_layout().unwrap();
        (l.title.clone(), l.heading.clone(), l.labels.clone(), l.typed_label)
    });
    assert_eq!(title, "Sketch Order for State…");
    assert_eq!(heading, "Proposed from 3 writes read");
    assert_eq!(labels, ["status = :paid · 1 write", "status = :new · 1 write", "status = :shipped · 1 write"]);
    assert_eq!(typed_label, "Other State: ");
    v.simulate_keystrokes("enter");
    settle(cx, &f, |r| run_done(r, 0));
    draw(&mut v);
    let (title, buttons) = f.view.update(&mut v, |r, _| {
        let l = r.sketch_layout().unwrap();
        (l.title.clone(), l.buttons.iter().map(|(_, id, ..)| *id).collect::<Vec<_>>())
    });
    assert!(title.contains("Order for status = :paid"), "{title}");
    assert!(buttons.contains(&CommandId::SketchClass), "the header asks another state: {buttons:?}");
    let rows = shown(&mut v, &f);
    assert!(rows.iter().any(|r| r.contains("@status = :shipped  = :shipped  ← 11–12")), "{rows:?}");
    let painted = f.view.read_with(&v, |r, _| r.sketch_painted());
    assert!(painted.contains(&(13, Some('×'), false)), "the raise cannot run when paid: {painted:?}");

    // `n` in the pane asks another state of the class; `c` compares with a second state.
    v.simulate_keystrokes("n");
    settle(cx, &f, |r| r.session().state().case_picker().is_some_and(|p| !p.loading));
    draw(&mut v);
    assert_eq!(f.view.update(&mut v, |r, _| r.picker_layout().unwrap().title.clone()), "Sketch Order for State…");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && r.session().state().sketch().is_some()));
    f.view.update(&mut v, |r, _| r.sketch_focus = true);
    v.simulate_keystrokes("c");
    settle(cx, &f, |r| r.session().state().case_picker().is_some_and(|p| !p.loading));
    draw(&mut v);
    assert_eq!(f.view.update(&mut v, |r, _| r.picker_layout().unwrap().title.clone()), "Compare Order with State…");
    v.simulate_keystrokes("escape");
    f.view.update(&mut v, |r, _| r.sketch_focus = true);
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().sketch().is_none()));
    settle(cx, &f, |v| v.session().state().loading().is_none());
    assert_eq!(std::fs::read_to_string(root.join("order.rb")).unwrap(), ORDER, "the class file is unchanged");
}
