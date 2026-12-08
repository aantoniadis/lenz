//! Lenz SQL's text fields in the terminal: keys and the pointer place a caret and a selection, as in Lenz Code's
//! popups; each dialog's other keys stay its own.
use super::*;
use base64::Engine;
use sql_core::Field;

fn form(app: &App) -> sql_core::Form { match app.sql.dialog() { Some(Dialog::Form(f)) => f.clone(), other => panic!("{other:?}") } }
fn name(app: &App) -> String { form(app).value(Field::Name).to_owned() }
fn ctrl(app: &mut App, c: char) { press(app, KeyCode::Char(c), KeyModifiers::CONTROL); }
fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
}
/// What the last copy sent to the terminal's clipboard, if anything.
fn copied(app: &mut App) -> Option<String> {
    let mut out = Vec::new();
    app.editor.0.flush_clipboard(&mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    let encoded = out.strip_prefix("\x1b]52;c;")?.strip_suffix('\x07')?;
    Some(String::from_utf8(base64::engine::general_purpose::STANDARD.decode(encoded).unwrap()).unwrap())
}

#[test]
fn a_form_field_takes_caret_keys_selections_the_clipboard_and_the_pointer() {
    let (_dir, mut app, path) = console("select 1;\n");
    keys(&mut app, &menu_row(&Command::AddConnection));
    type_text(&mut app, "Sals");
    keys(&mut app, &[KeyCode::Left]);
    type_text(&mut app, "e");
    assert_eq!(name(&app), "Sales", "typed at the caret");
    // Shift+Left selects; typing replaces the selection.
    press(&mut app, KeyCode::Left, KeyModifiers::SHIFT);
    type_text(&mut app, "E");
    assert_eq!(name(&app), "SalEs");
    // Home and End; Ctrl+Left and Ctrl+Right move by words.
    keys(&mut app, &[KeyCode::Home]);
    type_text(&mut app, "<");
    keys(&mut app, &[KeyCode::End]);
    type_text(&mut app, "> two");
    press(&mut app, KeyCode::Left, KeyModifiers::CONTROL);
    type_text(&mut app, "_");
    press(&mut app, KeyCode::Right, KeyModifiers::CONTROL);
    type_text(&mut app, "!");
    assert_eq!(name(&app), "<SalEs> _two!");
    // Ctrl+A, Ctrl+C copies; Ctrl+X cuts.
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'c');
    assert_eq!(copied(&mut app).as_deref(), Some("<SalEs> _two!"));
    ctrl(&mut app, 'x');
    assert_eq!((name(&app), copied(&mut app).as_deref()), (String::new(), Some("<SalEs> _two!")));
    // Ctrl+Backspace deletes a word, Delete the character after the caret.
    type_text(&mut app, "one two");
    press(&mut app, KeyCode::Backspace, KeyModifiers::CONTROL);
    keys(&mut app, &[KeyCode::Home, KeyCode::Delete]);
    assert_eq!(name(&app), "ne ");
    // The pointer: a click places the caret, a double click selects a word, a drag selects.
    ctrl(&mut app, 'a');
    type_text(&mut app, "alpha beta gamma");
    let rows = screen(&mut app, 100, 30);
    let at = app.field_at;
    assert!(at.width > 20 && rows[usize::from(at.y)].contains("Name") && rows[usize::from(at.y)].contains("alpha beta gamma"), "{at:?} {rows:#?}");
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), at.x + 6, at.y);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), at.x + 6, at.y);
    type_text(&mut app, "B");
    assert_eq!(name(&app), "alpha Bbeta gamma");
    screen(&mut app, 100, 30);
    for _ in 0..2 {
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), at.x + 1, at.y);
        mouse(&mut app, MouseEventKind::Up(MouseButton::Left), at.x + 1, at.y);
    }
    type_text(&mut app, "A");
    assert_eq!(name(&app), "A Bbeta gamma", "a double click selected the word");
    screen(&mut app, 100, 30);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), at.x + 2, at.y);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), at.x + 7, at.y);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), at.x + 7, at.y);
    type_text(&mut app, "b");
    assert_eq!(name(&app), "A b gamma", "the drag selected Bbeta");
    // The caret and a selection draw at every size; a long name scrolls to its caret.
    press(&mut app, KeyCode::Left, KeyModifiers::SHIFT);
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    // The selection in the theme's text-selection colour inside the field's own background; the cursor at the caret.
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|frame| app.draw(frame)).unwrap();
    let p = **app.editor.session().state().palette();
    let (x, y) = (app.field_at.x + 2, app.field_at.y);
    let buffer = terminal.backend().buffer();
    assert_eq!((buffer[(x, y)].symbol(), buffer[(x, y)].bg, buffer[(x - 1, y)].bg), ("b", Color::from_u32(p.sel_bg), Color::from_u32(p.bg)));
    assert_eq!(terminal.get_cursor_position().unwrap(), ratatui::layout::Position { x, y });
    keys(&mut app, &[KeyCode::End]);
    type_text(&mut app, &"z".repeat(120));
    let rows = screen(&mut app, 60, 20);
    assert!(rows[usize::from(app.field_at.y)].contains(&"z".repeat(30)) && !shows(&rows, "A b"), "scrolled to its end: {rows:#?}");
    keys(&mut app, &[KeyCode::Esc]);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;\n", "no key reached the console");
}

#[test]
fn the_password_shows_dots_moves_its_caret_and_copies_nothing() {
    let (_dir, mut app, _) = console("select 1;\n");
    keys(&mut app, &menu_row(&Command::AddConnection));
    press(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT);
    keys(&mut app, &[KeyCode::Right, KeyCode::Right]);
    // Name, Host, Port, Database, User, the password's source, then the password.
    keys(&mut app, &[KeyCode::Tab; 7]);
    assert_eq!(form(&app).focus, sql_core::Stop::Field(Field::Password));
    type_text(&mut app, "hunter2");
    keys(&mut app, &[KeyCode::Left, KeyCode::Left]);
    type_text(&mut app, "X");
    assert_eq!(form(&app).value(Field::Password), "hunteXr2");
    let rows = screen(&mut app, 100, 30);
    assert!(shows(&rows, "••••••••") && !shows(&rows, "hunte"), "{rows:#?}");
    ctrl(&mut app, 'a');
    ctrl(&mut app, 'c');
    assert_eq!(app.sql.notice(), Some(sql_core::NO_PASSWORD_COPY));
    assert_eq!(copied(&mut app), None);
    ctrl(&mut app, 'x');
    assert_eq!(form(&app).value(Field::Password), "hunteXr2", "Cut takes nothing");
}

#[test]
fn exports_path_historys_filter_and_the_grids_filter_edit_at_their_caret() {
    let (_dir, mut app, path) = console("select 1;");
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('e')]);
    let export = |app: &App| match app.sql.dialog() { Some(Dialog::Export(e)) => (e.path.clone(), e.selected), other => panic!("{other:?}") };
    let (before, _) = export(&app);
    // From the Export row the arrows stay the list's; on the File row they move the path's caret.
    keys(&mut app, &[KeyCode::Up, KeyCode::Up, KeyCode::Up, KeyCode::Home, KeyCode::Right]);
    type_text(&mut app, "x");
    assert_eq!(export(&app), (format!("{}x{}", &before[..1], &before[1..]), 0));
    keys(&mut app, &[KeyCode::End, KeyCode::Left, KeyCode::Left, KeyCode::Left, KeyCode::Left]);
    type_text(&mut app, "-2");
    assert!(export(&app).0.ends_with("console-1-2.csv"), "{:?}", export(&app));
    // A click in the path places its caret.
    screen(&mut app, 100, 30);
    let at = app.field_at;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), at.x, at.y);
    type_text(&mut app, "y");
    assert!(export(&app).0.starts_with("y/x"), "{:?}", export(&app));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Esc]);
    // History's filter takes Left, Right, Home and End; Up and Down stay the list's.
    keys(&mut app, &menu_row(&Command::History));
    type_text(&mut app, "selct");
    keys(&mut app, &[KeyCode::Left, KeyCode::Left]);
    type_text(&mut app, "e");
    keys(&mut app, &[KeyCode::Home, KeyCode::Down]);
    type_text(&mut app, "x");
    assert!(matches!(app.sql.dialog(), Some(Dialog::History { filter, selected: 0 }) if filter == "xselect"), "{:?}", app.sql.dialog());
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    keys(&mut app, &[KeyCode::Esc]);
    // The grid's filter: typed at its caret, kept with Enter.
    assert_eq!(app.sql.area(), Area::Results);
    keys(&mut app, &[KeyCode::Char('/'), KeyCode::Char('1'), KeyCode::Char('3'), KeyCode::Left, KeyCode::Char('2')]);
    assert_eq!(app.sql.filtering(app.editor.session()), Some("123"));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    let rows = screen(&mut app, 100, 30);
    assert!(rows[usize::from(app.field_at.y)].contains("filter: 123"), "{rows:#?}");
    keys(&mut app, &[KeyCode::Enter]);
    assert_eq!(app.sql.results(app.editor.session()).unwrap().statements[0].view.filter, "123");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}
