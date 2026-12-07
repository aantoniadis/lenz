//! One session replayed through both adapters' real input mapping, each on its own consoles folder and SQLite
//! database: after every step the core state both present and the console's bytes must match.
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

use code_core::session::{Command as Code, Session};
use crossterm::event::{KeyCode, KeyModifiers};
use gpui::{TestAppContext, VisualTestContext, WindowHandle, px, size};
use sql_core::{Area, Dialog, Sql, State};
use sql_gui::SqlWindow;

use crate::{App, tests::{NUMBERS, config, folder, settle_until}};

const ENDLESS: &str = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";

/// What both adapters must agree on: each result's statement, state, rows fetched, sort and first shown row; the
/// shown result; the notice and status; where keys go; the dialog; the active file (in the consoles folder) and the
/// console's bytes.
type Seen = (Vec<(String, State, usize, Option<(usize, bool)>, Option<usize>)>, Option<usize>, Option<String>, String, Area, Option<Dialog>, Option<PathBuf>, String);

fn seen(sql: &Sql, session: &Session, console: &Path) -> Seen {
    let results = sql.results(session);
    let statements = results.map_or(Vec::new(), |r| r.statements.iter().map(|s| (s.sql.clone(), s.state.clone(), s.rows.len(), s.view.sort, s.order.first().copied())).collect());
    let active = session.state().active().map(|t| t.source().strip_prefix(sql.consoles()).unwrap_or(t.source()).to_owned());
    (statements, results.map(|r| r.shown), sql.notice().map(str::to_owned), sql.status(session), sql.area(), sql.dialog().cloned(), active,
        std::fs::read_to_string(console).unwrap())
}

/// A folder with the connection "Numbers" and its console holding `text`, written before the app starts.
fn workspace(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = folder(Some(NUMBERS));
    let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
    std::fs::create_dir_all(console.parent().unwrap()).unwrap();
    std::fs::write(&console, text).unwrap();
    (dir, console)
}

struct Gui {
    window: WindowHandle<SqlWindow>,
    v: VisualTestContext,
    console: PathBuf,
}

impl Gui {
    fn seen(&mut self) -> Seen {
        let console = self.console.clone();
        self.window.read_with(&self.v, |w, cx| seen(w.sql(), w.session(cx), &console)).unwrap()
    }

    fn poll(&mut self) {
        self.v.run_until_parked();
        self.window.update(&mut self.v, |w, _, cx| w.poll(cx)).unwrap();
    }

    fn until(&mut self, done: impl Fn(&SqlWindow, &gpui::App) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            self.poll();
            if self.window.read_with(&self.v, |w, cx| done(w, cx)).unwrap() { break; }
            assert!(Instant::now() < until, "GUI not settled: {:?}", self.seen());
            std::thread::sleep(Duration::from_millis(2));
        }
        self.v.update(|w, cx| { let _ = w.draw(cx); });
    }

    fn settle(&mut self) { self.until(|w, _| !w.sql().busy()); }
}

type Keys = Vec<(KeyCode, KeyModifiers)>;

fn tui_keys(app: &mut App, keys: &[(KeyCode, KeyModifiers)]) {
    for &(code, modifiers) in keys { app.handle(crossterm::event::Event::Key(crossterm::event::KeyEvent::new(code, modifiers))); }
}

#[gpui::test]
fn a_console_session_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let text = format!("select 1;\nselect x, label from t order by x;\nwith recursive n(i) as (select 1 union all select i + 1 from n where i < 2000) select i, 'row ' || i from n;\n{ENDLESS};\n");
    let ((_gui_dir, gui_console), (_tui_dir, tui_console)) = (workspace(&text), workspace(&text));

    // Both open the console as their command line does.
    let base = _gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = cx.update(|cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path))).unwrap();
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(_tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    let compare = |gui: &mut Gui, tui: &mut App, step: &str| {
        let t = seen(&tui.sql, tui.editor.session(), &tui_console);
        assert_eq!(gui.seen(), t, "after {step}");
        t
    };
    compare(&mut gui, &mut tui, "opening the console");

    let none = KeyModifiers::NONE;
    let (ctrl, shift) = (KeyModifiers::CONTROL, KeyModifiers::SHIFT);
    // (step, GUI keystrokes, terminal keys, the statements then shown and where keys go)
    let steps: Vec<(&str, &str, Keys, &[&str], Area)> = vec![
        ("Run at the caret in the 2nd statement", "ctrl-home down ctrl-enter", vec![(KeyCode::Home, ctrl), (KeyCode::Down, none), (KeyCode::F(9), none)],
            &["select x, label from t order by x"], Area::Editor),
        ("Run of a selection of two statements", "ctrl-home shift-down shift-down ctrl-enter",
            vec![(KeyCode::Home, ctrl), (KeyCode::Down, shift), (KeyCode::Down, shift), (KeyCode::F(9), none)], &["select 1", "select x, label from t order by x"], Area::Editor),
        ("Run of the 3rd statement", "escape ctrl-home down down ctrl-enter", vec![(KeyCode::Esc, none), (KeyCode::Home, ctrl), (KeyCode::Down, none), (KeyCode::Down, none), (KeyCode::F(9), none)],
            &["with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000) select i, 'row ' || i from n"], Area::Editor),
        ("Fetch More in the grid", "f6 f", vec![(KeyCode::F(6), none), (KeyCode::Char('f'), none)], &[], Area::Results),
        ("sorting by the first column twice", "s s", vec![(KeyCode::Char('s'), none), (KeyCode::Char('s'), none)], &[], Area::Results),
        ("selecting two rows and columns and copying them", "shift-down shift-right ctrl-c",
            vec![(KeyCode::Down, shift), (KeyCode::Right, shift), (KeyCode::Char('c'), ctrl)], &[], Area::Results),
        ("returning to the editor", "escape", vec![(KeyCode::Esc, none)], &[], Area::Editor),
    ];
    for (step, keys, terminal, sqls, area) in steps {
        gui.v.simulate_keystrokes(keys);
        gui.settle();
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, |app| !app.sql.busy());
        let (statements, _, _, _, now, ..) = compare(&mut gui, &mut tui, step);
        if !sqls.is_empty() { assert_eq!(statements.iter().map(|s| s.0.as_str()).collect::<Vec<_>>(), sqls, "{step}"); }
        assert!(statements.iter().all(|s| s.1 == State::Done), "{step}: {statements:?}");
        assert_eq!(now, area, "{step}");
    }
    // Both put the same text on the clipboard: the GUI's own, the terminal's through OSC 52.
    let gui_copy = gui.v.read_from_clipboard().and_then(|item| item.text()).unwrap_or_default();
    let mut out = Vec::new();
    tui.editor.0.flush_clipboard(&mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let encoded = out.strip_prefix("\x1b]52;c;").and_then(|o| o.strip_suffix('\x07')).unwrap_or_default();
    use base64::Engine;
    let tui_copy = String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()).unwrap();
    assert_eq!(gui_copy, tui_copy, "copied text");
    assert_eq!(gui_copy.lines().count(), 2);
    let (statements, ..) = compare(&mut gui, &mut tui, "the grid");
    assert_eq!(statements[0].2, 2 * sql_core::result::PAGE, "a second page was fetched");
    assert_eq!((statements[0].3, statements[0].4), (Some((0, false)), Some(2 * sql_core::result::PAGE - 1)), "descending");

    // A click on the 1st statement's gutter control runs it alone, and marks it.
    gui.v.update(|w, cx| { let _ = w.draw(cx); });
    let (x, y) = gui.window.read_with(&gui.v, |w, cx| w.editor().read(cx).run_control_point(0, 0)).unwrap().expect("a GUI run column");
    gui.v.simulate_click(gpui::point(px(x), px(y)), gpui::Modifiers::none());
    gui.settle();
    crate::tests::screen(&mut tui, 100, 30);
    let (column, row) = tui.editor.0.run_control_cell(0).expect("a terminal run column");
    for kind in [crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), crossterm::event::MouseEventKind::Up(crossterm::event::MouseButton::Left)] {
        tui.handle(crossterm::event::Event::Mouse(crossterm::event::MouseEvent { kind, column, row, modifiers: none }));
    }
    settle_until(&mut tui, |app| !app.sql.busy());
    let (statements, ..) = compare(&mut gui, &mut tui, "a click on the 1st statement's gutter control");
    assert_eq!(statements.iter().map(|s| (s.0.as_str(), s.1.clone())).collect::<Vec<_>>(), [("select 1", State::Done)]);
    let tab = tui.editor.session().state().active().unwrap().id();
    let marks = |session: &Session| session.state().test_controls(tab, 0..10).iter().map(|c| c.mark.glyph()).collect::<String>();
    assert_eq!(gui.window.read_with(&gui.v, |w, cx| { let s = w.session(cx); let t = s.state().active().unwrap().id(); s.state().test_controls(t, 0..10).iter().map(|c| c.mark.glyph()).collect::<String>() }).unwrap(), marks(tui.editor.session()));
    assert_eq!(marks(tui.editor.session()), "✓▶▶▶");

    // Run File reaches the endless statement; Stop ends it and skips nothing after it.
    gui.v.simulate_keystrokes("ctrl-shift-enter");
    tui_keys(&mut tui, &[(KeyCode::F(9), shift)]);
    let running = |sql: &Sql, session: &Session| sql.running().is_some() && sql.results(session).is_some_and(|r| r.statements.len() == 4 && r.statements[3].state == State::Running);
    gui.until(move |w, cx| running(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| running(&app.sql, app.editor.session()));
    compare(&mut gui, &mut tui, "Run File up to the endless statement");
    gui.v.simulate_keystrokes("ctrl-f2");
    gui.settle();
    tui_keys(&mut tui, &[(KeyCode::F(2), ctrl)]);
    settle_until(&mut tui, |app| !app.sql.busy());
    let (statements, ..) = compare(&mut gui, &mut tui, "Stop");
    assert_eq!(statements.iter().map(|s| s.1.clone()).collect::<Vec<_>>(), [State::Done, State::Done, State::Done, State::Stopped]);

    // Closing the console and opening it again.
    gui.v.simulate_keystrokes("ctrl-f4");
    gui.settle();
    tui_keys(&mut tui, &[(KeyCode::F(4), ctrl)]);
    settle_until(&mut tui, |app| !app.sql.busy());
    let (.., active, _) = compare(&mut gui, &mut tui, "closing the console");
    assert_eq!(active, None);
    let path = gui.console.clone();
    gui.window.update(&mut gui.v, |w, _, cx| w.editor().update(cx, |v, cx| v.host_dispatch(Code::Open(path), cx))).unwrap();
    gui.until(|w, cx| w.session(cx).state().active().is_some_and(|t| t.loaded()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    settle_until(&mut tui, |app| app.editor.session().state().active().is_some_and(|t| t.loaded()));
    let (.., file) = compare(&mut gui, &mut tui, "opening the console again");
    assert_eq!(file, text, "no step changed the file");
}
