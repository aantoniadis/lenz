//! Pivot tables: their numbers against a database's own GROUP BY, and the steps from a result to a saved pivot.
use super::*;
use std::collections::HashMap;
use lenz_content::field_edit::Command as FieldEdit;
use crate::{chart::{Chart, Kind, Shape, Sort, Spot}, group::Aggregate, mark::Marked, pivot::{MAX_ACROSS, Pivot, Set, Share, Table}, result::{Column, Rows, Value}};

const COLUMNS: [&str; 6] = ["country", "city", "status", "total", "qty", "note"];

/// Rows with NULLs in every column, exact numbers, and a city's name in two countries.
fn sales(n: u64) -> Vec<Vec<Value>> {
    let mut seed = 7u64;
    let mut next = |of: u64| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) % of };
    let name = |of: &[&str], next: &mut dyn FnMut(u64) -> u64| match next(of.len() as u64 + 1) as usize { 0 => Value::Null, i => Value::Text(of[i - 1].into()) };
    (0..n).map(|_| vec![
        name(&["Greece", "Spain", "Japan", "NULL"], &mut next), name(&["Athens", "Rome", "Kyoto"], &mut next), name(&["paid", "open"], &mut next),
        if next(9) == 0 { Value::Null } else { Value::Decimal(format!("{}{}.{:02}", if next(5) == 0 { "-" } else { "" }, 1 + next(90_000), next(100))) },
        if next(9) == 0 { Value::Null } else { Value::Integer(next(50) as i64) },
        name(&["a", "b", "c"], &mut next),
    ]).collect()
}

fn rows(columns: &[&str], data: Vec<Vec<Value>>) -> Rows {
    let mut rows = Rows::new(columns.iter().map(|c| Column { name: (*c).to_owned(), declared: None }).collect());
    rows.add(data, false);
    rows
}

fn drawn(chart: &Chart, rows: &Rows) -> Table {
    let order: Vec<usize> = (0..rows.len()).collect();
    match chart.plot(rows, &order).shape { Shape::Table(t) => t, other => panic!("{other:?}") }
}

fn literal(v: &Value) -> String { match v { Value::Null => "null".into(), Value::Text(t) => format!("'{t}'"), v => v.display().into_owned() } }

fn full() -> Chart {
    let hows = vec![(3, Aggregate::Sum), (4, Aggregate::Average), (5, Aggregate::Count), (0, Aggregate::Count)];
    Chart { kind: Kind::Pivot, x: 0, series: Some(2), ys: vec![3, 4, 5], pivot: Pivot { within: [Some(1), None], hows, ..Pivot::default() }, ..Chart::default() }
}

/// The groups a pivot of country, city and status shows, as SQL names them.
const SETS: [&str; 6] = ["country, city, status", "country, city", "country, status", "country", "status", ""];

/// Every cell of the pivot by its line and column, `*` for a total.
fn cells(t: &Table) -> HashMap<(String, String, String), Vec<String>> {
    let (names, lines) = t.rows(true);
    let mut out: HashMap<(String, String, String), Vec<String>> = HashMap::new();
    let shown = |v: &Value| match v { Value::Null => "∅".to_owned(), v => v.display().into_owned() };
    for line in &lines {
        let (a, b) = match (&line[0], &line[1]) {
            (Value::Text(t), Value::Null) if t == "Total" => ("*".to_owned(), "*".to_owned()),
            (a, Value::Text(t)) if t == "Total" => (shown(a), "*".to_owned()),
            (a, b) => (shown(a), shown(b)),
        };
        for (c, name) in names.iter().enumerate().skip(2) {
            let status = name.split(" · ").next().unwrap();
            let status = match status { "Total" => "*", "NULL" => "∅", s => s };
            out.entry((a.clone(), b.clone(), status.to_owned())).or_default().push(match &line[c] { Value::Null => String::new(), Value::Real(r) => format!("{r:.6}"), v => v.display().into_owned() });
        }
    }
    out.retain(|_, v| v.iter().any(|v| !v.is_empty()));
    out
}

/// What the database says, a line per group: country, city, status, sum, average, count.
fn same_as(said: Vec<[Option<String>; 6]>, t: &Table) {
    let shown = |v: &Option<String>| v.clone().unwrap_or_else(|| "∅".into());
    let expected: HashMap<(String, String, String), Vec<String>> = said.into_iter().map(|r| ((shown(&r[0]), shown(&r[1]), shown(&r[2])),
        vec![r[3].clone().unwrap_or_default(), r[4].as_ref().map_or(String::new(), |a| format!("{:.6}", a.parse::<f64>().unwrap())), r[5].clone().unwrap_or_default()])).collect();
    let got = cells(t);
    assert_eq!(expected.len(), got.len());
    for (key, value) in &expected { assert_eq!(got.get(key), Some(value), "{key:?}"); }
}

fn grouped(sum: &str) -> String {
    SETS.map(|set| {
        let column = |c: &str| if set.split(", ").any(|s| s == c) { c.to_owned() } else { "'*'".to_owned() };
        format!("select {}, {}, {}, {sum}, avg(qty), count(note) from t{}{set}", column("country"), column("city"), column("status"), if set.is_empty() { "" } else { " group by " })
    }).join(" union all ")
}

fn table_of(data: &[Vec<Value>], number: &str) -> String {
    let lines: Vec<String> = data.iter().map(|r| format!("({})", r.iter().map(literal).collect::<Vec<_>>().join(","))).collect();
    format!("create table t(country text, city text, status text, total {number}, qty integer, note text); insert into t values {};", lines.join(","))
}

#[test]
fn every_cell_subtotal_and_total_is_the_databases_own() {
    // SQLite has no exact decimals: whole cents there.
    let mut data = sales(1_500);
    for r in &mut data { if let Value::Decimal(d) = &r[3] { r[3] = Value::Integer(d.replace('.', "").parse().unwrap()); } }
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(&table_of(&data, "integer")).unwrap();
    let mut query = db.prepare(&grouped("sum(total)")).unwrap();
    let text = |v: rusqlite::types::Value| match v { rusqlite::types::Value::Null => None, rusqlite::types::Value::Integer(i) => Some(i.to_string()), rusqlite::types::Value::Real(r) => Some(r.to_string()), rusqlite::types::Value::Text(t) => Some(t), other => panic!("{other:?}") };
    let said = query.query_map([], |r| Ok([0, 1, 2, 3, 4, 5].map(|i| text(r.get(i).unwrap())))).unwrap().map(Result::unwrap).collect();
    same_as(said, &drawn(&full(), &rows(&COLUMNS, data)));
}

#[test]
fn exact_numbers_are_duckdbs_to_the_digit() {
    let Ok(cli) = crate::duckdb::executable(None, Path::new("settings.json")) else { return eprintln!("no duckdb: skipped") };
    let data = sales(1_500);
    // Its own ROLLUP over the lines, beside the same for the columns.
    let sql = format!("{} select case when grouping(country) = 1 then '*' else country end a, case when grouping(city) = 1 then '*' else city end b, case when grouping(status) = 1 then '*' else status end c, sum(total)::varchar d, avg(qty)::varchar e, count(note)::varchar f \
        from t group by rollup(country, city), grouping sets ((status), ());", table_of(&data, "decimal(18, 2)"));
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("q.sql"), sql).unwrap();
    let out = std::process::Command::new(cli).args(["-json", "-f"]).arg(dir.path().join("q.sql")).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let said: Vec<serde_json::Map<String, serde_json::Value>> = serde_json::from_slice(&out.stdout).unwrap();
    let said = said.into_iter().map(|r| { let v: Vec<Option<String>> = r.values().map(|v| v.as_str().map(str::to_owned)).collect(); v.try_into().unwrap() }).collect();
    same_as(said, &drawn(&full(), &rows(&COLUMNS, data)));
}

fn few() -> Rows {
    let t = |s: &str| Value::Text(s.into());
    let n = Value::Integer;
    rows(&["country", "city", "status", "total"], vec![
        vec![t("Spain"), t("Rome"), t("paid"), n(5)], vec![t("Greece"), t("Athens"), t("paid"), n(10)], vec![t("Greece"), t("Athens"), t("open"), n(0)],
        vec![t("Greece"), t("Volos"), t("paid"), n(30)], vec![Value::Null, t("Rome"), t("paid"), n(55)],
    ])
}

fn paths(t: &Table) -> Vec<&str> { t.lines.iter().map(|l| l.path.as_str()).collect() }

#[test]
fn a_pivot_folds_sorts_and_shows_parts_of_its_totals() {
    let r = few();
    let mut c = Chart { kind: Kind::Pivot, x: 0, series: Some(2), ys: vec![3], pivot: Pivot { within: [Some(1), None], ..Pivot::default() }, ..Chart::default() };
    let t = drawn(&c, &r);
    assert_eq!(paths(&t), ["NULL", "NULL · Rome", "Greece", "Greece · Athens", "Greece · Volos", "Spain", "Spain · Rome", "Total"]);
    assert_eq!(t.heads.iter().map(|h| h.label()).collect::<Vec<_>>(), ["open · sum of total", "paid · sum of total", "Total · sum of total"]);
    // No rows is not zero.
    assert_eq!((t.lines[3].cell(0).map(|c| c.at), t.lines[4].cell(0), t.lines[7].cell(2).map(|c| c.at)), (Some(0.0), None, Some(100.0)));

    // The rows behind a cell, a line's total, and the corner.
    let at = |c, l| Marked::at(Spot::Cell(c, l));
    assert_eq!((t.rows_behind(&at(1, 3)), t.rows_behind(&at(2, 2)), t.rows_behind(&at(0, 4)), t.rows_behind(&at(2, 7)).len()), (vec![1], vec![1, 2, 3], vec![], 5));
    assert_eq!(t.mark_name(&at(2, 2)).as_deref(), Some("Greece · Total · sum of total"));

    // By a heading: greatest, least, then by name. Each line keeps its own inside it, those without a value last.
    c.set_pivot(&Set::Order(1), Some(&t));
    assert_eq!(paths(&drawn(&c, &r)), ["NULL", "NULL · Rome", "Greece", "Greece · Volos", "Greece · Athens", "Spain", "Spain · Rome", "Total"]);
    c.set_pivot(&Set::Order(1), Some(&t));
    assert_eq!(paths(&drawn(&c, &r)), ["Spain", "Spain · Rome", "Greece", "Greece · Athens", "Greece · Volos", "NULL", "NULL · Rome", "Total"]);
    c.set_pivot(&Set::Order(1), Some(&t));
    assert_eq!(c.pivot.order, None);
    c.sort = Sort::Value;
    assert_eq!(paths(&drawn(&c, &r))[0], "NULL");
    c.sort = Sort::Name;

    c.set_pivot(&Set::Fold(2), Some(&t));
    let folded = drawn(&c, &r);
    assert_eq!((paths(&folded), folded.lines[2].open, folded.lines[2].cell(2).map(|c| c.at)), (vec!["NULL", "NULL · Rome", "Greece", "Spain", "Spain · Rome", "Total"], Some(false), Some(40.0)));
    c.set_pivot(&Set::Fold(2), Some(&folded));
    assert_eq!(drawn(&c, &r), t);

    for (share, value) in [(Share::Row, 100.0), (Share::Column, 10.0), (Share::All, 10.0)] {
        c.pivot.share = share;
        let t = drawn(&c, &r);
        assert!(t.percent && t.lines[3].cell(1).is_some_and(|c| (c.at - value).abs() < 1e-9), "{share:?}");
    }
    c.pivot.hows = vec![(3, Aggregate::Average)];
    assert!(!drawn(&c, &r).percent, "an average is no part");
    let plot = c.plot(&r, &[0, 1, 2, 3, 4]);
    assert!(c.setting_ready(&Command::Pivot(Set::Share(Share::All)), &r, &plot).is_err() && c.setting_ready(&Command::Pivot(Set::Of(0, Aggregate::Count)), &r, &plot).is_err());
}

#[test]
fn columns_change_places_without_one_having_two() {
    let r = few();
    let mut c = Chart { kind: Kind::Pivot, x: 0, series: Some(2), ys: vec![3], pivot: Pivot { within: [Some(1), None], ..Pivot::default() }, ..Chart::default() };
    // A pivot has each column once; the kind it came from has its Y columns back.
    let mut bars = Chart { kind: Kind::BarLine, x: 0, series: Some(4), ys: vec![3, 4], ..Chart::default() };
    bars.set(&Command::ChartKind(Kind::Pivot));
    assert_eq!((bars.ys.as_slice(), bars.across()), (&[3][..], Some(4)));
    bars.set(&Command::ChartKind(Kind::Pivot));
    bars.set(&Command::ChartKind(Kind::BarLine));
    assert_eq!(bars.ys, [3, 4]);
    // X steps on to what is across, or inside it: they trade places.
    c.set(&Command::ChartX(2));
    assert_eq!((c.x, c.series, c.pivot.within), (2, Some(0), [Some(1), None]));
    c.set(&Command::ChartX(1));
    assert_eq!((c.x, c.series, c.pivot.within), (1, Some(0), [Some(2), None]));
    // A value that becomes a column of rows is no value; without values the rows are counted.
    c.set_pivot(&Set::Within(1, Some(3)), None);
    assert_eq!((c.ys.len(), c.pivot.within), (0, [Some(2), Some(3)]));
    let t = drawn(&c, &r);
    assert_eq!((t.heads[0].value.as_str(), t.lines.last().unwrap().cell(t.heads.len() - 1).map(|c| c.at)), ("rows", Some(5.0)));
    c.set_pivot(&Set::Within(0, None), None);
    assert_eq!(c.pivot.within, [Some(3), None], "what was inside it moves out");
    for i in 0..4 { c.set_pivot(&Set::Within(0, Some(i)), None); assert!(!drawn(&c, &r).lines.is_empty()); }
}

#[test]
fn a_wide_pivot_folds_the_rest_and_says_so_and_none_has_no_rows() {
    let data = (0..300).map(|i| vec![Value::Integer(i % 7), Value::Integer(if i < 250 { i % 150 } else { 3 }), Value::Integer(1)]).collect();
    let r = rows(&["k", "wide", "n"], data);
    let c = Chart { kind: Kind::Pivot, x: 0, series: Some(1), ys: vec![2], ..Chart::default() };
    let order: Vec<usize> = (0..300).collect();
    let plot = c.plot(&r, &order);
    let Shape::Table(t) = &plot.shape else { panic!() };
    assert_eq!((t.heads.len(), t.heads[MAX_ACROSS - 1].group.as_deref(), t.lines.last().unwrap().cell(MAX_ACROSS).map(|c| c.at)), (MAX_ACROSS + 1, Some("Other"), Some(300.0)));
    assert_eq!(plot.summary(), "Pivot table of 300 rows · 51 columns with the fewest rows are Other");
    let none = c.plot(&r, &[]);
    assert_eq!(none.problem, Some("No rows for a pivot table"));
    assert!(none.step(None, crate::GridMove::Down, false).is_none_or(|m| none.mark_name(&m).is_none()));
}

const SETUP: &str = "create table orders(id integer primary key, placed_at text, country text, city text, status text, total integer);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 599)
    insert into orders select i, date('2026-01-01', '+' || (i % 90) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, 'city ' || (i % 6), case when i % 5 then 'paid' else 'open' end, i from k;";
const QUERY: &str = "select placed_at, country, city, status, total from orders order by id";

fn shown(f: &Fixture) -> &Statement { f.results().shown().unwrap() }
fn table(f: &Fixture) -> &Table { shown(f).pivot().unwrap() }

#[test]
fn a_result_becomes_a_pivot_its_cell_the_rows_behind_it_and_a_file_that_opens_as_it_was() {
    let mut f = fixture(&[("Shop", SETUP)]);
    let file = f.console("Shop").with_file_name("work.sql");
    f.open(&file, &format!("{QUERY};\n"));
    f.run(Command::Run);
    f.run(Command::ShowPivot);
    f.run(Command::FetchAll);
    f.settle(|s, e| s.results(e).unwrap().shown().is_some_and(|s| !s.fetching && !s.rows.more));
    // Proposed: a column that repeats down, one of few values across, the sum of the measure.
    let c = shown(&f).chart.clone().unwrap();
    assert_eq!((c.x, c.series, c.ys.as_slice(), table(&f).lines.len(), table(&f).heads.len()), (1, Some(2), [4].as_slice(), 4, 7));
    assert_eq!(f.sql.ready(&Command::ShowPivot, f.editor.session()), Err("The pivot table is shown"));
    assert_eq!(f.sql.ready(&Command::FoldLine, f.editor.session()), Err("Select a cell of the pivot table first"));
    for c in [Command::ChartSeries(Some(3)), Command::Pivot(Set::Within(0, Some(2)))] { f.run(c); }
    assert_eq!((table(&f).lines.len(), table(&f).heads.len()), (3 + 6 + 1, 3));

    // The keys: a line closes and sorts by the marked column, whose mark goes along.
    f.run(Command::MarkChart(Some(Marked::at(Spot::Cell(1, 0)))));
    let name = shown(&f).mark.clone().unwrap().1;
    assert_eq!(name, "Greece · paid · sum of total");
    f.run(Command::FoldLine);
    assert_eq!((table(&f).lines[0].open, table(&f).lines.len()), (Some(false), 8));
    f.run(Command::SortLines);
    let (mark, still) = shown(&f).mark.clone().unwrap();
    assert_eq!((still, table(&f).mark_name(&mark).as_deref(), table(&f).order), (name.clone(), Some(name.as_str()), Some((1, false))));
    // The chart's list of settings names them as the side bar does.
    let settings: Vec<String> = { let s = shown(&f); let (c, p) = (s.chart.as_ref().unwrap(), s.plot.as_ref().unwrap()); c.settings(p).into_iter().map(|x| c.picker(x, s.rows.columns(), p)).map(|p| format!("{} {}", p.label, p.shown)).collect() };
    assert_eq!(settings, ["Kind Pivot Table", "Rows country", "Inside city", "Inside 2 none", "Columns status", "total Sum", "Show Value", "Sort paid · sum of total ↓", "Totals On", "Shade Off"]);

    f.run(Command::Copy);
    assert_eq!(f.sql.take_clipboard().as_deref(), Some(table(&f).lines.iter().find(|l| l.path == "Greece").unwrap().cell(1).unwrap().value.display().as_ref()));
    f.run(Command::ShowTheseRows);
    assert_eq!((shown(&f).plot.is_none(), shown(&f).order.len()), (true, 160));
    f.run(Command::ShowPivot);
    f.run(Command::MarkChart(None));
    f.run(Command::Copy);
    let all = f.sql.take_clipboard().unwrap();
    assert!(all.starts_with("country\tcity\topen\tpaid\tTotal\n") && all.lines().count() == 1 + 8, "{all}");

    // A file has every line, open or not; its totals when asked for.
    for (totals, lines) in [(false, 6), (true, 10)] {
        f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
        let path = f.dir.path().join(format!("p{totals}.csv"));
        f.sql.run(Command::ExportPath(path.display().to_string()), &mut f.editor).unwrap();
        if totals { for c in [Command::MenuMove(Move::Up), Command::MenuCycle(true), Command::MenuMove(Move::Down)] { f.sql.run(c, &mut f.editor).unwrap(); } }
        f.run(Command::MenuRun);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.lines().count(), 1 + lines, "{text}");
        assert_eq!(text.lines().next().unwrap().trim_end(), if totals { "country,city,open,paid,Total" } else { "country,city,open,paid" });
    }

    for c in [Command::ChartSeries(Some(3)), Command::Pivot(Set::Share(Share::Row)), Command::Pivot(Set::Shade(true)), Command::Pivot(Set::Of(4, Aggregate::Sum))] { f.run(c); }
    f.run(Command::Pivot(Set::Order(1)));
    let before = table(&f).clone();
    f.sql.run(Command::SaveChart, &mut f.editor).unwrap();
    for edit in [FieldEdit::SelectAll, FieldEdit::Insert("Orders".into())] { f.sql.run(Command::Edit(edit), &mut f.editor).unwrap(); }
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    let kept = f.sql.consoles().join("Shop/charts/Orders.sql");
    assert_eq!(std::fs::read_to_string(&kept).unwrap(), format!("-- chart: Orders\n-- pivot table, rows country, inside city, columns status, y sum total, show row, order \"paid · sum of total\", shaded\n{QUERY};\n"));
    f.sql.open_chart("Shop", kept, &mut f.editor);
    f.settle(|s, e| s.results(e).is_some_and(|r| r.shown().is_some_and(|s| s.plot.is_some() && !s.rows.more && !s.fetching)));
    // What was closed is not kept.
    let mut open = shown(&f).chart.clone().unwrap();
    open.pivot.closed = vec!["Greece".into()];
    assert_eq!(drawn(&open, &shown(&f).rows), before);
    // A change writes its line again.
    f.run(Command::Pivot(Set::Totals(false)));
    let state = f.editor.state();
    let snapshot = state.active().and_then(|t| state.view(t.id())).unwrap().snapshot();
    assert!(snapshot.copy_range(0..snapshot.len_bytes()).unwrap().contains("no totals, shaded\n"));
}

#[test]
fn a_pivot_on_a_dashboard_filters_the_others_by_what_its_cell_is() {
    let mut f = fixture(&[("Shop", SETUP)]);
    let put = |f: &Fixture, name: &str, text: &str| { let path = f.sql.consoles().with_file_name(name); std::fs::create_dir_all(path.parent().unwrap()).unwrap(); std::fs::write(&path, text).unwrap(); path };
    put(&f, "consoles/Shop/charts/pivot.sql", &format!("-- chart: Pivot\n-- pivot table, rows country, inside city, columns status, y sum total\n{QUERY};\n"));
    put(&f, "consoles/Shop/charts/bars.sql", &format!("-- chart: Bars\n-- bar, x country, y sum total\n{QUERY};\n"));
    let page = put(&f, "dashboards/Page.toml", "[lenz-dashboard]\ntitle = \"Page\"\n\n[[chart]]\nfile = \"../consoles/Shop/charts/pivot.sql\"\n\n[[chart]]\nfile = \"../consoles/Shop/charts/bars.sql\"\n");
    f.editor.dispatch(Code::Open(page));
    f.settle(|s, e| s.board(e).is_some_and(|b| b.cells.iter().all(|c| !c.reading)) && !s.dash_busy());
    let board = |f: &Fixture| f.sql.board(&f.editor).unwrap().cells.iter().map(|c| c.shown.as_ref().unwrap().order.len()).collect::<Vec<_>>();
    assert_eq!(board(&f), [600, 600]);
    // Greece's paid orders, then all of Greece, then everything paid.
    for (at, left) in [((1, 0), 160), ((2, 0), 200), ((1, 9), 480)] {
        f.sql.run(Command::Dash(crate::dash::Dash::Pick { tile: 0, mark: Marked::at(Spot::Cell(at.0, at.1)), add: false }), &mut f.editor).unwrap();
        f.settle(|s, _| !s.dash_busy());
        assert_eq!(board(&f), [600, left], "{at:?}");
        f.sql.run(Command::Dash(crate::dash::Dash::ClearPicks), &mut f.editor).unwrap();
        f.settle(|s, _| !s.dash_busy());
    }
}

/// Run with `--ignored --nocapture` in a release build.
#[test]
#[ignore = "a measurement"]
fn a_pivot_of_the_most_rows_takes_a_charts_time() {
    let t = |s: String| Value::Text(s);
    let data = (0..200_000i64).map(|i| (0..12).map(|c| match c { 0 => t(format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 28)), 1 => t(format!("country {}", i % 40)), 2 => t(format!("city {}", i % 2_000)), 3 => t(format!("s{}", i % 6)), c => Value::Integer(i * c % 1_000) }).collect()).collect();
    let r = rows(&["at", "country", "city", "status", "a", "b", "c", "d", "e", "f", "g", "h"], data);
    let order: Vec<usize> = (0..r.len()).collect();
    let pivot = |within: [Option<usize>; 2], ys: Vec<usize>| Chart { kind: Kind::Pivot, x: 1, series: Some(3), ys, pivot: Pivot { within, ..Pivot::default() }, ..Chart::default() };
    for (name, chart) in [("stacked bars", Chart { kind: Kind::Bar, x: 1, series: Some(3), ys: vec![4], ..Chart::default() }), ("heatmap", Chart { kind: Kind::Heatmap, x: 1, series: Some(3), ys: vec![4], ..Chart::default() }),
        ("bars by month", Chart { kind: Kind::Bar, x: 0, series: Some(3), ys: vec![4], by: Some(crate::dates::Period::Month), ..Chart::default() }), ("pivot", pivot([None, None], vec![4])), ("pivot, 2 levels", pivot([Some(2), None], vec![4])),
        ("pivot, 3 levels, 4 values", pivot([Some(2), Some(0)], vec![4, 5, 6, 7])), ("pivot of every row", Chart { x: 2, ..pivot([Some(0), Some(4)], vec![5]) })] {
        let mut times: Vec<f64> = (0..5).map(|_| { let at = Instant::now(); std::hint::black_box(chart.plot(&r, &order)); at.elapsed().as_secs_f64() * 1000.0 }).collect();
        times.sort_by(f64::total_cmp);
        let plot = chart.plot(&r, &order);
        println!("{name}: {:.1} ms (of 5: {:.1}–{:.1}), {} lines", times[2], times[0], times[4], plot.down().unwrap_or(0));
    }
}
