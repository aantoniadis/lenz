//! The hosted pane: one buffer of a host's session drawn in the area the host gives, without an [`App`], a tab
//! strip, breadcrumbs or a status bar.
use super::Pane;
use code_core::session::{Command, Session};
use ratatui::{buffer::Buffer, layout::Rect};
use std::time::{Duration, Instant};

/// Draws until the session asks for no further draw (its layout work is done), applying background results.
fn draw(session: &mut Session, pane: &mut Pane, buf: &mut Buffer, area: Rect) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while pane.draw(session, buf, area) | {
        let mut applied = false;
        while let Ok(done) = session.completions().try_recv() { session.dispatch(done); applied = true; }
        applied
    } {
        assert!(Instant::now() < deadline, "the pane never settled");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn rows(buf: &Buffer, area: Rect) -> Vec<String> {
    (area.top()..area.bottom()).map(|y| (area.left()..area.right()).map(|x| buf[(x, y)].symbol()).collect()).collect()
}

#[test]
fn a_hosted_pane_draws_one_buffer_at_the_requested_height() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::with_text_input(crate::app::tests::config(dir.path()), true);
    let text = (1..=12).map(|n| format!("SELECT {n};\n")).collect::<String>() + &"x".repeat(200);
    session.dispatch(Command::NewHostBuffer { name: "Cell 1".into(), language: Some(lenz_content::highlight::Language::Sql), text });
    let mut pane = Pane::default();
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 12));
    let untouched = buf[(0, 0)].clone();

    let area = Rect::new(5, 2, 40, 3);
    draw(&mut session, &mut pane, &mut buf, area);
    assert_eq!(session.state().text_size(0).map(|s| s.1), Some(3));
    let shown = rows(&buf, area);
    assert!(shown[0].contains("SELECT 1;") && shown[2].contains("SELECT 3;"), "{shown:#?}");
    assert!(shown.iter().all(|row| !row.contains("Cell 1")), "no tab strip: {shown:#?}");
    assert_eq!(buf[(0, 0)], untouched, "nothing is drawn outside the area");
    assert_eq!(buf[(5, 5)], untouched);

    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 12));
    let area = Rect::new(0, 0, 40, 1);
    draw(&mut session, &mut pane, &mut buf, area);
    assert_eq!(session.state().text_size(0).map(|s| s.1), Some(1));
    assert!(rows(&buf, area)[0].contains("SELECT 1;"));
    draw(&mut session, &mut pane, &mut buf, Rect::new(0, 0, 40, 0));
    assert_eq!(session.state().text_size(0).map(|s| s.1), Some(0));

    session.dispatch(Command::SetSoftWrap(true));
    session.dispatch(Command::Scroll(12));
    let mut buf = Buffer::empty(Rect::new(0, 0, 60, 12));
    let area = Rect::new(0, 0, 20, 4);
    draw(&mut session, &mut pane, &mut buf, area);
    let (cols, height) = session.state().text_size(0).unwrap();
    assert!(cols < 20 && height == 4, "{cols} × {height}");
    let shown = rows(&buf, area);
    assert!(shown.iter().filter(|row| row.contains("xxxx")).count() >= 2, "the long line wraps in the narrow pane: {shown:#?}");
}

#[test]
fn an_empty_hosted_pane_draws_only_its_background() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::with_text_input(crate::app::tests::config(dir.path()), true);
    let mut pane = Pane::default();
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 6));
    let area = Rect::new(2, 1, 30, 4);
    draw(&mut session, &mut pane, &mut buf, area);
    assert!(rows(&buf, area).iter().all(|row| row.trim().is_empty()), "{:#?}", rows(&buf, area));
}

#[test]
fn a_hosted_pane_takes_editing_keys_and_leaves_code_commands_to_the_host() {
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let dir = tempfile::tempdir().unwrap();
    let mut session = Session::with_text_input(crate::app::tests::config(dir.path()), true);
    session.dispatch(Command::NewHostBuffer { name: "Cell 1".into(), language: Some(lenz_content::highlight::Language::Sql), text: "SELECT 1".into() });
    let tab = session.state().active().unwrap().id();
    let mut pane = Pane::default();
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 5));
    draw(&mut session, &mut pane, &mut buf, Rect::new(0, 0, 40, 5));
    let text = |s: &Session| s.state().current_source().and_then(|d| d.copy_range(0..d.len_bytes())).unwrap_or_default();
    let key = |code, modifiers| KeyEvent::new(code, modifiers);
    assert!(pane.key(&mut session, key(KeyCode::End, KeyModifiers::CONTROL)).is_some());
    for c in "0;".chars() { assert!(pane.key(&mut session, key(KeyCode::Char(c), KeyModifiers::NONE)).is_some()); }
    pane.key(&mut session, key(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(text(&session), "SELECT 10;\n");
    pane.key(&mut session, key(KeyCode::Backspace, KeyModifiers::NONE));
    pane.key(&mut session, key(KeyCode::Left, KeyModifiers::SHIFT));
    let copied = pane.key(&mut session, key(KeyCode::Char('c'), KeyModifiers::CONTROL)).and_then(|e| e.copy);
    assert_eq!(copied.as_deref(), Some(";"));
    assert!(pane.paste(&mut session, "\nSELECT 2;").is_some());
    assert_eq!(text(&session), "SELECT 10\nSELECT 2;");
    pane.key(&mut session, key(KeyCode::Char('z'), KeyModifiers::CONTROL));
    assert_eq!(text(&session), "SELECT 10;", "Undo goes back one step in this buffer");
    // Find File (Ctrl+P) would open a file tab in the host's session: the pane leaves it to the host.
    assert!(pane.key(&mut session, key(KeyCode::Char('p'), KeyModifiers::CONTROL)).is_none());
    assert!(pane.key(&mut session, key(KeyCode::F(10), KeyModifiers::NONE)).is_none(), "the host's command menu key");
    assert_eq!(session.state().tabs().len(), 1);
    assert_eq!(session.state().active().unwrap().id(), tab);
}
