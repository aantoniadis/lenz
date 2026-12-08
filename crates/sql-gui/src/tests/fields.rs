//! Lenz SQL's text fields in the window: keys, the clipboard and the pointer place a caret and a selection, as in
//! Lenz Code's popups; each dialog's other keys stay its own.
use super::*;
use sql_core::Field;

fn name(f: &mut Fixture) -> String { form(f).value(Field::Name).to_owned() }
fn clipboard(f: &mut Fixture) -> Option<String> { f.v.read_from_clipboard().and_then(|item| item.text()) }

/// The point `cells` character cells into the drawn text field `selector`, a tenth of a cell past the boundary.
fn cell(f: &mut Fixture, selector: &'static str, cells: f32) -> gpui::Point<gpui::Pixels> {
    draw(&mut f.v);
    let bounds = f.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"));
    let char_w = read(f, |w, _| lenz_gpui::cell_w(w.font_size));
    point(bounds.origin.x + px(char_w * (cells + 0.1)), bounds.center().y)
}

fn press(f: &mut Fixture, at: gpui::Point<gpui::Pixels>, clicks: usize) {
    f.v.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count: clicks, first_mouse: false });
    f.v.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: at, modifiers: Modifiers::none(), click_count: clicks });
}

#[gpui::test]
fn a_form_field_takes_caret_keys_selections_the_clipboard_and_the_pointer(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    menu(&mut f, &Command::AddConnection);
    f.v.simulate_keystrokes("s a l s left e");
    assert_eq!(name(&mut f), "sales", "typed at the caret");
    // Shift+Left selects; typing replaces the selection.
    f.v.simulate_keystrokes("shift-left y");
    assert_eq!(name(&mut f), "salys");
    // Home and End; Ctrl+Left and Ctrl+Right move by words.
    f.v.simulate_keystrokes("home q end w space t w o ctrl-left u ctrl-right k");
    assert_eq!(name(&mut f), "qsalysw utwok");
    // Ctrl+A, Ctrl+C copies; Ctrl+X cuts; Ctrl+V pastes several lines on one.
    f.v.simulate_keystrokes("ctrl-a ctrl-c");
    assert_eq!(clipboard(&mut f).as_deref(), Some("qsalysw utwok"));
    f.v.simulate_keystrokes("ctrl-x");
    assert_eq!((name(&mut f), clipboard(&mut f).as_deref()), (String::new(), Some("qsalysw utwok")));
    f.v.write_to_clipboard(gpui::ClipboardItem::new_string("a\nb".into()));
    f.v.simulate_keystrokes("ctrl-v left");
    f.v.simulate_keystrokes("ctrl-v");
    assert_eq!(name(&mut f), "aabb");
    // Ctrl+Backspace deletes a word, Delete the character after the caret.
    f.v.simulate_keystrokes("ctrl-a o n e space t w o ctrl-backspace home delete");
    assert_eq!(name(&mut f), "ne ");
    // The pointer: a click places the caret, a double click selects a word, a drag selects.
    f.v.simulate_keystrokes("ctrl-a a l p h a space b e t a space g a m m a");
    let at = cell(&mut f, "text-name", 6.0);
    press(&mut f, at, 1);
    f.v.simulate_keystrokes("b");
    assert_eq!(name(&mut f), "alpha bbeta gamma");
    let at = cell(&mut f, "text-name", 1.0);
    press(&mut f, at, 1);
    press(&mut f, at, 2);
    f.v.simulate_keystrokes("a");
    assert_eq!(name(&mut f), "a bbeta gamma", "a double click selected the word");
    let (from, to) = (cell(&mut f, "text-name", 2.0), cell(&mut f, "text-name", 7.0));
    f.v.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    f.v.simulate_keystrokes("b");
    assert_eq!(name(&mut f), "a b gamma", "the drag selected bbeta");
    // A click in another field focuses it with its caret there; the first keeps its text.
    f.v.simulate_keystrokes("tab d b");
    let at = cell(&mut f, "text-name", 1.0);
    press(&mut f, at, 1);
    assert_eq!(form(&mut f).focus, sql_core::Stop::Field(Field::Name));
    f.v.simulate_keystrokes("z");
    assert_eq!((name(&mut f), form(&mut f).value(Field::Path).to_owned()), ("az b gamma".to_owned(), "db".to_owned()));
    // The password: dots, its caret among them, and nothing copied.
    click(&mut f, "kind-postgresql");
    click(&mut f, "field-password");
    f.v.simulate_keystrokes("h u n t e r 2 left left x");
    assert_eq!(form(&mut f).value(Field::Password), "huntexr2");
    f.v.simulate_keystrokes("ctrl-a ctrl-c ctrl-x");
    assert_eq!(read(&mut f, |w, _| w.sql.notice().map(str::to_owned)).as_deref(), Some(sql_core::NO_PASSWORD_COPY));
    assert_eq!((form(&mut f).value(Field::Password), clipboard(&mut f).as_deref()), ("huntexr2", Some("a\nb")));
    // Narrow windows still draw a field and its caret.
    for (w, h) in [(240.0, 160.0), (80.0, 40.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
    f.v.simulate_keystrokes("escape");
    assert_eq!(dialog(&mut f), None);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;", "no key reached the console");
}

#[gpui::test]
fn exports_path_historys_filter_and_the_grids_filter_edit_at_their_caret(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    let path = console(&mut f, "select 1;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    menu(&mut f, &Command::ExportResult);
    let export = |f: &mut Fixture| match dialog(f) { Some(Dialog::Export(e)) => (e.path, e.selected), other => panic!("{other:?}") };
    let (before, _) = export(&mut f);
    // From the Export row the arrows stay the list's; on the File row they move the path's caret.
    f.v.simulate_keystrokes("up up up home right x");
    assert_eq!(export(&mut f), (format!("{}x{}", &before[..1], &before[1..]), 0));
    // A click in the path places its caret, from any row.
    f.v.simulate_keystrokes("down down");
    let at = cell(&mut f, "text-export", 0.0);
    press(&mut f, at, 1);
    f.v.simulate_keystrokes("y");
    assert_eq!(export(&mut f), (format!("y{}x{}", &before[..1], &before[1..]), 0));
    f.v.simulate_keystrokes("escape");
    // History's filter takes Left, Right, Home and End; Up and Down stay the list's.
    menu(&mut f, &Command::History);
    f.v.simulate_keystrokes("s e l c t left left e home down x");
    assert!(matches!(dialog(&mut f), Some(Dialog::History { filter, selected: 0 }) if filter == "xselect"), "{:?}", dialog(&mut f));
    f.v.simulate_keystrokes("escape");
    // The grid's filter: typed at its caret, kept with Enter.
    click(&mut f, "value-0-0");
    f.v.simulate_keystrokes("/ 1 3 left 2");
    assert_eq!(read(&mut f, |w, cx| w.sql.filtering(w.session(cx)).map(str::to_owned)).as_deref(), Some("123"));
    assert!(f.v.debug_bounds("text-filter").is_some());
    f.v.simulate_keystrokes("enter");
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).unwrap().statements[0].view.filter.clone()), "123");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;");
}
