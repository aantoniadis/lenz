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
    (statements, results.map(|r| r.shown), sql.notice().map(untimed), untimed(sql.status(session)), sql.area(), sql.dialog().cloned(),
        active, std::fs::read_to_string(console).unwrap())
}

/// `text` with each duration ("0.1 s") as "# s": the adapters' wall clocks differ by a tick on a busy machine.
fn untimed(text: impl AsRef<str>) -> String {
    let text = text.as_ref();
    let (mut out, mut at) = (String::new(), 0);
    while let Some(i) = text[at..].find(" s").map(|i| at + i) {
        let start = text[..i].trim_end_matches(|c: char| c.is_ascii_digit() || c == '.').len();
        let end = if text[i + 2..].starts_with(|c: char| c.is_alphanumeric()) { i + 2 } else { i };
        out.push_str(&text[at..start]);
        out.push_str(if start < i && end == i { "#" } else { &text[start..end] });
        out.push_str(&text[end..i + 2]);
        at = i + 2;
    }
    out + &text[at..]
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
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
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
    // A paste while the grid holds the keys reaches no text in either.
    gui.v.simulate_keystrokes("f6 ctrl-v");
    gui.settle();
    tui_keys(&mut tui, &[(KeyCode::F(6), none)]);
    tui.handle(crossterm::event::Event::Paste(tui_copy));
    let (.., area, _, _, file) = compare(&mut gui, &mut tui, "a paste with the grid holding the keys");
    assert_eq!((area, file), (Area::Results, text.clone()));
    let gui_text = gui.window.read_with(&gui.v, |w, cx| crate::tests::buffer(w.session(cx))).unwrap();
    assert_eq!((gui_text, crate::tests::buffer(tui.editor.session())), (text.clone(), text.clone()), "the console's text, unsaved");
    gui.v.simulate_keystrokes("escape");
    tui_keys(&mut tui, &[(KeyCode::Esc, none)]);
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

/// The connection form through both adapters' keys: each step leaves the same dialog, notice and connections, and
/// the same `connections.toml` bytes (each folder's own path aside).
#[gpui::test]
fn a_connection_added_edited_and_deleted_writes_the_same_list_in_both_adapters(cx: &mut TestAppContext) {
    let ((gui_dir, gui_console), (tui_dir, _)) = (workspace(""), workspace(""));
    for dir in [gui_dir.path(), tui_dir.path()] {
        rusqlite::Connection::open(dir.join("config/lenz-sql/b.db")).unwrap().execute_batch(NUMBERS).unwrap();
        // Save needs the file only to exist; DuckDB itself opens it later.
        std::fs::write(dir.join("config/lenz-sql/e.duckdb"), "").unwrap();
    }
    let base = gui_dir.path().to_owned();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), None));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    gui.settle();
    let mut tui = App::new(config(tui_dir.path()));
    type State = (Option<Dialog>, Option<String>, Vec<String>, String);
    let state = |sql: &Sql, dir: &Path| -> State {
        let strip = |text: &str| text.replace(&dir.display().to_string(), "");
        (sql.dialog().cloned(), sql.notice().map(strip), sql.connections().iter().map(|c| format!("{} {}", c.id, c.name)).collect(),
            strip(&std::fs::read_to_string(dir.join("config/lenz-sql/connections.toml")).unwrap()))
    };
    let tested = |sql: &Sql| !matches!(sql.dialog(), Some(Dialog::Form(f)) if matches!(f.test, sql_core::Probe::Testing(_)));
    let row = |command: sql_core::Command| sql_core::MENU.iter().position(|c| *c == command).unwrap();
    let none = KeyModifiers::NONE;
    let chars = |text: &str| text.chars().map(|c| (KeyCode::Char(c), none)).collect::<Keys>();
    let menu = |command: sql_core::Command| -> (String, Keys) {
        let n = row(command);
        let gui = format!("f7 {}enter", "down ".repeat(n));
        let mut tui = vec![(KeyCode::F(7), none)];
        tui.extend(std::iter::repeat_n((KeyCode::Down, none), n));
        tui.push((KeyCode::Enter, none));
        (gui, tui)
    };
    let (add, edit, delete) = (menu(sql_core::Command::AddConnection), menu(sql_core::Command::EditConnection), menu(sql_core::Command::DeleteConnection));
    let tab = (KeyCode::Tab, none);
    let enter = (KeyCode::Enter, none);
    let back = (KeyCode::Backspace, none);
    let down = (KeyCode::Down, none);
    let steps: Vec<(&str, String, Keys)> = vec![
        ("opening Add Connection", add.0.clone(), add.1.clone()),
        ("saving an empty form", "enter".into(), vec![enter]),
        ("typing the name and path", "b e e tab b . d b".into(), [chars("bee"), vec![tab], chars("b.db")].concat()),
        ("testing it", "tab tab tab tab tab enter".into(), vec![tab, tab, tab, tab, tab, enter]),
        ("saving it", "tab enter".into(), vec![tab, enter]),
        ("renaming it", format!("{} down enter backspace backspace backspace b a r enter", edit.0),
            [edit.1.clone(), vec![down, enter, back, back, back], chars("bar"), vec![enter]].concat()),
        // Mid-text: the caret after the first letter, Shift+Right selects the next, typing replaces it.
        ("editing its name mid-text", format!("{} down enter home right shift-right o enter", edit.0),
            [edit.1, vec![down, enter, (KeyCode::Home, none), (KeyCode::Right, none), (KeyCode::Right, KeyModifiers::SHIFT)], chars("o"), vec![enter]].concat()),
        ("deleting it, keeping its folder", format!("{} down enter enter", delete.0), [delete.1, vec![down, enter, enter]].concat()),
        ("adding a DuckDB connection", format!("{} shift-tab right tab e v tab e . d u c k d b enter", add.0),
            [add.1.clone(), vec![(KeyCode::BackTab, none), (KeyCode::Right, none), tab], chars("ev"), vec![tab], chars("e.duckdb"), vec![enter]].concat()),
        // PostgreSQL: Save needs no server; the password goes to secrets.toml, never to the list.
        ("adding a PostgreSQL connection", format!("{} shift-tab right right tab w h tab h o s t tab tab d tab u tab right tab p w tab left enter", add.0),
            [add.1.clone(), vec![(KeyCode::BackTab, none), (KeyCode::Right, none), (KeyCode::Right, none), tab], chars("wh"), vec![tab], chars("host"), vec![tab, tab],
                chars("d"), vec![tab], chars("u"), vec![tab, (KeyCode::Right, none), tab], chars("pw"), vec![tab, (KeyCode::Left, none), enter]].concat()),
        // Redshift: port 5439, keyring or plaintext only, verify-full as left.
        ("adding a Redshift connection", format!("{} shift-tab right right right tab r s tab h o s t tab tab d tab u tab right tab p w enter", add.0),
            [add.1, vec![(KeyCode::BackTab, none), (KeyCode::Right, none), (KeyCode::Right, none), (KeyCode::Right, none), tab], chars("rs"), vec![tab],
                chars("host"), vec![tab, tab], chars("d"), vec![tab], chars("u"), vec![tab, (KeyCode::Right, none), tab], chars("pw"), vec![enter]].concat()),
    ];
    for (step, keys, terminal) in steps {
        gui.v.simulate_keystrokes(&keys);
        gui.until(|w, _| tested(w.sql()));
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, |app| tested(&app.sql));
        let g = gui.window.read_with(&gui.v, |w, _| state(w.sql(), gui_dir.path())).unwrap();
        assert_eq!(g, state(&tui.sql, tui_dir.path()), "after {step}");
        match step {
            "testing it" => assert!(matches!(&g.0, Some(Dialog::Form(f)) if f.test == sql_core::Probe::Passed("Opened read-only: 1 table or view".into())), "{g:?}"),
            "saving it" => assert!(g.3.ends_with("\n[[connection]]\nname = \"bee\"\nkind = \"sqlite\"\npath = \"b.db\"\n"), "{g:?}"),
            "renaming it" => assert!(g.3.ends_with("name = \"bar\"\nkind = \"sqlite\"\npath = \"b.db\"\nid = \"bee\"\n"), "{g:?}"),
            "editing its name mid-text" => assert!(g.3.ends_with("name = \"bor\"\nkind = \"sqlite\"\npath = \"b.db\"\nid = \"bee\"\n"), "{g:?}"),
            "deleting it, keeping its folder" => assert_eq!(g.2, ["Numbers Numbers"]),
            "adding a DuckDB connection" => assert!(g.3.ends_with("\n[[connection]]\nname = \"ev\"\nkind = \"duckdb\"\npath = \"e.duckdb\"\n"), "{g:?}"),
            "adding a PostgreSQL connection" => assert!(g.3.ends_with("\n[[connection]]\nname = \"wh\"\nkind = \"postgresql\"\nhost = \"host\"\nport = 5432\n\
                database = \"d\"\nuser = \"u\"\ntls = \"require\"\nsecret = \"plaintext\"\n"), "{g:?}"),
            "adding a Redshift connection" => assert!(g.3.ends_with("\n[[connection]]\nname = \"rs\"\nkind = \"redshift\"\nhost = \"host\"\nport = 5439\n\
                database = \"d\"\nuser = \"u\"\ntls = \"verify-full\"\nsecret = \"plaintext\"\n"), "{g:?}"),
            _ => {}
        }
    }
    let secrets = |dir: &Path| std::fs::read_to_string(dir.join("config/lenz-sql/secrets.toml")).unwrap();
    assert_eq!(secrets(gui_dir.path()), secrets(tui_dir.path()));
    assert!(secrets(gui_dir.path()).contains("wh = \"pw\"") && secrets(gui_dir.path()).contains("rs = \"pw\""));
    for dir in [gui_dir.path(), tui_dir.path()] { assert!(dir.join("data/lenz-sql/consoles/bee/console.sql").exists()); }
}

/// The connection form through both adapters' pointers: a click in its second field focuses it and typing goes
/// there; both save the same list.
#[gpui::test]
fn a_click_in_the_forms_second_field_types_there_in_both_adapters(cx: &mut TestAppContext) {
    let ((gui_dir, gui_console), (tui_dir, _)) = (workspace(""), workspace(""));
    for dir in [gui_dir.path(), tui_dir.path()] { rusqlite::Connection::open(dir.join("config/lenz-sql/b.db")).unwrap().execute_batch(NUMBERS).unwrap(); }
    let base = gui_dir.path().to_owned();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), None));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    gui.settle();
    let mut tui = App::new(config(tui_dir.path()));
    let none = KeyModifiers::NONE;
    let add = sql_core::MENU.iter().position(|c| *c == sql_core::Command::AddConnection).unwrap();
    gui.v.simulate_keystrokes(&format!("f7 {}enter b e e", "down ".repeat(add)));
    let mut keys = vec![(KeyCode::F(7), none)];
    keys.extend(std::iter::repeat_n((KeyCode::Down, none), add));
    keys.extend([(KeyCode::Enter, none), (KeyCode::Char('b'), none), (KeyCode::Char('e'), none), (KeyCode::Char('e'), none)]);
    tui_keys(&mut tui, &keys);
    // The click: the window's path field, the terminal's path cells.
    gui.v.update(|w, cx| { let _ = w.draw(cx); });
    let at = gui.v.debug_bounds("text-path").expect("the path field is drawn");
    gui.v.simulate_click(at.center(), gpui::Modifiers::none());
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
    terminal.draw(|f| tui.draw(f)).unwrap();
    let cells = tui.form_at.iter().rev().find(|(_, s, _)| *s == sql_core::Stop::Field(sql_core::Field::Path)).unwrap().0;
    for kind in [crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left), crossterm::event::MouseEventKind::Up(crossterm::event::MouseButton::Left)] {
        tui.handle(crossterm::event::Event::Mouse(crossterm::event::MouseEvent { kind, column: cells.x + 2, row: cells.y, modifiers: none }));
    }
    let form = |sql: &Sql| match sql.dialog() { Some(Dialog::Form(f)) => f.clone(), other => panic!("{other:?}") };
    assert_eq!(gui.window.read_with(&gui.v, |w, _| form(w.sql())).unwrap(), form(&tui.sql), "after the click");
    assert_eq!(form(&tui.sql).focus, sql_core::Stop::Field(sql_core::Field::Path));
    gui.v.simulate_keystrokes("b . d b enter");
    tui_keys(&mut tui, &[(KeyCode::Char('b'), none), (KeyCode::Char('.'), none), (KeyCode::Char('d'), none), (KeyCode::Char('b'), none), (KeyCode::Enter, none)]);
    gui.settle();
    settle_until(&mut tui, |app| !app.sql.busy());
    let list = |dir: &Path| std::fs::read_to_string(dir.join("config/lenz-sql/connections.toml")).unwrap().replace(&dir.display().to_string(), "");
    assert_eq!(list(gui_dir.path()), list(tui_dir.path()));
    assert!(list(tui_dir.path()).ends_with("\n[[connection]]\nname = \"bee\"\nkind = \"sqlite\"\npath = \"b.db\"\n"), "{}", list(tui_dir.path()));
}

/// A chart drawn by its toggle, changed by its side bar and the keys, dropped by the toggle, then exports by the CSV
/// button and the keys, through both adapters' real clicks and keys: the same plot, dialog, notice and file bytes.
#[gpui::test]
fn a_chart_and_an_export_end_alike_in_both_adapters(cx: &mut TestAppContext) {
    let text = "select day, total, city from d;\n";
    let space = || {
        let dir = folder(Some(crate::tests::SALES));
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, text).unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let base = gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(1100.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    // Each adapter's own folder is left out of paths, so the rest compares.
    // The mark on the chart, the rows shown and their name, too.
    type Marks = (Option<String>, Vec<usize>, Option<String>);
    type Both = (Seen, Option<sql_core::chart::Plot>, Marks);
    let both = |sql: &Sql, session: &Session, console: &Path, dir: &Path| -> Both {
        let mut seen = seen(sql, session, console);
        let dir = dir.display().to_string();
        seen.2 = seen.2.map(|n| n.replace(&dir, ""));
        if let Some(Dialog::Export(e)) = &mut seen.5 { e.path = e.path.replace(&dir, ""); }
        let s = sql.results(session).and_then(|r| r.shown());
        let marks = s.map_or_else(Default::default, |s| (s.mark.as_ref().map(|m| m.1.clone()), s.order.clone(), s.view.only.as_ref().map(|o| o.name.clone())));
        (seen, s.and_then(|s| s.plot.as_deref().cloned()), marks)
    };
    let none = KeyModifiers::NONE;
    let key = |c: KeyCode| (c, none);
    use sql_core::{Command, chart::Kind};
    /// Keys in each adapter, or a click on the drawn control (the GUI's by its selector, the terminal's by its command).
    /// A kind is its icon in the GUI; the terminal's side bar opens the list of kinds, where it is typed.
    enum Step { Keys(&'static str, Keys), Click(&'static str, Command), Kind(&'static str, Kind) }
    let steps: Vec<(&str, Step)> = vec![
        ("running the statement", Step::Keys("ctrl-enter", vec![key(KeyCode::F(9))])),
        ("the results", Step::Keys("f6", vec![key(KeyCode::F(6))])),
        ("the chart by its toggle", Step::Click("view-chart", Command::ShowChart)),
        ("bars by the side bar", Step::Kind("chart-kind-bar", Kind::Bar)),
        ("text refused as Y", Step::Click("chart-y-2", Command::ChartY(2))),
        ("a Y column off", Step::Click("chart-y-1", Command::ChartY(1))),
        ("the Y column on", Step::Click("chart-y-1", Command::ChartY(1))),
        ("the greatest five", Step::Click("chart-top-next", Command::ChartTop(Some(5)))),
        ("by value", Step::Click("chart-sort-next", Command::ChartSort(sql_core::chart::Sort::Value))),
        ("as fetched", Step::Click("chart-sort-back", Command::ChartSort(sql_core::chart::Sort::Fetched))),
        ("all categories", Step::Click("chart-top-back", Command::ChartTop(None))),
        ("the days by the greatest", Step::Click("chart-value-back", Command::ChartValue(sql_core::chart::Measure::With(sql_core::group::Aggregate::Max)))),
        ("the days as they are", Step::Click("chart-value-next", Command::ChartValue(sql_core::chart::Measure::Auto))),
        ("a series column", Step::Click("chart-series-next", Command::ChartSeries(Some(0)))),
        ("no series", Step::Click("chart-series-back", Command::ChartSeries(None))),
        ("a histogram by the keys", Step::Keys("enter home left left escape",
            vec![key(KeyCode::Enter), key(KeyCode::Home), key(KeyCode::Left), key(KeyCode::Left), key(KeyCode::Esc)])),
        ("the table by its toggle", Step::Click("view-table", Command::ShowTable)),
        ("a line again", Step::Keys("c enter home right right right right escape",
            vec![key(KeyCode::Char('c')), key(KeyCode::Enter), key(KeyCode::Home), key(KeyCode::Right), key(KeyCode::Right), key(KeyCode::Right), key(KeyCode::Right), key(KeyCode::Esc)])),
        ("a mark over two days", Step::Keys("right right shift-right", vec![key(KeyCode::Right), key(KeyCode::Right), (KeyCode::Right, KeyModifiers::SHIFT)])),
        ("the rows of the mark", Step::Keys("r", vec![key(KeyCode::Char('r'))])),
        ("the chart with its mark", Step::Click("back-to-chart", Command::ShowChart)),
        ("the rows by their button", Step::Click("show-these-rows", Command::ShowTheseRows)),
        ("the chart by its key", Step::Keys("c", vec![key(KeyCode::Char('c'))])),
        ("no mark", Step::Click("clear-mark", Command::MarkChart(None))),
        ("the last day, let go", Step::Keys("left escape", vec![key(KeyCode::Left), key(KeyCode::Esc)])),
        ("bars that lie", Step::Kind("chart-kind-horizontal-bar", Kind::HorizontalBar)),
        ("a series of cities", Step::Click("chart-series-back", Command::ChartSeries(Some(2)))),
        ("stacked", Step::Click("chart-stack-next", Command::ChartStack(sql_core::chart::Stack::Stacked))),
        ("stacked to 100%", Step::Click("chart-stack-next", Command::ChartStack(sql_core::chart::Stack::Percent))),
        ("the colours of a series by its name", Step::Click("chart-part-0", Command::ChooseInk(0))),
        ("red", Step::Keys("r e d enter", vec![key(KeyCode::Char('r')), key(KeyCode::Char('e')), key(KeyCode::Char('d')), key(KeyCode::Enter)])),
        ("the list of colours", Step::Keys("f7 c h a r t space c o l enter", std::iter::once(KeyCode::F(7)).chain("chart col".chars().map(KeyCode::Char)).chain([KeyCode::Enter]).map(key).collect())),
        ("a cool palette", Step::Keys("c o o enter", vec![key(KeyCode::Char('c')), key(KeyCode::Char('o')), key(KeyCode::Char('o')), key(KeyCode::Enter)])),
        ("areas", Step::Kind("chart-kind-area", Kind::Area)),
        ("a heatmap", Step::Kind("chart-kind-heatmap", Kind::Heatmap)),
        ("a pie", Step::Kind("chart-kind-pie", Kind::Pie)),
        ("a donut", Step::Kind("chart-kind-donut", Kind::Donut)),
        ("a number", Step::Kind("chart-kind-number", Kind::Number)),
        ("a bar and a line, of one column", Step::Kind("chart-kind-bar-and-line", Kind::BarLine)),
        ("points", Step::Kind("chart-kind-scatter", Kind::Scatter)),
        ("a pivot by its key", Step::Keys("p", vec![key(KeyCode::Char('p'))])),
        ("cities down the side", Step::Click("chart-x-back", Command::ChartX(2))),
        ("a cell", Step::Keys("right down down", vec![key(KeyCode::Right), key(KeyCode::Down), key(KeyCode::Down)])),
        ("sorted by its column", Step::Keys("s", vec![key(KeyCode::Char('s'))])),
        ("as parts of their line", Step::Click("chart-show-next", Command::Pivot(sql_core::pivot::Set::Share(sql_core::pivot::Share::Row)))),
        ("the pivot's lines copied", Step::Keys("ctrl-c escape", vec![(KeyCode::Char('c'), KeyModifiers::CONTROL), key(KeyCode::Esc)])),
        ("points again", Step::Kind("chart-kind-scatter", Kind::Scatter)),
        ("the list of kinds", Step::Keys("enter home enter d o n u", vec![key(KeyCode::Enter), key(KeyCode::Home), key(KeyCode::Enter),
            key(KeyCode::Char('d')), key(KeyCode::Char('o')), key(KeyCode::Char('n')), key(KeyCode::Char('u'))])),
        ("a donut from the list", Step::Keys("enter escape", vec![key(KeyCode::Enter), key(KeyCode::Esc)])),
        ("the table", Step::Keys("c", vec![key(KeyCode::Char('c'))])),
        ("the Export button", Step::Click("export", Command::ExportResult)),
        ("exporting CSV", Step::Keys("enter", vec![key(KeyCode::Enter)])),
        ("the export dialog, JSON", Step::Keys("e up up right right", vec![key(KeyCode::Char('e')), key(KeyCode::Up), key(KeyCode::Up), key(KeyCode::Right), key(KeyCode::Right)])),
        ("exporting", Step::Keys("down down enter", vec![key(KeyCode::Down), key(KeyCode::Down), key(KeyCode::Enter)])),
        ("keeping it by its pin", Step::Click("keep-result-0", Command::KeepResult)),
        ("running again beside it", Step::Keys("escape ctrl-enter", vec![key(KeyCode::Esc), key(KeyCode::F(9))])),
        ("the kept one, let go by its key", Step::Keys("f6 [ k", vec![key(KeyCode::F(6)), key(KeyCode::Char('[')), key(KeyCode::Char('k'))])),
        ("running a third time", Step::Keys("escape ctrl-enter", vec![key(KeyCode::Esc), key(KeyCode::F(9))])),
    ];
    let kept = |app: &App| -> Vec<(bool, bool)> { app.sql.results(app.editor.session()).map_or(Vec::new(), |r| r.statements.iter().map(|s| (s.kept, s.earlier)).collect()) };
    for (step, action) in steps {
        match action {
            Step::Keys(keys, terminal) => {
                gui.v.simulate_keystrokes(keys);
                tui_keys(&mut tui, &terminal);
            }
            Step::Click(selector, command) => {
                let at = gui.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
                gui.v.simulate_click(at, gpui::Modifiers::none());
                crate::tests::screen(&mut tui, 100, 40);
                crate::tests::click_control(&mut tui, &command);
            }
            Step::Kind(selector, kind) => {
                let at = gui.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
                gui.v.simulate_click(at, gpui::Modifiers::none());
                crate::tests::choose_kind(&mut tui, kind.label());
                tui_keys(&mut tui, &[key(KeyCode::Enter)]);
            }
        }
        gui.settle();
        settle_until(&mut tui, |app| !app.sql.busy());
        let g = gui.window.read_with(&gui.v, |w, cx| both(w.sql(), w.session(cx), &gui.console, gui_dir.path())).unwrap();
        let t = both(&tui.sql, tui.editor.session(), &tui_console, tui_dir.path());
        assert_eq!(g, t, "after {step}");
        match step {
            "the chart by its toggle" => assert_eq!(t.1.as_ref().map(|p| (p.kind, p.plotted)), Some((Kind::Line, 60)), "{step}"),
            "bars by the side bar" => assert_eq!(t.1.as_ref().map(|p| p.kind), Some(Kind::Bar), "{step}"),
            "text refused as Y" => assert_eq!(t.0.2.as_deref(), Some(sql_core::chart::NOT_NUMERIC), "{step}"),
            "a Y column off" => assert_eq!(t.1.as_ref().and_then(|p| p.problem), Some("Choose a Y column"), "{step}"),
            "a histogram by the keys" => assert_eq!(t.1.as_ref().map(|p| p.kind), Some(Kind::Histogram), "{step}"),
            "the table by its toggle" | "the table" => assert!(t.1.is_none(), "{step}"),
            "stacked to 100%" => assert_eq!(t.1.as_ref().map(|p| (p.kind, p.percent, p.problem)), Some((Kind::HorizontalBar, true, None)), "{step}"),
            "areas" => assert_eq!(t.1.as_ref().map(|p| (p.kind, p.problem)), Some((Kind::Area, None)), "{step}"),
            "a heatmap" => assert!(matches!(t.1.as_ref().map(|p| &p.shape), Some(sql_core::chart::Shape::Grid(_))), "{step}"),
            "a pie" | "a donut" | "a donut from the list" => assert!(matches!(t.1.as_ref().map(|p| &p.shape), Some(sql_core::chart::Shape::Slices(_))), "{step}"),
            "sorted by its column" | "as parts of their line" => assert!(matches!(t.1.as_ref().map(|p| &p.shape), Some(sql_core::chart::Shape::Table(p)) if p.order == Some((0, false)) && p.lines.len() == 3) && t.2.0.as_deref() == Some("Total · 2026-01-01 · sum of total"), "{step}: {:?}", t.2.0),
            "a number" => assert!(matches!(t.1.as_ref().map(|p| &p.shape), Some(sql_core::chart::Shape::Number(_))), "{step}"),
            "a line again" => assert_eq!(t.1.as_ref().map(|p| (p.kind, p.plotted)), Some((Kind::Line, 60)), "{step}"),
            "a mark over two days" | "the chart with its mark" | "the chart by its key" => assert_eq!((t.2.0.as_deref(), t.2.1.len(), t.2.2.as_deref()), (Some("2026-01-02 – 2026-01-03"), 60, None), "{step}"),
            "the rows of the mark" | "the rows by their button" => assert_eq!((t.1.is_none(), t.2.1.as_slice(), t.2.2.as_deref()), (true, &[1, 2][..], Some("2026-01-02 – 2026-01-03")), "{step}"),
            "no mark" | "the last day, let go" => assert_eq!((t.2.0.as_deref(), t.1.is_some(), t.0.4), (None, true, Area::Results), "{step}"),
            "exporting CSV" => assert_eq!(t.0.2.as_deref(), Some("Exported 60 rows to /console-1.csv")),
            "keeping it by its pin" => assert_eq!(kept(&tui), [(true, false)], "{step}"),
            "running again beside it" => assert_eq!(kept(&tui), [(true, true), (false, false)], "{step}"),
            "the kept one, let go by its key" => assert_eq!(kept(&tui), [(false, true), (false, false)], "{step}"),
            "running a third time" => assert_eq!(kept(&tui), [(false, false)], "{step}"),
            "exporting" => assert_eq!(t.0.2.as_deref(), Some("Exported 60 rows to /console-1.json")),
            _ => {}
        }
    }
    let csv = |dir: &Path| std::fs::read(dir.join("console-1.csv")).unwrap();
    assert_eq!(csv(gui_dir.path()), csv(tui_dir.path()));
    let bytes = |dir: &Path| std::fs::read(dir.join("console-1.json")).unwrap();
    assert_eq!(bytes(gui_dir.path()), bytes(tui_dir.path()));
    assert!(String::from_utf8(bytes(tui_dir.path())).unwrap().ends_with("{\"day\":\"2026-03-01\",\"total\":88.5,\"city\":\"Kyoto\"}\n]\n"));
}

#[test]
fn untimed_hides_only_durations() {
    assert_eq!(untimed("Ran 3 statements in 0.12 s client time · 5 sorts"), "Ran 3 statements in # s client time · 5 sorts");
    assert_eq!(untimed("Stopped after 0.1 s"), "Stopped after # s");
}

/// What both adapters' Database panels must agree on: the dialog, the filter, each row's id and expansion, the
/// selection, whether it shows, where keys go, the notice and the active file.
type PanelSeen = (Option<String>, Option<String>, Vec<(String, Option<bool>, String)>, Option<usize>, bool, Area, Option<String>, Option<PathBuf>);

fn panel_seen(sql: &Sql, session: &Session) -> PanelSeen {
    let p = sql.panel();
    let active = session.state().active().map(|t| t.source().strip_prefix(sql.consoles()).unwrap_or(t.source()).to_owned());
    // A form by its connection's name: each folder's database path differs.
    let dialog = match sql.dialog() { Some(Dialog::Form(f)) => Some(format!("Form {}", f.value(sql_core::Field::Name))), d => d.map(|d| format!("{d:?}")) };
    (dialog, p.filter().map(str::to_owned), p.rows().iter().map(|r| (r.id.clone(), r.expanded, r.detail.clone())).collect(), p.selected(), p.shown, sql.area(), sql.notice().map(untimed), active)
}

/// The Database panel through both adapters' keys: open a console, read the schema, filter it, Refresh after a change,
/// hide and show, a connection's row menu and Edit; each step leaves both panels, dialogs and files alike.
#[gpui::test]
fn the_database_panel_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (workspace(""), workspace(""));
    let base = gui_dir.path().to_owned();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), None));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    gui.settle();
    let mut tui = App::new(config(tui_dir.path()));
    settle_until(&mut tui, |app| !app.sql.busy());
    crate::tests::screen(&mut tui, 100, 30);
    let compare = |gui: &mut Gui, tui: &mut App, step: &str| {
        let g = gui.window.read_with(&gui.v, |w, cx| panel_seen(w.sql(), w.session(cx))).unwrap();
        let t = panel_seen(&tui.sql, tui.editor.session());
        assert_eq!(g, t, "after {step}");
        t
    };
    compare(&mut gui, &mut tui, "starting");
    let none = KeyModifiers::NONE;
    let alt = KeyModifiers::ALT;
    let refresh = sql_core::MENU.iter().position(|c| *c == sql_core::Command::RefreshSchema).unwrap();
    let (refresh_gui, mut refresh_tui) = (format!("alt-1 home f7{} enter", " down".repeat(refresh)), vec![(KeyCode::Char('1'), alt), (KeyCode::Home, none), (KeyCode::F(7), none)]);
    refresh_tui.extend(std::iter::repeat_n((KeyCode::Down, none), refresh).chain([(KeyCode::Enter, none)]));
    // (step, GUI keystrokes, terminal keys, a row label both then show)
    let steps: Vec<(&str, String, Keys, Option<&str>)> = vec![
        ("Alt+1 to the panel and Right on the connection", "alt-1 right".into(), vec![(KeyCode::Char('1'), alt), (KeyCode::Right, none)], Some("Schema")),
        ("expanding Consoles and opening the console", "down right down enter".into(),
            vec![(KeyCode::Down, none), (KeyCode::Right, none), (KeyCode::Down, none), (KeyCode::Enter, none)], Some("console.sql")),
        ("expanding Schema reads it", "alt-1 end right".into(), vec![(KeyCode::Char('1'), alt), (KeyCode::End, none), (KeyCode::Right, none)], Some("t")),
        ("typing filters the panel", "l a b".into(), vec![(KeyCode::Char('l'), none), (KeyCode::Char('a'), none), (KeyCode::Char('b'), none)], None),
        ("Backspace and Up in the filter", "backspace up".into(), vec![(KeyCode::Backspace, none), (KeyCode::Up, none)], None),
        ("Enter ends the filter on its row", "enter".into(), vec![(KeyCode::Enter, none)], None),
        ("Ctrl+F filters again, matching nothing", "ctrl-f z".into(), vec![(KeyCode::Char('f'), KeyModifiers::CONTROL), (KeyCode::Char('z'), none)], None),
        ("Esc clears the filter, Esc leaves the panel", "escape escape".into(), vec![(KeyCode::Esc, none), (KeyCode::Esc, none)], None),
        ("Refresh after a table was made", refresh_gui, refresh_tui, Some("u")),
        ("Alt+1 with the keys hides it", "alt-1".into(), vec![(KeyCode::Char('1'), alt)], None),
        ("Alt+1 shows it again", "alt-1".into(), vec![(KeyCode::Char('1'), alt)], None),
        ("Shift+F10 opens the connection's menu", "home shift-f10".into(), vec![(KeyCode::Home, none), (KeyCode::F(10), KeyModifiers::SHIFT)], None),
        ("moving in it and Esc", "down escape".into(), vec![(KeyCode::Down, none), (KeyCode::Esc, none)], None),
        ("F2 edits the selected connection", "f2".into(), vec![(KeyCode::F(2), none)], None),
        ("Esc leaves its form", "escape".into(), vec![(KeyCode::Esc, none)], None),
        ("its menu's Edit Connection…", "shift-f10 enter".into(), vec![(KeyCode::F(10), KeyModifiers::SHIFT), (KeyCode::Enter, none)], None),
        ("Esc again", "escape".into(), vec![(KeyCode::Esc, none)], None),
    ];
    for (step, keys, terminal, label) in steps {
        if step.starts_with("Refresh") {
            for dir in [&gui_dir, &tui_dir] { rusqlite::Connection::open(dir.path().join("a.db")).unwrap().execute_batch("create table u(y)").unwrap(); }
        }
        gui.v.simulate_keystrokes(&keys);
        tui_keys(&mut tui, &terminal);
        if let Some(label) = label {
            let shows = move |sql: &Sql| sql.panel().rows().iter().any(|r| r.label == label);
            gui.until(move |w, _| !w.sql().busy() && shows(w.sql()));
            settle_until(&mut tui, move |app| !app.sql.busy() && shows(&app.sql));
        } else {
            gui.settle();
            settle_until(&mut tui, |app| !app.sql.busy());
        }
        crate::tests::screen(&mut tui, 100, 30);
        let (dialog, filter, rows, .., shown, area, _, _) = compare(&mut gui, &mut tui, step);
        if step.starts_with("typing") { assert_eq!((filter.as_deref(), rows.len()), (Some("lab"), 4), "{step}"); }
        if step.starts_with("Enter ends") { assert_eq!(filter, None, "{step}"); }
        if step.starts_with("Ctrl+F") { assert_eq!((filter.as_deref(), rows[0].0.as_str()), (Some("z"), "?"), "{step}"); }
        if step.starts_with("Alt+1 with") { assert!(!shown && area == Area::Editor, "{step}"); }
        if step.starts_with("Shift+F10") { assert_eq!(dialog.as_deref(), Some("RowMenu { selected: 0 }"), "{step}"); }
        if step.starts_with("F2") || step.starts_with("its menu") { assert_eq!(dialog.as_deref(), Some("Form Numbers"), "{step}"); }
    }
    let (.., shown, area, _, active) = compare(&mut gui, &mut tui, "the end");
    assert!(shown && area == Area::Panel);
    assert_eq!(active.as_deref(), Some(Path::new("Numbers/console.sql")));
    assert_eq!(std::fs::read_to_string(&gui.console).unwrap(), std::fs::read_to_string(&tui_console).unwrap());
    assert_eq!(std::fs::read(gui_dir.path().join("state/lenz-sql/panel.json")).unwrap(), std::fs::read(tui_dir.path().join("state/lenz-sql/panel.json")).unwrap(),
        "both keep the same panel state");
}

/// Allow Writes on a Production connection, refused by a wrong name and by Esc, then granted; a write rolled back,
/// then committed, through both adapters' keys: the same state, console and database rows after every step.
#[gpui::test]
fn write_mode_on_a_production_connection_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let text = "update t set label = 'changed' where x = 1;\n";
    let space = || {
        let (dir, console) = workspace(text);
        let list = dir.path().join("config/lenz-sql/connections.toml");
        std::fs::write(&list, std::fs::read_to_string(&list).unwrap() + "production = true\n").unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let base = gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    let label = |dir: &Path| -> String {
        rusqlite::Connection::open_with_flags(dir.join("a.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
            .query_row("select label from t where x = 1", [], |r| r.get(0)).unwrap()
    };

    let none = KeyModifiers::NONE;
    let chars = |text: &str| text.chars().map(|c| (KeyCode::Char(c), none)).collect::<Keys>();
    let menu = |command: sql_core::Command| -> (String, Keys) {
        let n = sql_core::MENU.iter().position(|c| *c == command).unwrap();
        let mut tui = vec![(KeyCode::F(7), none)];
        tui.extend(std::iter::repeat_n((KeyCode::Down, none), n));
        tui.push((KeyCode::Enter, none));
        (format!("f7 {}enter", "down ".repeat(n)), tui)
    };
    let (allow, commit, rollback) = (menu(sql_core::Command::AllowWrites), menu(sql_core::Command::Commit), menu(sql_core::Command::Rollback));
    let (enter, esc, run) = ((KeyCode::Enter, none), (KeyCode::Esc, none), (KeyCode::F(9), none));
    // (step, GUI keystrokes, terminal keys, the row's label then)
    let steps: Vec<(&str, String, Keys, &str)> = vec![
        ("asking for the name", allow.0.clone(), allow.1.clone(), "one"),
        ("typing grid and run keys into it", "s c e f ctrl-enter f6".into(), [chars("scef"), vec![run, (KeyCode::F(6), none)]].concat(), "one"),
        ("a wrong name", "enter".into(), vec![enter], "one"),
        ("dismissing it", format!("{} x escape", allow.0), [allow.1.clone(), chars("x"), vec![esc]].concat(), "one"),
        ("running read-only", "ctrl-enter".into(), vec![run], "one"),
        ("the right name", format!("{} N u m b e r s enter", allow.0), [allow.1, chars("Numbers"), vec![enter]].concat(), "one"),
        // A statement that may write on Production asks first; Enter runs it.
        ("writing", "ctrl-enter enter".into(), vec![run, enter], "one"),
        ("rolling back", rollback.0, rollback.1, "one"),
        ("writing again", "ctrl-enter enter".into(), vec![run, enter], "one"),
        ("committing", commit.0, commit.1, "changed"),
    ];
    for (step, keys, terminal, row) in steps {
        gui.v.simulate_keystrokes(&keys);
        gui.settle();
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, |app| !app.sql.busy());
        let t = seen(&tui.sql, tui.editor.session(), &tui_console);
        assert_eq!(gui.seen(), t, "after {step}");
        assert_eq!((label(gui_dir.path()), label(tui_dir.path())), (row.to_owned(), row.to_owned()), "after {step}");
        match step {
            "a wrong name" => assert_eq!(t.2.as_deref(), Some("The name does not match: Numbers stays read-only")),
            "dismissing it" => assert_eq!(t.2.as_deref(), Some("Numbers stays read-only")),
            "running read-only" => assert!(matches!(&t.0[..], [(_, State::Failed(_), ..)]), "{t:?}"),
            "the right name" => assert!(t.3.ends_with("· Production · writes allowed"), "{t:?}"),
            "writing" => assert!(t.3.ends_with("transaction open: Commit or Rollback"), "{t:?}"),
            "rolling back" => assert_eq!(t.2.as_deref(), Some("Rolled back Numbers")),
            "committing" => assert_eq!(t.2.as_deref(), Some("Committed Numbers")),
            _ => {}
        }
    }
    assert_eq!(std::fs::read_to_string(&tui_console).unwrap(), text);
}

/// Compare Schemas through both adapters' keys: the connection with a folder of `.sql` files. Each step leaves the
/// same dialog and notice; both write the same DDL bytes and start Lenz Diff on the same folders (each adapter's
/// own folder left out of paths).
#[gpui::test]
fn a_schema_compare_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (workspace("select 1;\n"), workspace("select 1;\n"));
    for dir in [gui_dir.path(), tui_dir.path()] {
        std::fs::create_dir_all(dir.join("snap/tables")).unwrap();
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        for name in ["lenz-diff", "lenz-diff-tui"] { std::fs::write(dir.join("bin").join(name), "").unwrap(); }
    }
    let base = gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| sql_core::Config { terminal: false, ..config(&base) }, Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    let state = |sql: &Sql, dir: &Path| (sql.dialog().cloned(), sql.notice().map(|n| n.replace(&dir.display().to_string(), "")));
    let none = KeyModifiers::NONE;
    let key = |c: KeyCode| (c, none);
    let row = sql_core::MENU.iter().position(|c| *c == sql_core::Command::CompareSchemas).unwrap();
    let steps: Vec<(&str, String, Keys)> = vec![
        ("the compare dialog", format!("f7 {}enter", "down ".repeat(row)), [key(KeyCode::F(7))].into_iter().chain(vec![key(KeyCode::Down); row]).chain([key(KeyCode::Enter)]).collect()),
        ("the connection on the right, refused", "up up right".into(), vec![key(KeyCode::Up), key(KeyCode::Up), key(KeyCode::Right)]),
        ("typing with the connection on the right, refused", "x".into(), vec![key(KeyCode::Char('x'))]),
        // Mid-text: "sp", the caret back one, then "na" between.
        ("the folder typed", "right down s p left n a".into(), vec![key(KeyCode::Right), key(KeyCode::Down), key(KeyCode::Char('s')), key(KeyCode::Char('p')),
            key(KeyCode::Left), key(KeyCode::Char('n')), key(KeyCode::Char('a'))]),
        ("compared", "down enter".into(), vec![key(KeyCode::Down), key(KeyCode::Enter)]),
    ];
    for (step, keys, terminal) in steps {
        gui.v.simulate_keystrokes(&keys);
        gui.settle();
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, |app| !app.sql.busy());
        if step == "compared" {
            gui.until(|w, _| !w.launched.is_empty());
            settle_until(&mut tui, |app| app.sql.notice().is_some_and(|n| n.starts_with("Comparing")));
        }
        let g = gui.window.read_with(&gui.v, |w, _| state(w.sql(), gui_dir.path())).unwrap();
        assert_eq!(g, state(&tui.sql, tui_dir.path()), "after {step}");
        match step {
            "typing with the connection on the right, refused" => assert_eq!(g.1.as_deref(), Some(sql_core::RIGHT_CONNECTION)),
            "the folder typed" => assert!(matches!(&g.0, Some(Dialog::Compare(c)) if c.folder == "snap"), "{g:?}"),
            _ => {}
        }
    }
    let gui_launch = gui.window.read_with(&gui.v, |w, _| w.launched.clone()).unwrap().remove(0);
    let tui_launch = tui.sql.take_launch().unwrap();
    let args = |args: &[String], dir: &Path| args.iter().map(|a| a.replace(&dir.display().to_string(), "")).collect::<Vec<_>>();
    assert_eq!(args(&gui_launch.args, gui_dir.path()), args(&tui_launch.args, tui_dir.path()));
    assert_eq!((gui_launch.program.ends_with("lenz-diff"), tui_launch.program.ends_with("lenz-diff-tui")), (true, true));
    let ddl = |dir: &Path| std::fs::read(dir.join("cache/lenz-sql/compare/Numbers/tables/t.sql")).unwrap();
    assert_eq!(ddl(gui_dir.path()), ddl(tui_dir.path()));
}

/// A table view opened from the panel, edited (a typed value, NULL, a row deleted and kept), applied with Ctrl+S
/// once writes are allowed and committed: both adapters' state, staged edits and database rows agree at each step.
#[gpui::test]
fn editing_a_table_view_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    const KEYED: &str = "create table k(id integer primary key, name text); insert into k values (1, 'a'), (2, 'b'), (3, 'c');";
    let space = || {
        let dir = folder(Some(KEYED));
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, "").unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let base = gui_dir.path().to_owned();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), None));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    let rows = |dir: &Path| rusqlite::Connection::open_with_flags(dir.join("a.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .prepare("select id || ':' || coalesce(name, 'NULL') from k order by id").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>();
    let edits = |sql: &Sql, session: &Session| sql.results(session).and_then(|r| r.shown()).map(|s| (s.edits.clone(), s.rows.len(), s.edit.as_ref().map(|e| e.key.clone())));

    let none = KeyModifiers::NONE;
    let menu = |command: sql_core::Command| -> (String, Keys) {
        let n = sql_core::MENU.iter().position(|c| *c == command).unwrap();
        let mut tui = vec![(KeyCode::F(7), none)];
        tui.extend(std::iter::repeat_n((KeyCode::Down, none), n));
        tui.push((KeyCode::Enter, none));
        (format!("f7 {}enter", "down ".repeat(n)), tui)
    };
    let (allow, commit) = (menu(sql_core::Command::AllowWrites), menu(sql_core::Command::Commit));
    let k = |code| (code, none);
    // (step, GUI keystrokes, terminal keys, the table's rows then)
    let steps: Vec<(&str, String, Keys, &[&str])> = vec![
        ("expanding the schema", "alt-1 right end right".into(), vec![(KeyCode::Char('1'), KeyModifiers::ALT), k(KeyCode::Right), k(KeyCode::End), k(KeyCode::Right)], &["1:a", "2:b", "3:c"]),
        ("opening the table", "down f4".into(), vec![k(KeyCode::Down), k(KeyCode::F(4))], &["1:a", "2:b", "3:c"]),
        ("typing a value", "right enter z enter".into(), vec![k(KeyCode::Right), k(KeyCode::Enter), k(KeyCode::Char('z')), k(KeyCode::Enter)], &["1:a", "2:b", "3:c"]),
        ("NULL and a deleted row", "down n down delete".into(), vec![k(KeyCode::Down), k(KeyCode::Char('n')), k(KeyCode::Down), k(KeyCode::Delete)], &["1:a", "2:b", "3:c"]),
        ("allowing writes", allow.0, allow.1, &["1:a", "2:b", "3:c"]),
        ("applying", "ctrl-s".into(), vec![(KeyCode::Char('s'), KeyModifiers::CONTROL)], &["1:a", "2:b", "3:c"]),
        ("committing", commit.0, commit.1, &["1:az", "2:NULL"]),
    ];
    for (step, keys, terminal, expected) in steps {
        gui.v.simulate_keystrokes(&keys);
        // The schema, the table view's run and a reopening arrive from the database: wait for each.
        let ready = |sql: &Sql| !sql.busy() && (step != "expanding the schema" || sql.panel().rows().iter().any(|r| r.label == "k"));
        gui.until(move |w, _| ready(w.sql()));
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, move |app| ready(&app.sql));
        let t = seen(&tui.sql, tui.editor.session(), &tui_console);
        assert_eq!(gui.seen(), t, "after {step}");
        let g = gui.window.read_with(&gui.v, |w, cx| edits(w.sql(), w.session(cx))).unwrap();
        assert_eq!(g, edits(&tui.sql, tui.editor.session()), "edits after {step}");
        assert_eq!((rows(gui_dir.path()), rows(tui_dir.path())), (expected.iter().map(|r| (*r).to_owned()).collect(), expected.iter().map(|r| (*r).to_owned()).collect()), "after {step}");
        match step {
            "opening the table" => assert!(t.6.as_ref().is_some_and(|p| p.ends_with(".tables/k.sql")) && t.4 == Area::Results, "{t:?}"),
            "NULL and a deleted row" => assert_eq!(g.as_ref().map(|e| e.0.count()), Some(3)),
            "applying" => assert_eq!(t.2.as_deref(), Some("Applied 3 changes to \"k\"; Commit or Rollback ends the transaction")),
            _ => {}
        }
    }
}

#[gpui::test]
fn adding_rows_previewing_filtering_and_the_diagram_end_alike_in_both_adapters(cx: &mut TestAppContext) {
    const SHOP: &str = "create table c(id integer primary key, name text); create table o(id integer primary key, c_id integer references c(id));
        insert into c values (1, 'a'), (2, 'b'), (3, 'c'); insert into o values (1, 1);";
    let space = || {
        let dir = folder(Some(SHOP));
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, "").unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let base = gui_dir.path().to_owned();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), None));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    let rows = |dir: &Path| rusqlite::Connection::open_with_flags(dir.join("a.db"), rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .prepare("select id || ':' || coalesce(name, 'NULL') from c order by id").unwrap().query_map([], |r| r.get::<_, String>(0)).unwrap().map(Result::unwrap).collect::<Vec<_>>();
    let view = |sql: &Sql, session: &Session| sql.results(session).and_then(|r| r.shown()).map(|s| (s.edits.clone(), s.view.clone(), s.order.clone(), s.cursor, s.summary()))
        .map(|(e, v, o, c, summary)| (e, v, o, c, untimed(summary)));

    let none = KeyModifiers::NONE;
    let menu = |command: sql_core::Command| -> (String, Keys) {
        let n = sql_core::MENU.iter().position(|c| *c == command).unwrap();
        let mut tui = vec![(KeyCode::F(7), none)];
        tui.extend(std::iter::repeat_n((KeyCode::Down, none), n));
        tui.push((KeyCode::Enter, none));
        (format!("f7 {}enter", "down ".repeat(n)), tui)
    };
    let (allow, commit, diagram, diagram_again) = (menu(sql_core::Command::AllowWrites), menu(sql_core::Command::Commit), menu(sql_core::Command::SchemaDiagram), menu(sql_core::Command::SchemaDiagram));
    let k = |code| (code, none);
    let shift = |c| (KeyCode::Char(c), KeyModifiers::SHIFT);
    let original: &[&str] = &["1:a", "2:b", "3:c"];
    let after: &[&str] = &["1:a", "2:b", "3:c", "9:NULL", "10:c"];
    // (step, GUI keystrokes, terminal keys, the table's rows then)
    let steps: Vec<(&str, String, Keys, &[&str])> = vec![
        ("expanding the schema", "alt-1 right end right".into(), vec![(KeyCode::Char('1'), KeyModifiers::ALT), k(KeyCode::Right), k(KeyCode::End), k(KeyCode::Right)], original),
        ("opening the table", "down f4".into(), vec![k(KeyCode::Down), k(KeyCode::F(4))], original),
        ("inserting a row", "insert 9 enter".into(), vec![k(KeyCode::Insert), k(KeyCode::Char('9')), k(KeyCode::Enter)], original),
        ("duplicating one", "up shift-d escape".into(), vec![k(KeyCode::Up), shift('D'), k(KeyCode::Esc)], original),
        ("previewing", "shift-p".into(), vec![shift('P')], original),
        ("closing the preview", "escape".into(), vec![k(KeyCode::Esc)], original),
        ("filtering by a value", "up up right =".into(), vec![k(KeyCode::Up), k(KeyCode::Up), k(KeyCode::Right), k(KeyCode::Char('='))], original),
        ("filtering a column by typing", "shift-f backspace b enter".into(), vec![shift('F'), k(KeyCode::Backspace), k(KeyCode::Char('b')), k(KeyCode::Enter)], original),
        ("the grid's menu", "shift-f10".into(), vec![(KeyCode::F(10), KeyModifiers::SHIFT)], original),
        ("clearing the filters from it", "down down down down down down enter".into(), vec![k(KeyCode::Down); 6].into_iter().chain([k(KeyCode::Enter)]).collect(), original),
        ("allowing writes", allow.0, allow.1, original),
        ("applying", "ctrl-s".into(), vec![(KeyCode::Char('s'), KeyModifiers::CONTROL)], original),
        ("committing", commit.0, commit.1, &["1:a", "2:b", "3:c", "9:NULL", "10:c"]),
        ("the diagram", diagram.0, diagram.1, after),
        ("its last table", "end".into(), vec![k(KeyCode::End)], after),
        ("marking its relation", "tab".into(), vec![k(KeyCode::Tab)], after),
        ("going to its other end", "g".into(), vec![k(KeyCode::Char('g'))], after),
        ("hiding its columns", "space".into(), vec![k(KeyCode::Char(' '))], after),
        ("hiding every table's", "c".into(), vec![k(KeyCode::Char('c'))], after),
        ("finding a table", "/ o enter".into(), vec![k(KeyCode::Char('/')), k(KeyCode::Char('o')), k(KeyCode::Enter)], after),
        ("opening it from the diagram", "enter".into(), vec![k(KeyCode::Enter)], after),
        ("the diagram again", diagram_again.0, diagram_again.1, after),
        ("closing it", "escape".into(), vec![k(KeyCode::Esc)], after),
    ];
    // What the core holds of the diagram: the adapters differ only in how they show it.
    let drawn = |sql: &Sql| sql.diagram().map(|d| (d.selected, d.relation, d.collapsed.clone(), d.find.clone(), d.finding, d.at.clone(), d.links.len()));
    for (step, keys, terminal, expected) in steps {
        gui.v.simulate_keystrokes(&keys);
        let ready = |sql: &Sql| !sql.busy() && (step != "expanding the schema" || sql.panel().rows().iter().any(|r| r.label == "c"))
            && (!step.starts_with("the diagram") || sql.diagram().is_some());
        gui.until(move |w, _| ready(w.sql()));
        tui_keys(&mut tui, &terminal);
        settle_until(&mut tui, move |app| ready(&app.sql));
        let t = seen(&tui.sql, tui.editor.session(), &tui_console);
        assert_eq!(gui.seen(), t, "after {step}");
        let g = gui.window.read_with(&gui.v, |w, cx| view(w.sql(), w.session(cx))).unwrap();
        assert_eq!(g, view(&tui.sql, tui.editor.session()), "the table view after {step}");
        let d = drawn(&tui.sql);
        assert_eq!(gui.window.read_with(&gui.v, |w, _| drawn(w.sql())).unwrap(), d, "the diagram after {step}");
        assert_eq!((rows(gui_dir.path()), rows(tui_dir.path())), (expected.iter().map(|r| (*r).to_owned()).collect(), expected.iter().map(|r| (*r).to_owned()).collect()), "after {step}");
        match step {
            "duplicating one" => assert_eq!(g.as_ref().map(|v| v.0.added.len()), Some(2), "{g:?}"),
            "previewing" => assert!(matches!(&t.5, Some(Dialog::Pages { title, .. }) if title == "Pending Changes · 2"), "{t:?}"),
            "filtering by a value" => assert_eq!(g.as_ref().map(|v| v.1.columns.clone().into_iter().collect::<Vec<_>>()), Some(vec![(1, "=c".to_owned())])),
            "filtering a column by typing" => assert_eq!(g.as_ref().map(|v| v.1.columns.get(&1).cloned()), Some(Some("=b".to_owned()))),
            "the grid's menu" => assert!(matches!(t.5, Some(Dialog::GridMenu { .. }))),
            "clearing the filters from it" => assert!(g.as_ref().is_some_and(|v| v.1.columns.is_empty()), "{g:?}"),
            "the diagram" => assert!(matches!(&d, Some((None, None, collapsed, _, false, at, 1)) if collapsed == &[false, false] && at[0].0 < at[1].0), "the referenced table stands left: {d:?}"),
            "marking its relation" => assert!(matches!(&d, Some((Some(1), Some(0), ..))), "{d:?}"),
            "going to its other end" => assert!(matches!(&d, Some((Some(0), None, ..))), "{d:?}"),
            "hiding every table's" => assert!(matches!(&d, Some((_, _, collapsed, ..)) if collapsed == &[true, true]), "{d:?}"),
            "finding a table" => assert!(matches!(&d, Some((Some(1), _, _, find, false, ..)) if find == "o"), "{d:?}"),
            "opening it from the diagram" => assert!(d.is_none() && t.6.as_ref().is_some_and(|p| p.ends_with(".tables/o.sql")), "{t:?}"),
            "the diagram again" => assert!(matches!(&d, Some((Some(1), _, collapsed, find, false, ..)) if collapsed == &[true, true] && find.is_empty()), "{d:?}"),
            "closing it" => assert!(d.is_none(), "{d:?}"),
            _ => {}
        }
    }
}

/// DuckDB DECIMAL sums, with the `duckdb` CLI on PATH (skipped without one), through both adapters' real header
/// clicks and chart toggle: the column sorts by value, keeps its digits, and charts.
#[gpui::test]
fn decimals_sort_by_value_and_chart_alike_in_both_adapters(cx: &mut TestAppContext) {
    let Ok(cli) = sql_core::duckdb::executable(None, Path::new("settings.json")) else { eprintln!("skipped: no duckdb CLI on PATH"); return };
    let text = "select k, sum(amount) as total from (values ('a', 959.00::decimal(10,2)), ('b', 1.37), ('c', 100.01), ('d', 10.96), ('e', 109.60), ('f', 9.59)) v(k, amount) group by k order by k;\n";
    let space = || {
        let dir = folder(None);
        let db = dir.path().join("e.duckdb");
        assert!(std::process::Command::new(&cli).args(["-no-agent", "-init", "/dev/null"]).arg(&db).arg("select 1").status().unwrap().success());
        std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), format!("[[connection]]\nname = \"Numbers\"\nkind = \"duckdb\"\npath = {:?}\n", db.display().to_string())).unwrap();
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, text).unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let base = gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · DuckDB");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    let shown = |sql: &Sql, session: &Session| {
        let s = sql.results(session).and_then(|r| r.shown()).unwrap();
        (s.order.iter().map(|&r| s.rows.rows()[r][1].display().into_owned()).collect::<Vec<_>>(), s.view.sort, s.plot.as_deref().map(|p| (p.kind, p.plotted)))
    };
    gui.v.simulate_keystrokes("ctrl-enter");
    tui_keys(&mut tui, &[(KeyCode::F(9), KeyModifiers::NONE)]);
    gui.settle();
    crate::tests::settle(&mut tui);
    for (step, clicks, expected) in [("ascending", 1, ["1.37", "9.59", "10.96", "100.01", "109.60", "959.00"]),
        ("descending", 1, ["959.00", "109.60", "100.01", "10.96", "9.59", "1.37"])] {
        for _ in 0..clicks {
            gui.v.update(|w, cx| { let _ = w.draw(cx); });
            let at = gui.v.debug_bounds("head-1").expect("the header is drawn").center();
            gui.v.simulate_click(at, gpui::Modifiers::none());
            crate::tests::screen(&mut tui, 100, 30);
            let (x, y) = tui.cells_at.iter().find(|(_, c)| *c == crate::Cell::Head(1)).map(|(r, _)| (r.x, r.y)).expect("the header is drawn");
            tui.handle(crossterm::event::Event::Mouse(crossterm::event::MouseEvent { kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: x, row: y, modifiers: KeyModifiers::NONE }));
        }
        gui.settle();
        let g = gui.window.read_with(&gui.v, |w, cx| shown(w.sql(), w.session(cx))).unwrap();
        let t = shown(&tui.sql, tui.editor.session());
        assert_eq!(g, t, "{step}");
        assert_eq!(t.0, expected, "{step}");
    }
    // A result whose only numbers are decimals charts: the toggle draws its bars.
    let at = gui.v.debug_bounds("view-chart").expect("the toggle is drawn").center();
    gui.v.simulate_click(at, gpui::Modifiers::none());
    crate::tests::screen(&mut tui, 100, 30);
    crate::tests::click_control(&mut tui, &sql_core::Command::ShowChart);
    gui.settle();
    let g = gui.window.read_with(&gui.v, |w, cx| shown(w.sql(), w.session(cx))).unwrap();
    let t = shown(&tui.sql, tui.editor.session());
    assert_eq!(g, t);
    assert_eq!(t.2, Some((sql_core::chart::Kind::Bar, 6)));
}

/// The results pane's height and the chart side bar, changed from each adapter's command menu by the keys, end alike.
#[gpui::test]
fn the_pane_and_chart_bar_menu_commands_end_alike_in_both_adapters(cx: &mut TestAppContext) {
    let text = "select x, x * 2 as twice from t;\n";
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (workspace(text), workspace(text));
    let base = gui_dir.path().to_owned();
    let path = gui_console.clone();
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console.clone()));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    gui.v.simulate_keystrokes("ctrl-enter");
    gui.settle();
    tui_keys(&mut tui, &[(KeyCode::F(9), KeyModifiers::NONE)]);
    settle_until(&mut tui, |app| !app.sql.busy());
    gui.v.simulate_keystrokes("f6 c");
    tui_keys(&mut tui, &[(KeyCode::F(6), KeyModifiers::NONE), (KeyCode::Char('c'), KeyModifiers::NONE)]);
    let menu = |command: sql_core::Command| {
        let at = sql_core::MENU.iter().position(|c| *c == command).unwrap();
        let gui = std::iter::once("f7").chain(std::iter::repeat_n("down", at)).chain(["enter"]).collect::<Vec<_>>().join(" ");
        let tui: Keys = std::iter::once(KeyCode::F(7)).chain(std::iter::repeat_n(KeyCode::Down, at)).chain([KeyCode::Enter]).map(|k| (k, KeyModifiers::NONE)).collect();
        (gui, tui)
    };
    use sql_core::Command::{ResetPane, ShorterPane, TallerPane, ToggleChartBar};
    for command in [TallerPane, TallerPane, ShorterPane, ToggleChartBar, ResetPane, TallerPane] {
        let (keys, terminal) = menu(command.clone());
        gui.v.simulate_keystrokes(&keys);
        gui.v.run_until_parked();
        tui_keys(&mut tui, &terminal);
        let g = gui.window.read_with(&gui.v, |w, _| *w.sql().layout()).unwrap();
        assert_eq!(g, *tui.sql.layout(), "after {command:?}");
    }
    let end = *tui.sql.layout();
    assert_eq!((end.share, end.bar_shown), (Some(sql_core::layout::DEFAULT_SHARE + sql_core::layout::STEP), false));
}

/// What both must agree on of a dashboard: the file's text, its charts' order, places and lines, what is picked, pointed at,
/// selected, over the page, and what stands in the heading.
fn dashed(sql: &Sql, session: &Session) -> impl PartialEq + std::fmt::Debug + use<> {
    let b = sql.board(session).expect("a dashboard");
    let state = session.state();
    let text = state.active().and_then(|t| state.view(t.id())).map(|v| { let s = v.snapshot(); s.copy_range(0..s.len_bytes()).unwrap() });
    let places: Vec<_> = b.slots.iter().map(|s| (s.tile, s.x, s.width, s.height)).collect();
    let lines: Vec<_> = (0..b.cells.len()).map(|i| (b.cells[i].title.clone(), b.line(i), b.cells[i].listed.len())).collect();
    ((text, places, lines), (b.picks.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), b.at, b.selected, b.full, b.editing), (sql.area(), sql.dialog().cloned(), b.commands().to_vec()))
}

#[gpui::test]
fn a_dashboard_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let ((gui_dir, gui_page), (tui_dir, tui_page)) = (crate::tests::dash::shop(), crate::tests::dash::shop());
    let (base, path) = (gui_dir.path().to_owned(), gui_page.clone());
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_page.clone() };
    gui.v.simulate_resize(size(px(1440.0), px(900.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_page.clone()));
    let read = |sql: &Sql, session: &Session| sql.board(session).is_some_and(|b| b.cells.iter().all(|c| c.shown.is_some() && !c.reading));
    gui.until(move |w, cx| read(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| read(&app.sql, app.editor.session()));
    crate::tests::screen(&mut tui, 160, 48);
    use KeyCode as K;
    let (none, shift, ctrl) = (KeyModifiers::NONE, KeyModifiers::SHIFT, KeyModifiers::CONTROL);
    let steps: [(&str, Keys); 32] = [
        ("right", vec![(K::Right, none)]), ("down", vec![(K::Down, none)]), ("home", vec![(K::Home, none)]), ("enter", vec![(K::Enter, none)]), ("right", vec![(K::Right, none)]), ("right", vec![(K::Right, none)]),
        ("space", vec![(K::Char(' '), none)]), ("r", vec![(K::Char('r'), none)]), ("escape", vec![(K::Esc, none)]), ("escape", vec![(K::Esc, none)]),
        ("e", vec![(K::Char('e'), none)]), ("-", vec![(K::Char('-'), none)]), ("shift-down", vec![(K::Down, shift)]), ("+", vec![(K::Char('+'), none)]), (">", vec![(K::Char('>'), none)]), ("b", vec![(K::Char('b'), none)]), ("s", vec![(K::Char('s'), none)]), ("delete", vec![(K::Delete, none)]),
        ("ctrl-z", vec![(K::Char('z'), ctrl)]), ("ctrl-y", vec![(K::Char('y'), ctrl)]), ("ctrl-z", vec![(K::Char('z'), ctrl)]), ("escape", vec![(K::Esc, none)]),
        ("c", vec![(K::Char('c'), none)]), ("down down down enter", vec![(K::Down, none), (K::Down, none), (K::Down, none), (K::Enter, none)]),
        ("e", vec![(K::Char('e'), none)]), ("c", vec![(K::Char('c'), none)]), ("s p a enter r e d enter", "spa\nred\n".chars().map(|c| (if c == '\n' { K::Enter } else { K::Char(c) }, none)).collect()), ("escape escape", vec![(K::Esc, none), (K::Esc, none)]),
        ("t", vec![(K::Char('t'), none)]), ("f6", vec![(K::F(6), none)]), ("t", vec![(K::Char('t'), none)]), ("ctrl-s", vec![(K::Char('s'), ctrl)]),
    ];
    for (n, (gui_key, tui_key)) in steps.into_iter().enumerate() {
        if gui_key.chars().count() == 1 { gui.v.simulate_input(gui_key) } else { gui.v.simulate_keystrokes(gui_key) }
        tui_keys(&mut tui, &tui_key);
        gui.until(move |w, cx| read(w.sql(), w.session(cx)));
        settle_until(&mut tui, move |app| read(&app.sql, app.editor.session()));
        crate::tests::screen(&mut tui, 160, 48);
        let g = gui.window.read_with(&gui.v, |w, cx| format!("{:#?}", dashed(w.sql(), w.session(cx)))).unwrap();
        let t = format!("{:#?}", dashed(&tui.sql, tui.editor.session()));
        assert!(g == t, "after step {n}, {gui_key}:\n{}", g.lines().zip(t.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("GUI {a}\nTUI {b}")).collect::<Vec<_>>().join("\n"));
    }
    gui.settle();
    assert_eq!(std::fs::read(gui_page).unwrap(), std::fs::read(tui_page).unwrap());
}

/// What both must agree on of a comparison: what is counted, matched by and left out, each shown row's cells, and the dialog.
fn diffed(sql: &Sql, session: &Session) -> impl PartialEq + std::fmt::Debug + use<> {
    let s = sql.results(session).and_then(|r| r.shown()).expect("a result");
    let diff = s.diff.as_ref().map(|d| (d.verdict(), s.chips().into_iter().map(|c| (c.label, c.on)).collect::<Vec<_>>()));
    let cells: Vec<Vec<_>> = s.order.iter().map(|&r| (0..s.rows.columns().len()).map(|c| (s.shown_value(r, c).cloned(), s.was(r, c).cloned(), s.mark(r, c))).collect()).collect();
    ((s.title(), diff, cells), (s.cursor, s.view.sort, s.view.filter.clone()), (sql.area(), sql.notice().map(untimed)), sql.checklist(session).map(|c| c.1))
}

#[gpui::test]
fn a_comparison_of_two_results_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    const DATA: &str = "create table old(id integer, city text, total real); insert into old values (1, 'Athens', 1.5), (2, 'Volos', 2), (3, null, 3), (4, 'Chania', 4);
        create table new(id integer, city text, total real); insert into new values (4, 'Chania', 4.001), (3, '', 3), (2, 'Volos', 20), (5, 'Rome', 5);";
    let space = || {
        let dir = folder(Some(DATA));
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, "select * from old;\nselect * from new;\n").unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let (base, path) = (gui_dir.path().to_owned(), gui_console.clone());
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(1100.0), px(900.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    use KeyCode as K;
    let none = KeyModifiers::NONE;
    let typed = |text: &str| text.chars().map(|c| (K::Char(c), none)).collect::<Keys>();
    let steps: Vec<(&str, Keys)> = vec![
        ("ctrl-shift-enter", vec![(K::F(9), KeyModifiers::SHIFT)]), ("f6", vec![(K::F(6), none)]), ("d", typed("d")), ("enter", vec![(K::Enter, none)]),
        ("d", typed("d")), ("d", typed("d")), ("d", typed("d")), ("d", typed("d")), ("d", typed("d")),
        ("right right", vec![(K::Right, none), (K::Right, none)]), ("s", typed("s")), ("down", vec![(K::Down, none)]), ("v", typed("v")), ("escape", vec![(K::Esc, none)]),
        ("m", typed("m")), ("space", typed(" ")), ("end enter", vec![(K::End, none), (K::Enter, none)]), ("m", typed("m")), ("enter end enter", vec![(K::Enter, none), (K::End, none), (K::Enter, none)]), ("k", typed("k")), ("e", typed("e")),
    ];
    for (n, (gui_key, tui_key)) in steps.into_iter().enumerate() {
        if gui_key.chars().count() == 1 { gui.v.simulate_input(gui_key) } else { gui.v.simulate_keystrokes(gui_key) }
        tui_keys(&mut tui, &tui_key);
        gui.settle();
        crate::tests::settle(&mut tui);
        crate::tests::screen(&mut tui, 150, 44);
        let g = gui.window.read_with(&gui.v, |w, cx| format!("{:#?}", diffed(w.sql(), w.session(cx)))).unwrap();
        let t = format!("{:#?}", diffed(&tui.sql, tui.editor.session()));
        assert!(g == t, "after step {n}, {gui_key}:\n{}", g.lines().zip(t.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("GUI {a}\nTUI {b}")).collect::<Vec<_>>().join("\n"));
    }
    // The export is open in both: each its own path, then the same file.
    let file = |sql: &Sql| match sql.dialog() { Some(Dialog::Export(e)) => PathBuf::from(&e.path), other => panic!("{other:?}") };
    let (gui_file, tui_file) = (gui.window.read_with(&gui.v, |w, _| file(w.sql())).unwrap(), file(&tui.sql));
    gui.v.simulate_keystrokes("down down enter");
    tui_keys(&mut tui, &[(K::Down, none), (K::Down, none), (K::Enter, none)]);
    gui.settle();
    crate::tests::settle(&mut tui);
    let text = std::fs::read_to_string(gui_file).unwrap();
    assert_eq!(text.lines().next().map(str::trim_end), Some("change,id,city before,city after,total before,total after"));
    assert_eq!((text.lines().count(), &text), (6, &std::fs::read_to_string(tui_file).unwrap()));
}

/// What both must agree on of a plan: its tab, its steps, what stands out, and what it says on the statement's lines.
fn explained(sql: &Sql, session: &Session) -> impl PartialEq + std::fmt::Debug + use<> {
    let state = session.state();
    let tab = state.active().expect("a file");
    let s = sql.results(session).and_then(|r| r.shown()).expect("a result");
    let cells: Vec<Vec<_>> = s.order.iter().map(|&r| (0..s.rows.columns().len()).map(|c| s.shown_value(r, c).cloned()).collect()).collect();
    ((s.title(), untimed(s.summary()), s.chips().into_iter().map(|c| (c.label, c.on)).collect::<Vec<_>>(), s.lines(9), cells), (s.cursor, s.view.sort), (sql.area(), sql.notice().map(untimed), sql.dialog().is_some()),
        (state.host_notes(tab).to_vec(), state.host_mark(tab), state.selection().map(|s| s.head)))
}

#[gpui::test]
fn a_plan_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    const DATA: &str = "create table o(id integer primary key, c integer, note text); create table c(id integer primary key, name text); create index oc on o(c);";
    let space = || {
        let dir = folder(Some(DATA));
        let console = dir.path().join("data/lenz-sql/consoles/Numbers/console.sql");
        std::fs::create_dir_all(console.parent().unwrap()).unwrap();
        std::fs::write(&console, "select c.name, o.note\nfrom c\njoin o on o.c = c.id\norder by o.note;\n").unwrap();
        (dir, console)
    };
    let ((gui_dir, gui_console), (tui_dir, tui_console)) = (space(), space());
    let (base, path) = (gui_dir.path().to_owned(), gui_console.clone());
    let window = sql_gui::testing::opened(cx, |cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(path)));
    let v = VisualTestContext::from_window(window.into(), cx);
    let mut gui = Gui { window, v, console: gui_console };
    gui.v.simulate_resize(size(px(1100.0), px(900.0)));
    let mut tui = App::new(config(tui_dir.path()));
    tui.editor.0.dispatch(Code::Open(tui_console));
    let connected = |sql: &Sql, session: &Session| session.state().active().is_some_and(|t| t.loaded()) && sql.status(session).starts_with("Numbers · SQLite");
    gui.until(move |w, cx| connected(w.sql(), w.session(cx)));
    settle_until(&mut tui, move |app| connected(&app.sql, app.editor.session()));
    use KeyCode as K;
    let none = KeyModifiers::NONE;
    let typed = |text: &str| text.chars().map(|c| (K::Char(c), none)).collect::<Keys>();
    let steps: Vec<(&str, Keys)> = vec![
        ("explain", vec![]), ("down", vec![(K::Down, none)]), ("g", typed("g")), ("f6", vec![(K::F(6), none)]), ("n", typed("n")), ("m", typed("m")), ("n", typed("n")), ("s", typed("s")), ("s", typed("s")), ("s", typed("s")),
        ("t", typed("t")), ("escape", vec![(K::Esc, none)]), ("end", vec![(K::End, none)]), ("g", typed("g")), ("enter", vec![(K::Enter, none)]), ("ctrl-z", vec![(K::Char('z'), KeyModifiers::CONTROL)]),
    ];
    for (n, (gui_key, tui_key)) in steps.into_iter().enumerate() {
        match gui_key {
            "explain" => {
                let at = sql_core::MENU.iter().position(|c| *c == sql_core::Command::ExplainPlan).unwrap();
                gui.v.simulate_keystrokes(&std::iter::once("f7").chain(std::iter::repeat_n("down", at)).chain(["enter"]).collect::<Vec<_>>().join(" "));
                tui_keys(&mut tui, &std::iter::once(K::F(7)).chain(std::iter::repeat_n(K::Down, at)).chain([K::Enter]).map(|k| (k, none)).collect::<Vec<_>>());
            }
            key if key.chars().count() == 1 => gui.v.simulate_input(key),
            key => gui.v.simulate_keystrokes(key),
        }
        tui_keys(&mut tui, &tui_key);
        let made = |sql: &Sql, session: &Session| !sql.busy() && sql.results(session).and_then(|r| r.shown()).is_some_and(|s| s.plan.is_some() && s.state == sql_core::State::Done);
        gui.until(move |w, cx| made(w.sql(), w.session(cx)));
        settle_until(&mut tui, move |app| made(&app.sql, app.editor.session()));
        crate::tests::screen(&mut tui, 150, 44);
        let g = gui.window.read_with(&gui.v, |w, cx| format!("{:#?}", explained(w.sql(), w.session(cx)))).unwrap();
        let t = format!("{:#?}", explained(&tui.sql, tui.editor.session()));
        assert!(g == t, "after step {n}, {gui_key}:\n{}", g.lines().zip(t.lines()).filter(|(a, b)| a != b).map(|(a, b)| format!("GUI {a}\nTUI {b}")).collect::<Vec<_>>().join("\n"));
    }
}
