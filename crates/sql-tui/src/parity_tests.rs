//! One scenario replayed through both adapters' real input mapping: the core state after each step must match.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use gpui::{TestAppContext, VisualTestContext, px, size};
use sql_core::{Config, Dialog};

fn config(dir: &std::path::Path) -> Config {
    Config {
        themes: lenz_content::theme::ThemePaths::shared_under(&dir.join("config"), &dir.join("state")),
        overrides: Default::default(),
        dark: true,
        connections: Some(dir.join("config/lenz-sql/connections.toml")),
    }
}

#[gpui::test]
fn the_empty_state_scenario_ends_alike_in_both_adapters(cx: &mut TestAppContext) {
    let (gui_dir, tui_dir) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let base = gui_dir.path().to_owned();
    let window = cx.update(|cx| sql_gui::open_window(cx, move |_| config(&base), Default::default())).unwrap();
    let mut v = VisualTestContext::from_window(window.into(), cx);
    v.simulate_resize(size(px(320.0), px(200.0)));
    let mut tui = crate::App::new(config(tui_dir.path()));
    // (GUI keystroke, terminal key)
    let steps: &[(&str, KeyCode, KeyModifiers)] = &[
        ("ctrl-r", KeyCode::Char('r'), KeyModifiers::CONTROL),
        ("f10", KeyCode::F(10), KeyModifiers::NONE),
        ("enter", KeyCode::Enter, KeyModifiers::NONE),
        ("ctrl-r", KeyCode::Char('r'), KeyModifiers::CONTROL),
        ("down", KeyCode::Down, KeyModifiers::NONE),
        ("end", KeyCode::End, KeyModifiers::NONE),
        ("up", KeyCode::Up, KeyModifiers::NONE),
        ("enter", KeyCode::Enter, KeyModifiers::NONE),
        ("end", KeyCode::End, KeyModifiers::NONE),
        ("f10", KeyCode::F(10), KeyModifiers::NONE),
        ("escape", KeyCode::Esc, KeyModifiers::NONE),
        ("escape", KeyCode::Esc, KeyModifiers::NONE),
        ("f10", KeyCode::F(10), KeyModifiers::NONE),
        ("escape", KeyCode::Esc, KeyModifiers::NONE),
    ];
    let mut dialogs = Vec::new();
    for &(keystroke, code, modifiers) in steps {
        v.simulate_keystrokes(keystroke);
        v.update(|w, cx| { let _ = w.draw(cx); });
        tui.key(KeyEvent::new(code, modifiers));
        let gui = window.read_with(&v, |w, _| (w.sql().dialog(), w.sql().notice().map(str::to_owned))).unwrap();
        assert_eq!(gui, (tui.sql.dialog(), tui.sql.notice().map(str::to_owned)), "after {keystroke}");
        dialogs.push(gui.0);
    }
    assert!(dialogs.contains(&Some(Dialog::About)), "the scenario reached About: {dialogs:?}");
    assert_eq!(dialogs.last(), Some(&None));
}
