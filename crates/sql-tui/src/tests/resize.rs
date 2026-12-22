//! The results pane's heading dragged and double-clicked, the chart side bar's edge dragged, their menu commands by the
//! keys, tiny terminals, and plain marks without Nerd Font glyphs.
use code_core::session::Command as Code;
use crossterm::event::{Event, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use sql_core::{Command, layout};

use super::{SALES, SIZES, config, folder, keys, menu_row, press, screen, settle, settle_until, shows, click_control};
use crate::App;

fn ran() -> (tempfile::TempDir, App) {
    let dir = folder(Some(SALES));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, "select day, total, city from d;").unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == path && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    (dir, app)
}

fn pointer(app: &mut App, kind: MouseEventKind, column: u16, row: u16) {
    app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }));
}

fn drag(app: &mut App, (x, y): (u16, u16), (to_x, to_y): (u16, u16)) {
    pointer(app, MouseEventKind::Down(MouseButton::Left), x, y);
    pointer(app, MouseEventKind::Drag(MouseButton::Left), to_x, to_y);
    pointer(app, MouseEventKind::Up(MouseButton::Left), to_x, to_y);
}

/// A column of the heading that is neither a result's tab nor a control.
fn heading_blank(app: &App) -> u16 {
    let y = app.pane_at.y;
    (app.pane_at.x..app.pane_at.right()).rev().find(|&x| !app.tabs_at.iter().any(|(r, _)| r.contains(&x))
        && !app.controls_at.iter().any(|(r, _)| r.y == y && x >= r.x && x < r.right())).expect("a blank column")
}

#[test]
fn the_heading_drags_the_pane_lights_under_the_pointer_resets_on_a_double_click_and_steps_from_the_menu() {
    let (_dir, mut app) = ran();
    screen(&mut app, 130, 30);
    let (y, height) = (app.pane_at.y, app.pane_at.height);
    let x = heading_blank(&app);
    // Under the pointer the heading says it drags.
    pointer(&mut app, MouseEventKind::Moved, x, y);
    assert!(shows(&screen(&mut app, 100, 30), "↕ drag"), "a short heading says it shorter");
    let rows = screen(&mut app, 130, 30);
    assert!(shows(&rows, "double-click: reset"), "{x},{y} {:?} {rows:#?}", app.pane_at);
    pointer(&mut app, MouseEventKind::Moved, x, y + 2);
    assert!(!shows(&screen(&mut app, 130, 30), "double-click: reset"));
    drag(&mut app, (x, y), (x, y - 5));
    screen(&mut app, 130, 30);
    assert_eq!(app.pane_at.height, height + 5);
    assert!(app.sql.layout().share.is_some());
    // A drag that starts on a result's tab shows it and resizes too.
    let tab = app.tabs_at[0].0.start;
    let top = app.pane_at.y;
    drag(&mut app, (tab, top), (tab, top + 3));
    screen(&mut app, 130, 30);
    assert_eq!(app.pane_at.height, height + 2);
    // A double click gives the default height back.
    let top = app.pane_at.y;
    for _ in 0..2 {
        pointer(&mut app, MouseEventKind::Down(MouseButton::Left), x, top);
        pointer(&mut app, MouseEventKind::Up(MouseButton::Left), x, top);
    }
    screen(&mut app, 130, 30);
    assert_eq!((app.sql.layout().share, app.pane_at.height), (None, height));
    // The menu's steps.
    keys(&mut app, &menu_row(&Command::TallerPane));
    assert_eq!(app.sql.layout().share, Some(layout::DEFAULT_SHARE + layout::STEP));
    keys(&mut app, &menu_row(&Command::ResetPane));
    assert_eq!(app.sql.layout().share, None);
}

#[test]
fn a_dragged_pane_keeps_both_minimums_at_every_size_and_end_then_up_stays_in_view() {
    let (_dir, mut app) = ran();
    screen(&mut app, 100, 30);
    let x = heading_blank(&app);
    let top = app.pane_at.y;
    drag(&mut app, (x, top), (x, 0));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
    screen(&mut app, 100, 30);
    assert!(app.pane_at.y >= 3, "Lenz Code's view keeps three rows: {:?}", app.pane_at);
    let top = app.pane_at.y;
    drag(&mut app, (x, top), (x, 29));
    screen(&mut app, 100, 30);
    assert!(app.pane_at.height >= 3);
    keys(&mut app, &[KeyCode::F(6), KeyCode::End, KeyCode::Up]);
    let rows = screen(&mut app, 70, 14);
    assert_eq!(app.sql.results(app.editor.session()).and_then(|r| r.shown()).map(|s| s.cursor.0), Some(58));
    assert!(shows(&rows, "2026-02-28"), "the cursor's row in view: {rows:#?}");
}

#[test]
fn the_chart_bar_resizes_from_its_edge_and_hides_from_the_menu() {
    let (_dir, mut app) = ran();
    screen(&mut app, 120, 30);
    click_control(&mut app, &Command::ShowChart);
    screen(&mut app, 120, 30);
    let edge = app.bar_edge;
    assert!(edge.width == 1 && edge.height > 0, "{edge:?}");
    drag(&mut app, (edge.x, edge.y + 1), (edge.x - 10, edge.y + 1));
    assert_eq!(app.sql.layout().bar, layout::DEFAULT_BAR + 10);
    screen(&mut app, 120, 30);
    assert_eq!(app.bar_edge.x, edge.x - 10);
    // Far right: the bar keeps its minimum.
    let edge = app.bar_edge;
    drag(&mut app, (edge.x, edge.y), (119, edge.y));
    let bar = app.sql.layout().bar;
    let rows = screen(&mut app, 120, 30);
    assert_eq!(bar, layout::MIN_BAR, "{edge:?} {:?} {rows:#?}", app.pane_at);
    keys(&mut app, &menu_row(&Command::ToggleChartBar));
    let rows = screen(&mut app, 120, 30);
    assert!(app.bar_edge.width == 0 && !shows(&rows, " Series"), "{rows:#?}");
    keys(&mut app, &menu_row(&Command::ToggleChartBar));
    let rows = screen(&mut app, 120, 30);
    assert!(app.bar_edge.width == 1 && shows(&rows, " Series"));
    for &(w, h) in SIZES { screen(&mut app, w, h); }
}

/// With Lenz Code's File Icons off (a terminal without a Nerd Font), the panel shows no glyphs, only plain marks.
#[test]
fn without_file_icons_the_panel_draws_no_glyph() {
    let (_dir, mut app) = ran();
    press(&mut app, KeyCode::Char('1'), KeyModifiers::ALT);
    keys(&mut app, &[KeyCode::Right]);
    settle(&mut app);
    let panel = |app: &mut App| {
        let rows = screen(app, 120, 30);
        let x = usize::from(app.panel_at.x);
        rows.iter().map(|r| r.chars().skip(x).collect::<String>()).collect::<Vec<_>>()
    };
    let glyph = |rows: &[String]| rows.iter().any(|r| r.chars().any(|c| ('\u{e000}'..='\u{f8ff}').contains(&c)));
    let on = panel(&mut app);
    assert!(glyph(&on) && shows(&on, "Consoles"), "glyphs with File Icons on: {on:#?}");
    app.editor.0.dispatch(Code::SetFileIcons(false));
    let off = panel(&mut app);
    assert!(!glyph(&off) && shows(&off, "Consoles"), "{off:#?}");
}
