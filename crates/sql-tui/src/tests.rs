use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};
use sql_core::{Config, Dialog, Effect};

use crate::App;

fn app() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let config = Config {
        themes: lenz_content::theme::ThemePaths::shared_under(&dir.path().join("config"), &dir.path().join("state")),
        overrides: Default::default(),
        dark: true,
        connections: Some(dir.path().join("config/lenz-sql/connections.toml")),
    };
    (dir, App::new(config))
}

fn press(app: &mut App, code: KeyCode, modifiers: KeyModifiers) -> Option<Effect> {
    app.key(KeyEvent::new(code, modifiers))
}

fn keys(app: &mut App, codes: &[KeyCode]) {
    for &code in codes { press(app, code, KeyModifiers::NONE); }
}

/// The screen's text, one string per row.
fn screen(app: &mut App, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height).map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect()).collect()
}

fn shows(rows: &[String], text: &str) -> bool {
    rows.iter().any(|row| row.contains(text))
}

const SIZES: &[(u16, u16)] = &[(0, 0), (1, 1), (2, 1), (5, 2), (12, 3), (20, 5), (30, 8), (80, 24)];

#[test]
fn the_empty_state_names_the_connection_list_at_every_size() {
    let (dir, mut app) = app();
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 24);
    assert!(shows(&rows, "Lenz SQL"), "{rows:#?}");
    assert!(shows(&rows, "No connections yet"), "{rows:#?}");
    assert!(shows(&rows, &dir.path().join("config/lenz-sql/connections.toml").display().to_string()), "{rows:#?}");
    assert!(shows(&rows, "F10 Commands"), "{rows:#?}");
}

#[test]
fn the_command_menu_shows_disabled_reasons_and_runs_about_then_escape_dismisses() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10)]);
    assert_eq!(app.sql.dialog(), Some(Dialog::Commands { selected: 0 }));
    let rows = screen(&mut app, 80, 24);
    assert!(shows(&rows, "Connect"), "{rows:#?}");
    assert!(shows(&rows, "No connections yet"), "the disabled row says why: {rows:#?}");
    assert!(shows(&rows, "About Lenz SQL"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // Enter on the disabled row keeps the menu; End, Up chooses About.
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(Dialog::Commands { selected: 0 }));
    keys(&mut app, &[KeyCode::End, KeyCode::Up, KeyCode::Enter]);
    assert_eq!(app.sql.dialog(), Some(Dialog::About));
    let rows = screen(&mut app, 80, 24);
    assert!(shows(&rows, "About Lenz SQL") && shows(&rows, env!("CARGO_PKG_VERSION")), "{rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
}

#[test]
fn the_command_menu_wraps_disabled_reasons_and_keeps_the_selection_in_a_short_box() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10)]);
    let rows = screen(&mut app, 24, 14);
    let text: String = rows.concat().replace([' ', '│'], "");
    assert!(text.contains("Connect—Noconnectionsyet:addonetoconnections.toml"), "the whole reason is shown: {rows:#?}");
    keys(&mut app, &[KeyCode::End]);
    assert!(shows(&screen(&mut app, 24, 4), "Quit"), "the selected last row is in view");
    keys(&mut app, &[KeyCode::Home]);
    assert!(shows(&screen(&mut app, 24, 4), "Connect"), "the selected first row is in view");
}

#[test]
fn about_scrolls_in_a_tiny_terminal_and_closes_from_a_scrolled_position() {
    let (_dir, mut app) = app();
    keys(&mut app, &[KeyCode::F(10), KeyCode::End, KeyCode::Up, KeyCode::Enter]);
    let top = screen(&mut app, 16, 5);
    keys(&mut app, &[KeyCode::End]);
    let end = screen(&mut app, 16, 5);
    assert_ne!(top, end, "End scrolls a dialog taller than the terminal");
    keys(&mut app, &[KeyCode::End, KeyCode::End, KeyCode::Up]);
    let up = screen(&mut app, 16, 5);
    assert_ne!(up, end, "Up after End moves at once: the scroll was clamped to the last page");
    // A larger terminal shows it all from the top.
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "Version") && shows(&rows, "Project"), "{rows:#?}");
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::PageDown, KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    assert!(shows(&screen(&mut app, 100, 24), "No connections yet"));
}

#[test]
fn reload_and_quit_work_without_a_connection_and_a_dialog_holds_the_keys() {
    let (_dir, mut app) = app();
    assert_eq!(press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL), Some(Effect::None));
    assert!(shows(&screen(&mut app, 80, 24), "Reloaded: no connections"));
    keys(&mut app, &[KeyCode::F(10), KeyCode::Down, KeyCode::Down]);
    // Reload's key is held by the menu: it neither reloads nor moves the selection.
    press(&mut app, KeyCode::Char('r'), KeyModifiers::CONTROL);
    assert_eq!(app.sql.dialog(), Some(Dialog::Commands { selected: 2 }));
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(app.sql.dialog(), None);
    // A key release (the enhanced keyboard protocol reports them) does nothing.
    assert_eq!(app.key(KeyEvent::new_with_kind(KeyCode::F(10), KeyModifiers::NONE, KeyEventKind::Release)), None);
    assert_eq!(app.sql.dialog(), None);
    assert_eq!(press(&mut app, KeyCode::Char('q'), KeyModifiers::CONTROL), Some(Effect::Quit));
}
