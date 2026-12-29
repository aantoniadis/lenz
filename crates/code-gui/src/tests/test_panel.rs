//! The Tests tab of the Run and Debug windows through real clicks and keys: a stand-in `bin/rspec` reports, and the list, the
//! details, the row's menu and the tabs do what the core says.
use super::*;
use crate::test_panel::TestPanelLayout;
use code_core::session::{DebugTab, Detail, RunScope, TestCommand, TestTab};
use code_core::terminal::{Command as Terminal, Panel};

const SPEC: &str = "RSpec.describe \"Api\" do\n  it \"matches\" do\n    n = 1\n    expect(n).to eq 2\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A project whose `bin/rspec` reports a failure with `message` and a pass, and with `waits` then runs until `go` exists; the spec
/// is open, and a run of it has begun.
fn tested(cx: &mut TestAppContext, message: &str, waits: bool) -> (Fixture, PathBuf) {
    let (f, root) = project(cx, message, waits);
    run(cx, &f, Command::RunTests(RunScope::File));
    if waits { settle(cx, &f, |r| r.session().state().test_results().last_summary().passed == 1) } else { settle(cx, &f, |r| !r.session().state().test_results().running()) }
    (f, root)
}

fn project(cx: &mut TestAppContext, message: &str, waits: bool) -> (Fixture, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture(cx, None);
    let root = f.dir.path().join("proj");
    std::fs::create_dir_all(root.join("spec")).unwrap();
    let root = std::fs::canonicalize(&root).unwrap();
    let write = |file: &str, text: &str| {
        std::fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        std::fs::write(root.join(file), text).unwrap();
        std::fs::set_permissions(root.join(file), std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    write("spec/api_spec.rb", SPEC);
    let file = root.join("spec/api_spec.rb").display().to_string();
    let failed = serde_json::json!({"event": "example", "file": file, "line": 2, "name": "Api matches", "status": "failed", "message": message, "duration": 0.012,
        "kind": "text", "expected": "2", "actual": "1", "backtrace": [{"file": file, "line": 4, "label": "block"}]});
    let passed = serde_json::json!({"event": "example", "file": file, "line": 7, "name": "Api passes", "status": "passed", "duration": 0.002});
    write("report", &format!("{failed}\n{passed}\n"));
    let wait = if waits { "while [ ! -e go ]; do sleep 0.02; done\n" } else { "" };
    write("bin/rspec", &format!("#!/bin/sh\necho \"$*\" >> args\ncat report >> \"$LENZ_TEST_REPORT\"\necho reported\n{wait}exit 1\n"));
    write("tools/rdbg", "#!/bin/sh\nwhile [ \"$1\" != -- ]; do shift; done\nshift\nexec \"$@\"\n");
    let path = format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default());
    write(".lenz/run.toml", &format!("[[configuration]]\nname = \"Api\"\nkind = \"rspec\"\npath = \"spec/api_spec.rb\"\nenv = {{ PATH = \"{path}\" }}\n"));
    f.view.update(cx, |v, cx| v.open_root(root.clone(), cx));
    settle(cx, &f, scanned);
    f.view.update(cx, |v, cx| v.open(root.join("spec/api_spec.rb"), cx));
    settle(cx, &f, |v| active_is("spec/api_spec.rb")(v) && v.session().state().active().is_some_and(|t| v.session().state().has_test_controls(t.id())));
    settle(cx, &f, |v| v.session().state().run_selected() == Some("Api"));
    (f, root)
}

fn run(cx: &mut TestAppContext, f: &Fixture, command: Command) {
    f.view.update(cx, |v, cx| v.dispatch(command, cx));
    assert!(f.view.read_with(cx, |v, _| v.session().state().test_results().running()), "{:?}", f.view.read_with(cx, |v, _| v.session().status_message()));
}

/// The window `w` × `h`, drawn, with the view as it lies there.
fn sized(v: &mut VisualTestContext, f: &Fixture, w: f32, h: f32) -> Option<TestPanelLayout> {
    v.simulate_resize(size(px(w), px(h)));
    drawn(v, f)
}
fn drawn(v: &mut VisualTestContext, f: &Fixture) -> Option<TestPanelLayout> {
    draw(v);
    draw(v);
    f.view.read_with(v, |r, _| r.test_panel_layout())
}

fn middle(b: Bounds<Pixels>) -> gpui::Point<Pixels> { b.center() }

/// The place of the row called `name`, and of the first line of the detail that `of` finds.
fn row(v: &mut VisualTestContext, f: &Fixture, name: &str) -> gpui::Point<Pixels> {
    let l = drawn(v, f).unwrap();
    f.view.read_with(v, |r, _| middle(l.rows.iter().find(|(_, i)| r.session().state().test_rows()[*i].name == name).unwrap().0))
}
fn detail(v: &mut VisualTestContext, f: &Fixture, of: impl Fn(&Detail) -> bool) -> gpui::Point<Pixels> {
    let l = drawn(v, f).unwrap();
    f.view.read_with(v, |r, _| middle(l.details.iter().find(|(_, i)| of(&r.session().state().test_details()[*i])).unwrap().0))
}

fn chosen(v: &VisualTestContext, f: &Fixture) -> String {
    f.view.read_with(v, |r, _| r.session().state().test_row().map(|i| r.session().state().test_rows()[i].name.clone()).unwrap_or_default())
}

/// The file in front and the caret's 1-based line in it.
fn at(v: &VisualTestContext, f: &Fixture) -> u32 {
    f.view.read_with(v, |r, _| { let s = r.session().state(); s.current_source().unwrap().line_of(s.selection().unwrap().head) as u32 + 1 })
}

fn double_click(v: &mut VisualTestContext, at: gpui::Point<Pixels>) {
    for count in 1..=2 {
        v.simulate_event(MouseDownEvent { position: at, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: count, first_mouse: false });
        v.simulate_event(gpui::MouseUpEvent { position: at, button: MouseButton::Left, modifiers: Modifiers::default(), click_count: count });
    }
}

fn has_keys(v: &VisualTestContext, f: &Fixture) -> bool { f.view.read_with(v, |r, _| r.session().test_view_has_keys()) }

#[gpui::test]
fn gui_the_run_window_lists_tests_and_shows_a_failure(cx: &mut TestAppContext) {
    let (f, root) = tested(cx, "expected: 2\n     got: 1", false);
    let mut v = visual(cx, &f);
    let l = sized(&mut v, &f, 1000.0, 1100.0).unwrap();
    // Every row and every detail has its place, inside the window's two columns.
    let (rows, details) = f.view.read_with(&v, |r, _| (r.session().state().test_rows().len(), r.session().state().test_details()));
    assert_eq!((rows, l.rows.iter().map(|r| r.1).collect::<Vec<_>>()), (4, vec![0, 1, 2, 3]));
    let side = l.side.unwrap();
    assert!(l.rows.iter().all(|(b, _)| b.right() <= side.left() && b.bottom() <= l.list.bottom()), "{l:?}");
    assert!(l.details.iter().all(|(b, _)| b.left() >= side.left()));
    for (i, _) in details.iter().enumerate() { assert!(l.details.iter().any(|(_, d)| *d == i), "{i}: {details:?}") }
    assert_eq!(l.tabs.iter().map(|t| t.1).collect::<Vec<_>>(), [TestTab::Tests, TestTab::Output]);
    assert_eq!(l.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [CommandId::RerunFailedTests, CommandId::ShowFailedTestsOnly]);
    assert_eq!(chosen(&v, &f), "matches", "the first failure");
    assert!(!has_keys(&v, &f), "a run leaves the keys in the editor");

    // A click selects, and gives the list the keys.
    let at_passes = row(&mut v, &f, "passes");
    v.simulate_click(at_passes, Modifiers::default());
    assert_eq!((chosen(&v, &f).as_str(), has_keys(&v, &f)), ("passes", true));
    // On a chevron it closes the group, and opens it again.
    let group = drawn(&mut v, &f).unwrap().rows[1].0;
    let (from, width) = debug_panel::chevron_span(1);
    let chevron = point(group.left() + px(from + width / 2.0), group.center().y);
    v.simulate_click(chevron, Modifiers::default());
    assert_eq!(drawn(&mut v, &f).unwrap().rows.len(), 2);
    v.simulate_click(chevron, Modifiers::default());
    assert_eq!(drawn(&mut v, &f).unwrap().rows.len(), 4);
    // A double click goes to where the test failed, with the keys in the editor.
    let at_matches = row(&mut v, &f, "matches");
    double_click(&mut v, at_matches);
    assert_eq!((at(&v, &f), has_keys(&v, &f)), (4, false));
    // So does a click on its place, to the test itself.
    let place = detail(&mut v, &f, |d| matches!(d, Detail::Place { .. }));
    v.simulate_click(place, Modifiers::default());
    assert_eq!(at(&v, &f), 2);

    // The heading's buttons.
    let only = drawn(&mut v, &f).unwrap().buttons[1].0;
    v.simulate_click(middle(only), Modifiers::default());
    assert_eq!(drawn(&mut v, &f).unwrap().rows.len(), 3);
    v.simulate_click(middle(only), Modifiers::default());
    let again = drawn(&mut v, &f).unwrap().buttons[0].0;
    v.simulate_click(middle(again), Modifiers::default());
    settle(&mut v, &f, |r| !r.session().state().test_results().running());
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap().lines().last().unwrap().split(' ').next_back(), Some("spec/api_spec.rb:2"));
    // And its tabs.
    let output = drawn(&mut v, &f).unwrap().tabs[1].0;
    v.simulate_click(middle(output), Modifiers::default());
    let l = drawn(&mut v, &f).unwrap();
    assert_eq!((l.rows.len(), l.details.len(), l.tabs.len()), (0, 0, 2));
}

#[gpui::test]
fn gui_the_test_list_s_keys_and_menu(cx: &mut TestAppContext) {
    let (f, root) = tested(cx, "expected: 2\n     got: 1", false);
    let mut v = visual(cx, &f);
    sized(&mut v, &f, 1000.0, 700.0);
    let show = |v: &mut VisualTestContext| f.view.update(v, |r, cx| r.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx));
    show(&mut v);
    let press = |v: &mut VisualTestContext, keys: &str| { v.simulate_keystrokes(keys); draw(v); chosen(v, &f) };
    assert_eq!(press(&mut v, "home"), "spec/api_spec.rb");
    assert_eq!(press(&mut v, "down"), "Api");
    assert_eq!(press(&mut v, "end"), "passes");
    assert_eq!(press(&mut v, "up"), "matches");
    assert_eq!(press(&mut v, "pageup"), "spec/api_spec.rb");
    assert_eq!(press(&mut v, "pagedown"), "passes");
    // Left goes to what holds the row, then closes it; Right opens it, then steps into it.
    assert_eq!(press(&mut v, "left"), "Api");
    assert_eq!((press(&mut v, "left").as_str(), drawn(&mut v, &f).unwrap().rows.len()), ("Api", 2));
    assert_eq!((press(&mut v, "right").as_str(), drawn(&mut v, &f).unwrap().rows.len()), ("Api", 4));
    assert_eq!(press(&mut v, "right"), "matches");
    // Tab goes to the details: the place, Show Difference and the backtrace are what can be chosen there.
    let picked = |v: &VisualTestContext| f.view.read_with(v, |r, _| { let s = r.session().state(); s.test_detail().map(|i| s.test_details()[i].clone()) });
    press(&mut v, "tab");
    assert!(matches!(picked(&v), Some(Detail::Place { line: 2, .. })), "{:?}", picked(&v));
    press(&mut v, "down");
    assert_eq!(picked(&v), Some(Detail::Difference));
    press(&mut v, "end");
    assert!(matches!(picked(&v), Some(Detail::Frame { line: 4, .. })), "{:?}", picked(&v));
    press(&mut v, "enter");
    assert_eq!((at(&v, &f), has_keys(&v, &f)), (4, false));
    show(&mut v);
    press(&mut v, "shift-tab");
    // Enter goes to the test; Escape gives the editor the keys where it is.
    press(&mut v, "end enter");
    assert_eq!((at(&v, &f), has_keys(&v, &f)), (7, false));
    show(&mut v);
    press(&mut v, "escape");
    assert_eq!((at(&v, &f), has_keys(&v, &f)), (7, false));
    // The tabs by their numbers.
    show(&mut v);
    let tab = |v: &VisualTestContext| f.view.read_with(v, |r, _| r.session().state().test_tab());
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Tab(TestTab::Tests)), cx));
    press(&mut v, "alt-2");
    assert_eq!(tab(&v), TestTab::Output);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Tab(TestTab::Tests)), cx));

    // A right click selects the row and opens its menu, whose Run runs that test alone.
    let passes = row(&mut v, &f, "passes");
    v.simulate_event(MouseDownEvent { position: passes, button: MouseButton::Right, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    let menu = f.view.read_with(&v, |r, _| match &r.modal { Some(Modal::Context { entries, .. }) => Some((entries.clone(), r.session().state().test_row_menu())), _ => None });
    let (entries, expected) = menu.expect("a menu");
    assert_eq!((entries, chosen(&v, &f).as_str()), (expected, "passes"));
    // The menu has the keys while it is open.
    v.simulate_keystrokes("down up enter");
    settle(&mut v, &f, |r| !r.session().state().test_results().running());
    assert!(std::fs::read_to_string(root.join("args")).unwrap().lines().last().unwrap().ends_with("spec/api_spec.rb:7"));
}

#[gpui::test]
fn gui_typing_in_the_list_never_reaches_the_program(cx: &mut TestAppContext) {
    let (f, root) = tested(cx, "wrong", true);
    let mut v = visual(cx, &f);
    sized(&mut v, &f, 1000.0, 700.0);
    let source = f.view.read_with(&v, |r, _| r.session().state().current_source().unwrap().key());
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx));
    draw(&mut v);
    assert!(has_keys(&v, &f));
    v.write_to_clipboard(gpui::ClipboardItem::new_string("pasted".into()));
    v.simulate_input("typed");
    v.simulate_keystrokes("x space ctrl-v ctrl-shift-v backspace delete");
    let list = drawn(&mut v, &f).unwrap().list;
    v.simulate_click(list.center(), Modifiers::default());
    let shows = |v: &VisualTestContext, text: &str| f.view.read_with(v, |r, _| {
        let screen = r.session().state().terminal().view(Panel::Run).active().unwrap().frame().unwrap().cells.iter().map(|c| c.text.as_str()).collect::<String>();
        screen.contains(text)
    });
    // In Output it does, so what the list kept would show there too.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Tab(TestTab::Output)), cx));
    draw(&mut v);
    v.simulate_input("hello");
    settle(&mut v, &f, |r| r.session().state().terminal().view(Panel::Run).active().unwrap().frame().unwrap().cells.iter().map(|c| c.text.as_str()).collect::<String>().contains("hello"));
    assert!(!shows(&v, "typed") && !shows(&v, "pasted"));
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().current_source().unwrap().key()), source, "nor the file");
    std::fs::write(root.join("go"), "").unwrap();
    settle(&mut v, &f, |r| !r.session().state().test_results().running());
}

#[gpui::test]
fn gui_changing_the_test_tab_keeps_the_program_s_size(cx: &mut TestAppContext) {
    let (f, root) = tested(cx, "wrong", true);
    let mut v = visual(cx, &f);
    let cells = |r: &ReaderView| r.session().state().terminal().view(Panel::Run).active().unwrap().frame().map(|f| (f.columns, f.rows)).unwrap();
    sized(&mut v, &f, 1000.0, 700.0);
    // The first frame in this size may be a moment away.
    settle(&mut v, &f, |r| r.terminal_layout(Panel::Run).is_some_and(|l| cells(r).1 == ((f32::from(l.grid.size.height) / line_h()).floor() as usize)));
    let before = f.view.read_with(&v, |r, _| cells(r));
    let grid = f.view.read_with(&v, |r, _| r.terminal_layout(Panel::Run).unwrap().grid);
    assert!(grid.top() >= drawn(&mut v, &f).unwrap().tab_row.bottom(), "below the tabs");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Tab(TestTab::Output)), cx));
    draw(&mut v);
    draw(&mut v);
    assert_eq!(f.view.read_with(&v, |r, _| (cells(r), r.terminal_layout(Panel::Run).unwrap().grid)), (before, grid));
    std::fs::write(root.join("go"), "").unwrap();
    settle(&mut v, &f, |r| !r.session().state().test_results().running());
}

#[gpui::test]
fn gui_the_test_view_in_narrow_and_tiny_windows(cx: &mut TestAppContext) {
    let (f, _root) = tested(cx, "expected: 2\n     got: 1", false);
    let mut v = visual(cx, &f);
    for (w, h) in [(900.0, 500.0), (400.0, 500.0), (260.0, 160.0), (120.0, 120.0), (1.0, 1.0), (400.0, 500.0)] {
        for tab in [TestTab::Tests, TestTab::Details, TestTab::Output] {
            f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Tab(tab)), cx));
            let Some(l) = sized(&mut v, &f, w, h) else { continue };
            assert_eq!(l.tabs.len(), if w >= 520.0 { 2 } else { 3 }, "{w}x{h}");
            for (b, _) in l.rows.iter().chain(&l.details) { assert!(b.right() <= px(w) && b.bottom() <= px(h), "{w}x{h} {tab:?}: {b:?}") }
            if w < 520.0 { assert!(l.side.is_none() || l.rows.is_empty(), "one column at a time") }
        }
    }
    // One column: Tab changes the tab, and the keys choose there.
    f.view.update(&mut v, |r, cx| { r.dispatch(Command::Tests(TestCommand::Tab(TestTab::Tests)), cx); r.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx) });
    draw(&mut v);
    v.simulate_keystrokes("end up");
    assert_eq!(chosen(&v, &f), "matches", "End, then Up moves by one");
    v.simulate_keystrokes("tab");
    let l = drawn(&mut v, &f).unwrap();
    assert_eq!((f.view.read_with(&v, |r, _| r.session().state().test_tab()), l.rows.len()), (TestTab::Details, 0));
    assert!(!l.details.is_empty());
    v.simulate_keystrokes("shift-tab");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().test_tab()), TestTab::Tests);
    // A wide window shows both, whichever was in front.
    v.simulate_keystrokes("tab");
    let l = sized(&mut v, &f, 900.0, 500.0).unwrap();
    assert!(!l.rows.is_empty() && !l.details.is_empty());
}

#[gpui::test]
fn gui_a_long_failure_wraps_and_scrolls(cx: &mut TestAppContext) {
    let lines: String = (1..=5000).map(|i| format!("line {i}\n")).collect();
    let (f, _root) = tested(cx, &format!("{lines}{}\nthe end", "数".repeat(10_000)), false);
    let mut v = visual(cx, &f);
    let l = sized(&mut v, &f, 1000.0, 700.0).unwrap();
    let side = l.side.unwrap();
    assert!(l.details.len() < 60, "only what shows is placed: {}", l.details.len());
    let wheel = |v: &mut VisualTestContext, at: gpui::Point<Pixels>, lines: f32| v.simulate_event(ScrollEvent { position: at, delta: ScrollDelta::Lines(point(0.0, lines)), ..Default::default() });
    let last = |v: &mut VisualTestContext| { let l = drawn(v, &f).unwrap(); f.view.read_with(v, |r, _| r.session().state().test_details().len() - 1 == l.details.last().unwrap().1) };
    assert!(!last(&mut v));
    wheel(&mut v, side.center(), -100_000.0);
    assert!(last(&mut v), "the backtrace is reached");
    // One step up from the end moves at once.
    let top = |v: &mut VisualTestContext| { drawn(v, &f); f.view.read_with(v, |r, _| r.test_panel.side_first) };
    let end = top(&mut v);
    wheel(&mut v, side.center(), 1.0);
    assert!(top(&mut v) < end);
    // A place chosen by the keys comes into view.
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx));
    v.simulate_keystrokes("tab home");
    assert_eq!(top(&mut v), 0);
    v.simulate_keystrokes("end");
    assert!(last(&mut v));
    // Another row's details start at their top.
    let passes = row(&mut v, &f, "passes");
    v.simulate_click(passes, Modifiers::default());
    assert_eq!(top(&mut v), 0);
}

#[gpui::test]
fn gui_the_debug_window_has_the_tests_of_a_debugged_run(cx: &mut TestAppContext) {
    let (f, _root) = project(cx, "expected: 2\n     got: 1", false);
    run(cx, &f, Command::Launch { name: "Api".into(), debug: true });
    settle(cx, &f, |r| !r.session().state().test_results().running() && r.session().state().debug().is_some_and(|d| d.tab == DebugTab::Tests));
    let mut v = visual(cx, &f);
    let l = sized(&mut v, &f, 1000.0, 700.0).unwrap();
    assert!(l.tabs.is_empty(), "the window's own tabs name it");
    assert_eq!((l.rows.len(), l.side.is_some()), (4, true));
    let passes = row(&mut v, &f, "passes");
    v.simulate_click(passes, Modifiers::default());
    assert_eq!((chosen(&v, &f).as_str(), has_keys(&v, &f)), ("passes", true));
    v.simulate_keystrokes("up");
    assert_eq!(chosen(&v, &f), "matches");
    v.simulate_event(MouseDownEvent { position: passes, button: MouseButton::Right, modifiers: Modifiers::default(), click_count: 1, first_mouse: false });
    assert!(f.view.read_with(&v, |r, _| matches!(r.modal, Some(Modal::Context { .. }))));
    v.simulate_keystrokes("escape alt-1");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().debug().unwrap().tab), DebugTab::Variables, "the window's tabs by their numbers");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Debug(code_core::session::DebugCommand::Tab(DebugTab::Tests)), cx));
    draw(&mut v);
    v.simulate_keystrokes("escape");
    assert!(!has_keys(&v, &f));
    // One column: the details are a tab of the window.
    let l = sized(&mut v, &f, 400.0, 600.0).unwrap();
    assert!(!l.rows.is_empty() && l.side.is_none());
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Debug(code_core::session::DebugCommand::Tab(DebugTab::TestDetails)), cx));
    let l = drawn(&mut v, &f).unwrap();
    assert!(l.rows.is_empty() && !l.details.is_empty());
}

/// A frame of the window with 10,000 results in 200 files, all of them open, as Down goes through the list.
/// Run with `LENZ_PERF_JSON=1 cargo test --release -p code-gui --features test-support --lib test_panel_perf -- --ignored --nocapture`.
#[gpui::test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn test_panel_perf(cx: &mut TestAppContext) {
    let (f, root) = project(cx, "expected: 2", true);
    many_results(&root);
    run(cx, &f, Command::RunTests(RunScope::Directory));
    settle(cx, &f, |r| r.session().state().test_results().last_summary().total() == 10_000);
    let mut v = visual(cx, &f);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Terminal(Terminal::Show(Panel::Run)), cx));
    sized(&mut v, &f, 1440.0, 900.0);
    f.view.update(&mut v, |r, cx| for file in 0..200 {
        let name = format!("spec/part{file:03}_spec.rb");
        let s = r.session().state();
        let at = s.test_rows().iter().position(|r| r.name == name).unwrap();
        if s.test_rows()[at].open == Some(false) { r.dispatch(Command::Tests(TestCommand::Fold(at, true)), cx) }
    });
    settle(&mut v, &f, |r| r.session().state().test_rows().iter().filter(|r| r.name.starts_with("does thing")).count() == 10_000);
    f.view.update(&mut v, |r, cx| r.dispatch(Command::Tests(TestCommand::Select(0)), cx));
    draw(&mut v);
    let mut frames: Vec<f64> = (0..400).map(|_| {
        let started = std::time::Instant::now();
        v.simulate_keystrokes("down");
        draw(&mut v);
        started.elapsed().as_secs_f64() * 1000.0
    }).collect();
    assert_eq!(f.view.read_with(&v, |r, _| r.session().state().test_row()), Some(400));
    frames.sort_by(f64::total_cmp);
    if std::env::var_os("LENZ_PERF_JSON").is_some() { println!("{}", serde_json::json!({ "schema": 1, "probe": "gui_test_panel", "tests": 10_000, "down_frame_median_ms": frames[200], "down_frame_p95_ms": frames[380] })) }
    std::fs::write(root.join("go"), "").unwrap();
}

/// Has the stand-in runner report 200 files of 50 tests, each hundredth of which fails.
fn many_results(root: &Path) {
    let mut report = String::new();
    for file in 0..200 {
        let path = root.join(format!("spec/part{file:03}_spec.rb"));
        let tests: String = (0..50).map(|t| format!("  it 'does thing {t}' do\n  end\n")).collect();
        std::fs::write(&path, format!("RSpec.describe 'Part {file}' do\n{tests}end\n")).unwrap();
        for t in 0..50 {
            let failed = (file * 50 + t) % 100 == 0;
            let event = serde_json::json!({"event": "example", "file": path, "line": t * 2 + 2, "name": format!("Part {file} does thing {t}"), "status": if failed { "failed" } else { "passed" }, "duration": 0.002, "message": failed.then_some("expected: 2")});
            report.push_str(&format!("{event}\n"));
        }
    }
    std::fs::write(root.join("report"), report).unwrap();
}
