//! A pivot table in the terminal: its headings, names, signs, cells and scrolling by the pointer and the keys.
use super::*;
use sql_core::{chart::{Kind, Shape, Spot}, dash::Dash, pivot::{Set, Table}};
use crate::chart::Hit;

const DATA: &str = "create table sales(country text, city text, day text, total integer);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 2399)
    insert into sales select case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, 'city ' || printf('%02d', i % 90), date('2026-01-01', '+' || (i * 7 % 365) || ' days'), 100 + i * 7 % 90 from k;";
const QUERY: &str = "select country, city, day, total from sales;";

fn run(app: &mut App, command: Command) { app.command(command); settle(app); }
fn plot(app: &App) -> &Table {
    match &app.sql.results(app.editor.session()).and_then(|r| r.shown()).unwrap().plot.as_ref().unwrap().shape { Shape::Table(t) => t, other => panic!("{other:?}") }
}
fn mark(app: &App) -> Option<(Spot, Spot)> { app.sql.results(app.editor.session()).and_then(|r| r.shown())?.mark.as_ref().map(|m| (m.0.from, m.0.to)) }
fn send(app: &mut App, kind: MouseEventKind, (column, row): (u16, u16), modifiers: KeyModifiers) { app.handle(Event::Mouse(MouseEvent { kind, column, row, modifiers })); }
fn press_at(app: &mut App, at: (u16, u16)) {
    send(app, MouseEventKind::Down(MouseButton::Left), at, KeyModifiers::NONE);
    send(app, MouseEventKind::Up(MouseButton::Left), at, KeyModifiers::NONE);
}
/// Where cell `(c, l)` is drawn, its heading above the first, its name before it.
fn at(hit: Option<Hit>, c: i32, l: i32) -> (u16, u16) {
    let Some(Hit::Table { at, names, width, .. }) = hit else { panic!("a pivot table") };
    (if c < 0 { names + 5 } else { at.x + c as u16 * width + width / 2 }, (i32::from(at.y) + l) as u16)
}

fn opened() -> (tempfile::TempDir, App) {
    let dir = folder(Some(DATA));
    let mut app = App::new(config(dir.path()));
    let path = app.sql.consoles().join("Numbers/console.sql");
    std::fs::write(&path, QUERY).unwrap();
    app.editor.0.dispatch(Code::Open(path.clone()));
    settle_until(&mut app, move |app| app.editor.session().state().active().is_some_and(|t| t.source() == path && t.loaded())
        && app.sql.ready(&Command::Run, app.editor.session()) != Err("Still connecting"));
    press(&mut app, KeyCode::F(9), KeyModifiers::NONE);
    settle(&mut app);
    keys(&mut app, &[KeyCode::F(6), KeyCode::Char('p')]);
    for command in [Command::FetchAll, Command::ChartSeries(Some(2)), Command::Pivot(Set::Within(0, Some(1)))] { run(&mut app, command); }
    (dir, app)
}

#[test]
fn a_pivot_sorts_by_its_headings_opens_by_its_signs_and_scrolls_both_ways() {
    let (_dir, mut app) = opened();
    let rows = screen(&mut app, 150, 40);
    for said in ["country · city", "2026-01", "▾ Greece", "sum of total", "Pivot table"] { assert!(shows(&rows, said), "no {said}: {rows:#?}"); }
    assert_eq!((plot(&app).lines.len(), plot(&app).heads.len()), (94, 13));
    // A heading orders the lines by it, pressed again the other way.
    let head = at(app.plot_at, 1, -1);
    press_at(&mut app, head);
    assert_eq!(plot(&app).order, Some((1, false)));
    assert!(shows(&screen(&mut app, 150, 40), "2026-02 ↓"));
    press_at(&mut app, head);
    assert_eq!(plot(&app).order, Some((1, true)));
    // The sign before a name closes its lines; the name itself marks all of its cells.
    screen(&mut app, 150, 40);
    let Some(Hit::Table { names, at: cells, .. }) = app.plot_at else { panic!() };
    press_at(&mut app, (names, cells.y));
    assert_eq!((plot(&app).lines.len(), plot(&app).lines[0].open, mark(&app)), (64, Some(false), None));
    assert!(shows(&screen(&mut app, 150, 40), "▸ "));
    press_at(&mut app, (names, cells.y));
    assert_eq!(plot(&app).lines.len(), 94);
    let name = at(app.plot_at, -1, 2);
    press_at(&mut app, name);
    assert_eq!(mark(&app), Some((Spot::Cell(0, 2), Spot::Cell(12, 2))));
    // The wheel moves the lines, a sideways one and Shift the columns, both kept where there is more to show.
    screen(&mut app, 100, 30);
    let over = at(app.plot_at, 1, 1);
    send(&mut app, MouseEventKind::ScrollDown, over, KeyModifiers::NONE);
    send(&mut app, MouseEventKind::ScrollDown, over, KeyModifiers::SHIFT);
    send(&mut app, MouseEventKind::ScrollRight, over, KeyModifiers::NONE);
    let rows = screen(&mut app, 100, 30);
    assert_eq!((app.chart_first.line, app.chart_first.column), (3, 2));
    assert!(shows(&rows, "columns 3–") && !shows(&rows, "2026-02") && shows(&rows, "2026-03"), "{rows:#?}");
    for _ in 0..30 { send(&mut app, MouseEventKind::ScrollRight, over, KeyModifiers::NONE); }
    screen(&mut app, 100, 30);
    let Some(Hit::Table { first, at: cells, width, .. }) = app.plot_at else { panic!() };
    assert_eq!(first.column + usize::from(cells.width / width), 13, "the last column is the last in view");
    // A click there is the cell drawn there.
    let cell = at(app.plot_at, 0, 1);
    press_at(&mut app, cell);
    assert_eq!(mark(&app), Some((Spot::Cell(first.column, 4), Spot::Cell(first.column, 4))));
    // The arrows bring the cell they go to into view.
    keys(&mut app, &[KeyCode::Left; 12]);
    screen(&mut app, 100, 30);
    assert_eq!((mark(&app).unwrap().1, app.chart_first.line, app.chart_first.column), (Spot::Cell(0, 4), 3, 0));
    // The keys: this column's order, the line closed and open, the rows behind a cell.
    keys(&mut app, &[KeyCode::Char('s')]);
    assert_eq!(plot(&app).order, Some((0, false)));
    let all = plot(&app).lines.len();
    keys(&mut app, &[KeyCode::Char(' ')]);
    assert!(plot(&app).lines.len() < all);
    keys(&mut app, &[KeyCode::Char(' ')]);
    assert_eq!(plot(&app).lines.len(), all);
    keys(&mut app, &[KeyCode::Char('r')]);
    let s = app.sql.results(app.editor.session()).and_then(|r| r.shown()).unwrap();
    assert_eq!((s.plot.is_none(), s.order.len()), (true, 68), "Greece in January");
}

#[test]
fn a_pivot_draws_at_any_size_with_every_setting() {
    let (_dir, mut app) = opened();
    let steps = [Command::Pivot(Set::Shade(true)), Command::ChartY(1), Command::Pivot(Set::Share(sql_core::pivot::Share::Row)), Command::Pivot(Set::Totals(false)), Command::Pivot(Set::Within(0, None)), Command::ChartSeries(None), Command::ChartY(3)];
    for step in steps {
        run(&mut app, step);
        for (w, h) in SIZES.iter().copied().chain([(39, 30), (60, 13), (79, 40), (150, 40)]) {
            screen(&mut app, w, h);
            for n in 0..40u16 { send(&mut app, MouseEventKind::Moved, (w * (n % 8) / 8, h * n / 40), KeyModifiers::NONE); screen(&mut app, w, h); }
            for _ in 0..40 { for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollRight] { send(&mut app, kind, (w / 3, h.saturating_sub(4)), KeyModifiers::NONE); } }
            screen(&mut app, w, h);
        }
    }
}

#[test]
fn a_pivot_on_a_dashboard_filters_by_a_cell_a_name_and_a_heading() {
    let dir = folder(Some(DATA));
    let own = dir.path().join("data/lenz-sql");
    let charts = own.join("consoles/Numbers/charts");
    std::fs::create_dir_all(&charts).unwrap();
    std::fs::create_dir_all(own.join("dashboards")).unwrap();
    std::fs::write(charts.join("pivot.sql"), format!("-- chart: Cities\n-- pivot table, rows country, inside city, columns day, by month, y sum total\n{QUERY}\n")).unwrap();
    std::fs::write(charts.join("all.sql"), QUERY).unwrap();
    let page = own.join("dashboards/Sales.toml");
    std::fs::write(&page, "[lenz-dashboard]\ntitle = \"Sales\"\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/pivot.sql\"\nwidth = 7\nheight = 20\n\n[[chart]]\nfile = \"../consoles/Numbers/charts/all.sql\"\nshow = \"table\"\nwidth = 5\nheight = 20\n").unwrap();
    let mut app = App::new(config(dir.path()));
    app.editor.0.dispatch(Code::Open(page));
    settle_until(&mut app, dash::read);
    let on = |app: &mut App, c: i32, l: i32| {
        screen(app, 150, 44);
        let t = app.page.tiles.iter().find(|t| t.tile == 0).unwrap();
        let (x, y) = at(t.plot, c, l);
        // The plot is placed in its chart's own cells.
        let (dx, dy) = (0..150).flat_map(|x| (0..44).map(move |y| (x, y))).find(|(sx, sy)| t.local(*sx, *sy) == Some((x, y))).unwrap();
        press_at(app, (dx, dy));
        settle_until(app, dash::read);
        let b = app.sql.board(app.editor.session()).unwrap();
        let said = (b.picks.iter().map(|p| p.name.clone()).collect::<Vec<_>>(), b.line(1));
        keys(app, &[KeyCode::Esc]);
        settle_until(app, dash::read);
        said
    };
    let (picks, _) = on(&mut app, 0, 1);
    assert!(picks.len() == 1 && picks[0].contains("city 00") && picks[0].contains("2026-01"), "{picks:?}");
    let (picks, line) = on(&mut app, -1, 0);
    assert!(picks.len() == 1 && picks[0].contains("Greece") && line.starts_with("800 "), "{picks:?} {line}");
    let (picks, line) = on(&mut app, 1, -1);
    assert!(picks.len() == 1 && picks[0].contains("2026-02"), "{picks:?} {line}");
    // One chart over the page scrolls both ways.
    app.command(Command::Dash(Dash::Select(0)));
    app.command(Command::Dash(Dash::Full));
    screen(&mut app, 80, 24);
    for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollRight] { send(&mut app, kind, (40, 14), KeyModifiers::NONE); }
    screen(&mut app, 80, 24);
    assert_eq!((app.page.first.line, app.page.first.column), (3, 1));
}

#[test]
fn the_list_of_kinds_and_the_side_bar_make_a_pivot() {
    let (_dir, mut app) = opened();
    choose_kind(&mut app, "bar");
    keys(&mut app, &[KeyCode::Enter]);
    choose_kind(&mut app, "pivot");
    keys(&mut app, &[KeyCode::Enter]);
    let chart = |app: &App| app.sql.results(app.editor.session()).and_then(|r| r.shown()).and_then(|s| s.chart.clone()).unwrap();
    assert_eq!(chart(&app).kind, Kind::Pivot);
    let rows = screen(&mut app, 120, 60);
    for said in [" Rows     ‹ ", " Inside   ‹ ", " Columns  ‹ ", " By       ‹ ", " total    ‹ Sum", " Show     ‹ ", " Totals   ‹ On", " Shade    ‹ Off"] { assert!(shows(&rows, said), "no {said}: {rows:#?}"); }
    for set in [Set::Shade(true), Set::Totals(false)] {
        let before = chart(&app);
        screen(&mut app, 120, 60);
        click_control(&mut app, &Command::Pivot(set));
        assert_ne!(chart(&app).pivot, before.pivot);
    }
}
