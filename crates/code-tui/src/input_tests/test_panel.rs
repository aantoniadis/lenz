//! The Tests tab of the Run and Debug windows through real keys and clicks: a stand-in `bin/rspec` reports, and the list, the
//! details, the row's menu and the tabs do what the core says.
use super::*;
use crate::test_panel::TestPanelGeometry;
use code_core::session::{DebugCommand, DebugTab, Detail, RunScope, TestCommand, TestTab};
use code_core::terminal::{Command as Terminal, Panel};
use ratatui::layout::{Position, Rect};

const SPEC: &str = "RSpec.describe \"Api\" do\n  it \"matches\" do\n    n = 1\n    expect(n).to eq 2\n  end\n\n  it \"passes\" do\n    expect(1).to eq 1\n  end\nend\n";

/// A project whose `bin/rspec` reports a failure with `message` and a pass, and with `waits` then runs until `go` exists; the
/// spec is open.
fn project(dir: &Path, message: &str, waits: bool) -> (App, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let root = dir.canonicalize().unwrap();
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
    let mut a = app(&root);
    a.dispatch(Command::OpenRetained(root.join("spec/api_spec.rb")));
    settle(&mut a, |a| a.session.state().active().is_some_and(|t| a.session.state().has_test_controls(t.id())));
    settle(&mut a, |a| a.session.state().run_selected() == Some("Api"));
    (a, root)
}

/// The project with a run of its spec begun (and, unless it waits, over).
fn tested(dir: &Path, message: &str, waits: bool) -> (App, std::path::PathBuf) {
    let (mut a, root) = project(dir, message, waits);
    a.dispatch(Command::RunTests(RunScope::File));
    assert!(a.session.state().test_results().running(), "{:?}", a.session.state().notices());
    if waits { settle(&mut a, |a| a.session.state().test_results().last_summary().passed == 1) } else { ended(&mut a) }
    (a, root)
}

fn ended(a: &mut App) { settle(a, |a| !a.session.state().test_results().running()) }
fn tab(a: &mut App, tab: TestTab) { a.dispatch(Command::Tests(TestCommand::Tab(tab))) }
fn show(a: &mut App) { a.dispatch(Command::Terminal(Terminal::Show(Panel::Run))) }
fn press(a: &mut App, code: KeyCode) -> String { key(a, code, KeyModifiers::NONE); chosen(a) }
fn has_keys(a: &App) -> bool { a.session.test_view_has_keys() }

/// The view as it lies on a `w` × `h` screen, and that screen.
fn sized(a: &mut App, w: u16, h: u16) -> (&TestPanelGeometry, String) {
    draw_screen(a, w, h);
    let screen = draw_screen(a, w, h);
    (&a.layout.test_panel, screen)
}

/// Their first row: the tabs, the counts and the buttons.
fn tab_row(g: &TestPanelGeometry) -> Rect { Rect { height: 1, ..g.area } }

/// The cells of `r` on a screen `w` wide.
fn within(screen: &str, w: u16, r: Rect) -> String {
    let cells: Vec<char> = screen.chars().collect();
    (r.x..r.right()).map(|x| cells[usize::from(r.y) * usize::from(w) + usize::from(x)]).collect::<String>().trim_end().to_owned()
}

fn row(a: &App, name: &str) -> Rect {
    a.layout.test_panel.rows.iter().find(|(_, i)| a.session.state().test_rows()[*i].name == name).unwrap().0
}
fn detail(a: &App, of: impl Fn(&Detail) -> bool) -> Rect {
    a.layout.test_panel.details.iter().find(|(_, i)| of(&a.session.state().test_details()[*i])).unwrap().0
}
fn press_at(a: &mut App, r: Rect) { click(a, r.x + r.width / 2, r.y) }
fn chosen(a: &App) -> String { a.session.state().test_row().map(|i| a.session.state().test_rows()[i].name.clone()).unwrap_or_default() }

/// The caret's 1-based line in the file in front.
fn at(a: &App) -> usize { let s = a.session.state(); s.current_source().unwrap().line_of(s.selection().unwrap().head) + 1 }

fn wheel(a: &mut App, r: Rect, down: bool) {
    a.handle(Event::Mouse(MouseEvent { kind: if down { MouseEventKind::ScrollDown } else { MouseEventKind::ScrollUp }, column: r.x + 1, row: r.y + 1, modifiers: KeyModifiers::NONE }));
}

#[test]
fn the_run_window_lists_tests_and_shows_a_failure() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = tested(dir.path(), "expected: 2\n     got: 1", false);
    let (g, screen) = sized(&mut a, 120, 50);
    let side = g.side;
    assert!(g.list.width > 0 && side.width > 0 && g.list.right() < side.x, "{g:?}");
    assert_eq!(g.tabs.iter().map(|t| t.1).collect::<Vec<_>>(), [TestTab::Tests, TestTab::Output]);
    assert_eq!(g.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [CommandId::RerunFailedTests, CommandId::ShowFailedTestsOnly]);
    let drawn: Vec<String> = g.rows.iter().map(|(r, _)| within(&screen, 120, *r)).collect();
    assert_eq!(drawn.iter().map(|r| r.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>(),
        ["▾ ✗ spec/api_spec.rb 14 ms", "▾ ✗ Api 14 ms", "✗ matches 12 ms", "✓ passes 2 ms"], "{drawn:#?}");
    let details: Vec<String> = (side.y..side.bottom()).map(|y| within(&screen, 120, Rect::new(side.x, y, side.width - 1, 1)).trim().to_owned()).take_while(|l| !l.contains("api_spec.rb:4")).collect();
    assert_eq!(details, ["Api matches", "failed · 12 ms", "spec/api_spec.rb:2", "", "expected: 2", "got: 1", "", "Show Difference", ""]);
    assert!(within(&screen, 120, tab_row(g)).contains("✗ 1 failed · 1 passed"), "{}", within(&screen, 120, tab_row(g)));
    assert_eq!(chosen(&a), "matches", "the first failure");
    assert!(!has_keys(&a), "a run leaves the keys in the editor");

    // A click selects, and gives the list the keys.
    let passes = row(&a, "passes");
    press_at(&mut a, passes);
    assert_eq!((chosen(&a).as_str(), has_keys(&a)), ("passes", true));
    // On a chevron it closes the group, and opens it again.
    let group = row(&a, "Api");
    click(&mut a, group.x + 3, group.y);
    assert_eq!(sized(&mut a, 120, 50).0.rows.len(), 2);
    click(&mut a, group.x + 3, group.y);
    assert_eq!(sized(&mut a, 120, 50).0.rows.len(), 4);
    // A double click goes to where the test failed, with the keys in the editor.
    let matches = row(&a, "matches");
    press_at(&mut a, matches);
    press_at(&mut a, matches);
    assert_eq!((at(&a), has_keys(&a)), (4, false));
    // So does a click on its place, to the test itself.
    sized(&mut a, 120, 50);
    let place = detail(&a, |d| matches!(d, Detail::Place { .. }));
    press_at(&mut a, place);
    assert_eq!(at(&a), 2);

    // The heading's buttons.
    let only = sized(&mut a, 120, 50).0.buttons[1].0;
    press_at(&mut a, only);
    assert_eq!(sized(&mut a, 120, 50).0.rows.len(), 3);
    press_at(&mut a, only);
    let again = sized(&mut a, 120, 50).0.buttons[0].0;
    press_at(&mut a, again);
    assert!(a.session.state().test_results().running());
    ended(&mut a);
    assert_eq!(std::fs::read_to_string(root.join("args")).unwrap().lines().last().unwrap().split(' ').next_back(), Some("spec/api_spec.rb:2"));
    // And its tabs.
    let output = sized(&mut a, 120, 50).0.tabs[1].0;
    press_at(&mut a, output);
    let (g, screen) = sized(&mut a, 120, 50);
    assert_eq!((g.rows.len(), g.details.len(), g.tabs.len()), (0, 0, 2));
    assert!(screen.contains("reported"), "the program's text");
}

#[test]
fn the_test_list_s_keys_and_menu() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = tested(dir.path(), "expected: 2\n     got: 1", false);
    sized(&mut a, 120, 40);
    show(&mut a);
    assert_eq!(press(&mut a, KeyCode::Home), "spec/api_spec.rb");
    assert_eq!(press(&mut a, KeyCode::Down), "Api");
    assert_eq!(press(&mut a, KeyCode::End), "passes");
    assert_eq!(press(&mut a, KeyCode::Up), "matches");
    assert_eq!(press(&mut a, KeyCode::PageUp), "spec/api_spec.rb");
    assert_eq!(press(&mut a, KeyCode::PageDown), "passes");
    // Left goes to what holds the row, then closes it; Right opens it, then steps into it.
    assert_eq!(press(&mut a, KeyCode::Left), "Api");
    press(&mut a, KeyCode::Left);
    assert_eq!((chosen(&a).as_str(), sized(&mut a, 120, 40).0.rows.len()), ("Api", 2));
    press(&mut a, KeyCode::Right);
    assert_eq!((chosen(&a).as_str(), sized(&mut a, 120, 40).0.rows.len()), ("Api", 4));
    assert_eq!(press(&mut a, KeyCode::Right), "matches");
    // Tab goes to the details: the place, Show Difference and the backtrace are what can be chosen there.
    let picked = |a: &App| { let s = a.session.state(); s.test_detail().map(|i| s.test_details()[i].clone()) };
    press(&mut a, KeyCode::Tab);
    assert!(matches!(picked(&a), Some(Detail::Place { line: 2, .. })), "{:?}", picked(&a));
    press(&mut a, KeyCode::Down);
    assert_eq!(picked(&a), Some(Detail::Difference));
    press(&mut a, KeyCode::End);
    assert!(matches!(picked(&a), Some(Detail::Frame { line: 4, .. })), "{:?}", picked(&a));
    press(&mut a, KeyCode::Enter);
    assert_eq!((at(&a), has_keys(&a)), (4, false));
    show(&mut a);
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    // Enter goes to the test; Escape gives the editor the keys where it is.
    press(&mut a, KeyCode::End);
    press(&mut a, KeyCode::Enter);
    assert_eq!((at(&a), has_keys(&a), a.focus), (7, false, Focus::Text));
    show(&mut a);
    press(&mut a, KeyCode::Esc);
    assert_eq!((at(&a), has_keys(&a), a.focus), (7, false, Focus::Text));
    // The tabs by their numbers.
    show(&mut a);
    key(&mut a, KeyCode::Char('2'), KeyModifiers::ALT);
    assert_eq!(a.session.state().test_tab(), TestTab::Output);
    tab(&mut a, TestTab::Tests);
    // F10 opens the commands, Ctrl+Q quits (no program takes it here), and Ctrl+F looks in the output.
    press(&mut a, KeyCode::F(10));
    assert!(a.modal.is_some());
    press(&mut a, KeyCode::Esc);
    assert!(a.modal.is_none() && has_keys(&a) && !a.quit);
    key(&mut a, KeyCode::Char('q'), KeyModifiers::CONTROL);
    assert!(std::mem::take(&mut a.quit));
    key(&mut a, KeyCode::Char('f'), KeyModifiers::CONTROL);
    assert!(a.session.state().test_tab() == TestTab::Output && a.session.state().terminal().view(Panel::Run).find().is_some());
    press(&mut a, KeyCode::Esc);
    tab(&mut a, TestTab::Tests);

    // A right click selects the row and opens its menu, whose Run runs that test alone.
    sized(&mut a, 120, 40);
    let passes = row(&a, "passes");
    press(&mut a, KeyCode::Home);
    mouse(&mut a, MouseButton::Right, passes.x + 9, passes.y);
    let Some(Modal { kind: Prompt::Context { entries, .. }, .. }) = &a.modal else { panic!("no menu") };
    assert_eq!((entries, chosen(&a).as_str()), (&a.session.state().test_row_menu(), "passes"));
    // The menu has the keys while it is open.
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Up);
    assert_eq!(chosen(&a), "passes");
    press(&mut a, KeyCode::Enter);
    assert!(a.session.state().test_results().running());
    ended(&mut a);
    assert!(std::fs::read_to_string(root.join("args")).unwrap().lines().last().unwrap().ends_with("spec/api_spec.rb:7"));
}

#[test]
fn typing_in_the_list_never_reaches_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = tested(dir.path(), "wrong", true);
    sized(&mut a, 120, 40);
    let source = a.session.state().current_source().unwrap().key();
    show(&mut a);
    assert!(has_keys(&a));
    for c in "typed x".chars() { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    a.handle(Event::Paste("pasted".into()));
    for code in [KeyCode::Backspace, KeyCode::Delete] { key(&mut a, code, KeyModifiers::NONE); }
    let list = sized(&mut a, 120, 40).0.list;
    press_at(&mut a, Rect::new(list.x, list.bottom() - 1, list.width, 1));
    a.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Moved, column: list.x + 2, row: list.y + 1, modifiers: KeyModifiers::NONE }));
    // In Output it does, so what the list kept would show there too.
    tab(&mut a, TestTab::Output);
    let shows = |a: &App, text: &str| a.session.state().terminal().view(Panel::Run).active().unwrap().frame().is_some_and(|f| f.cells.iter().map(|c| c.text.as_str()).collect::<String>().contains(text));
    for c in "hello".chars() { key(&mut a, KeyCode::Char(c), KeyModifiers::NONE); }
    settle(&mut a, |a| shows(a, "hello"));
    assert!(!shows(&a, "typed") && !shows(&a, "pasted"));
    assert_eq!(a.session.state().current_source().unwrap().key(), source, "nor the file");
    std::fs::write(root.join("go"), "").unwrap();
    ended(&mut a);
}

#[test]
fn changing_the_test_tab_keeps_the_program_s_size() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = tested(dir.path(), "wrong", true);
    let cells = |a: &App| a.session.state().terminal().view(Panel::Run).active().unwrap().frame().map(|f| (f.columns, f.rows));
    // Its size is the one it has in Output, below the tabs, whichever tab is in front. A frame drawn after its first text says so.
    settle(&mut a, |a| cells(a).is_some());
    let row = tab_row(sized(&mut a, 120, 40).0);
    let below = usize::from(a.layout.run.area.bottom() - row.bottom());
    settle(&mut a, |a| cells(a) == Some((120 - usize::from(a.layout.run.area.x), below)));
    let before = cells(&a);
    tab(&mut a, TestTab::Output);
    sized(&mut a, 120, 40);
    assert_eq!(Some((usize::from(a.layout.run.cells.width), usize::from(a.layout.run.cells.height))), before);
    assert_eq!(cells(&a), before);
    std::fs::write(root.join("go"), "").unwrap();
    ended(&mut a);
}

/// A width is counted in more than a screen has.
#[test]
fn a_name_as_long_as_can_be_is_cut() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = project(dir.path(), "no", false);
    let report = std::fs::read_to_string(root.join("report")).unwrap();
    std::fs::write(root.join("report"), report.replace("Api passes", &format!("Api {}", "x".repeat(usize::from(u16::MAX) - 5)))).unwrap();
    a.dispatch(Command::RunTests(RunScope::File));
    ended(&mut a);
    show(&mut a);
    let (_, screen) = sized(&mut a, 120, 40);
    assert!(screen.contains("xxx…"), "{screen}");
}

#[test]
fn the_test_view_in_tiny_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _root) = tested(dir.path(), "expected: 2\n     got: 1", false);
    for (w, h) in [(100, 30), (60, 20), (30, 8), (20, 6), (1, 1), (60, 20)] {
        for t in [TestTab::Tests, TestTab::Details, TestTab::Output] {
            tab(&mut a, t);
            let (g, _) = sized(&mut a, w, h);
            let screen = Rect::new(0, 0, w, h);
            for r in g.rows.iter().chain(&g.details).map(|r| r.0).chain(g.tabs.iter().map(|t| t.0)).chain(g.buttons.iter().map(|b| b.0)) { assert_eq!(r.intersection(screen), r, "{w}x{h} {t:?}") }
            if w < 64 { assert!(g.rows.is_empty() || g.details.is_empty(), "one column at a time") }
        }
    }
    // One column: Tab changes the tab, and the keys choose there.
    tab(&mut a, TestTab::Tests);
    show(&mut a);
    let (g, _) = sized(&mut a, 60, 20);
    assert_eq!(g.tabs.iter().map(|t| t.1).collect::<Vec<_>>(), [TestTab::Tests, TestTab::Details, TestTab::Output]);
    press(&mut a, KeyCode::End);
    assert_eq!(press(&mut a, KeyCode::Up), "matches", "End, then Up moves by one");
    press(&mut a, KeyCode::Tab);
    assert_eq!(a.session.state().test_tab(), TestTab::Details);
    let (g, _) = sized(&mut a, 60, 20);
    assert!(g.rows.is_empty() && !g.details.is_empty());
    key(&mut a, KeyCode::BackTab, KeyModifiers::SHIFT);
    assert_eq!(a.session.state().test_tab(), TestTab::Tests);
    // A wide window shows both, whichever was in front.
    press(&mut a, KeyCode::Tab);
    let (g, _) = sized(&mut a, 100, 30);
    assert!(!g.rows.is_empty() && !g.details.is_empty());
    // Where there is no room the counts stay longest.
    let (g, screen) = sized(&mut a, 60, 20);
    assert_eq!(g.buttons.iter().map(|b| b.1).collect::<Vec<_>>(), [], "{}", within(&screen, 60, tab_row(g)));
    assert!(within(&screen, 60, tab_row(g)).contains("1 failed"));
}

#[test]
fn a_long_failure_wraps_and_scrolls() {
    let dir = tempfile::tempdir().unwrap();
    let lines: String = (1..=5000).map(|i| format!("line {i}\n")).collect();
    let (mut a, _root) = tested(dir.path(), &format!("{lines}{}\nthe end", "数".repeat(10_000)), false);
    let (g, _) = sized(&mut a, 120, 40);
    let side = g.side;
    assert!(g.details.len() <= usize::from(side.height), "only what shows is placed: {}", g.details.len());
    let last = |a: &mut App| { sized(a, 120, 40); a.session.state().test_details().len() - 1 == a.layout.test_panel.details.last().unwrap().1 };
    assert!(!last(&mut a));
    // The keys: a place chosen comes into view, and one step up from the end moves at once.
    show(&mut a);
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::End);
    assert!(last(&mut a), "the backtrace is reached");
    let end = a.test_panel.side_first;
    wheel(&mut a, side, false);
    sized(&mut a, 120, 40);
    assert_eq!(a.test_panel.side_first, end - 3);
    press(&mut a, KeyCode::PageUp);
    sized(&mut a, 120, 40);
    assert_eq!(a.test_panel.side_first, end - 3 - usize::from(side.height));
    press(&mut a, KeyCode::Home);
    sized(&mut a, 120, 40);
    assert_eq!(a.test_panel.side_first, 0);
    wheel(&mut a, side, true);
    assert_eq!(a.test_panel.side_first, 3);
    // Another row's details start at their top.
    let passes = row(&a, "passes");
    press_at(&mut a, passes);
    sized(&mut a, 120, 40);
    assert_eq!(a.test_panel.side_first, 0);
}

#[test]
fn the_debug_window_has_the_tests_of_a_debugged_run() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _root) = project(dir.path(), "expected: 2\n     got: 1", false);
    a.dispatch(Command::Launch { name: "Api".into(), debug: true });
    assert!(a.session.state().test_results().running(), "{:?}", a.session.state().notices());
    settle(&mut a, |a| !a.session.state().test_results().running() && a.session.state().debug().is_some_and(|d| d.tab == DebugTab::Tests));
    let (g, screen) = sized(&mut a, 120, 40);
    assert!(g.tabs.is_empty(), "the window's own tabs name it");
    assert_eq!((g.rows.len(), g.side.width > 0), (4, true));
    assert!(within(&screen, 120, tab_row(g)).contains("1 failed"));
    let passes = row(&a, "passes");
    press_at(&mut a, passes);
    assert_eq!((chosen(&a).as_str(), has_keys(&a)), ("passes", true));
    assert_eq!(press(&mut a, KeyCode::Up), "matches");
    let source = a.session.state().current_source().unwrap().key();
    a.handle(Event::Paste("pasted".into()));
    key(&mut a, KeyCode::Char('x'), KeyModifiers::NONE);
    assert_eq!(a.session.state().current_source().unwrap().key(), source);
    mouse(&mut a, MouseButton::Right, passes.x + 9, passes.y);
    assert!(matches!(&a.modal, Some(Modal { kind: Prompt::Context { .. }, .. })) && chosen(&a) == "passes");
    press(&mut a, KeyCode::Esc);
    key(&mut a, KeyCode::Char('1'), KeyModifiers::ALT);
    assert_eq!(a.session.state().debug().unwrap().tab, DebugTab::Variables, "the window's tabs by their numbers");
    assert!(sized(&mut a, 120, 40).0.rows.is_empty());
    a.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::Tests)));
    sized(&mut a, 120, 40);
    press(&mut a, KeyCode::Esc);
    assert!(!has_keys(&a) && a.focus == Focus::Text);
    // One column: the details are a tab of the window.
    let (g, _) = sized(&mut a, 60, 30);
    assert!(!g.rows.is_empty() && g.side.is_empty());
    a.dispatch(Command::Debug(DebugCommand::Tab(DebugTab::TestDetails)));
    let (g, _) = sized(&mut a, 60, 30);
    assert!(g.rows.is_empty() && !g.details.is_empty());
}

/// The line between the list and the details drags, and stays where it was dropped.
#[test]
fn the_line_between_the_tests_and_the_details_drags() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _root) = tested(dir.path(), "wrong", false);
    let g = sized(&mut a, 120, 40).0;
    let (x, y, side) = (g.list.right(), g.list.y + 1, g.side.x);
    assert_eq!(x + 1, side);
    let event = |a: &mut App, kind, column| a.handle(Event::Mouse(MouseEvent { kind, column, row: y, modifiers: KeyModifiers::NONE }));
    event(&mut a, MouseEventKind::Down(MouseButton::Left), x);
    event(&mut a, MouseEventKind::Drag(MouseButton::Left), x - 20);
    event(&mut a, MouseEventKind::Up(MouseButton::Left), x - 20);
    let moved = sized(&mut a, 120, 40).0.list.right();
    assert!(moved.abs_diff(x - 20) <= 1, "{x} {moved}");
    assert!(a.session.state().layout().results_list_permille.is_some());
}

/// A selection dragged from the text over the list ends there: its release is the editor's.
#[test]
fn a_drag_from_the_text_ends_over_the_test_list() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, _root) = tested(dir.path(), "wrong", false);
    let list = sized(&mut a, 120, 18).0.list;
    let text = a.layout.panes[0].text;
    let event = |a: &mut App, kind, column, row| a.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
    event(&mut a, MouseEventKind::Down(MouseButton::Left), text.x, text.y);
    sized(&mut a, 120, 18);
    event(&mut a, MouseEventKind::Drag(MouseButton::Left), list.x + 40, list.y + 1);
    event(&mut a, MouseEventKind::Up(MouseButton::Left), list.x + 40, list.y + 1);
    let selection = a.session.state().selection().unwrap();
    assert!(selection.head > selection.anchor, "{selection:?}");
    assert!(!list.contains(Position::new(text.x, text.y)) && !has_keys(&a));
}

/// The clock wakes the app while the run's time is on the screen, and only then.
#[test]
fn the_run_s_time_moves_only_while_it_shows() {
    let dir = tempfile::tempdir().unwrap();
    let (mut a, root) = tested(dir.path(), "wrong", true);
    sized(&mut a, 120, 40);
    let due = a.next_deadline().expect("a run's time shows");
    assert!(due > Instant::now() && due <= Instant::now() + Duration::from_millis(500));
    assert!(!a.tick(Instant::now()));
    assert!(a.tick(due), "its time is drawn again");
    a.dispatch(Command::Terminal(Terminal::Hide(Panel::Run)));
    sized(&mut a, 120, 40);
    assert_eq!(a.next_deadline(), None);
    show(&mut a);
    sized(&mut a, 120, 40);
    assert!(a.next_deadline().is_some());
    std::fs::write(root.join("go"), "").unwrap();
    ended(&mut a);
    sized(&mut a, 120, 40);
    assert_eq!(a.next_deadline(), None);
}

/// A frame of the terminal with 10,000 results in 200 files, all of them open, as Down goes through the list.
/// Run with `LENZ_PERF_JSON=1 cargo test --release -p code-tui --lib test_panel_perf -- --ignored --nocapture`.
#[test]
#[ignore = "release-mode performance probe; LENZ_PERF_JSON=1 prints its samples"]
fn test_panel_perf() {
    let d = tempfile::tempdir().unwrap();
    let (mut a, root) = project(d.path(), "expected: 2", true);
    many_results(&root);
    a.dispatch(Command::RunTests(RunScope::Directory));
    settle(&mut a, |a| a.session.state().test_results().last_summary().total() == 10_000);
    show(&mut a);
    sized(&mut a, 160, 48);
    for file in 0..200 {
        let name = format!("spec/part{file:03}_spec.rb");
        let rows = a.session.state().test_rows();
        let at = rows.iter().position(|r| r.name == name).unwrap();
        if rows[at].open == Some(false) { a.dispatch(Command::Tests(TestCommand::Fold(at, true))) }
    }
    settle(&mut a, |a| a.session.state().test_rows().iter().filter(|r| r.name.starts_with("does thing")).count() == 10_000);
    a.dispatch(Command::Tests(TestCommand::Select(0)));
    let mut frames: Vec<f64> = (0..400).map(|_| {
        let started = std::time::Instant::now();
        key(&mut a, KeyCode::Down, KeyModifiers::NONE);
        draw_screen(&mut a, 160, 48);
        started.elapsed().as_secs_f64() * 1000.0
    }).collect();
    assert_eq!(a.session.state().test_row(), Some(400));
    frames.sort_by(f64::total_cmp);
    if std::env::var_os("LENZ_PERF_JSON").is_some() { println!("{}", serde_json::json!({ "schema": 1, "probe": "tui_test_panel", "tests": 10_000, "down_frame_median_ms": frames[200], "down_frame_p95_ms": frames[380] })) }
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
