//! One scenario replayed through both adapters' real input mapping: the core state and the notebook file after each
//! step must match.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use gpui::{TestAppContext, VisualTestContext, px, size};
use sql_core::{Dialog, State};

use crate::tests::{NUMBERS, config, folder, settle};

/// What both adapters must agree on: the dialog, the notice, where keys go, the filter being typed, the focused cell,
/// each cell's text and its results' states, row counts, sort, filter and selected value.
type Seen = (Option<Dialog>, Option<String>, (sql_core::Area, Option<String>), usize, Vec<(String, Vec<(State, usize, Option<(usize, bool)>, String, (usize, usize))>)>);

fn seen(sql: &sql_core::Sql, editor: &code_core::session::Session) -> Seen {
    let cells = sql.book().cells().iter().enumerate().map(|(i, c)| {
        let results = c.results.iter().map(|s| (s.state.clone(), s.rows.len(), s.view.sort, s.view.filter.clone(), s.cursor)).collect();
        (sql.cell_text(i, editor).to_string(), results)
    }).collect();
    (sql.dialog().cloned(), sql.notice().map(str::to_owned), (sql.area(), sql.filtering().map(str::to_owned)), sql.book().focused(), cells)
}

#[gpui::test]
fn a_notebook_session_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let text = "-- %%\nselect x, label from t order by x;\n-- %% md\n# Notes\n";
    let (gui_dir, tui_dir) = (folder(Some(text), Some(NUMBERS)), folder(Some(text), Some(NUMBERS)));
    let (base, notebook) = (gui_dir.path().to_owned(), gui_dir.path().join("notes.sql"));
    let window = cx.update(|cx| sql_gui::open_window(cx, move |_| config(&base), Default::default(), Some(notebook))).unwrap();
    let mut v = VisualTestContext::from_window(window.into(), cx);
    v.simulate_resize(size(px(900.0), px(700.0)));
    let mut tui = crate::App::new(config(tui_dir.path()), Some(tui_dir.path().join("notes.sql")));
    let connect = sql_core::MENU.iter().position(|c| *c == sql_core::Command::Connect).unwrap();
    // (GUI keystrokes, terminal keys)
    let mut steps: Vec<(String, Vec<(KeyCode, KeyModifiers)>)> = vec![("f10".into(), vec![(KeyCode::F(10), KeyModifiers::NONE)])];
    for _ in 0..connect { steps.push(("down".into(), vec![(KeyCode::Down, KeyModifiers::NONE)])); }
    let none = KeyModifiers::NONE;
    steps.extend([
        ("enter enter".to_owned(), vec![(KeyCode::Enter, none), (KeyCode::Enter, none)]),
        ("f5".into(), vec![(KeyCode::F(5), none)]),
        ("shift-f5".into(), vec![(KeyCode::F(5), KeyModifiers::SHIFT)]),
        ("f6 down right".into(), vec![(KeyCode::F(6), none), (KeyCode::Down, none), (KeyCode::Right, none)]),
        ("s s".into(), vec![(KeyCode::Char('s'), none), (KeyCode::Char('s'), none)]),
        ("/ o".into(), vec![(KeyCode::Char('/'), none), (KeyCode::Char('o'), none)]),
        ("enter".into(), vec![(KeyCode::Enter, none)]),
        ("home enter".into(), vec![(KeyCode::Home, none), (KeyCode::Enter, none)]),
        ("escape escape".into(), vec![(KeyCode::Esc, none), (KeyCode::Esc, none)]),
        ("alt-down".into(), vec![(KeyCode::Down, KeyModifiers::ALT)]),
        ("x".into(), vec![(KeyCode::Char('x'), none)]),
        ("alt-up".into(), vec![(KeyCode::Up, KeyModifiers::ALT)]),
        ("f10 escape".into(), vec![(KeyCode::F(10), none), (KeyCode::Esc, none)]),
        ("ctrl-s".into(), vec![(KeyCode::Char('s'), KeyModifiers::CONTROL)]),
        // Before this step another program rewrites both files: neither adapter overwrites them.
        ("alt-down y ctrl-s".into(), vec![(KeyCode::Down, KeyModifiers::ALT), (KeyCode::Char('y'), none), (KeyCode::Char('s'), KeyModifiers::CONTROL)]),
    ]);
    let saved = "-- %%\nselect x, label from t order by x;\n-- %% md\nx# Notes\n";
    let files = || [gui_dir.path(), tui_dir.path()].map(|d| std::fs::read_to_string(d.join("notes.sql")).unwrap());
    for (keystrokes, keys) in &steps {
        if keystrokes.starts_with("alt-down y") {
            assert_eq!(files(), [saved, saved], "Save wrote the edited cell alike");
            for d in [gui_dir.path(), tui_dir.path()] { std::fs::write(d.join("notes.sql"), "changed elsewhere\n").unwrap(); }
        }
        v.simulate_keystrokes(keystrokes);
        for &(code, modifiers) in keys { tui.key(KeyEvent::new(code, modifiers)); }
        // Replies from both databases, then the state each adapter shows.
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            v.run_until_parked();
            window.update(&mut v, |w, _, cx| w.poll(cx)).unwrap();
            settle(&mut tui);
            if !window.read_with(&v, |w, _| w.sql().busy()).unwrap() { break; }
            assert!(std::time::Instant::now() < until);
        }
        v.update(|w, cx| { let _ = w.draw(cx); });
        let gui = window.read_with(&v, |w, cx| seen(w.sql(), w.session(cx))).unwrap();
        // Times and folders differ between the runs; the rest must not.
        let strip = |mut s: Seen, dir: &std::path::Path| {
            s.1 = s.1.map(|n| n.replace(&dir.display().to_string(), "<dir>").split(" in ").next().unwrap_or_default().to_owned());
            s
        };
        assert_eq!(strip(gui, gui_dir.path()), strip(seen(&tui.sql, &tui.editor), tui_dir.path()), "after {keystrokes}");
        let [gui, tui] = files();
        assert_eq!(gui, tui, "after {keystrokes}");
    }
    assert_eq!(files(), ["changed elsewhere\n", "changed elsewhere\n"]);
    assert!(window.read_with(&v, |w, _| w.sql().notice().is_some_and(|n| n.contains("changed on disk"))).unwrap());
}
