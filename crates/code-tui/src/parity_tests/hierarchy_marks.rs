//! Hierarchy markers through both adapters' real pointer input: the same arrows drawn, the same targets opened and
//! listed, and the View menu toggle removing the column.
use super::*;
use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
use std::path::PathBuf;

const FILES: [(&str, &str); 4] = [
    ("animal.rb", "class Animal\n  def speak\n  end\nend\n"),
    ("dog.rb", "class Dog < Animal\n  include Loud\n\n  def speak\n    super\n  end\n\n  def fetch\n  end\nend\n"),
    ("puppy.rb", "class Puppy < Dog\n  def speak\n  end\nend\n"),
    ("loud.rb", "module Loud\nend\n"),
];

fn marks(s: &Session) -> Vec<(u32, bool, bool)> {
    let Some(tab) = s.state().active() else { return Vec::new() };
    s.state().hierarchy_marks(tab.id(), 0..100).iter().map(|m| (m.line, m.up, m.down)).collect()
}

fn active(s: &Session) -> String {
    s.state().current_source().map(|d| d.source().file_name().unwrap().to_string_lossy().into_owned()).unwrap_or_default()
}

#[gpui::test]
fn hierarchy_markers_draw_open_and_list_alike_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let make = |side: &str| -> (Config, PathBuf) {
        let root = dir.path().join(side).join("project");
        std::fs::create_dir_all(&root).unwrap();
        for (name, text) in FILES { std::fs::write(root.join(name), text).unwrap(); }
        (config(&dir.path().join(side).join("private")), root)
    };
    let ((gc, groot), (tc, troot)) = (make("gui"), make("tui"));
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("dog.rb")), cx));
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| gui.clone())).unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(700.0)));
    let focus = gui.read_with(&visual, |v, _| v.focus_handle());
    visual.update(|w, cx| focus.focus(w, cx));
    let mut tui = App::new(tc, Some(troot.clone()));
    tui.dispatch(Command::OpenRetained(troot.join("dog.rb")));
    tui.focus = crate::app::Focus::Text;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 32)).unwrap();
    let settle = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>, done: &dyn Fn(&Session) -> bool| {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            gui.update(visual, |v, cx| v.poll(cx));
            while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
            visual.update(|w, cx| { let _ = w.draw(cx); });
            terminal.draw(|f| tui.draw(f)).unwrap();
            if gui.read_with(visual, |v, _| done(v.session())) && done(&tui.session) { break; }
            assert!(Instant::now() < until, "GUI {:?} {:?}; TUI {:?} {:?}", gui.read_with(visual, |v, _| marks(v.session())), gui.read_with(visual, |v, _| v.session().state().notices().to_vec()), marks(&tui.session), tui.session.state().notices());
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    let indexed = |s: &Session| s.state().index_coverage().complete() && s.state().index_coverage().indexed >= 4;
    settle(&mut visual, &mut tui, &mut terminal, &|s| indexed(s) && active(s) == "dog.rb" && marks(s).len() == 2);
    assert_eq!(marks(&tui.session), [(0, true, true), (3, true, true)]);
    assert_eq!(gui.read_with(&visual, |v, _| marks(v.session())), marks(&tui.session));
    // Drawn: the desktop paints both lines' arrows; the terminal puts ↑ and ↓ in the two cells right of the numbers.
    let painted = gui.read_with(&visual, |v, _| v.hierarchy_marks_painted().iter().map(|(_, m)| (m.line, m.up, m.down)).collect::<Vec<_>>());
    assert_eq!(painted, marks(&tui.session));
    let g = &tui.layout.panes[0];
    let x = g.mark_x.expect("the terminal reserves the markers' cells");
    assert_eq!(x + 3, g.text.x, "↑, ↓, then the fold mark");
    let cell = |terminal: &ratatui::Terminal<ratatui::backend::TestBackend>, x: u16, y: u16| terminal.backend().buffer()[(x, y)].symbol().to_owned();
    let drawn: Vec<(usize, String, String)> = g.marks.iter().map(|&(y, m)| (m.line as usize, cell(&terminal, x, y), cell(&terminal, x + 1, y))).collect();
    assert_eq!(drawn, [(0, "↑".into(), "↓".into()), (3, "↑".into(), "↓".into())]);
    let fetch = g.rows.iter().find(|r| r.1 == 7).unwrap().0;
    assert_eq!((cell(&terminal, x, fetch), cell(&terminal, x + 1, fetch)), (" ".into(), " ".into()), "`fetch` has none");
    // What a marker says: the desktop's tooltip over ↑; the terminal's status line with the caret on its line.
    let (px_, py) = gui.read_with(&visual, |v, _| v.hierarchy_mark_point(0, 3, true)).unwrap();
    visual.simulate_mouse_move(gpui::point(gpui::px(px_), gpui::px(py)), None, gpui::Modifiers::default());
    visual.update(|w, cx| { let _ = w.draw(cx); });
    assert_eq!(gui.read_with(&visual, |v, _| v.run_tooltip()).as_deref(), Some("Overrides `speak` in Animal"));
    // The status line's own notices come first (as for a test's run control): the missing Ruby LSP's is turned off here.
    tui.dispatch(Command::SetServerEnabled(false));
    let speak = tui.session.state().current_source().unwrap().line_range(3).unwrap().start + 4;
    tui.dispatch(Command::Select(code_core::session::Selection { anchor: speak, head: speak }));
    terminal.draw(|f| tui.draw(f)).unwrap();
    let status: String = { let b = terminal.backend().buffer(); let y = b.area.bottom() - 1; (0..b.area.width).map(|x| b[(x, y)].symbol().to_owned()).collect() };
    assert!(status.contains("Overrides `speak` in Animal · Is overridden in Puppy"), "{status}");

    // ↑ on `Dog#speak`, clicked: `Animal#speak` opens in both, its name selected.
    let click_tui = |tui: &mut App, line: usize, up: bool| {
        let g = &tui.layout.panes[0];
        let y = g.marks.iter().find(|(_, m)| m.line as usize == line).unwrap().0;
        let column = g.mark_x.unwrap() + u16::from(!up);
        tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column, row: y, modifiers: KeyModifiers::NONE }));
        tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Up(MouseButton::Left), column, row: y, modifiers: KeyModifiers::NONE }));
    };
    let click_gui = |visual: &mut VisualTestContext, line: usize, up: bool| {
        let (x, y) = gui.read_with(visual, |v, _| v.hierarchy_mark_point(0, line, up)).unwrap();
        visual.simulate_click(gpui::point(gpui::px(x), gpui::px(y)), gpui::Modifiers::default());
    };
    click_gui(&mut visual, 3, true);
    click_tui(&mut tui, 3, true);
    let selected = |s: &Session| s.state().selection().map(|sel| sel.range());
    settle(&mut visual, &mut tui, &mut terminal, &|s| s.state().asking().is_none() && active(s) == "animal.rb" && marks(s).len() == 2);
    let at = "class Animal\n  def ".len();
    assert_eq!(selected(&tui.session), Some(at..at + "speak".len()));
    assert_eq!(gui.read_with(&visual, |v, _| selected(v.session())), selected(&tui.session));

    // ↓ on `Animal#speak`, clicked: both overrides listed alike.
    click_gui(&mut visual, 1, false);
    click_tui(&mut tui, 1, false);
    let listed = |s: &Session| s.state().results().filter(|r| r.results_kind() == code_core::search::ResultsKind::Overrides)
        .map(|r| r.hits().iter().map(|h| (h.path.rsplit('/').next().unwrap().to_owned(), h.line)).collect::<Vec<_>>());
    settle(&mut visual, &mut tui, &mut terminal, &|s| s.state().asking().is_none() && listed(s).is_some());
    assert_eq!(listed(&tui.session), Some(vec![("dog.rb".to_owned(), 3), ("puppy.rb".to_owned(), 1)]));
    assert_eq!(gui.read_with(&visual, |v, _| listed(v.session())), listed(&tui.session));

    // View → Hierarchy Markers through each adapter's application menu, with the same keys: the column goes.
    visual.simulate_click(gpui::point(gpui::px(12.0), gpui::px(10.0)), gpui::Modifiers::default());
    let button = tui.layout.app_menu;
    tui.handle(Event::Mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: button.x + 1, row: button.y, modifiers: KeyModifiers::NONE }));
    for row in menu_path(&tui.session, CommandId::HierarchyMarkers) {
        visual.simulate_keystrokes(&format!("home {}enter", "down ".repeat(row)));
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Home, KeyModifiers::NONE)));
        for _ in 0..row { tui.handle(Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE))); }
        tui.handle(Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)));
    }
    settle(&mut visual, &mut tui, &mut terminal, &|s| !s.state().hierarchy_markers());
    assert!(tui.layout.panes[0].mark_x.is_none() && tui.layout.panes[0].marks.is_empty());
    assert!(gui.read_with(&visual, |v, _| v.panes[0].hier == 0.0 && v.hierarchy_marks_painted().is_empty()));
    for root in [&groot, &troot] {
        for (name, text) in FILES { assert_eq!(std::fs::read_to_string(root.join(name)).unwrap(), text, "navigation writes nothing"); }
    }
}

/// A test file whose class includes a project module: the run controls and the hierarchy markers side by side, each
/// in its own place, each answering its own pointer.
#[gpui::test]
fn run_controls_and_hierarchy_markers_share_the_gutter_in_both_adapters(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("Gemfile", "\n"), ("test/helpers.rb", "module Helpers\nend\n"),
        ("test/dog_test.rb", "class DogTest < Minitest::Test\n  include Helpers\n\n  def test_bark\n    assert true\n  end\nend\n"),
    ];
    let make = |side: &str| -> (Config, PathBuf) {
        let root = dir.path().join(side).join("project");
        std::fs::create_dir_all(root.join("test")).unwrap();
        for (name, text) in files { std::fs::write(root.join(name), text).unwrap(); }
        (config(&dir.path().join(side).join("private")), root)
    };
    let ((gc, groot), (tc, troot)) = (make("gui"), make("tui"));
    let mut session = Session::new(gc);
    session.dispatch(Command::OpenRoot(groot.clone()));
    let gui = cx.new(|cx| ReaderView::new(session, Some(groot.join("test/dog_test.rb")), cx));
    let window = cx.update(|cx| cx.open_window(Default::default(), |_, _| gui.clone())).unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(gpui::size(gpui::px(1100.0), gpui::px(700.0)));
    let mut tui = App::new(tc, Some(troot.clone()));
    tui.dispatch(Command::OpenRetained(troot.join("test/dog_test.rb")));
    tui.focus = crate::app::Focus::Text;
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(110, 32)).unwrap();
    let both = |s: &Session| s.state().active().is_some_and(|t| s.state().has_test_controls(t.id()) && s.state().has_hierarchy_marks(t.id()));
    let until = Instant::now() + Duration::from_secs(20);
    let step = |visual: &mut VisualTestContext, tui: &mut App, terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>| {
        gui.update(visual, |v, cx| v.poll(cx));
        while let Ok(completion) = tui.session.completions().try_recv() { tui.apply(completion); }
        visual.update(|w, cx| { let _ = w.draw(cx); });
        terminal.draw(|f| tui.draw(f)).unwrap();
    };
    while !(gui.read_with(&visual, |v, _| both(v.session())) && both(&tui.session)) {
        step(&mut visual, &mut tui, &mut terminal);
        assert!(Instant::now() < until, "GUI {:?}; TUI {:?}", gui.read_with(&visual, |v, _| marks(v.session())), marks(&tui.session));
        std::thread::sleep(Duration::from_millis(2));
    }
    step(&mut visual, &mut tui, &mut terminal);
    assert_eq!(marks(&tui.session), [(0, true, false)]);
    // Terminal: ▶, then ↑ ↓, then the fold mark, on the class line.
    let g = &tui.layout.panes[0];
    let (run, mark) = (g.run_x.unwrap(), g.mark_x.unwrap());
    assert_eq!((run + 1, mark + 3), (mark, g.text.x));
    let y = g.marks[0].0;
    let buf = terminal.backend().buffer();
    assert_eq!((buf[(run, y)].symbol(), buf[(mark, y)].symbol(), buf[(mark + 1, y)].symbol()), ("▶", "↑", " "));
    // Desktop: both columns; the pointer over ▶ gets the test's tooltip, over ↑ the marker's.
    let (g, (mx, my)) = gui.read_with(&visual, |v, _| (v.panes[0], v.hierarchy_mark_point(0, 0, true).unwrap()));
    assert!(g.run > 0.0 && g.hier > 0.0);
    assert!(gui.read_with(&visual, |v, _| !v.run_controls().is_empty() && !v.hierarchy_marks_painted().is_empty()));
    let run_point = gpui::point(g.text.origin.x - gpui::px(g.ann + g.run / 2.0), gpui::px(my));
    visual.simulate_mouse_move(run_point, None, gpui::Modifiers::default());
    visual.update(|w, cx| { let _ = w.draw(cx); });
    let tip = gui.read_with(&visual, |v, _| v.run_tooltip()).unwrap_or_default();
    assert!(!tip.is_empty() && !tip.starts_with("Extends"), "{tip}");
    visual.simulate_mouse_move(gpui::point(gpui::px(mx), gpui::px(my)), None, gpui::Modifiers::default());
    visual.update(|w, cx| { let _ = w.draw(cx); });
    assert_eq!(gui.read_with(&visual, |v, _| v.run_tooltip()).as_deref(), Some("Extends Helpers"));
    // ↑ clicked in both: the module opens.
    visual.simulate_click(gpui::point(gpui::px(mx), gpui::px(my)), gpui::Modifiers::default());
    for kind in [MouseEventKind::Down(MouseButton::Left), MouseEventKind::Up(MouseButton::Left)] {
        tui.handle(Event::Mouse(MouseEvent { kind, column: mark, row: y, modifiers: KeyModifiers::NONE }));
    }
    let until = Instant::now() + Duration::from_secs(20);
    while !(gui.read_with(&visual, |v, _| active(v.session())) == "helpers.rb" && active(&tui.session) == "helpers.rb") {
        step(&mut visual, &mut tui, &mut terminal);
        assert!(Instant::now() < until, "GUI {}; TUI {}", gui.read_with(&visual, |v, _| active(v.session())), active(&tui.session));
        std::thread::sleep(Duration::from_millis(2));
    }
}
