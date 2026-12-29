//! Ruby test run controls in the editor gutter: drawn on test lines only, a click runs that test through a stand-in
//! `bin/rspec`, the marks follow its report, and a dialog keeps the click.
use super::*;

/// A spec with a failing example and a passing one (lines 2, 3 and 7 start tests, 0-based).
const SPEC: &str = "require \"json\"\n\nRSpec.describe \"Api\" do\n  it \"matches\" do\n    expect(1).to eq 2\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A stand-in `bin/rspec` that records its arguments and writes what Lenz's reporter would.
fn fake_rspec(root: &Path) {
    let report = [
        r#"{"event":"start","framework":"rspec"}"#.to_owned(),
        format!(r#"{{"event":"example","file":"{0}/spec/api_spec.rb","line":4,"name":"Api matches","status":"failed","message":"expected: 2\n     got: 1"}}"#, root.display()),
        format!(r#"{{"event":"example","file":"{0}/spec/api_spec.rb","line":8,"name":"Api passes","status":"passed"}}"#, root.display()),
        r#"{"event":"finish","examples":2,"failures":1}"#.to_owned(),
    ];
    code_core::test_run::fake_rspec(root, &report, false, "2 examples, 1 failure");
}

/// A trusted project with the spec, a plain Ruby file and a text file; the spec is open with its tests parsed.
fn spec_project(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    let f = fixture(cx, None);
    let root = f.dir.path().join("proj");
    std::fs::create_dir_all(root.join("spec")).unwrap();
    std::fs::create_dir_all(root.join("lib")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    std::fs::write(root.join("Gemfile"), "\n").unwrap();
    std::fs::write(root.join("spec/api_spec.rb"), SPEC).unwrap();
    std::fs::write(root.join("lib/api.rb"), "class Api\n  def call\n  end\nend\n").unwrap();
    std::fs::write(root.join("notes.txt"), "describe 'not a test' do\nend\n").unwrap();
    fake_rspec(&root);
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    open_parsed(cx, &f, &root, "spec/api_spec.rb");
    assert!(f.view.read_with(cx, |v, _| v.session().state().active().is_some_and(|t| v.session().state().has_test_controls(t.id()))));
    (f, root)
}

/// Open `rel` in the focused pane and wait for its parse (tests are found with the highlights).
fn open_parsed(cx: &mut TestAppContext, f: &Fixture, root: &Path, rel: &'static str) {
    f.view.update(cx, |v, cx| v.open(root.join(rel), cx));
    settle(cx, f, move |v| active_is(rel)(v) && (!rel.ends_with(".rb") || v.session().state().highlights().is_some()));
}

fn glyphs(v: &mut VisualTestContext, f: &Fixture) -> Vec<(u8, usize, char)> {
    f.view.read_with(v, |r, _| r.run_controls().iter().map(|&(pane, line, glyph, _)| (pane, line, glyph)).collect())
}

/// The middle of the run control beside a pane's text row.
fn control(g: PaneGeom, row: f32) -> gpui::Point<Pixels> {
    point(g.text.origin.x - px(g.ann + g.run / 2.0), g.text.origin.y + px(line_h() * (row + 0.5)))
}

fn running(v: &ReaderView) -> bool {
    v.session().state().test_results().running()
}

/// The run is over: its results are read and its tab has ended. Until the tab has, the same tests are not run again.
pub(super) fn tests_ended(v: &ReaderView) -> bool {
    let state = v.session().state();
    !state.test_results().running() && !state.terminal().view(code_core::terminal::Panel::Run).tabs().any(|t| t.running())
}

#[gpui::test]
fn gui_run_controls_mark_test_lines_and_a_click_runs_that_test(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let spec = root.join("spec/api_spec.rb");
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    assert_eq!(glyphs(&mut v, &f), [(0, 2, '▶'), (0, 3, '▶'), (0, 7, '▶')], "one control per test line, viewport rows only");
    let g = f.view.read_with(&v, |r, _| r.panes[0]);
    assert_eq!(g.run, run_w(), "a tab with tests reserves the column");
    // The pointer over a control: its tooltip and a pointing hand; over a line without a test, neither.
    v.simulate_mouse_move(control(g, 3.0), None, Modifiers::default());
    draw(&mut v);
    let tip = f.view.read_with(&v, |r, _| r.run_tooltip()).unwrap_or_default();
    assert!(tip.starts_with("Run ") && tip.contains("matches"), "{tip}");
    assert_eq!(f.view.read_with(&v, |r, _| r.pointer()), Some(gpui::CursorStyle::PointingHand));
    v.simulate_mouse_move(control(g, 4.0), None, Modifiers::default());
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.run_tooltip()), None);
    v.simulate_click(control(g, 4.0), Modifiers::default());
    assert!(!f.view.read_with(&v, |r, _| running(r)), "no test on that line: nothing runs");

    // A click on the group's control runs it by line; every mark in it shows the run.
    v.simulate_click(control(g, 2.0), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| running(r)));
    draw(&mut v);
    assert_eq!(glyphs(&mut v, &f), [(0, 2, '●'), (0, 3, '●'), (0, 7, '●')]);
    let accent = f.view.read_with(&v, |r, _| r.session().state().palette().accent);
    assert!(f.view.read_with(&v, |r, _| r.run_controls().iter().all(|c| c.3 == accent)));
    settle(cx, &f, tests_ended);
    // The group holds every test in the file, so the file runs.
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb\n");
    draw(&mut v);
    assert_eq!(glyphs(&mut v, &f), [(0, 2, '✗'), (0, 3, '✗'), (0, 7, '✓')]);
    let colors = |v: &mut VisualTestContext| f.view.read_with(v, |r, _| r.run_controls().iter().map(|c| c.3).collect::<Vec<_>>());
    let dark = lenz_content::theme::DARCULA;
    assert_eq!(colors(&mut v), [dark.error, dark.error, dark.status[0]]);
    v.simulate_mouse_move(control(g, 7.0), None, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.run_tooltip()).is_some_and(|t| t.contains("passes") && t.ends_with("(passed) · right-click to debug")));

    // The light appearance draws the same marks in its own colours.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Theme(ThemeCommand::Select(ThemeSelection::from_id("light").unwrap())), cx));
    draw(&mut v);
    let light = lenz_content::theme::LIGHT;
    assert_eq!(colors(&mut v), [light.error, light.error, light.status[0]]);

    // The file changed on disk after the run: the marks stay, dimmed.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&spec).unwrap().set_modified(later).unwrap();
    settle(cx, &f, |r| r.session().state().test_results().stale(&root.join("spec/api_spec.rb")));
    draw(&mut v);
    assert_eq!(glyphs(&mut v, &f), [(0, 2, '✗'), (0, 3, '✗'), (0, 7, '✓')]);
    assert_eq!(colors(&mut v), [lenz_content::theme::mix(light.error, light.bg, 0.5), lenz_content::theme::mix(light.error, light.bg, 0.5), lenz_content::theme::mix(light.status[0], light.bg, 0.5)]);
    assert_eq!(std::fs::read_to_string(&spec).unwrap(), SPEC, "the run never writes the file");
}

#[gpui::test]
fn gui_only_a_tab_with_tests_reserves_the_run_column_in_either_pane(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1000.0), px(500.0)));
    draw(&mut v);
    let with_tests = f.view.read_with(&v, |r, _| r.panes[0]);
    // A plain Ruby file and a text file: no run column, the text where it always was, no controls. A Ruby file's line
    // numbers take breakpoints, which needs no column of its own.
    assert!(with_tests.dbg);
    for (rel, dbg) in [("lib/api.rb", true), ("notes.txt", false)] {
        open_parsed(cx, &f, &root, rel);
        draw(&mut v);
        let g = f.view.read_with(&v, |r, _| r.panes[0]);
        assert_eq!((g.run, g.dbg), (0.0, dbg), "{rel}");
        assert_eq!(g.text.origin.x, with_tests.text.origin.x - px(run_w()), "{rel}: only the run column moves the text");
        assert!(glyphs(&mut v, &f).is_empty(), "{rel}");
    }
    // Split: the spec in the second pane has its controls there; the first keeps none.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Split(Split::Columns), cx));
    open_parsed(cx, &f, &root, "spec/api_spec.rb");
    draw(&mut v);
    let (focused, panes) = f.view.read_with(&v, |r, _| (r.session().state().focused_pane(), r.panes.clone()));
    let other = 1 - focused;
    let spec_pane = panes.iter().find(|g| g.pane == focused).copied().unwrap();
    assert!(spec_pane.run > 0.0 && panes.iter().find(|g| g.pane == other).unwrap().run == 0.0);
    assert_eq!(glyphs(&mut v, &f), [(focused, 2, '▶'), (focused, 3, '▶'), (focused, 7, '▶')]);
    // From the other pane, a click on a control focuses the spec's pane and runs its test.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::FocusPane(other), cx));
    assert!(f.view.read_with(&v, |r, _| active_is("notes.txt")(r)));
    draw(&mut v);
    v.simulate_click(control(spec_pane, 7.0), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| running(r) && r.session().state().focused_pane() == focused));
    settle(cx, &f, tests_ended);
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\n");
}

#[gpui::test]
fn gui_a_run_control_under_a_dialog_neither_shows_nor_runs(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(1600.0), px(500.0)));
    draw(&mut v);
    let g = f.view.read_with(&v, |r, _| r.panes[0]);
    v.simulate_keystrokes("f10");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    v.simulate_mouse_move(control(g, 3.0), None, Modifiers::default());
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| r.modal_layout().is_some_and(|l| !l.bounds.contains(&control(g, 3.0)))), "the control is beside the menu");
    assert_eq!(f.view.read_with(&v, |r, _| (r.run_tooltip(), r.pointer())), (None, None), "no tooltip or hand under the menu");
    // The click goes to the menu (outside it: it closes), never to the control under it.
    v.simulate_click(control(g, 3.0), Modifiers::default());
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && !running(r)));
    cx.run_until_parked();
    assert!(!root.join("args").exists(), "nothing ran");
    assert_eq!(std::fs::read_to_string(root.join("spec/api_spec.rb")).unwrap(), SPEC);
}

#[gpui::test]
fn gui_the_menu_and_keys_run_tests_and_show_their_results(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    let toolbar = f.view.read_with(&v, |r, _| r.nav_buttons().into_iter().map(|b| b.2).collect::<Vec<_>>());
    // F10 lists the run commands with their shared labels and reasons; Enter on Run Tests in File runs the file.
    v.simulate_keystrokes("f10");
    let rows = f.view.read_with(&v, |r, _| r.modal_rows());
    for id in [CommandId::RunTestAtCaret, CommandId::RunTestsInFile, CommandId::RunTestsInDirectory, CommandId::RerunTests, CommandId::RerunFailedTests, CommandId::StopTestRun, CommandId::ShowTestDifference, CommandId::ShowTestResults, CommandId::NextTestFailure, CommandId::PreviousTestFailure, CommandId::RunLocalChangesTests, CommandId::RunBranchChangesTests] {
        assert!(rows.iter().any(|row| row.0 == id.label()), "{id:?}");
    }
    assert_eq!(rows.iter().find(|row| row.0 == CommandId::RerunTests.label()).and_then(|row| row.1), Some("No test run yet"));
    let at = rows.iter().position(|row| row.0 == CommandId::RunTestsInFile.label()).unwrap();
    for _ in 0..at { v.simulate_keystrokes("down"); }
    v.simulate_keystrokes("enter");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none() && running(r)));
    settle(cx, &f, tests_ended);
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb\n");
    // Test Results: the Run window lists the outcomes with their marks, and has the keys.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::ShowTestResults, cx));
    draw(&mut v);
    let rows = f.view.read_with(&v, |r, _| {
        let state = r.session().state();
        r.test_panel_layout().unwrap().rows.iter().map(|(_, i)| &state.test_rows()[*i]).map(|row| format!("{} {}", row.mark.unwrap().glyph(), row.name)).collect::<Vec<_>>()
    });
    assert!(rows.contains(&"✗ matches".to_owned()), "{rows:?}");
    assert!(f.view.read_with(&v, |r, _| r.session().test_view_has_keys()));
    v.simulate_keystrokes("escape");
    // The IntelliJ keys: Ctrl+Shift+F10 runs the test at the caret, Shift+F10 reruns it.
    std::fs::remove_file(root.join("args")).unwrap();
    f.view.update(&mut v, |r, cx| {
        let at = r.session().state().current_source().unwrap().line_range(8).unwrap().start;
        r.dispatch(Command::Select(Selection { anchor: at, head: at }), cx);
    });
    v.simulate_keystrokes("ctrl-shift-f10");
    assert!(f.view.read_with(&v, |r, _| running(r)));
    settle(cx, &f, tests_ended);
    v.simulate_keystrokes("shift-f10");
    settle(cx, &f, tests_ended);
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\nspec/api_spec.rb:8\n");
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| r.nav_buttons().into_iter().map(|b| b.2).collect::<Vec<_>>()), toolbar, "the toolbar is unchanged");
}

#[gpui::test]
fn gui_the_run_column_gives_way_in_narrow_and_tiny_windows(cx: &mut TestAppContext) {
    let (f, _root) = spec_project(cx);
    let mut v = visual(cx, &f);
    let mut gave_way = false;
    for (w, h) in [(900.0, 500.0), (260.0, 160.0), (120.0, 120.0), (1.0, 1.0), (900.0, 500.0)] {
        v.simulate_resize(size(px(w), px(h)));
        draw(&mut v);
        let panes = f.view.read_with(&v, |r, _| r.panes.clone());
        gave_way |= panes.iter().any(|g| g.run == 0.0);
        for g in &panes {
            assert!(g.run == 0.0 || f32::from(g.text.size.width) - num_w() - 16.0 >= 40.0, "{w}x{h}: the column leaves the text room: {g:?}");
        }
        // Whatever is drawn is on a row the pane shows.
        let rows = panes.first().map_or(0, |g| g.rows);
        assert!(f.view.read_with(&v, |r, _| r.run_controls().iter().all(|c| c.1 < rows.max(1) + 2)), "{w}x{h}");
    }
    assert!(gave_way, "a narrow pane keeps its text room instead");
    assert!(f.view.read_with(&v, |r, _| r.panes[0].run) > 0.0, "the column comes back with room");
    assert_eq!(glyphs(&mut v, &f).len(), 3);
}

#[gpui::test]
fn gui_a_sticky_test_class_keeps_its_control_and_hides_the_one_under_it(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let body: String = (0..40).map(|i| format!("  def test_case_{i}\n    assert_equal {i}, {i}\n  end\n")).collect();
    std::fs::create_dir_all(root.join("test")).unwrap();
    std::fs::write(root.join("test/long_test.rb"), format!("class LongTest < Minitest::Test\n{body}end\n")).unwrap();
    open_parsed(cx, &f, &root, "test/long_test.rb");
    settle(cx, &f, |r| r.session().state().active().is_some_and(|t| r.session().state().view(t.id()).is_some_and(|view| view.declarations().is_some())));
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(400.0)));
    draw(&mut v);
    // Line 31 is a test's first line: scrolled to the top, the band covers it with the class.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Scroll(31), cx));
    draw(&mut v);
    draw(&mut v);
    let (g, band) = f.view.read_with(&v, |r, _| (r.panes[0], r.sticky_hits.first().map(|h| (h.0, h.2))));
    let (bounds, line) = band.expect("the class line is pinned over the top row");
    assert_eq!(line, 0);
    let lines: Vec<usize> = glyphs(&mut v, &f).into_iter().map(|c| c.1).collect();
    assert_eq!(lines.first(), Some(&0), "the pinned class's control: {lines:?}");
    assert!(!lines.contains(&31), "the row under the band shows none: {lines:?}");
    // The pointer over it: the class's control, not the hidden row's.
    let at = point(g.text.origin.x - px(g.ann + g.run / 2.0), bounds.origin.y + px(line_h() / 2.0));
    v.simulate_mouse_move(at, None, Modifiers::default());
    draw(&mut v);
    let tip = f.view.read_with(&v, |r, _| r.run_tooltip()).unwrap_or_default();
    assert!(tip.starts_with("Run tests in") && tip.contains("LongTest"), "{tip}");
}

/// Create Test asks for the path in a dialog, filled with the core's proposal: an existing file is refused there with
/// nothing written, Escape cancels, and an edited path is created with the proposed text and opened.
#[gpui::test]
fn gui_create_test_dialog_proposes_an_editable_path(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    std::fs::write(root.join("lib/widget.rb"), "class Widget\nend\n").unwrap();
    open_parsed(cx, &f, &root, "lib/widget.rb");
    let mut v = visual(cx, &f);
    let (proposed, text) = f.view.read_with(&v, |r, _| r.session().create_test_proposal().unwrap());
    choose_menu_command(&mut v, &f, CommandId::CreateTest);
    let input = f.view.read_with(&v, |r, _| match &r.modal { Some(Modal::CreateTest { input, .. }) => Some(input.clone()), _ => None });
    assert_eq!(input.as_deref(), Some(proposed.as_str()));
    for (w, h) in [(1.0, 1.0), (200.0, 80.0), (900.0, 400.0)] { v.simulate_resize(size(px(w), px(h))); draw(&mut v); }
    v.simulate_keystrokes("ctrl-a backspace");
    type_text(&mut v, "spec/api_spec.rb");
    v.simulate_keystrokes("enter");
    let error = f.view.read_with(&v, |r, _| match &r.modal { Some(Modal::CreateTest { error, .. }) => error.clone(), _ => None });
    assert_eq!(error.as_deref(), Some("spec/api_spec.rb already exists"));
    assert_eq!(std::fs::read_to_string(root.join("spec/api_spec.rb")).unwrap(), SPEC);
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    assert!(!root.join(&proposed).exists(), "Escape creates nothing");
    choose_menu_command(&mut v, &f, CommandId::CreateTest);
    v.simulate_keystrokes("ctrl-a backspace");
    type_text(&mut v, "spec/models/widget_spec.rb");
    v.simulate_keystrokes("enter");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()));
    assert_eq!(std::fs::read_to_string(root.join("spec/models/widget_spec.rb")).unwrap(), text);
    assert!(!root.join(&proposed).exists());
    settle(cx, &f, active_is("spec/models/widget_spec.rb"));
}

/// Right-clicking inside a test offers Run Test at Caret first (the click moved the caret into it), and the
/// explorer's row menu runs a highlighted file's tests: both through real clicks and keys.
#[gpui::test]
fn gui_right_click_menus_run_the_clicked_test_and_an_explorer_file(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    let right = |v: &mut VisualTestContext, p| {
        v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Right, position: p, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
        v.simulate_event(gpui::MouseUpEvent { button: MouseButton::Right, position: p, modifiers: Modifiers::default(), click_count: 1 });
    };
    let g = f.view.read_with(&v, |r, _| r.panes[0]);
    // Line 5 (0-based 4) is inside "matches", whose control is on line 4.
    right(&mut v, point(g.text.origin.x + px(num_w() + 40.0), g.text.origin.y + px(line_h() * 4.5)));
    let rows = f.view.read_with(&v, |r, _| r.modal_rows());
    assert_eq!(rows.iter().take(2).map(|r| r.0.as_str()).collect::<Vec<_>>(), ["Run Test at Caret", "Debug Test at Caret"]);
    v.simulate_keystrokes("enter");
    drop(v);
    settle(cx, &f, |r| tests_ended(r) && std::fs::read_to_string(root.join("args")).is_ok_and(|s| s.ends_with('\n')));
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:4\n");

    // The explorer: with lib expanded, right-click api.rb, choose Run Tests: its spec runs whole.
    let mut v = visual(cx, &f);
    let row = |v: &VisualTestContext, name: &str| f.view.read_with(v, |r, _| {
        let i = r.session().state().tree_rows().position(|row| &*row.path == name).unwrap() - r.tree_scroll;
        point(px(20.0), px(body_top() + tree_h() * (i as f32 + 0.5)))
    });
    f.view.update(&mut v, |r, cx| r.dispatch(Command::ToggleDir("lib".into()), cx));
    draw(&mut v);
    let api = row(&v, "lib/api.rb");
    right(&mut v, api);
    let rows = f.view.read_with(&v, |r, _| r.modal_rows());
    let index = rows.iter().position(|r| r.0 == "Run Tests").expect("the explorer menu runs tests");
    assert_eq!(rows[index].1, None, "enabled for a Ruby file");
    for _ in 0..index - rows[..index].iter().filter(|r| r.0 == "—").count() { v.simulate_keystrokes("down"); }
    v.simulate_keystrokes("enter");
    drop(v);
    settle(cx, &f, |r| tests_ended(r) && std::fs::read_to_string(root.join("args")).is_ok_and(|s| s.ends_with('\n') && s.lines().count() == 2));
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:4\nspec/api_spec.rb\n");

    // A folder's Run Tests runs every test in it and in the folders inside it, under the folder's name.
    std::fs::create_dir_all(root.join("spec/models")).unwrap();
    std::fs::write(root.join("spec/models/user_spec.rb"), SPEC).unwrap();
    std::fs::remove_file(root.join("args")).unwrap();
    // (a refresh can see the new folder before its file, so wait for the file itself)
    settle(cx, &f, |r| r.session().state().project().is_some_and(|p| !p.refreshing() && p.inventoried("spec/models/user_spec.rb")));
    let mut v = visual(cx, &f);
    draw(&mut v);
    let spec = row(&v, "spec");
    right(&mut v, spec);
    let rows = f.view.read_with(&v, |r, _| r.modal_rows());
    let index = rows.iter().position(|r| r.0 == "Run Tests").expect("a folder's menu runs its tests");
    assert_eq!(rows[index].1, None, "enabled for a folder");
    for _ in 0..index - rows[..index].iter().filter(|r| r.0 == "—").count() { v.simulate_keystrokes("down"); }
    v.simulate_keystrokes("enter");
    assert!(f.view.read_with(&v, |r, _| running(r)));
    drop(v);
    settle(cx, &f, tests_ended);
    let mut ran: Vec<String> = std::fs::read_to_string(root.join("args")).unwrap().lines().map(str::to_owned).collect();
    ran.sort();
    assert_eq!(ran, ["spec/api_spec.rb", "spec/models/user_spec.rb"]);
    assert_eq!(f.view.read_with(cx, |r, _| r.session().state().terminal().active().map(|t| t.label().to_owned())).as_deref(), Some("RSpec: spec (2 files)"));
    assert!(f.view.read_with(cx, |r, _| r.session().tab_menu().contains(&code_core::session::MenuEntry::Command(CommandId::RunTestsInDirectory))));
}

/// Where tests stand beside what they test, Create Test asks for no path: it writes into the open file.
#[gpui::test]
fn gui_create_test_writes_a_rust_module_into_the_open_file(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    std::fs::create_dir_all(root.join("shop/src")).unwrap();
    std::fs::write(root.join("shop/Cargo.toml"), "[package]\nname = \"shop\"\n").unwrap();
    std::fs::write(root.join("shop/src/lib.rs"), "pub fn total() {}\n").unwrap();
    f.view.update(cx, |v, cx| { v.enable_draft_input_for_test(); v.open(root.join("shop/src/lib.rs"), cx) });
    settle(cx, &f, |v| active_is("shop/src/lib.rs")(v) && v.session().state().highlights().is_some());
    let mut v = visual(cx, &f);
    choose_menu_command(&mut v, &f, CommandId::CreateTest);
    assert!(f.view.read_with(&v, |r, _| r.modal.is_none()), "no path to ask for");
    let text = f.view.read_with(&v, |r, _| { let doc = r.session().state().current_source().unwrap(); doc.copy_range(0..doc.len_bytes()).unwrap() });
    assert_eq!(text, "pub fn total() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn () {\n    }\n}\n");
    assert_eq!(std::fs::read_to_string(root.join("shop/src/lib.rs")).unwrap(), "pub fn total() {}\n");
}

/// A right-click on a run control puts the caret on its test and offers Run and Debug for it; under a dialog it does nothing.
#[gpui::test]
fn gui_a_right_click_on_a_run_control_offers_run_and_debug(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let mut v = visual(cx, &f);
    v.simulate_resize(size(px(900.0), px(500.0)));
    draw(&mut v);
    let g = f.view.read_with(&v, |r, _| r.panes[0]);
    let right = |v: &mut VisualTestContext| {
        v.simulate_mouse_down(control(g, 7.0), MouseButton::Right, Modifiers::default());
        v.simulate_mouse_up(control(g, 7.0), MouseButton::Right, Modifiers::default());
    };
    v.simulate_keystrokes("f10");
    assert!(f.view.read_with(&v, |r, _| r.modal.is_some()));
    right(&mut v);
    assert!(!f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Context { .. }))), "the dialog keeps the click");
    v.simulate_keystrokes("escape");
    draw(&mut v);

    right(&mut v);
    f.view.read_with(&v, |r, _| {
        let Some(Modal::Context { entries, .. }) = &r.modal else { panic!("no menu") };
        assert_eq!(*entries, [MenuEntry::Command(CommandId::RunTestAtCaret), MenuEntry::Command(CommandId::DebugTestAtCaret)]);
        let state = r.session().state();
        assert_eq!(state.current_source().unwrap().line_of(state.selection().unwrap().head), 7);
        assert!(!running(r), "the menu runs nothing by itself");
    });
    v.simulate_keystrokes("enter");
    assert!(f.view.read_with(&v, |r, _| running(r)));
    settle(cx, &f, tests_ended);
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\n");
}

#[gpui::test]
fn gui_the_last_tests_run_again_from_the_run_widget_and_its_list(cx: &mut TestAppContext) {
    let (f, root) = spec_project(cx);
    let window = crate::testing::window(cx, &f.view);
    let mut v = VisualTestContext::from_window(window.into(), cx);
    v.simulate_resize(size(px(1200.0), px(600.0)));
    let button = |v: &mut VisualTestContext, id: CommandId| {
        draw(v);
        f.view.read_with(v, |r, _| r.nav_buttons().into_iter().find(|b| b.2 == id).map(|b| (point(px((b.0 + b.1) / 2.0), px(crate::frame::toolbar_h() / 2.0)), b.4)))
    };
    let args = || std::fs::read_to_string(root.join("args")).unwrap_or_default();
    f.view.update(&mut v, |r, cx| r.dispatch(Command::RunTests(code_core::session::RunScope::File), cx));
    assert!(button(&mut v, CommandId::StopLaunch).is_some(), "it is stopped there");
    settle(cx, &f, tests_ended);
    assert_eq!(button(&mut v, CommandId::ChooseRunConfiguration).unwrap().1, "RSpec: spec/api_spec.rb");
    // Run in the widget.
    std::fs::remove_file(root.join("args")).unwrap();
    let run = button(&mut v, CommandId::RunSelectedConfiguration).unwrap().0;
    v.simulate_click(run, Modifiers::default());
    settle(cx, &f, tests_ended);
    assert_eq!(args(), "spec/api_spec.rb\n");
    // First in Run…, where Enter runs it.
    std::fs::remove_file(root.join("args")).unwrap();
    v.update(|w, cx| f.view.update(cx, |r, cx| r.run(CommandId::RunConfiguration, w, cx)));
    draw(&mut v);
    assert!(f.view.read_with(&v, |r, _| { let row = &r.session().state().navigation().unwrap().rows[0]; row.label == "RSpec: spec/api_spec.rb" && row.detail == "last test run" }));
    v.simulate_keystrokes("enter");
    settle(cx, &f, tests_ended);
    assert_eq!(args(), "spec/api_spec.rb\n");
}
