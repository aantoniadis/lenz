//! Ruby test run controls in the gutter: drawn on their tests' lines, run by a click through the real mouse path.
use super::*;
use code_core::session::State;
use code_core::test_results::{Mark, Outcome};
use ratatui::buffer::Buffer;

/// A spec with a failing and a passing example (lines 2, 3 and 7 start tests, 0-based).
const SPEC: &str = "require \"json\"\n\nRSpec.describe \"Api\" do\n  it \"matches\" do\n    expect(1).to eq 2\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A stand-in `bin/rspec` that records its arguments and writes what Lenz's reporter would.
fn fake_rspec(root: &Path) {
    let file = root.join("spec/api_spec.rb");
    let report = [
        r#"{"event":"start","framework":"rspec"}"#.to_owned(),
        format!(r#"{{"event":"example","file":"{}","line":4,"name":"Api matches","status":"failed","message":"expected: 2\n     got: 1","backtrace":[{{"file":"spec/api_spec.rb","line":5,"label":"block (2 levels)"}}]}}"#, file.display()),
        format!(r#"{{"event":"example","file":"{}","line":8,"name":"Api passes","status":"passed"}}"#, file.display()),
        r#"{"event":"finish","examples":2,"failures":1}"#.to_owned(),
    ];
    code_core::test_run::fake_rspec(root, &report, false, "2 examples, 1 failure");
}

fn controls(state: &State) -> Vec<(usize, char)> {
    let Some(tab) = state.active() else { return Vec::new() };
    state.test_controls(tab.id(), 0..1000).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

/// A project with the spec open and its controls known.
fn spec_project(dir: &Path, spec: &str) -> (App, std::path::PathBuf) {
    std::fs::write(dir.join("Gemfile"), "\n").unwrap();
    std::fs::create_dir_all(dir.join("spec")).unwrap();
    let path = dir.join("spec/api_spec.rb");
    std::fs::write(&path, spec).unwrap();
    fake_rspec(dir);
    let mut a = app(dir);
    a.dispatch(Command::OpenRetained(path.clone()));
    settle(&mut a, |a| !controls(a.session.state()).is_empty());
    (a, path)
}

fn buffer(a: &mut App, width: u16, height: u16) -> Buffer {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| a.draw(f)).unwrap();
    terminal.backend().buffer().clone()
}

/// Each drawn control sits on its own line's first row, in the column right of the numbers, with the glyph the core
/// gives that line; every other row has a blank there. Returns the (line, glyph) pairs drawn.
fn drawn(a: &App, buf: &Buffer, pane: usize) -> Vec<(usize, String)> {
    let g = &a.layout.panes[pane];
    let Some(x) = g.run_x else {
        assert!(g.runs.is_empty());
        return Vec::new();
    };
    let arrows = if g.mark_x.is_some() { 2 } else { 0 };
    assert_eq!(x + 2 + arrows, g.text.x, "the control is right of the numbers, left of the hierarchy markers and the fold mark");
    let tab = a.session.state().shown(g.pane).unwrap().id();
    for &(y, line, index) in &g.rows {
        let symbol = buf[(x, y)].symbol().to_owned();
        match g.runs.iter().find(|(ry, _)| *ry == y) {
            Some(&(_, run)) => {
                assert_eq!((run, index), (line, 0), "a control is on its own line's first row");
                let control = a.session.state().test_controls(tab, line..line + 1).remove(0);
                assert_eq!(symbol, control.mark.glyph().to_string());
                let palette = a.session.state().palette();
                assert_eq!(buf[(x, y)].fg, crate::render::color(control.color(palette, palette.gutter_bg)));
            }
            None => assert_eq!(symbol, " ", "row {y} (line {line}) has no control"),
        }
    }
    g.runs.iter().map(|&(y, line)| (line, buf[(x, y)].symbol().to_owned())).collect()
}

fn click_line(a: &mut App, line: usize) {
    let g = &a.layout.panes[0];
    let y = g.runs.iter().find(|(_, l)| *l == line).unwrap().0;
    click(a, g.run_x.unwrap(), y);
}

#[test]
fn run_controls_draw_on_their_lines_and_a_click_runs_that_test() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut a, path) = spec_project(root, SPEC);
    let buf = buffer(&mut a, 100, 30);
    assert_eq!(drawn(&a, &buf, 0), [(2, "▶".into()), (3, "▶".into()), (7, "▶".into())]);
    let g = &a.layout.panes[0];
    let digits = 2;
    assert_eq!(g.text.x - g.gutter_x, digits + 3 + 2 + 1 + 1, "one cell more than a Ruby file without tests (which has the breakpoints' cell)");
    // The fold mark keeps its cell (and its click) beside the text.
    let y = g.runs[0].0;
    assert_eq!(buf[(g.text.x - 1, y)].symbol(), "▾");

    // With the caret on a control's line (and nothing more specific to say), the status bar names what it runs.
    a.dispatch(Command::Select(Selection { anchor: SPEC.find("  it \"matches\"").unwrap(), head: SPEC.find("  it \"matches\"").unwrap() }));
    assert_eq!(a.session.caret_test_tooltip().as_deref(), Some("Run “Api matches” · right-click to debug"));
    assert!(draw_screen(&mut a, 100, 30).contains("Run “Api matches” · right-click to debug"));

    // A click under an open dialog runs nothing.
    key(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    assert!(a.modal.is_some());
    buffer(&mut a, 100, 30);
    click_line(&mut a, 2);
    assert!(!a.session.state().test_results().running());
    assert!(!root.join("args").exists());
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());

    // A click on the control of the group holding every test runs the file, and the marks follow the run.
    buffer(&mut a, 100, 30);
    click_line(&mut a, 2);
    assert!(a.session.state().test_results().running());
    let buf = buffer(&mut a, 100, 30);
    assert!(drawn(&a, &buf, 0).iter().all(|(_, glyph)| glyph == "●"));
    // A second click while it runs is refused by the core, not queued.
    click_line(&mut a, 7);
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb\n");
    let buf = buffer(&mut a, 100, 30);
    assert_eq!(drawn(&a, &buf, 0), [(2, "✗".into()), (3, "✗".into()), (7, "✓".into())]);
    let tab = a.session.state().active().unwrap().id();
    let marks: Vec<Mark> = a.session.state().test_controls(tab, 0..100).iter().map(|c| c.mark).collect();
    assert_eq!(marks, [Mark::Ended(Outcome::Failed), Mark::Ended(Outcome::Failed), Mark::Ended(Outcome::Passed)]);
    let palette = **a.session.state().palette();
    let (x, y) = (a.layout.panes[0].run_x.unwrap(), a.layout.panes[0].runs[2].0);
    assert_eq!(buf[(x, y)].fg, crate::render::color(lenz_content::branches::FileStatus::Added.color(&palette)));

    // Test Results lists the outcomes and the failure's frames; Enter on a frame opens its line.
    a.run(CommandId::ShowTestResults);
    let screen = draw_screen(&mut a, 100, 50);
    assert!(screen.contains("✗ matches") && screen.contains("✓ passes") && screen.contains("expected: 2"), "{screen}");
    assert!(screen.contains("block (2 levels)"), "{screen}");
    key(&mut a, KeyCode::Tab, KeyModifiers::NONE);
    key(&mut a, KeyCode::End, KeyModifiers::NONE);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    let line = |a: &App| a.session.state().selection().and_then(|s| Some(a.session.state().current_source()?.line_of(s.head)));
    settle(&mut a, |a| line(a) == Some(4));
    for (w, h) in [(30, 8), (20, 6), (100, 30)] { draw(&mut a, w, h); }
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);

    // Clicking a single example's control runs only that example.
    std::fs::remove_file(root.join("args")).unwrap();
    click_line(&mut a, 7);
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), SPEC, "running never writes the file");

    // The file changing on disk after the results dims them (the glyph stays).
    std::fs::write(&path, format!("{SPEC}\n")).unwrap();
    settle(&mut a, |a| {
        let tab = a.session.state().active().unwrap().id();
        a.session.state().test_controls(tab, 0..100).iter().all(|c| c.stale)
    });
    let buf = buffer(&mut a, 100, 30);
    assert_eq!(drawn(&a, &buf, 0), [(2, "✗".into()), (3, "✗".into()), (7, "✓".into())]);
    let (x, y) = (a.layout.panes[0].run_x.unwrap(), a.layout.panes[0].runs[0].0);
    assert_eq!(buf[(x, y)].fg, crate::render::color(lenz_content::theme::mix(palette.error, palette.gutter_bg, 0.5)));
}

#[test]
fn files_without_tests_keep_their_gutter_and_narrow_panes_drop_the_glyph() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut a, _) = spec_project(root, SPEC);
    // The same text outside a test path: no controls, and the gutter of any other file.
    std::fs::create_dir_all(root.join("lib")).unwrap();
    let plain = root.join("lib/api.rb");
    std::fs::write(&plain, SPEC).unwrap();
    a.dispatch(Command::OpenRetained(plain.clone()));
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| t.source() == plain && a.session.state().highlights().is_some()));
    let buf = buffer(&mut a, 100, 30);
    let g = &a.layout.panes[0];
    assert!(g.run_x.is_none() && g.runs.is_empty());
    // No run cell; the breakpoints' cell every Ruby file has.
    assert_eq!(g.text.x - g.gutter_x, 2 + 3 + 2 + 1);
    assert!(g.debug_x.is_some());
    // (The top bar's run widget has its own ▶: only the text pane's rows are this file's.)
    let pane: String = (g.text.y..g.text.bottom()).flat_map(|y| (g.gutter_x..g.text.right()).map(move |x| (x, y))).map(|p| buf[p].symbol().to_owned()).collect();
    assert!(!pane.contains('▶'));

    // Back on the spec: every size, down to a single cell, draws without panicking, and a glyph is drawn only where
    // the text keeps at least 8 columns beside it.
    a.dispatch(Command::OpenRetained(root.join("spec/api_spec.rb")));
    settle(&mut a, |a| !controls(a.session.state()).is_empty());
    for (w, h) in [(20, 6), (12, 4), (1, 1), (8, 3), (40, 8), (30, 5), (100, 30)] {
        let buf = buffer(&mut a, w, h);
        for pane in 0..a.layout.panes.len() {
            let g = &a.layout.panes[pane];
            if g.run_x.is_some() { assert!(g.text.width >= 8, "{w}x{h}: {:?}", g.text); }
            drawn(&a, &buf, pane);
        }
    }
    for w in 1..=40 {
        let buf = buffer(&mut a, w, 6);
        for pane in 0..a.layout.panes.len() { drawn(&a, &buf, pane); }
    }
}

#[test]
fn scrolling_and_split_panes_keep_each_glyph_on_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut spec = String::from("RSpec.describe \"Many\" do\n");
    for i in 0..60 {
        spec.push_str(&format!("  it \"case {i}\" do\n    expect({i}).to eq {i}\n  end\n\n"));
    }
    spec.push_str("end\n");
    let (mut a, _) = spec_project(root, &spec);
    let buf = buffer(&mut a, 100, 20);
    let first = drawn(&a, &buf, 0);
    assert_eq!(first.first().map(|(l, _)| *l), Some(0));
    assert!(first.iter().skip(1).all(|(l, _)| (l - 1) % 4 == 0), "{first:?}");
    for _ in 0..5 {
        key(&mut a, KeyCode::PageDown, KeyModifiers::NONE);
        let buf = buffer(&mut a, 100, 20);
        let shown = drawn(&a, &buf, 0);
        assert!(!shown.is_empty());
        assert!(shown.iter().all(|(l, glyph)| (*l == 0 || (l - 1) % 4 == 0) && glyph == "▶"), "{shown:?}");
    }
    assert!(a.layout.panes[0].rows.first().is_some_and(|(_, line, _)| *line > 20), "it scrolled");

    // Both panes of a split draw their own controls.
    a.run(CommandId::SplitRight);
    let buf = buffer(&mut a, 120, 20);
    assert_eq!(a.layout.panes.len(), 2);
    for pane in 0..2 {
        assert!(!drawn(&a, &buf, pane).is_empty(), "pane {pane}");
    }
}

/// The rows to pick, menu by menu, from the application menu to command `id`.
fn menu_path(a: &App, id: CommandId) -> Vec<usize> {
    use code_core::chrome::MenuTarget;
    let group = id.group();
    let (mut parent, mut steps) = (None, Vec::new());
    for group in group.parent().into_iter().chain([group]) {
        steps.push(a.session.menu(parent).iter().position(|r| r.target == MenuTarget::Group(group)).unwrap());
        parent = Some(group);
    }
    steps.push(a.session.menu(parent).iter().position(|r| r.target == MenuTarget::Run(id)).unwrap());
    steps
}

#[test]
fn the_run_menu_and_intellij_chords_reach_the_shared_run_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut a, _) = spec_project(root, SPEC);
    // Run is a top-level menu of the application menu, holding every run command.
    assert!(a.session.menu(None).iter().any(|r| r.target == code_core::chrome::MenuTarget::Group(code_core::actions::CommandGroup::Run)));
    buffer(&mut a, 100, 30);
    let button = a.layout.app_menu;
    click(&mut a, button.x + 1, button.y);
    for row in menu_path(&a, CommandId::RunTestsInFile) {
        key(&mut a, KeyCode::Home, KeyModifiers::NONE);
        for _ in 0..row { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
        key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    }
    assert!(a.modal.is_none());
    assert!(a.session.state().test_results().running());
    assert_eq!(a.session.disabled(CommandId::RunTestsInFile), Some("A test run is in progress"));
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb\n");

    // IntelliJ's chords, as a terminal reporting modified function keys delivers them.
    let chord = |code, modifiers| crate::app::key_press(KeyEvent::new(code, modifiers)).and_then(|p| a.session.key_command(&p));
    assert_eq!(chord(KeyCode::F(10), KeyModifiers::CONTROL | KeyModifiers::SHIFT), Some(CommandId::RunTestAtCaret));
    assert_eq!(chord(KeyCode::F(10), KeyModifiers::SHIFT), Some(CommandId::RerunTests));
    assert_eq!(chord(KeyCode::F(2), KeyModifiers::CONTROL), Some(CommandId::StopTestRun));
    std::fs::remove_file(root.join("args")).unwrap();
    let at = SPEC.find("  it \"passes\"").unwrap();
    a.dispatch(Command::Select(Selection { anchor: at, head: at }));
    key(&mut a, KeyCode::F(10), KeyModifiers::CONTROL | KeyModifiers::SHIFT);
    assert!(a.modal.is_none(), "the chord runs, not the command menu");
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\n");
    key(&mut a, KeyCode::F(10), KeyModifiers::SHIFT);
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\nspec/api_spec.rb:8\n", "Rerun repeats the last run");
    // Plain F10 still opens the command menu.
    key(&mut a, KeyCode::F(10), KeyModifiers::NONE);
    assert!(a.modal.is_some());
}

/// Create Test asks for the path, filled with the core's proposal: an existing file is refused in the prompt with
/// nothing written, Escape cancels, and an edited path is created with the proposed text and opened for typing.
#[test]
fn create_test_prompt_proposes_an_editable_path() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = spec_project(dir.path(), SPEC);
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    std::fs::write(dir.path().join("lib/widget.rb"), "class Widget\nend\n").unwrap();
    a.dispatch(Command::OpenRetained(dir.path().join("lib/widget.rb")));
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| t.title() == "widget.rb"));
    let (proposed, text) = a.session.create_test_proposal().unwrap();
    a.run(CommandId::CreateTest);
    assert_eq!(a.modal.as_ref().map(|m| (&m.kind, m.input.as_str())), Some((&Prompt::CreateTest, proposed.as_str())));
    for (w, h) in [(0, 0), (1, 1), (18, 6), (90, 30)] { draw(&mut a, w, h); }
    key(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    a.handle(Event::Paste("spec/api_spec.rb".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(a.modal.as_ref().and_then(|m| m.error.as_deref()), Some("spec/api_spec.rb already exists"));
    assert_eq!(std::fs::read_to_string(dir.path().join("spec/api_spec.rb")).unwrap(), SPEC);
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    assert!(!dir.path().join(&proposed).exists(), "Escape creates nothing");
    a.run(CommandId::CreateTest);
    key(&mut a, KeyCode::Char('u'), KeyModifiers::CONTROL);
    a.handle(Event::Paste("spec/models/widget_spec.rb".into()));
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.modal.is_none());
    assert_eq!(std::fs::read_to_string(dir.path().join("spec/models/widget_spec.rb")).unwrap(), text);
    assert!(!dir.path().join(&proposed).exists());
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| t.title() == "widget_spec.rb"));
    assert_eq!(a.focus, Focus::Text, "the keys go to the new test");
}

/// Right-clicking inside a test offers Run Test at Caret first (the click moved the caret into it), and the
/// explorer's row menu runs a highlighted file's tests: both through real mouse and keys.
#[test]
fn right_click_menus_run_the_clicked_test_and_an_explorer_file() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = spec_project(dir.path(), SPEC);
    std::fs::create_dir_all(dir.path().join("lib")).unwrap();
    std::fs::write(dir.path().join("lib/api.rb"), "class Api\nend\n").unwrap();
    draw(&mut a, 100, 30);
    let text = a.layout.panes[0].text;
    // Line 5 (0-based 4) is inside "matches", whose control is on line 4.
    mouse(&mut a, MouseButton::Right, text.x + 6, text.y + 4);
    let labels: Vec<String> = a.choices().into_iter().map(|c| c.label).collect();
    assert_eq!(labels[..3], ["Run Test at Caret", "Debug Test at Caret", "Run Tests in File"]);
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| !a.session.state().test_results().running() && std::fs::read_to_string(dir.path().join("args")).is_ok_and(|s| s.ends_with('\n')));
    assert_eq!(std::fs::read_to_string(dir.path().join("args")).unwrap(), "spec/api_spec.rb:4\n");

    // The explorer: with lib expanded, right-click api.rb and choose Run Tests: its spec runs whole.
    if a.layout.tree.width == 0 { a.run(CommandId::ToggleExplorer); }
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| !p.refreshing() && p.rows().iter().any(|r| &*r.name == "lib")));
    a.dispatch(Command::ToggleDir("lib".into()));
    settle(&mut a, |a| a.session.state().tree_rows().any(|r| &*r.path == "lib/api.rb"));
    draw(&mut a, 100, 30);
    let at = a.session.state().tree_rows().position(|r| &*r.path == "lib/api.rb").unwrap() - a.tree_top;
    let area = a.layout.tree;
    mouse(&mut a, MouseButton::Right, area.x + 1, area.y + at as u16);
    let choices = a.choices();
    let index = choices.iter().position(|c| c.label == "Run Tests").expect("the explorer menu runs tests");
    assert_eq!(choices[index].disabled, None);
    for _ in 0..index { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| !a.session.state().test_results().running() && std::fs::read_to_string(dir.path().join("args")).is_ok_and(|s| s.ends_with('\n') && s.lines().count() == 2));
    assert_eq!(std::fs::read_to_string(dir.path().join("args")).unwrap(), "spec/api_spec.rb:4\nspec/api_spec.rb\n");

    // A folder's Run Tests runs every test in it and in the folders inside it, under the folder's name.
    std::fs::create_dir_all(dir.path().join("spec/models")).unwrap();
    std::fs::write(dir.path().join("spec/models/user_spec.rb"), SPEC).unwrap();
    std::fs::remove_file(dir.path().join("args")).unwrap();
    // (a refresh can see the new folder before its file, so wait for the file itself)
    settle(&mut a, |a| a.session.state().project().is_some_and(|p| !p.refreshing() && p.inventoried("spec/models/user_spec.rb")));
    draw(&mut a, 100, 30);
    let at = a.session.state().tree_rows().position(|r| &*r.path == "spec").unwrap() - a.tree_top;
    let area = a.layout.tree;
    mouse(&mut a, MouseButton::Right, area.x + 1, area.y + at as u16);
    let choices = a.choices();
    let index = choices.iter().position(|c| c.label == "Run Tests").expect("a folder's menu runs its tests");
    assert_eq!(choices[index].disabled, None);
    for _ in 0..index { key(&mut a, KeyCode::Down, KeyModifiers::NONE); }
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.session.state().test_results().running());
    settle(&mut a, |a| !a.session.state().test_results().running());
    let mut ran: Vec<String> = std::fs::read_to_string(dir.path().join("args")).unwrap().lines().map(str::to_owned).collect();
    ran.sort();
    assert_eq!(ran, ["spec/api_spec.rb", "spec/models/user_spec.rb"]);
    assert_eq!(a.session.state().terminal().active().map(|t| t.label().to_owned()).as_deref(), Some("RSpec: spec (2 files)"));

    // The tab menu offers the open file's folder; F10's Run menu does too.
    assert!(a.session.tab_menu().contains(&code_core::session::MenuEntry::Command(CommandId::RunTestsInDirectory)));
    assert!(!menu_path(&a, CommandId::RunTestsInDirectory).is_empty());
}

/// Where tests stand beside what they test, Create Test asks for no path: it writes into the open file, and the keys go on there.
#[test]
fn create_test_writes_a_rust_module_into_the_open_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("Cargo.toml"), "[package]\nname = \"shop\"\n").unwrap();
    let file = dir.path().join("src/lib.rs");
    std::fs::write(&file, "pub fn total() {}\n").unwrap();
    let mut a = app(dir.path());
    a.enable_draft_input_for_test();
    a.dispatch(Command::OpenRetained(file.clone()));
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| t.title() == "lib.rs") && a.session.state().highlights().is_some());
    draw(&mut a, 90, 30);
    a.run(CommandId::CreateTest);
    assert!(a.modal.is_none(), "no path to ask for");
    assert!(a.session.state().notices().iter().any(|m| m.starts_with("Added mod tests to src/lib.rs")), "{:?}", a.session.state().notices());
    key(&mut a, KeyCode::Char('x'), KeyModifiers::NONE);
    let text = |a: &App| { let doc = a.session.state().current_source().unwrap(); doc.copy_range(0..doc.len_bytes()).unwrap() };
    assert_eq!(text(&a), "pub fn total() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn x() {\n    }\n}\n");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "pub fn total() {}\n");
}

/// A right-click on a run control puts the caret on its test and offers Run and Debug for it; under a dialog it does nothing.
#[test]
fn a_right_click_on_a_run_control_offers_run_and_debug() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (mut a, _) = spec_project(root, SPEC);
    buffer(&mut a, 100, 30);
    let g = &a.layout.panes[0];
    let (x, y) = (g.run_x.unwrap(), g.runs.iter().find(|(_, l)| *l == 7).unwrap().0);
    let right = |a: &mut App| a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Right), column: x, row: y, modifiers: KeyModifiers::NONE }));
    key(&mut a, KeyCode::F(1), KeyModifiers::NONE);
    right(&mut a);
    assert!(!matches!(a.modal, Some(Modal { kind: Prompt::Context { .. }, .. })), "the dialog keeps the click");
    key(&mut a, KeyCode::Esc, KeyModifiers::NONE);
    buffer(&mut a, 100, 30);

    right(&mut a);
    let Some(Modal { kind: Prompt::Context { entries, .. }, .. }) = &a.modal else { panic!("no menu") };
    assert_eq!(*entries, [MenuEntry::Command(CommandId::RunTestAtCaret), MenuEntry::Command(CommandId::DebugTestAtCaret)]);
    let state = a.session.state();
    assert_eq!(state.current_source().unwrap().line_of(state.selection().unwrap().head), 7);
    assert!(!state.test_results().running(), "the menu runs nothing by itself");
    let screen = draw_screen(&mut a, 100, 30);
    assert!(screen.contains("Debug Test at Caret"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    assert!(a.session.state().test_results().running());
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap(), "spec/api_spec.rb:8\n");
}

#[test]
fn the_last_tests_run_again_from_the_run_widget_and_its_list() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _) = spec_project(dir.path(), SPEC);
    let args = || std::fs::read_to_string(dir.path().join("args")).unwrap_or_default();
    let cell = |a: &App, id: CommandId| a.layout.controls.iter().find(|(i, _)| *i == id).map(|(_, r)| *r);
    a.run(CommandId::RunTestsInFile);
    draw_screen(&mut a, 140, 30);
    assert!(cell(&a, CommandId::StopLaunch).is_some(), "it is stopped there");
    settle(&mut a, |a| !a.session.state().test_results().running());
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.lines().next().unwrap().contains(" RSpec: spec/api_spec.rb ▾ "), "{screen}");
    // Run in the widget.
    std::fs::remove_file(dir.path().join("args")).unwrap();
    let run = cell(&a, CommandId::RunSelectedConfiguration).unwrap();
    click(&mut a, run.x + 1, run.y);
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(args(), "spec/api_spec.rb\n");
    // First in Run…, where Enter runs it.
    std::fs::remove_file(dir.path().join("args")).unwrap();
    a.run(CommandId::RunConfiguration);
    let screen = draw_screen(&mut a, 140, 30);
    assert!(screen.contains("RSpec: spec/api_spec.rb") && screen.contains("last test run"), "{screen}");
    key(&mut a, KeyCode::Enter, KeyModifiers::NONE);
    settle(&mut a, |a| !a.session.state().test_results().running());
    assert_eq!(args(), "spec/api_spec.rb\n");
}
