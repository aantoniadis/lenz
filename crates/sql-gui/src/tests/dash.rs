//! A dashboard's page in the window: painted from real databases, and moved, picked and laid out by keys and the pointer.
use super::*;
use sql_core::dash::Dash;

const SALES: &str = "create table orders(id integer primary key, placed_at text, country text, total real);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 1199)
    insert into orders select i, date('2026-01-01', '+' || (i % 240) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, 100 + i * 7 % 90 + i % 240 from k;";
const FILES: &[(&str, &str)] = &[
    ("area", "-- chart: Revenue by country\n-- area, x placed_at by month, y sum total, series country, stacked\nselect placed_at, country, total from orders order by id;\n"),
    ("bars", "-- chart: Countries\n-- horizontal bar, x country, y sum amount\nselect country, sum(total) as amount from orders group by 1 order by 1;\n"),
    ("line", "-- chart: Orders\n-- line, x day by week, y sum orders\nselect placed_at as day, count(*) as orders from orders group by 1;\n"),
    ("kpis", "-- chart: Figures\n-- line, x month by month, y sum revenue\nselect date(placed_at, 'start of month') as month, sum(total) as revenue, count(*) as orders from orders group by 1;\n"),
    ("last", "select id, placed_at, country, total from orders order by id desc;\n"),
];
const PAGE: &str = "[lenz-dashboard]\ntitle = \"Shop sales\"\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/area.sql\"\nwidth = 7\nheight = 12\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/line.sql\"\nplace = \"below\"\nheight = 8\n\n\
    [[chart]]\nfile = \"../consoles/Numbers/charts/kpis.sql\"\nshow = \"figures\"\nwidth = 5\nheight = 6\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/bars.sql\"\nplace = \"below\"\nheight = 7\n\n\
    [[chart]]\nfile = \"../consoles/Numbers/charts/last.sql\"\ntitle = \"Last orders\"\nshow = \"table\"\nplace = \"below\"\nheight = 6\n";


fn opened(cx: &mut TestAppContext) -> (Fixture, PathBuf) {
    let mut f = fixture(cx, Some(SALES));
    let own = f._dir.path().join("data/lenz-sql");
    for (name, text) in FILES {
        let path = own.join(format!("consoles/Numbers/charts/{name}.sql"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let page = own.join("dashboards/Shop sales.toml");
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, PAGE).unwrap();
    editor(&mut f, Code::Open(page.clone()));
    settle(&mut f, all_read);
    f.v.simulate_resize(size(px(1440.0), px(900.0)));
    draw(&mut f.v);
    (f, page)
}

fn all_read(w: &SqlWindow, cx: &gpui::App) -> bool { w.sql.board(w.session(cx)).is_some_and(|b| b.cells.iter().all(|c| c.shown.is_some() && !c.reading)) }
fn board<R>(f: &mut Fixture, read_it: impl FnOnce(&sql_core::dash::board::Board) -> R) -> R { read(f, |w, cx| read_it(w.sql.board(w.session(cx)).expect("a dashboard"))) }
fn picks(f: &mut Fixture) -> Vec<String> { board(f, |b| b.picks.iter().map(|p| p.name.clone()).collect()) }
/// All of chart `i`, and where its plot is.
fn tile(f: &mut Fixture, i: usize) -> (crate::chart::Area, Option<crate::chart::Hit>) { draw(&mut f.v); read(f, |w, _| w.page.tiles.iter().find(|t| t.tile == i).map(|t| (t.full, t.hit)).expect("a chart in view")) }
fn press_on(f: &mut Fixture, d: &Dash) {
    draw(&mut f.v);
    let at = read(f, |w, _| w.page.hits.iter().find(|h| h.1 == *d).map(|h| h.0).unwrap_or_else(|| panic!("no control for {d:?}")));
    f.v.simulate_click(point(px((at.left + at.right) / 2.0), px((at.top + at.bottom) / 2.0)), Modifiers::none());
}
fn drag(f: &mut Fixture, from: (f32, f32), to: (f32, f32)) {
    let at = |p: (f32, f32)| point(px(p.0), px(p.1));
    f.v.simulate_mouse_down(at(from), MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(at(to), Some(MouseButton::Left), Modifiers::none());
    draw(&mut f.v);
    f.v.simulate_mouse_up(at(to), MouseButton::Left, Modifiers::none());
}
fn mid(a: crate::chart::Area) -> (f32, f32) { ((a.left + a.right) / 2.0, (a.top + a.bottom) / 2.0) }

#[gpui::test]
fn a_dashboard_covers_its_file_and_marks_a_date_in_every_chart(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    assert_eq!(read(&mut f, |w, _| (w.sql.area(), w.page.tiles.len())), (Area::Results, 5));
    // The page has the room under the tabs, down to the status bar, and no buttons that run a statement.
    let page = read(&mut f, |w, _| w.page.at);
    assert!(page.width() > 1000.0 && page.height() > 750.0 && page.top > 60.0, "{page:?}");
    assert!(f.v.debug_bounds("Run").is_none() && f.v.debug_bounds("pane").is_none());
    let (x, y) = mid(tile(&mut f, 0).0);
    f.v.simulate_mouse_move(point(px(x), px(y)), None, Modifiers::none());
    let (tile_at, of) = board(&mut f, |b| (b.at.unwrap().0, b.figures(2).unwrap().of.unwrap()));
    assert!(tile_at == 0 && of != "2026-08", "{of}");
    assert!(board(&mut f, |b| b.hover(1).is_some() && b.hover(3).is_none()));
    // Off the page, nothing is marked.
    f.v.simulate_mouse_move(point(px(600.0), px(10.0)), None, Modifiers::none());
    assert!(board(&mut f, |b| b.at.is_none()));
}

#[gpui::test]
fn a_dashboard_is_painted_at_any_size_in_every_state(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    let sizes = |f: &mut Fixture| for (w, h) in [(120.0, 90.0), (320.0, 240.0), (700.0, 260.0), (420.0, 900.0), (2200.0, 500.0), (1440.0, 900.0)] {
        f.v.simulate_resize(size(px(w), px(h)));
        draw(&mut f.v);
        f.v.simulate_mouse_move(point(px(w / 3.0), px(h / 2.0)), None, Modifiers::none());
        draw(&mut f.v);
    };
    sizes(&mut f);
    for d in [Dash::EditLayout, Dash::EditLayout, Dash::Text, Dash::Text] { does(&mut f, d); sizes(&mut f); }
    for i in 0..5 { for d in [Dash::Select(i), Dash::Full, Dash::Back, Dash::Rows, Dash::Back] { does(&mut f, d); sizes(&mut f); } }
}

fn does(f: &mut Fixture, d: Dash) { f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(d), window, cx)).unwrap(); draw(&mut f.v); }

#[gpui::test]
fn a_click_filters_the_other_charts_and_its_button_and_escape_undo_it(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    let (_, Some(crate::chart::Hit::Down { top, band, .. })) = tile(&mut f, 3) else { panic!("bars read down") };
    let x = mid(tile(&mut f, 3).0).0;
    f.v.simulate_click(point(px(x), px(top + 2.5 * band)), Modifiers::none());
    settle(&mut f, all_read);
    assert_eq!(picks(&mut f), ["Spain"]);
    assert!(board(&mut f, |b| b.line(4)).starts_with("400 "), "{}", board(&mut f, |b| b.line(4)));
    press_on(&mut f, &Dash::Unpick(0));
    assert!(picks(&mut f).is_empty());
    // A series by its name, a range of dates by a drag.
    press_on(&mut f, &Dash::PickSeries { tile: 0, series: 2, add: false });
    assert_eq!(picks(&mut f), ["Japan"]);
    f.v.simulate_keystrokes("escape");
    assert!(picks(&mut f).is_empty());
    let (x, y) = mid(tile(&mut f, 0).0);
    drag(&mut f, (x - 120.0, y), (x + 60.0, y));
    assert!(picks(&mut f).first().is_some_and(|p| p.contains('–')), "{:?}", picks(&mut f));
}

#[gpui::test]
fn no_key_reaches_the_text_under_a_dashboard_and_tabs_keep_their_keys(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    let was = text_of(&mut f);
    f.v.simulate_input("qz1d");
    f.v.simulate_keystrokes("backspace ctrl-d ctrl-x enter down down");
    assert_eq!(text_of(&mut f), was);
    assert_eq!(board(&mut f, |b| b.full), Some(false));
    f.v.simulate_keystrokes("escape");
    // Another file and back: the keys come back to the page, also after a click on its tab.
    let page = read(&mut f, |w, cx| w.session(cx).state().active().unwrap().source().to_owned());
    console(&mut f, "select 1;", 0);
    editor(&mut f, Code::Open(page));
    settle(&mut f, all_read);
    f.window.update(&mut f.v, |w, window, cx| { let focus = w.editor.read(cx).focus_handle(); focus.focus(window, cx); }).unwrap();
    f.v.simulate_input("e");
    assert_eq!((text_of(&mut f), board(&mut f, |b| b.editing)), (was.clone(), true));
    f.v.simulate_input("-");
    assert_ne!(text_of(&mut f), was);
    f.v.simulate_keystrokes("ctrl-z");
    assert_eq!(text_of(&mut f), was);
}

#[gpui::test]
fn a_dashboard_is_laid_out_with_the_pointer(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    press_on(&mut f, &Dash::EditLayout);
    let slot = |f: &mut Fixture, i: usize| board(f, |b| b.slots.iter().find(|s| s.tile == i).map(|s| (s.width, s.height)).unwrap());
    let was = slot(&mut f, 0);
    let a = tile(&mut f, 0).0;
    let column = a.width() / f32::from(was.0);
    drag(&mut f, (a.right, a.top + 60.0), (a.right - 2.0 * column, a.top + 60.0));
    assert_eq!(slot(&mut f, 0).0, was.0 - 2);
    let a = tile(&mut f, 0).0;
    let line = a.height() / f32::from(was.1);
    drag(&mut f, (a.left + 80.0, a.bottom), (a.left + 80.0, a.bottom + 3.0 * line));
    assert_eq!(slot(&mut f, 0).1, was.1 + 3);
    // The figures to the middle of the first: they change places.
    let (from, to) = (tile(&mut f, 2).0, mid(tile(&mut f, 0).0));
    drag(&mut f, (from.left + 10.0, from.top + 30.0), to);
    assert_eq!(board(&mut f, |b| b.cells[0].title.clone()), "Figures");
    // A press without a move changes nothing.
    let text = text_of(&mut f);
    let a = tile(&mut f, 0).0;
    f.v.simulate_click(point(px(a.right), px(a.top + 30.0)), Modifiers::none());
    assert_eq!(text_of(&mut f), text);
}

#[gpui::test]
fn colours_are_chosen_from_the_side_bar_a_name_and_the_page(cx: &mut TestAppContext) {
    use sql_core::colors::{Colors, Hue};
    let (mut f, _) = opened(cx);
    f.v.simulate_input("c");
    click(&mut f, "pick-4");
    settle(&mut f, all_read);
    assert_eq!(board(&mut f, |b| (b.sheet.colors, b.plot(0).unwrap().colors)), (Colors::Cool, Colors::Cool));
    // A chart of a result: its palette's name lists them, › steps on, a series' name lists the colours for it alone.
    console(&mut f, "select country, id % 2 as part, sum(total) as total from orders group by 1, 2;", 0);
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |w, cx| w.sql.results(w.session(cx)).is_some_and(|r| r.statements.iter().all(|s| s.state == State::Done)));
    for command in [Command::ShowChart, Command::ChartSeries(Some(1)), Command::MaximizeResults] { f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap(); }
    let plot = |f: &mut Fixture| read(f, |w, cx| { let p = w.sql.results(w.session(cx)).unwrap().shown().unwrap().plot.clone().unwrap(); (p.colors, p.own.clone()) });
    click(&mut f, "chart-colors-next");
    assert_eq!(plot(&mut f), (Colors::Vivid, vec![]));
    click(&mut f, "chart-colors-name");
    click(&mut f, "pick-3");
    click(&mut f, "chart-part-1");
    f.v.simulate_input("#0a66c2");
    f.v.simulate_keystrokes("enter");
    let (colors, own) = plot(&mut f);
    assert_eq!((colors, own.iter().enumerate().filter_map(|(i, h)| Some((i, (*h)?))).collect::<Vec<_>>()), (Colors::Warm, vec![(1, Hue::Own(0x0a66c2))]));
    assert_eq!(dialog(&mut f), None);
    for size in [(320.0, 240.0), (120.0, 90.0)] { f.window.update(&mut f.v, |w, window, cx| w.command(Command::ChooseColors, window, cx)).unwrap(); f.v.simulate_resize(gpui::size(px(size.0), px(size.1))); draw(&mut f.v); f.v.simulate_keystrokes("escape"); }
}

#[gpui::test]
fn a_chart_of_many_points_is_one_picture_until_it_changes_or_goes(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(SALES));
    let own = f._dir.path().join("data/lenz-sql");
    std::fs::create_dir_all(own.join("consoles/Numbers/charts")).unwrap();
    std::fs::create_dir_all(own.join("dashboards")).unwrap();
    std::fs::write(own.join("consoles/Numbers/charts/Many.sql"), "-- chart: Many\n-- scatter, x i, y v, series k\nwith recursive n(i) as (select 0 union all select i + 1 from n where i < 1999) select i, (i * 7919) % 1000 as v, 'k' || (i % 2) as k from n;\n").unwrap();
    let page = own.join("dashboards/Points.toml");
    std::fs::write(&page, "[lenz-dashboard]\ntitle = \"Points\"\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/Many.sql\"\nheight = 12\n").unwrap();
    editor(&mut f, Code::Open(page.clone()));
    settle(&mut f, all_read);
    f.v.simulate_resize(size(px(1200.0), px(800.0)));
    draw(&mut f.v);
    let images = |f: &mut Fixture| { draw(&mut f.v); read(f, |w, _| w.dots.images()) };
    let first = images(&mut f);
    assert_eq!(first.len(), 1);
    let same = |a: &[std::sync::Weak<gpui::RenderImage>], b: &[std::sync::Weak<gpui::RenderImage>]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.ptr_eq(b));
    // Pointing at it paints the same one.
    let (full, _) = tile(&mut f, 0);
    f.v.simulate_mouse_move(point(px(mid(full).0), px(mid(full).1)), None, Modifiers::none());
    assert!(same(&first, &images(&mut f)));
    // Another size is another picture, and the old one is gone.
    f.v.simulate_resize(size(px(1000.0), px(800.0)));
    let second = images(&mut f);
    assert!(second.len() == 1 && !same(&first, &second) && first[0].upgrade().is_none());
    // Colours too.
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(Dash::Colors), window, cx)).unwrap();
    f.v.simulate_input("warm");
    f.v.simulate_keystrokes("enter");
    let third = images(&mut f);
    assert!(third.len() == 1 && second[0].upgrade().is_none());
    // A page that is closed keeps none; GPUI lets go of a texture with the frame after the last that showed it.
    f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(Dash::Save), window, cx)).unwrap();
    settle(&mut f, |_, _| std::fs::read_to_string(&page).is_ok_and(|t| t.contains("warm")));
    editor(&mut f, Code::Close);
    f.v.run_until_parked();
    assert!(images(&mut f).is_empty());
    images(&mut f);
    assert!(third[0].upgrade().is_none());
}

#[gpui::test]
fn a_question_over_a_dashboard_takes_the_click_and_the_close_button_closes(cx: &mut TestAppContext) {
    let (mut f, page) = opened(cx);
    // A change of the layout leaves the file unsaved.
    for d in [Dash::EditLayout, Dash::Wider] { f.window.update(&mut f.v, |w, window, cx| w.command(Command::Dash(d), window, cx)).unwrap(); }
    f.v.run_until_parked();
    draw(&mut f.v);
    assert!(!f.v.simulate_close());
    f.v.run_until_parked();
    draw(&mut f.v);
    assert!(read(&mut f, |w, cx| w.session(cx).close_prompt().is_some()));
    // The question is drawn over the page and is what a click there reaches.
    let discard = read(&mut f, |w, cx| w.editor.read(cx).details_button_for_test(1)).expect("the question's Discard");
    let covered = read(&mut f, |w, _| w.page.at.has(f32::from(discard.x), f32::from(discard.y)));
    assert!(covered, "{discard:?} is over the page");
    f.v.simulate_mouse_down(discard, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()), "Discard was clicked");
    assert_eq!(std::fs::read_to_string(page).unwrap(), PAGE);
}

#[gpui::test]
fn shift_twice_on_a_dashboard_finds_dashboards_and_their_commands(cx: &mut TestAppContext) {
    let (mut f, page) = opened(cx);
    shift_twice(&mut f);
    f.v.simulate_input("shop sales");
    settle(&mut f, |w, cx| w.session(cx).state().navigation().is_some_and(|n| !n.pending && n.rows.iter().any(|r| r.label == "Shop sales.toml" && r.detail == "dashboards/Shop sales.toml")));
    f.v.simulate_keystrokes("escape");
    f.v.run_until_parked();
    let active = read(&mut f, |w, cx| w.session(cx).state().active().unwrap().id());
    editor(&mut f, Code::CloseTab(active));
    settle(&mut f, |w, cx| w.session(cx).state().active().is_none());
    // Nothing is open: the file still is found, and opens as a page.
    f.window.update(&mut f.v, |w, window, cx| w.code(code_core::session::CommandId::SearchEverywhere, window, cx)).unwrap();
    f.v.run_until_parked();
    f.v.simulate_input("shop sales");
    settle(&mut f, |w, cx| w.session(cx).state().navigation().is_some_and(|n| !n.pending && !n.rows.is_empty()));
    f.v.simulate_keystrokes("enter");
    settle(&mut f, all_read);
    assert_eq!(read(&mut f, |w, cx| w.session(cx).state().active().map(|t| t.source().to_path_buf())), Some(page));
}

#[gpui::test]
fn a_dashboard_beside_its_own_code_stays_where_it_is(cx: &mut TestAppContext) {
    let (mut f, _) = opened(cx);
    editor(&mut f, Code::Split(code_core::session::Split::Columns));
    settle(&mut f, |_, _| true);
    let place = |f: &mut Fixture| { draw(&mut f.v); read(f, |w, cx| (w.session(cx).state().focused_pane(), w.sql.page_covers(w.session(cx)), w.page.at.left)) };
    let (front, covers, left) = place(&mut f);
    let covers = covers.expect("the page shows");
    for pane in [1 - front, front, 1 - front] {
        editor(&mut f, Code::FocusPane(pane));
        settle(&mut f, |_, _| true);
        assert_eq!(place(&mut f), (pane, Some(covers), left), "the page keeps its pane");
    }
    // The text beside it takes typing, and the page follows it.
    editor(&mut f, Code::FocusPane(1 - covers));
    settle(&mut f, |_, _| true);
    assert_eq!(read(&mut f, |w, _| w.sql.area()), Area::Editor);
    let at = text_of(&mut f).find("Shop sales").unwrap();
    editor(&mut f, Code::Select(Selection { anchor: at, head: at }));
    f.v.simulate_input("My ");
    settle(&mut f, |_, _| true);
    assert!(text_of(&mut f).contains("title = \"My Shop sales\""), "{}", text_of(&mut f));
    assert_eq!(read(&mut f, |w, cx| w.sql.page(w.session(cx)).map(|(pane, b)| (pane, b.sheet.title.clone()))), Some((covers, "My Shop sales".into())));
    // A click on the page brings it to the front.
    let (x, y) = mid(tile(&mut f, 1).0);
    f.v.simulate_click(point(px(x), px(y)), Modifiers::none());
    settle(&mut f, |_, _| true);
    assert_eq!((place(&mut f), read(&mut f, |w, _| w.sql.area())), ((covers, Some(covers), left), Area::Results));
    // The page's own control shows the code and hides it.
    press_on(&mut f, &Dash::Text);
    settle(&mut f, |_, _| true);
    assert!(board(&mut f, |b| b.text_shown && b.word(&Dash::Text) == "Hide Code"));
}
