//! A pivot table in the window: its headings, names, signs, cells and scrolling by the pointer and the keys.
use super::*;
use sql_core::{chart::{Kind, Shape, Spot}, dash::Dash, pivot::{Set, Table}};
use crate::chart::Hit;

const DATA: &str = "create table sales(country text, city text, day text, total integer);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 2399)
    insert into sales select case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, 'city ' || printf('%02d', i % 90), date('2026-01-01', '+' || (i * 7 % 365) || ' days'), 100 + i * 7 % 90 from k;";
const QUERY: &str = "select country, city, day, total from sales;";

fn run(f: &mut Fixture, command: Command) { f.window.update(&mut f.v, |w, window, cx| w.command(command, window, cx)).unwrap(); draw(&mut f.v); }
fn plot<R>(f: &mut Fixture, read_it: impl FnOnce(&Table) -> R) -> R {
    read(f, |w, cx| {
        let shown = w.sql.results(w.session(cx)).and_then(|r| r.shown()).unwrap();
        match &shown.plot.as_ref().unwrap().shape { Shape::Table(t) => read_it(t), other => panic!("{other:?}") }
    })
}
fn mark(f: &mut Fixture) -> Option<(Spot, Spot)> { read(f, |w, cx| w.shown_mark(cx)).map(|m| (m.from, m.to)) }
fn hit(f: &mut Fixture) -> Hit { draw(&mut f.v); read(f, |w, _| w.chart_frame.hit.get()).expect("a pivot table") }
fn corner(f: &mut Fixture) -> (usize, usize) { let Hit::Table { first, .. } = hit(f) else { panic!("a pivot table") }; (first.line, first.column) }
/// The middle of cell `(c, l)` as drawn, a heading above the first, a name before it.
fn at(f: &mut Fixture, c: isize, l: isize) -> gpui::Point<gpui::Pixels> {
    let Hit::Table { names, left, top, cell, .. } = hit(f) else { panic!("a pivot table") };
    point(px(if c < 0 { (names + left) / 2.0 } else { left + (c as f32 + 0.5) * cell.0 }), px(top + (l as f32 + 0.5) * cell.1))
}
fn press_at(f: &mut Fixture, c: isize, l: isize) { let p = at(f, c, l); f.v.simulate_click(p, Modifiers::none()); draw(&mut f.v); }
fn wheel(f: &mut Fixture, x: f32, y: f32, modifiers: Modifiers) {
    let position = at(f, 1, 1);
    f.v.simulate_event(gpui::ScrollEvent { position, delta: gpui::ScrollDelta::Lines(point(x, y)), modifiers, ..Default::default() });
    draw(&mut f.v);
}

fn opened(cx: &mut TestAppContext) -> Fixture {
    let mut f = fixture(cx, Some(DATA));
    console(&mut f, QUERY, 0);
    f.v.simulate_resize(size(px(1200.0), px(900.0)));
    f.v.simulate_keystrokes("ctrl-enter");
    settle(&mut f, |_, _| true);
    f.v.simulate_keystrokes("f6 p");
    for command in [Command::FetchAll, Command::ChartSeries(Some(2)), Command::Pivot(Set::Within(0, Some(1)))] { run(&mut f, command); settle(&mut f, |_, _| true); }
    f
}

#[gpui::test]
fn a_pivot_sorts_by_its_headings_opens_by_its_signs_and_scrolls_both_ways(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    assert_eq!(plot(&mut f, |t| (t.lines.len(), t.heads.len(), t.lines[0].name.clone())), (94, 13, "Greece".to_owned()));
    // A heading orders the lines by it, pressed again the other way.
    press_at(&mut f, 1, -1);
    assert_eq!(plot(&mut f, |t| t.order), Some((1, false)));
    press_at(&mut f, 1, -1);
    assert_eq!(plot(&mut f, |t| t.order), Some((1, true)));
    // The sign before a name closes its lines; the name itself marks all of its cells.
    let Hit::Table { names, .. } = hit(&mut f) else { panic!() };
    let sign = point(px(names + 6.0), at(&mut f, -1, 0).y);
    f.v.simulate_click(sign, Modifiers::none());
    assert_eq!((plot(&mut f, |t| (t.lines.len(), t.lines[0].open)), mark(&mut f)), ((64, Some(false)), None));
    f.v.simulate_click(sign, Modifiers::none());
    assert_eq!(plot(&mut f, |t| t.lines.len()), 94);
    press_at(&mut f, -1, 2);
    assert_eq!(mark(&mut f), Some((Spot::Cell(0, 2), Spot::Cell(12, 2))));
    // The wheel moves the lines, a sideways one and Shift the columns, both kept where there is more to show.
    f.v.simulate_resize(size(px(900.0), px(700.0)));
    wheel(&mut f, 0.0, -3.0, Modifiers::none());
    assert_eq!(corner(&mut f), (3, 0));
    wheel(&mut f, 0.0, -40.0, Modifiers::shift());
    let (line, column) = corner(&mut f);
    assert!(line == 3 && column > 0, "{line} {column}");
    for _ in 0..9 { wheel(&mut f, -400.0, 0.0, Modifiers::none()); }
    let Hit::Table { first, left, right, cell, .. } = hit(&mut f) else { panic!() };
    assert_eq!(first.column + ((right - left) / cell.0 + 0.01) as usize, 13, "the last column is the last in view");
    // A click there is the cell drawn there.
    press_at(&mut f, 0, 1);
    assert_eq!(mark(&mut f), Some((Spot::Cell(first.column, 4), Spot::Cell(first.column, 4))));
    // The arrows bring the cell they go to into view.
    f.v.simulate_keystrokes(&["left"; 12].join(" "));
    assert_eq!((mark(&mut f).unwrap().1, corner(&mut f)), (Spot::Cell(0, 4), (3, 0)));
    // The keys: this column's order, the line closed and open, the rows behind a cell.
    f.v.simulate_keystrokes("s");
    assert_eq!(plot(&mut f, |t| t.order), Some((0, false)));
    let all = plot(&mut f, |t| t.lines.len());
    f.v.simulate_keystrokes("space");
    let closed = plot(&mut f, |t| t.lines.len());
    assert!(closed < all);
    f.v.simulate_keystrokes("space");
    assert_eq!(plot(&mut f, |t| t.lines.len()), all);
    f.v.simulate_keystrokes("r");
    assert_eq!(read(&mut f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).map(|s| (s.plot.is_none(), s.order.len()))), Some((true, 68)), "Greece in January");
}

#[gpui::test]
fn a_drag_over_a_pivot_copies_its_cells_with_their_names(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    let (a, b) = (at(&mut f, 0, 1), at(&mut f, 1, 2));
    f.v.simulate_mouse_down(a, MouseButton::Left, Modifiers::none());
    f.v.simulate_mouse_move(b, Some(MouseButton::Left), Modifiers::none());
    f.v.simulate_mouse_up(b, MouseButton::Left, Modifiers::none());
    assert_eq!(mark(&mut f), Some((Spot::Cell(0, 1), Spot::Cell(1, 2))));
    run(&mut f, Command::Copy);
    let copied = f.v.read_from_clipboard().and_then(|c| c.text()).unwrap();
    let said: Vec<Vec<&str>> = copied.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!((said.len(), &said[0][..]), (3, &["country", "city", "2026-01", "2026-02"][..]), "{copied}");
    assert_eq!(&said[1][..2], ["Greece", "city 00"]);
}

#[gpui::test]
fn a_pivot_is_painted_at_any_size_with_every_setting(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    let steps = [Command::Pivot(Set::Shade(true)), Command::ChartY(1), Command::Pivot(Set::Share(sql_core::pivot::Share::Row)), Command::Pivot(Set::Totals(false)), Command::Pivot(Set::Within(0, None)), Command::ChartSeries(None), Command::ChartY(3)];
    for step in steps {
        run(&mut f, step);
        for (w, h) in [(120.0, 90.0), (320.0, 240.0), (700.0, 260.0), (420.0, 900.0), (2200.0, 500.0), (1200.0, 900.0)] {
            f.v.simulate_resize(size(px(w), px(h)));
            draw(&mut f.v);
            let Some(canvas) = f.v.debug_bounds("chart") else { continue };
            // The window draws itself when what the pointer is on changes.
            for n in 0..30 {
                f.v.simulate_mouse_move(canvas.origin + point(canvas.size.width * (n % 6) as f32 / 6.0, canvas.size.height * n as f32 / 30.0), None, Modifiers::none());
            }
            f.v.simulate_event(gpui::ScrollEvent { position: canvas.center(), delta: gpui::ScrollDelta::Lines(point(-300.0, -300.0)), ..Default::default() });
            draw(&mut f.v);
        }
    }
}

#[gpui::test]
fn a_pivot_on_a_dashboard_filters_by_a_cell_a_name_and_a_heading(cx: &mut TestAppContext) {
    let mut f = fixture(cx, Some(DATA));
    let own = f._dir.path().join("data/lenz-sql");
    let charts = own.join("consoles/Numbers/charts");
    std::fs::create_dir_all(&charts).unwrap();
    std::fs::create_dir_all(own.join("dashboards")).unwrap();
    std::fs::write(charts.join("pivot.sql"), format!("-- chart: Cities\n-- pivot table, rows country, inside city, columns day, by month, y sum total\n{QUERY}\n")).unwrap();
    std::fs::write(charts.join("all.sql"), QUERY).unwrap();
    let page = own.join("dashboards/Sales.toml");
    std::fs::write(&page, "[lenz-dashboard]\ntitle = \"Sales\"\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/pivot.sql\"\nwidth = 7\nheight = 20\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/all.sql\"\nshow = \"table\"\nwidth = 5\nheight = 20\n").unwrap();
    editor(&mut f, Code::Open(page));
    let all_read = |w: &SqlWindow, cx: &gpui::App| w.sql.board(w.session(cx)).is_some_and(|b| b.cells.iter().all(|c| c.shown.is_some() && !c.reading));
    settle(&mut f, all_read);
    f.v.simulate_resize(size(px(1440.0), px(900.0)));
    let on = |f: &mut Fixture, c: isize, l: isize| {
        draw(&mut f.v);
        let Some(Hit::Table { names, left, top, cell, .. }) = read(f, |w, _| w.page.tiles.iter().find(|t| t.tile == 0).and_then(|t| t.hit)) else { panic!("a pivot table") };
        let p = point(px(if c < 0 { (names + left) / 2.0 } else { left + (c as f32 + 0.5) * cell.0 }), px(top + (l as f32 + 0.5) * cell.1));
        f.v.simulate_click(p, Modifiers::none());
        settle(f, all_read);
        let said = read(f, |w, cx| { let b = w.sql.board(w.session(cx)).unwrap(); (b.picks.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), b.line(1)) });
        f.v.simulate_keystrokes("escape");
        settle(f, all_read);
        said
    };
    let (picks, line) = on(&mut f, 0, 1);
    assert!(picks.len() == 1 && picks[0].contains("city 00") && picks[0].contains("2026-01"), "{picks:?}");
    assert!(line.starts_with("2 ") || line.starts_with("3 "), "{line}");
    let (picks, line) = on(&mut f, -1, 0);
    assert!(picks.len() == 1 && picks[0].contains("Greece") && line.starts_with("800 "), "{picks:?} {line}");
    let (picks, line) = on(&mut f, 1, -1);
    assert!(picks.len() == 1 && picks[0].contains("2026-02"), "{picks:?} {line}");
    // One chart over the page scrolls both ways.
    run(&mut f, Command::Dash(Dash::Select(0)));
    run(&mut f, Command::Dash(Dash::Full));
    f.v.simulate_resize(size(px(700.0), px(500.0)));
    draw(&mut f.v);
    f.v.simulate_event(gpui::ScrollEvent { position: point(px(350.0), px(300.0)), delta: gpui::ScrollDelta::Lines(point(0.0, -4.0)), ..Default::default() });
    f.v.simulate_event(gpui::ScrollEvent { position: point(px(350.0), px(300.0)), delta: gpui::ScrollDelta::Pixels(point(px(-250.0), px(0.0))), ..Default::default() });
    draw(&mut f.v);
    let first = read(&mut f, |w, _| w.page.first);
    assert!(first.line > 0 && first.column > 0, "{first:?}");
}

#[gpui::test]
fn the_icon_and_the_side_bar_make_a_pivot(cx: &mut TestAppContext) {
    let mut f = opened(cx);
    f.v.simulate_resize(size(px(1200.0), px(1200.0)));
    click(&mut f, "chart-kind-bar");
    click(&mut f, "chart-kind-pivot-table");
    let chart = |f: &mut Fixture| read(f, |w, cx| w.sql.results(w.session(cx)).and_then(|r| r.shown()).and_then(|s| s.chart.clone())).unwrap();
    assert_eq!(chart(&mut f).kind, Kind::Pivot);
    for (id, said) in [("chart-shade-next", "shaded"), ("chart-totals-next", "bare"), ("chart-show-next", "share"), ("chart-value-1-next", "how")] {
        let before = chart(&mut f);
        click(&mut f, id);
        assert_ne!(chart(&mut f).pivot, before.pivot, "{said}");
    }
    let before = chart(&mut f).pivot.within;
    click(&mut f, "chart-inside-next");
    assert_ne!(chart(&mut f).pivot.within, before);
}
