//! Dashboards, on real files and databases: read, pointed at, picked in, given values, laid out.
use super::*;
use lenz_content::field_edit::Command as FieldEdit;
use crate::{chart::{Axis, Shape, Spot}, dash::{Dash, board::{Board, Side, View}, file::{Change, Place, Show}}, mark::Marked, panel::Item};

const SALES: &str = "create table orders(id integer primary key, placed_at text, country text, total real);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 1199)
    insert into orders select i, date('2026-01-01', '+' || (i % 240) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, i from k;";
const AREA: &str = "-- chart: Revenue by country\n-- area, x placed_at by month, y sum total, series country, stacked\nselect placed_at, country, total from orders order by id;\n";
const BARS: &str = "-- chart: Countries\n-- bar, x Country, y sum amount\nselect country as Country, sum(total) as amount from orders group by 1 order by 1;\n";
const LINE: &str = "-- chart: Orders\n-- line, x day by week, y sum orders\nselect placed_at as day, count(*) as orders from orders where placed_at < '2026-06-01' group by 1;\n";
const KPIS: &str = "-- chart: Figures\n-- line, x month by month, y sum revenue\nselect date(placed_at, 'start of month') as month, sum(total) as revenue, count(*) as orders from orders group by 1;\n";
const PAGE: &str = "[lenz-dashboard]\ntitle = \"Shop\"\n\n[[chart]]\nfile = \"../consoles/Shop/charts/area.sql\"\nwidth = 7\nheight = 10\n\n[[chart]]\nfile = \"../consoles/Shop/charts/line.sql\"\nplace = \"below\"\n\n\
    [[chart]]\nfile = \"../consoles/Shop/charts/bars.sql\"\nwidth = 5\n\n[[chart]]\nfile = \"../consoles/Shop/charts/kpis.sql\"\nshow = \"figures\"\n";

fn put(f: &Fixture, name: &str, text: &str) -> PathBuf {
    let path = f.sql.consoles().with_file_name(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

fn board(f: &Fixture) -> &Board { f.sql.board(&f.editor).expect("a dashboard") }
fn does(f: &mut Fixture, d: Dash) { f.sql.run(Command::Dash(d), &mut f.editor).unwrap(); }
fn read(f: &mut Fixture) { f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.iter().all(|c| !c.reading)) && !s.dash_busy()); }

/// A shop with four charts, and `page` open.
fn shop(page: &str) -> Fixture {
    let mut f = fixture(&[("Shop", SALES)]);
    for (name, text) in [("area", AREA), ("bars", BARS), ("line", LINE), ("kpis", KPIS)] { put(&f, &format!("consoles/Shop/charts/{name}.sql"), text); }
    let path = put(&f, "dashboards/Shop sales.toml", page);
    f.editor.dispatch(Code::Open(path));
    read(&mut f);
    f.sql.set_page(View { lines: 30, narrow: false, gap: 1 }, &f.editor);
    f
}

fn text(f: &Fixture) -> String {
    let state = f.editor.state();
    let snapshot = state.active().and_then(|t| state.view(t.id())).unwrap().snapshot();
    snapshot.copy_range(0..snapshot.len_bytes()).unwrap()
}

fn names(f: &Fixture, i: usize) -> Vec<String> { board(f).plot(i).unwrap().series.iter().map(|s| s.name.clone()).collect() }

#[test]
fn a_dashboard_reads_its_charts_and_points_at_the_same_dates_in_all() {
    let mut f = shop(PAGE);
    let b = board(&f);
    assert_eq!((b.title(), b.problem.as_ref(), b.cells.len(), f.sql.area()), ("Shop", None, 4, Area::Results));
    assert!(b.status().starts_with("Read ") && b.status().len() == 10, "{}", b.status());
    assert_eq!(b.cells.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Revenue by country", "Orders", "Countries", "Figures"]);
    for i in 0..4 { assert_eq!(b.trouble(i), None); }
    assert_eq!((b.line(0).as_str(), b.line(2).as_str()), ("sum of total · placed_at by month", "sum of amount · Country"));
    assert!(f.sql.links.iter().all(|l| !l.writes));
    // August runs out before its end, but this year's August is long over: the last whole period is the last.
    let last = b.figures(3).unwrap();
    assert_eq!((last.of.as_deref(), last.against.as_deref(), last.list.len()), (Some("2026-08"), Some("2026-07"), 2));

    // March in the first is its weeks in the second, a month in the figures, and nothing in the countries.
    does(&mut f, Dash::Point(Some((0, Spot::X(2.0)))));
    let b = board(&f);
    assert!(b.line(0).starts_with("2026-03 · Greece "), "{}", b.line(0));
    let week = b.hover(1).unwrap();
    assert!(week.label.starts_with("2026-W1"), "{}", week.label);
    assert!(b.hover(2).is_none());
    let march = b.figures(3).unwrap();
    assert_eq!((march.of.as_deref(), march.against.as_deref()), (Some("2026-03"), Some("2026-02")));
    // 31 days of March, five orders a day.
    let db = rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap();
    let (revenue, orders, was): (f64, i64, f64) = db.query_row("select sum(total) filter (where placed_at like '2026-03%'), count(*) filter (where placed_at like '2026-03%'), sum(total) filter (where placed_at like '2026-02%') from orders", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
    assert_eq!(march.list[0].value.replace(',', ""), format!("{revenue}"));
    assert_eq!((march.list[0].change.as_deref().unwrap().replace(',', ""), march.list[1].value.as_str()), (format!("+{}", revenue - was), orders.to_string().as_str()));
    // A week in the second is its month in the others.
    does(&mut f, Dash::Point(Some((1, Spot::X(0.0)))));
    assert_eq!((board(&f).hover(0).unwrap().label.as_str(), board(&f).figures(3).unwrap().of.as_deref()), ("2026-01", Some("2026-01")));
    does(&mut f, Dash::Back);
    assert!(board(&f).at.is_none() && board(&f).hover(0).is_none());
}

#[test]
fn picks_filter_the_others_as_where_would_and_say_where_they_cannot() {
    let mut f = shop(PAGE);
    let all = board(&f).plot(0).unwrap().clone();
    let palette = lenz_content::theme::DARCULA;
    let japan = |f: &Fixture| { let p = board(f).plot(0).unwrap(); let i = p.series.iter().position(|s| s.name == "Japan").unwrap(); (p.color(&palette, i), p.series[i].points.iter().map(|p| p.0).collect::<Vec<_>>()) };
    let before = japan(&f);
    // The countries are 0 Greece, 1 Japan, 2 Spain; the column's name differs in case.
    let at = |n: usize| Marked::at(Spot::X(n as f64));
    does(&mut f, Dash::Pick { tile: 2, mark: at(1), add: false });
    assert_eq!((names(&f, 0), board(&f).picks.len(), board(&f).picks[0].name.as_str(), board(&f).picks[0].of.as_str()), (vec!["Japan".to_owned()], 1, "Japan", "Country"));
    assert_eq!(board(&f).cells[0].shown.as_ref().unwrap().order.len(), 400);
    assert_eq!(japan(&f), before, "it keeps its colour and its place");
    // The chart picked in keeps every bar; the ones without the column say so.
    assert_eq!(board(&f).plot(2).unwrap().series[0].points.len(), 3);
    assert_eq!(board(&f).marks(2), [at(1)]);
    assert!(board(&f).line(1).ends_with("no Country column, so not filtered"), "{}", board(&f).line(1));
    // Two of a column are either; two columns are both.
    does(&mut f, Dash::Pick { tile: 2, mark: at(0), add: true });
    assert_eq!(names(&f, 0), ["Greece", "Japan"]);
    does(&mut f, Dash::PickSeries { tile: 0, series: 0, add: false });
    assert_eq!(board(&f).picks.len(), 3);
    does(&mut f, Dash::ClearPicks);
    assert_eq!(board(&f).plot(0).unwrap().series, all.series);
    // A month in the first leaves the weeks' days of that month.
    does(&mut f, Dash::Pick { tile: 0, mark: at(1), add: false });
    let days = |f: &Fixture, i: usize| { let s = board(f).cells[i].shown.as_ref().unwrap(); s.order.iter().map(|r| s.rows.rows()[*r][0].display().into_owned()).collect::<Vec<_>>() };
    assert_eq!(board(&f).picks[0].name, "2026-02");
    assert!(board(&f).line(1).ends_with("no placed_at column, so not filtered"));
    put(&f, "consoles/Shop/charts/line.sql", &LINE.replace("as day", "as Placed_At").replace("x day", "x Placed_At"));
    does(&mut f, Dash::Refresh);
    read(&mut f);
    assert_eq!((days(&f, 1).len(), days(&f, 1)[0].as_str(), days(&f, 1)[27].as_str()), (28, "2026-02-01", "2026-02-28"));
    // Their axes stay as long as they were, so nothing jumps.
    let Axis::Labels(weeks) = &board(&f).plot(1).unwrap().axis else { panic!() };
    assert!(weeks.len() > 20, "{weeks:?}");
    // The rows behind what is picked.
    does(&mut f, Dash::Select(0));
    does(&mut f, Dash::Rows);
    assert_eq!((board(&f).full, board(&f).cells[0].listed.len()), (Some(true), 28 * 5));
    does(&mut f, Dash::Go(GridMove::Last));
    assert_eq!(board(&f).top, 28 * 5 - 29);
    does(&mut f, Dash::Back);
    // The same place again takes it back, as Escape does; a place of numbers is none.
    does(&mut f, Dash::Pick { tile: 0, mark: at(1), add: false });
    assert!(board(&f).picks.is_empty());
    does(&mut f, Dash::Pick { tile: 3, mark: at(1), add: false });
    assert!(board(&f).picks.len() < 2);
}

#[test]
fn layout_changes_are_edits_of_the_file_that_undo_byte_for_byte() {
    let mut f = shop(PAGE);
    assert_eq!(f.sql.run(Command::Dash(Dash::Wider), &mut f.editor), Err("Choose Edit Layout first"));
    does(&mut f, Dash::EditLayout);
    for (n, d) in [Dash::Wider, Dash::Shorter, Dash::Move(Side::Right), Dash::Place, Dash::Show, Dash::Remove, Dash::Drop(Change::Move { from: 0, to: 2, place: Place::Below })].into_iter().enumerate() {
        does(&mut f, Dash::Select(0));
        let before = text(&f);
        does(&mut f, d.clone());
        assert_ne!(text(&f), before, "{d:?}");
        assert_eq!(board(&f).problem, None, "{d:?}");
        does(&mut f, Dash::Undo);
        assert_eq!(text(&f), before, "{n} {d:?}");
    }
    assert_eq!(text(&f), PAGE);
    read(&mut f);
    // What is beside what, and the change a drop makes.
    let b = board(&f);
    assert_eq!((b.beside(0, Side::Right), b.beside(0, Side::Down), b.beside(1, Side::Right), b.beside(2, Side::Left), b.beside(0, Side::Up)), (Some(2), Some(1), Some(2), Some(0), None));
    assert_eq!(b.dropped(0, Some((2, 0.5, 0.2))), Some(Change::Swap(0, 2)));
    assert_eq!(b.dropped(0, Some((2, 0.5, 0.9))), Some(Change::Move { from: 0, to: 3, place: Place::Below }));
    assert_eq!((b.dropped(0, Some((0, 0.5, 0.5))), b.dropped(3, None)), (None, None));
    // A move keeps the rows read; the sizes dragged to show before they are kept.
    does(&mut f, Dash::Select(0));
    does(&mut f, Dash::Move(Side::Right));
    assert_eq!((board(&f).selected, board(&f).cells[2].title.as_str(), f.sql.dash_busy()), (2, "Revenue by country", false));
    assert!(board(&f).plot(2).is_some());
    does(&mut f, Dash::Sizing(Some((0, 40, 1))));
    assert_eq!((board(&f).slots[0].width, board(&f).slots[0].height, board(&f).sheet.tiles[0].width), (12, 3, 7));
    does(&mut f, Dash::Sized);
    assert_eq!((board(&f).sheet.tiles[0].width, board(&f).sheet.tiles[0].height), (12, 2));
    does(&mut f, Dash::Undo);
    assert_eq!((board(&f).sheet.tiles[0].width, board(&f).sheet.tiles[0].height), (7, 10), "one step");
    // As figures the chart is one of every measure.
    does(&mut f, Dash::Select(1));
    for show in [Show::Table, Show::Figures, Show::Chart] {
        does(&mut f, Dash::Show);
        read(&mut f);
        assert_eq!(board(&f).cells[1].show, show);
        if show != Show::Table { assert_eq!(board(&f).figures(1).unwrap().list[0].name, "orders"); }
    }
}

#[test]
fn values_are_never_sql_and_change_what_is_read() {
    let by = "-- chart: By day\n-- bar, x country, y sum total\nselect country, sum(total) as total from orders where placed_at >= :from and placed_at < :to and (:who is null or country = :who) group by 1;\n";
    let mut f = shop(PAGE);
    put(&f, "consoles/Shop/charts/bars.sql", by);
    does(&mut f, Dash::Refresh);
    read(&mut f);
    assert!(board(&f).trouble(2).unwrap().0.starts_with("Needs a value for :"), "{:?}", board(&f).trouble(2));
    assert_eq!(board(&f).wanted, ["from", "to", "who"]);
    let form = |f: &mut Fixture, values: [&str; 3]| {
        does(f, Dash::Values);
        let Some(Dialog::Prompt(p)) = f.sql.dialog().cloned() else { panic!() };
        assert_eq!(p.fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>(), ["period", "First day", "Last day", "who"]);
        while !matches!(f.sql.dialog(), Some(Dialog::Prompt(p)) if p.fields[0].value == "Two Dates") { f.sql.run(Command::MenuCycle(true), &mut f.editor).unwrap(); }
        for (i, v) in values.into_iter().enumerate() {
            f.sql.run(Command::MenuSelect(i + 1), &mut f.editor).unwrap();
            for edit in [FieldEdit::SelectAll, FieldEdit::Insert(v.into())] { f.sql.run(Command::Edit(edit), &mut f.editor).unwrap(); }
        }
        f.sql.run(Command::MenuPick(4), &mut f.editor)
    };
    assert!(form(&mut f, ["soon", "2026-02-28", ""]).is_err());
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    let bars = |f: &Fixture| board(f).cells[2].shown.as_ref().map(|s| s.rows.rows().iter().map(|r| (r[0].display().into_owned(), r[1].display().into_owned())).collect::<Vec<_>>()).unwrap_or_default();
    let db = rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap();
    let sum = |who: &str| db.query_row("select sum(total) from orders where placed_at >= '2026-02-01' and placed_at < '2026-03-01' and country = ?", [who], |r| r.get::<_, f64>(0)).unwrap();
    form(&mut f, ["2026-02-01", "2026-02-28", ""]).unwrap();
    read(&mut f);
    assert_eq!(bars(&f).iter().map(|(c, t)| (c.as_str(), t.parse::<f64>().unwrap())).collect::<Vec<_>>(), [("Greece", sum("Greece")), ("Japan", sum("Japan")), ("Spain", sum("Spain"))]);
    form(&mut f, ["2026-02-01", "2026-02-28", "Japan"]).unwrap();
    read(&mut f);
    assert_eq!(bars(&f).len(), 1);
    form(&mut f, ["2026-02-01", "2026-02-28", "Japan' or 1=1 --"]).unwrap();
    read(&mut f);
    assert_eq!((bars(&f).len(), board(&f).trouble(2).map(|t| t.0)), (0, Some("No rows".into())));
    assert!(text(&f).contains("Japan' or 1=1 --"));
    // Undo is the value before, read again.
    does(&mut f, Dash::Undo);
    read(&mut f);
    assert_eq!(bars(&f).len(), 1);
}

#[test]
fn a_dashboard_reads_only_after_a_yes_where_it_must_and_never_writes() {
    let mut f = shop(PAGE);
    // A statement that writes, two at once, no file, an unknown connection: each says so in its place.
    let bad = "[lenz-dashboard]\n[[chart]]\nfile = \"a.sql\"\nconnection = \"Shop\"\n[[chart]]\nfile = \"b.sql\"\nconnection = \"Shop\"\n[[chart]]\nfile = \"c.sql\"\nconnection = \"Shop\"\n[[chart]]\nfile = \"a.sql\"\nconnection = \"Other\"\n[[chart]]\nfile = \"d.sql\"\nconnection = \"Shop\"\n[[chart]]\nfile = \"d.sql\"\n[[chart]]\ntext = \"Words\"\n[[chart]]\nfile = \"d.sql\"\nconnection = \"Shop\"\nshow = \"table\"\n";
    for (name, sql) in [("a", "delete from orders"), ("b", "select 1; select 2"), ("d", "select 7 as n, 'x' as t")] { put(&f, &format!("repo/{name}.sql"), sql); }
    let page = put(&f, "repo/team.toml", bad);
    f.editor.dispatch(Code::Open(page));
    f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.len() == 8));
    let said = |f: &Fixture, i: usize| board(f).trouble(i).map(|t| t.0).unwrap_or_default();
    assert!(said(&f, 0).starts_with("It is not a query that only reads"));
    assert_eq!((said(&f, 1).as_str(), said(&f, 2).as_str()), ("Its file has more than one statement", "There is no file c.sql"));
    assert!(said(&f, 3).starts_with("There is no connection called Other here") && said(&f, 5).starts_with("Its connection is not known"));
    // It came from elsewhere, so nothing was sent; both tiles of one query are one.
    assert_eq!(board(&f).asks.as_deref(), Some("This dashboard runs 1 query on Shop."));
    assert!(!f.sql.dash_busy() && board(&f).cells[4].shown.is_none());
    does(&mut f, Dash::Allow);
    read(&mut f);
    assert_eq!((board(&f).asks.as_ref(), board(&f).cells[7].shown.as_ref().unwrap().rows.len(), board(&f).cells[6].text.as_deref()), (None, 1, Some("Words")));
    assert!(matches!(board(&f).figures(7).unwrap().list.as_slice(), [a, b] if a.value == "7" && b.value == "x"));

    // A Production connection is asked for in the user's own folder too.
    let list = std::fs::read_to_string(f.list()).unwrap().replace(".db\"\n", ".db\"\nproduction = true\n");
    std::fs::write(f.list(), list).unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    let own = put(&f, "dashboards/Other.toml", PAGE);
    f.editor.dispatch(Code::Open(own));
    f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.len() == 4));
    assert_eq!(board(&f).asks.as_deref(), Some("This dashboard runs 4 queries on Shop (Production)."));
}

#[test]
fn a_reading_that_fails_or_is_old_never_replaces_the_picture() {
    let mut f = shop(PAGE);
    let before = board(&f).plot(0).unwrap().clone();
    let db = rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap();
    db.execute_batch("alter table orders rename to sold").unwrap();
    does(&mut f, Dash::Refresh);
    assert!(board(&f).cells.iter().all(|c| c.reading) && board(&f).status() == "Reading 1 of 4…");
    assert_eq!(f.sql.run(Command::Dash(Dash::Refresh), &mut f.editor), Err("It is being read"));
    read(&mut f);
    let (why, old) = board(&f).trouble(0).unwrap();
    assert!(why.contains("no such table") && old, "{why}");
    assert_eq!(board(&f).plot(0).unwrap().series, before.series);
    db.execute_batch("alter table sold rename to orders").unwrap();
    does(&mut f, Dash::Refresh);
    // Closed while it reads: nothing stays of it.
    let tab = f.editor.state().active().unwrap().id();
    f.editor.dispatch(Code::CloseTab(tab));
    f.settle(|s, _| !s.dash_busy());
    assert!(f.sql.board(&f.editor).is_none() && f.sql.dash.is_empty());
}

#[test]
fn a_dashboard_is_made_filled_and_refreshed_by_itself() {
    let mut f = fixture(&[("Shop", SALES)]);
    let now = Arc::new(std::sync::Mutex::new(Instant::now()));
    let clock = now.clone();
    f.sql.config.clock = Arc::new(move || *clock.lock().unwrap());
    let chart = put(&f, "consoles/Shop/charts/area.sql", AREA);
    put(&f, "consoles/Shop/charts/bars.sql", BARS);
    f.editor.dispatch(Code::Open(chart));
    f.settle(|s, e| s.links.iter().any(|l| l.catalog.is_some()) && e.state().active().is_some_and(|t| t.loaded()));
    assert!(!f.sql.panel().rows().iter().any(|r| r.item == Item::Dashboards));
    does(&mut f, Dash::AddTo);
    let name = |f: &mut Fixture, text: &str| f.sql.run(Command::Edit(FieldEdit::Insert(text.into())), &mut f.editor).unwrap();
    name(&mut f, "Sales / week");
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.settle(|s, e| s.board(e).is_some_and(|b| b.plot(0).is_some()));
    let file = f.sql.dash_folder().join("Sales - week.toml");
    assert_eq!(text(&f), "[lenz-dashboard]\ntitle = \"Sales / week\"\n\n[[chart]]\nfile = \"../consoles/Shop/charts/area.sql\"\n");
    does(&mut f, Dash::AddChart);
    let rows = f.sql.pick(&f.editor).unwrap().1;
    assert_eq!(rows.iter().map(|r| (r.label.as_str(), r.detail.as_str())).collect::<Vec<_>>(), [("area", "Shop"), ("bars", "Shop")]);
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.settle(|s, e| s.board(e).is_some_and(|b| b.plot(1).is_some()));
    assert_eq!(board(&f).selected, 1);
    does(&mut f, Dash::Save);
    f.settle(|_, e| !e.state().active().and_then(|t| e.state().view(t.id())).unwrap().dirty());
    assert!(std::fs::read_to_string(&file).unwrap().ends_with("charts/bars.sql\"\n"));
    // In the panel, where it goes to the trash once its tab is closed.
    f.sql.panel.select_id("dashboards/Sales - week".into(), &["dashboards".into()]);
    f.sql.panel_dirty = true;
    f.sql.sync(&mut f.editor);
    assert!(f.sql.panel().selected_row().is_some_and(|r| r.item == Item::Dashboard(file.clone())));
    assert_eq!(f.sql.ready(&Command::Dash(Dash::Delete), &f.editor), if cfg!(target_os = "linux") { Err("Close its tab first") } else { Err("This platform has no trash Lenz SQL can use") });

    does(&mut f, Dash::Every);
    f.sql.run(Command::MenuPick(2), &mut f.editor).unwrap();
    f.settle(|_, _| true);
    assert!(text(&f).contains("refresh = 5\n") && board(&f).status().ends_with(", every 5 minutes"));
    let first = board(&f).cells[0].shown.as_ref().unwrap().id;
    let later = |minutes: u64| { let mut n = now.lock().unwrap(); *n += Duration::from_secs(60 * minutes); };
    later(4);
    f.sql.sync(&mut f.editor);
    assert!(!f.sql.dash_busy());
    later(2);
    f.sql.sync(&mut f.editor);
    assert!(f.sql.dash_busy());
    read(&mut f);
    assert_ne!(board(&f).cells[0].shown.as_ref().unwrap().id, first);
    // The text over the page, and a page whose text is wrong for a while.
    does(&mut f, Dash::Text);
    assert!(f.sql.area() == Area::Editor && f.sql.page_covers(&f.editor).is_none());
    f.editor.dispatch(Code::SelectAll);
    f.editor.dispatch(Code::InsertText { text: "[lenz-dashboard]\n[[chart]]\nwidth = \"x\"".into(), kind: code_core::text::EditKind::Paste });
    f.settle(|_, _| true);
    assert!(board(&f).problem.as_ref().unwrap().starts_with("Line 3") && board(&f).plot(0).is_some());
    let _ = Shape::Axes;
}

#[test]
fn a_dashboard_and_each_chart_have_colours_and_a_country_keeps_its_own_everywhere() {
    use crate::colors::{Colors, Hue, Inks};
    let mut f = shop(PAGE);
    let inks = |f: &Fixture, i: usize, name: &str| { let p = board(f).plot(i).unwrap(); p.inks(p.parts().iter().position(|n| n == name).unwrap()) };
    assert_eq!(inks(&f, 0, "Spain"), Inks::Of(Colors::Theme, 1));
    // One palette for the page, from its list.
    does(&mut f, Dash::Colors);
    let (title, rows, at) = f.sql.pick(&f.editor).unwrap();
    assert_eq!((title.as_str(), at, rows[3].label.as_str(), rows[3].inks), ("Dashboard Colors", 0, "Warm", Inks::All(Colors::Warm)));
    assert!(rows.iter().any(|r| r.label == "Greece") && rows.iter().any(|r| r.label == "orders"), "{rows:?}");
    f.sql.run(Command::MenuPick(3), &mut f.editor).unwrap();
    read(&mut f);
    assert_eq!((f.sql.dialog(), inks(&f, 0, "Spain"), inks(&f, 2, "amount")), (None, Inks::Of(Colors::Warm, 1), Inks::Of(Colors::Warm, 0)));
    // Greece is red on the whole page, and the list is there for the next.
    does(&mut f, Dash::Colors);
    let greece = f.sql.pick(&f.editor).unwrap().1.iter().position(|r| r.label == "Greece").unwrap();
    f.sql.run(Command::MenuPick(greece), &mut f.editor).unwrap();
    let (title, rows, _) = f.sql.pick(&f.editor).unwrap();
    assert_eq!((title.as_str(), rows[8].label.as_str(), rows[10].ready.is_err()), ("Color of Greece", "Red", true));
    f.sql.run(Command::MenuPick(8), &mut f.editor).unwrap();
    let (_, rows, at) = f.sql.pick(&f.editor).unwrap();
    assert_eq!((rows[at].label.as_str(), rows[at].detail.as_str(), rows[at].inks), ("Greece", "Red", Inks::One(Hue::Red)));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    // The first chart has its own palette here, where Greece stays red until it says otherwise.
    does(&mut f, Dash::Select(0));
    does(&mut f, Dash::TileColors);
    let (title, rows, at) = f.sql.pick(&f.editor).unwrap();
    assert_eq!((title.as_str(), rows[at].label.as_str(), rows[at].detail.as_str(), rows[5].label.as_str()), ("Chart Colors", "Dashboard's Colors", "Warm", "Cool"));
    f.sql.run(Command::MenuPick(5), &mut f.editor).unwrap();
    assert_eq!((inks(&f, 0, "Spain"), inks(&f, 0, "Greece"), inks(&f, 2, "amount")), (Inks::Of(Colors::Cool, 1), Inks::One(Hue::Red), Inks::Of(Colors::Warm, 0)));
    // A colour of one's own is typed.
    does(&mut f, Dash::TileColors);
    f.sql.run(Command::MenuPick(greece + 1), &mut f.editor).unwrap();
    for c in "#0a66c2".chars() { f.sql.run(Command::Edit(FieldEdit::Insert(c.to_string())), &mut f.editor).unwrap(); }
    assert_eq!(f.sql.pick(&f.editor).unwrap().1.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["#0a66c2"]);
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    assert_eq!(inks(&f, 0, "Greece"), Inks::One(Hue::Own(0x0a66c2)));
    let said = text(&f);
    assert!(said.contains("colors = \"warm\"\ncolor = { Greece = \"red\" }") && said.contains("height = 10\ncolors = \"cool\"\ncolor = { Greece = \"#0a66c2\" }"), "{said}");
    for _ in 0..4 { does(&mut f, Dash::Undo); read(&mut f); }
    assert_eq!((text(&f).as_str(), inks(&f, 0, "Greece")), (PAGE, Inks::Of(Colors::Theme, 0)));
    // A table has none.
    does(&mut f, Dash::EditLayout);
    does(&mut f, Dash::Show);
    read(&mut f);
    assert_eq!(f.sql.ready(&Command::Dash(Dash::TileColors), &f.editor), Err("Only a chart has colors"));
}
