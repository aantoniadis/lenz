//! The window's controls for the command menu's filter, the grid's menu, rows added and previewed, column filters,
//! paged dialogs, the schema diagram's canvas, result tabs' ×, the panel's title buttons, a dialog's ×, the empty
//! pane's button and the form's logos, through clicks and keys; each new dialog drawn in a narrow window.
use super::*;

const SHOP: &str = "create table c(id integer primary key, name text);
    create table o(id integer primary key, c_id integer references c(id), note text);
    insert into c values (1, 'Ada'), (2, 'Bob');
    insert into o values (1, 1, 'first'), (2, 2, 'second'), (3, 1, 'third');";

fn bounds(f: &mut Fixture, selector: &str) -> gpui::Bounds<gpui::Pixels> {
    draw(&mut f.v);
    let selector: &'static str = Box::leak(selector.to_owned().into_boxed_str());
    f.v.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn"))
}

/// The panel shows connection Numbers' tables.
fn tables(f: &mut Fixture) {
    click_row(f, 0);
    f.v.simulate_keystrokes("end right");
    settle(f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "o"));
}

fn shown<R>(f: &mut Fixture, read_it: impl FnOnce(&sql_core::Statement) -> R) -> R {
    read(f, |w, cx| read_it(w.sql.results(w.session(cx)).and_then(Results::shown).expect("a shown result")))
}

/// Draws the window at a few sizes, ending at its usual one.
fn sizes(f: &mut Fixture) {
    for (w, h) in [(320.0, 240.0), (120.0, 90.0), (900.0, 700.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
    }
}

#[gpui::test]
fn the_menus_filter_keeps_its_width_and_place_and_a_click_runs_a_row(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SHOP));
    f.v.simulate_keystrokes("f7");
    let before = bounds(&mut f, "text-commands");
    f.v.simulate_input("about lenz");
    assert_eq!(dialog(&mut f), Some(Dialog::Commands { selected: 0, filter: "about lenz".into() }));
    assert_eq!(bounds(&mut f, "text-commands"), before, "the field neither grows nor moves as it narrows the menu");
    assert!(f.v.debug_bounds("command-1").is_none());
    click(&mut f, "command-0");
    assert_eq!(dialog(&mut f), Some(Dialog::About));
    // The dialog's × closes it.
    click(&mut f, "dialog-close");
    assert_eq!(dialog(&mut f), None);
    f.v.simulate_keystrokes("f7");
    sizes(&mut f);
}

#[gpui::test]
fn the_grid_menu_opens_at_a_right_click_and_shift_f10_and_runs_its_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select x, label from t order by x;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some_and(|r| r.statements.iter().all(|s| s.state == State::Done)));
    let cell = bounds(&mut f, "value-0-1");
    f.v.simulate_mouse_down(cell.center(), MouseButton::Right, Modifiers::none());
    f.v.simulate_mouse_up(cell.center(), MouseButton::Right, Modifiers::none());
    assert_eq!(dialog(&mut f), Some(Dialog::GridMenu { selected: 0 }));
    assert_eq!(shown(&mut f, |s| s.cursor), (0, 1));
    // Its menu opens where it was clicked, its rows naming their keys.
    let menu = bounds(&mut f, "grid-menu");
    assert!((menu.origin.x - cell.center().x).abs() < px(2.0), "{menu:?} at {cell:?}");
    let at = sql_core::GRID_MENU.iter().position(|c| *c == Command::FilterByValue).unwrap();
    click(&mut f, &format!("grid-menu-{at}"));
    assert_eq!(dialog(&mut f), None);
    assert_eq!(shown(&mut f, |s| (s.view.columns.get(&1).cloned(), s.order.clone())), (Some("=one".into()), vec![0]));
    // Shift+F10 opens it from the keys; a click beside it closes it; the filters clear from its row.
    f.v.simulate_keystrokes("shift-f10");
    assert!(matches!(dialog(&mut f), Some(Dialog::GridMenu { .. })));
    sizes(&mut f);
    let at = sql_core::GRID_MENU.iter().position(|c| *c == Command::ClearColumnFilters).unwrap();
    click(&mut f, &format!("grid-menu-{at}"));
    assert_eq!(shown(&mut f, |s| s.order.len()), 3);
    f.v.simulate_keystrokes("shift-f");
    assert!(matches!(dialog(&mut f), Some(Dialog::Prompt(p)) if p.title == "Filter label"));
}

#[gpui::test]
fn rows_insert_and_preview_and_the_toolbar_offers_allow_writes_until_writes_are_allowed(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SHOP));
    tables(&mut f);
    let i = read(&mut f, |w, _| w.sql.panel().rows().iter().position(|r| r.label == "c").unwrap());
    click_row(&mut f, i);
    f.v.simulate_keystrokes("f4");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.edit.is_some()) && !w.sql.busy());
    f.v.simulate_keystrokes("insert");
    assert!(f.v.debug_bounds("text-cell").is_some(), "the new row's first cell takes the typing");
    f.v.simulate_input("9");
    f.v.simulate_keystrokes("enter up shift-d escape");
    assert_eq!(shown(&mut f, |s| (s.edits.added.len(), s.mark(2, 0))), (2, sql_core::table::Mark::Added));
    assert!(f.v.debug_bounds("allow-writes").is_some() && f.v.debug_bounds("apply").is_none());
    click(&mut f, "preview");
    let Some(Dialog::Pages { title, pages, .. }) = dialog(&mut f) else { panic!("no pages") };
    assert_eq!((title.as_str(), pages[0].text.as_str()), ("Pending Changes · 2", "INSERT INTO \"c\" (\"id\") VALUES (9);\nINSERT INTO \"c\" (\"name\") VALUES ('Bob');"));
    assert!(f.v.debug_bounds("page-text").is_some());
    sizes(&mut f);
    f.v.simulate_keystrokes("escape");
    click(&mut f, "allow-writes");
    settle(&mut f, |w, cx| w.sql.status(w.session(cx)).ends_with("writes allowed"));
    assert!(f.v.debug_bounds("apply").is_some() && f.v.debug_bounds("allow-writes").is_none());
    // Object Details: a click on a tab turns the page; Tab and a digit do too.
    // Allowing writes reopened the connection: its table is selected again.
    settle(&mut f, |w, _| w.sql.panel().rows().iter().any(|r| r.label == "c"));
    let i = read(&mut f, |w, _| w.sql.panel().rows().iter().position(|r| r.label == "c").unwrap());
    click_row(&mut f, i);
    f.v.simulate_keystrokes("f3");
    settle(&mut f, |w, _| matches!(w.sql.dialog(), Some(Dialog::Pages { .. })));
    let page = |f: &mut Fixture| match dialog(f) { Some(Dialog::Pages { page, .. }) => page, other => panic!("{other:?}") };
    click(&mut f, "page-2");
    assert_eq!(page(&mut f), 2);
    f.v.simulate_keystrokes("tab");
    assert_eq!(page(&mut f), 0);
    f.v.simulate_keystrokes("2");
    assert_eq!(page(&mut f), 1);
}

#[gpui::test]
fn the_diagrams_canvas_selects_a_table_on_a_click_and_opens_it_on_two(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SHOP));
    tables(&mut f);
    menu(&mut f, &Command::SchemaDiagram);
    settle(&mut f, |w, _| matches!(w.sql.dialog(), Some(Dialog::Diagram(_))));
    let canvas = bounds(&mut f, "diagram-canvas");
    assert!(canvas.size.height < px(400.0), "a diagram of two tables takes the room they need: {canvas:?}");
    // The second table's box, as laid out.
    let (d, char_w, line_h) = read(&mut f, |w, _| match w.sql.dialog() { Some(Dialog::Diagram(d)) => (d.clone(), lenz_gpui::cell_w(w.font_size), w.line_h()), _ => unreachable!() });
    let laid = crate::diagram::layout(&d, f32::from(canvas.size.width) - 2.0 * char_w, char_w, line_h);
    let painted = read(&mut f, |w, _| w.diagram_at.get());
    let (x, y, bw, _) = laid.boxes[1];
    let at = point(painted.origin.x + px(char_w + x + bw / 2.0), painted.origin.y + px(line_h * 0.5 + y + line_h * 0.6));
    f.v.simulate_click(at, Modifiers::none());
    assert!(matches!(dialog(&mut f), Some(Dialog::Diagram(d)) if d.selected == 1));
    sizes(&mut f);
    f.v.simulate_keystrokes("left");
    assert!(matches!(dialog(&mut f), Some(Dialog::Diagram(d)) if d.selected == 0));
    f.v.simulate_keystrokes("right enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(Results::shown).is_some_and(|s| s.state == State::Done));
    assert!(read(&mut f, |w, cx| w.session(cx).state().active().unwrap().source().ends_with(".tables/o.sql")));
    // The result's tab is its table's, with a × that closes it.
    click(&mut f, "close-result-0");
    assert!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).is_none_or(|r| r.statements.is_empty())));
}

#[gpui::test]
fn the_panels_title_buttons_and_the_empty_panes_button_run_their_commands(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SHOP));
    tables(&mut f);
    for id in ["panel-refresh", "panel-collapse", "panel-filter", "panel-add", "panel-switch"] { assert!(f.v.debug_bounds(id).is_some(), "{id} is drawn"); }
    click(&mut f, "panel-collapse");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().rows().len()), 1);
    click(&mut f, "panel-filter");
    assert_eq!(read(&mut f, |w, _| w.sql.panel().filter().map(str::to_owned)), Some(String::new()), "the filter opens");

    let mut f = fixture(cx, None);
    // The start screen's kinds open the form on that kind; a choice in it is picked by a click.
    click(&mut f, "start-postgresql");
    let value = |f: &mut Fixture, field| match dialog(f) { Some(Dialog::Form(form)) => (form.kind, form.value(field).to_owned()), other => panic!("{other:?}") };
    assert_eq!(value(&mut f, sql_core::Field::Name).0, sql_core::connections::Kind::Postgresql);
    click(&mut f, "kind-sqlite");
    click(&mut f, "choice-production-1");
    assert_eq!(value(&mut f, sql_core::Field::Production), (sql_core::connections::Kind::Sqlite, "yes".to_owned()));
    // The form's cards draw the kinds' logos while it is open; closing it releases them.
    assert_eq!(read(&mut f, |w, _| (w.kind_logos.len(), w.kind_uploads.len())), (4, 4));
    // The focused row is lit apart from its section's heading.
    let name = bounds(&mut f, "field-name");
    assert!(name.size.height < px(read(&mut f, |w, _| w.k(44.0))), "the row holds no heading: {name:?}");
    f.v.simulate_keystrokes("escape");
    draw(&mut f.v);
    assert_eq!(read(&mut f, |w, _| (w.kind_logos.len(), w.kind_uploads.len())), (0, 0));
}

/// The top bar's controls: the menu and the commands' field open theirs, the access chip asks before it allows writes,
/// and Run beside the tabs runs the statement at the caret.
#[gpui::test]
fn the_top_bar_opens_the_menu_and_the_commands_and_its_chip_changes_the_access(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(NUMBERS));
    console(&mut f, "select 1;", 0);
    f.v.simulate_resize(size(px(1200.0), px(700.0)));
    click(&mut f, "app-menu");
    assert!(read(&mut f, |w, cx| w.editor.read(cx).modal.is_some()), "Lenz Code's menu");
    f.v.simulate_keystrokes("escape");
    click(&mut f, "command-field");
    assert!(matches!(dialog(&mut f), Some(Dialog::Commands { .. })));
    f.v.simulate_keystrokes("escape");
    click(&mut f, "Run");
    settle(&mut f, |_, _| true);
    assert_eq!(states(&mut f), [State::Done]);
    let writes = |f: &mut Fixture| read(f, |w, cx| w.sql.place(w.session(cx)).and_then(|p| p.writes));
    assert_eq!(writes(&mut f), Some(false));
    click(&mut f, "access");
    settle(&mut f, |w, cx| w.sql.place(w.session(cx)).and_then(|p| p.writes) == Some(true));
    click(&mut f, "access");
    settle(&mut f, |w, cx| w.sql.place(w.session(cx)).and_then(|p| p.writes) == Some(false));
}
