//! The find widget's buttons, clicked where they are drawn, and the keys their tooltips name.
use super::*;
use lenz_content::find::FindOption;
use code_core::keymap::KeymapPreset;

fn find_box(v: &VisualTestContext, f: &Fixture) -> FindBox {
    f.view.read_with(v, |r, _| r.find_box(&r.panes[0]).unwrap())
}

fn click(v: &mut VisualTestContext, f: &Fixture, control: FindControl) {
    draw(v);
    let at = find_box(v, f).control(control).unwrap_or_else(|| panic!("{control:?} is drawn"));
    v.simulate_click(at.center(), Modifiers::default());
}

fn text(v: &VisualTestContext, f: &Fixture) -> String {
    f.view.read_with(v, |r, _| r.session().state().current_source().map(|d| d.copy_range(0..d.len_bytes()).unwrap()).unwrap())
}

fn opened(cx: &mut TestAppContext, f: &Fixture, keys: &str) -> VisualTestContext {
    settle(cx, f, |v| v.session().state().current_source().is_some());
    let mut v = visual(cx, f);
    f.view.update(&mut v, |view, _| view.enable_draft_input_for_test());
    v.simulate_resize(size(px(900.0), px(400.0)));
    v.simulate_keystrokes(keys);
    drop(v);
    settle(cx, f, find_settled);
    let mut v = visual(cx, f);
    draw(&mut v);
    v
}

#[gpui::test]
fn every_find_button_runs_its_command_when_clicked(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"foo Foo\nfoo\n")));
    let mut v = opened(cx, &f, "ctrl-f f o o");
    assert_eq!(find_counter(&v, &f), "1 of 3");
    click(&mut v, &f, FindControl::Next);
    assert_eq!(find_counter(&v, &f), "2 of 3");
    click(&mut v, &f, FindControl::Previous);
    assert_eq!(find_counter(&v, &f), "1 of 3");
    for option in FindOption::ALL {
        click(&mut v, &f, FindControl::Option(option));
        drop(v);
        settle(cx, &f, find_settled);
        v = visual(cx, &f);
        click(&mut v, &f, FindControl::Option(option));
        drop(v);
        settle(cx, &f, find_settled);
        v = visual(cx, &f);
    }
    click(&mut v, &f, FindControl::Option(FindOption::Case));
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert!(f.view.read_with(&v, |r, _| r.session().find_options().case));
    assert_eq!(find_counter(&v, &f), "1 of 2");
    assert!(find_box(&v, &f).on[0], "Match Case is drawn on");
    // The chevron opens the replace row and gives it the keys; Preserve Case, Replace and Replace All are its buttons.
    click(&mut v, &f, FindControl::ToggleReplace);
    draw(&mut v);
    let b = find_box(&v, &f);
    assert!(b.replace_open && b.replace_focused && b.replace_row.size.height > px(0.0));
    v.simulate_keystrokes("b a r");
    click(&mut v, &f, FindControl::PreserveCase);
    assert!(f.view.read_with(&v, |r, _| r.session().preserve_case()));
    click(&mut v, &f, FindControl::Replace);
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert_eq!(text(&v, &f), "bar Foo\nfoo\n");
    click(&mut v, &f, FindControl::Option(FindOption::Case));
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    click(&mut v, &f, FindControl::ReplaceAll);
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert_eq!(text(&v, &f), "bar Bar\nbar\n", "Preserve Case keeps Foo's capital");
    // The chevron again closes the row; × closes the find.
    click(&mut v, &f, FindControl::ToggleReplace);
    assert!(!f.view.read_with(&v, |r, _| r.session().replace_open()));
    click(&mut v, &f, FindControl::Close);
    assert!(f.view.read_with(&v, |r, _| r.session().state().active().unwrap().find().is_none()));
    assert_eq!(std::fs::read(f.dir.path().join("a.rs")).unwrap(), b"foo Foo\nfoo\n", "nothing is written");
}

#[gpui::test]
fn find_in_selection_is_a_toggle_button_limited_to_the_selection_find_opened_from(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"foo\nfoo foo\nfoo\n")));
    settle(cx, &f, |v| v.session().state().current_source().is_some());
    f.view.update(cx, |r, cx| r.dispatch(Command::Select(code_core::session::Selection { anchor: 4, head: 15 }), cx));
    let mut v = opened(cx, &f, "ctrl-f f o o");
    let disabled = |v: &VisualTestContext| find_box(v, &f).disabled.contains(&FindControl::InSelection);
    assert!(!disabled(&v), "a selection was there when the find opened");
    click(&mut v, &f, FindControl::InSelection);
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    draw(&mut v);
    assert_eq!(find_box(&v, &f).in_selection, Some(true));
    assert_eq!(find_counter(&v, &f), "1 of 3", "the three inside the multi-line selection");
    click(&mut v, &f, FindControl::InSelection);
    drop(v);
    settle(cx, &f, find_settled);
    let v = visual(cx, &f);
    assert!(find_counter(&v, &f).ends_with(" of 4"), "{}", find_counter(&v, &f));
}

#[gpui::test]
fn a_hovered_button_shows_its_tooltip_and_the_keys_it_names_run_it(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"foo foo\nfoo foo\n")));
    let mut v = opened(cx, &f, "ctrl-f f o o");
    let hover = |v: &mut VisualTestContext, control: FindControl| {
        draw(v);
        let at = find_box(v, &f).control(control).unwrap();
        v.simulate_mouse_move(at.center(), None, Modifiers::default());
        draw(v);
        find_box(v, &f).tooltip.unwrap_or_default()
    };
    // IntelliJ, then VS Code: each tooltip names its keys, and those keys do what the button does.
    assert_eq!(hover(&mut v, FindControl::Next), "Next Match (Enter, F3)");
    assert_eq!(hover(&mut v, FindControl::Previous), "Previous Match (Shift+Enter, Shift+F3)");
    assert_eq!(hover(&mut v, FindControl::Option(FindOption::Word)), "Whole Word (Alt+W)");
    assert_eq!(hover(&mut v, FindControl::Close), "Close (Escape) · Back to Editor (F6)");
    assert_eq!(hover(&mut v, FindControl::ToggleReplace), "Toggle Replace (Ctrl+Alt+R)");
    v.simulate_keystrokes("enter f3");
    assert_eq!(find_counter(&v, &f), "3 of 4");
    v.simulate_keystrokes("shift-enter shift-f3");
    assert_eq!(find_counter(&v, &f), "1 of 4");
    v.simulate_keystrokes("alt-w");
    assert!(f.view.read_with(&v, |r, _| r.session().find_options().word));
    v.simulate_keystrokes("alt-w ctrl-alt-r");
    assert!(f.view.read_with(&v, |r, _| r.session().replace_open() && r.find_replace));
    v.simulate_keystrokes("ctrl-alt-r");
    assert!(f.view.read_with(&v, |r, _| !r.session().replace_open() && !r.find_replace), "again, from the replace row, closes it");
    f.view.update(&mut v, |r, cx| r.dispatch(Command::SetKeymapPreset(KeymapPreset::VsCode), cx));
    assert_eq!(hover(&mut v, FindControl::ToggleReplace), "Toggle Replace (Ctrl+H)");
    v.simulate_keystrokes("ctrl-h");
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert!(f.view.read_with(&v, |r, _| r.session().replace_open() && r.find_replace));
    assert_eq!(hover(&mut v, FindControl::ReplaceAll), "Replace All (Alt+A, Ctrl+Alt+Enter)");
    v.simulate_keystrokes("x ctrl-alt-enter");
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert_eq!(text(&v, &f), "x x\nx x\n");
    // A disabled button's tooltip says why; Escape (the Close tooltip's key) closes the find.
    let tip = hover(&mut v, FindControl::ReplaceAll);
    assert!(tip.starts_with("Replace All (Alt+A, Ctrl+Alt+Enter) — "), "{tip}");
    assert!(find_box(&v, &f).disabled.contains(&FindControl::ReplaceAll));
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().active().unwrap().find().is_none()));
}

#[gpui::test]
fn ctrl_f_seeds_the_word_at_the_caret_and_select_all_matches_makes_cursors(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"alpha beta\nbeta alpha beta\n")));
    settle(cx, &f, |v| v.session().state().current_source().is_some());
    f.view.update(cx, |r, cx| r.dispatch(Command::Select(code_core::session::Selection { anchor: 7, head: 7 }), cx));
    let mut v = opened(cx, &f, "ctrl-f");
    assert_eq!(find_box(&v, &f).query, "beta");
    assert_eq!(find_counter(&v, &f), "1 of 3");
    // The seeded query is selected: typing replaces it.
    v.simulate_keystrokes("a l p h a");
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    assert_eq!(find_box(&v, &f).query, "alpha");
    // Up walks back to the committed "beta" search after Enter commits "alpha".
    v.simulate_keystrokes("enter up");
    drop(v);
    settle(cx, &f, find_settled);
    let mut v = visual(cx, &f);
    v.simulate_keystrokes("down");
    assert_eq!(find_box(&v, &f).query, "alpha");
    v.simulate_keystrokes("ctrl-alt-shift-j");
    let count = f.view.read_with(&v, |r, _| r.session().state().active().unwrap().selections().count());
    assert_eq!(count, 2);
    assert_eq!(f.view.read_with(&v, |r, _| r.find_focus), None, "the new cursors take the keys");
}

#[gpui::test]
fn the_replace_chord_opens_find_from_the_text_and_alt_l_limits_it(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"foo\nfoo foo\nfoo\n")));
    settle(cx, &f, |v| v.session().state().current_source().is_some());
    f.view.update(cx, |r, cx| r.dispatch(Command::Select(code_core::session::Selection { anchor: 4, head: 15 }), cx));
    // IntelliJ's Toggle Replace from the text: find opens with the replace row shown and focused.
    let mut v = opened(cx, &f, "ctrl-alt-r");
    assert!(f.view.read_with(&v, |r, _| r.session().replace_open() && r.find_replace && r.find_focus.is_some()));
    v.simulate_keystrokes("x");
    assert_eq!(f.view.read_with(&v, |r, _| r.session().replace_text().to_owned()), "x");
    v.simulate_keystrokes("shift-tab f o o alt-l");
    drop(v);
    settle(cx, &f, find_settled);
    let v = visual(cx, &f);
    assert_eq!(find_box(&v, &f).in_selection, Some(true), "Alt+L, its tooltip's key, turns Find in Selection on");
    assert_eq!(find_counter(&v, &f), "1 of 3");
}

#[gpui::test]
fn f6_gives_the_text_the_keys_and_the_box_keeps_its_matches(cx: &mut TestAppContext) {
    let f = fixture(cx, Some(("a.rs", b"foo foo foo\n")));
    let mut v = opened(cx, &f, "ctrl-f f o o");
    v.simulate_keystrokes("f6");
    assert_eq!(f.view.read_with(&v, |r, _| r.find_focus), None);
    assert_eq!(find_counter(&v, &f), "1 of 3", "the box and its matches stay");
    v.simulate_keystrokes("f3");
    assert_eq!(find_counter(&v, &f), "2 of 3");
    v.simulate_keystrokes("escape");
    assert!(f.view.read_with(&v, |r, _| r.session().state().active().unwrap().find().is_none()), "Escape closes the find");
}
