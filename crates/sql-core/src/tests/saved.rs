//! Saved charts: kept, listed, opened and changed, on real files.
use super::*;
use lenz_content::field_edit::Command as FieldEdit;
use crate::{chart, dates::Period, group::Aggregate, panel::Item};

const SALES: &str = "create table orders(id integer primary key, placed_at text, country text, total real);
    with recursive k(i) as (select 0 union all select i + 1 from k where i < 1199)
    insert into orders select i, date('2026-01-01', '+' || (i % 240) || ' days'), case i % 3 when 0 then 'Greece' when 1 then 'Spain' else 'Japan' end, i from k;";
const QUERY: &str = "select placed_at, country, total from orders order by id";

fn text(f: &Fixture) -> String {
    let state = f.editor.state();
    let view = state.active().and_then(|t| state.view(t.id())).unwrap();
    let snapshot = view.snapshot();
    snapshot.copy_range(0..snapshot.len_bytes()).unwrap()
}

fn shown(f: &Fixture) -> &Statement { f.results().shown().unwrap() }

/// Runs the statement at the start of a file and draws it as the mock-up's chart.
fn charted(f: &mut Fixture, sql: &str) {
    let file = f.console("Shop").with_file_name("work.sql");
    f.open(&file, sql);
    f.caret(sql.find("select").unwrap());
    f.run(Command::Run);
    f.run(Command::ShowChart);
    f.run(Command::FetchAll);
    f.settle(|s, e| s.results(e).unwrap().shown().is_some_and(|s| !s.fetching && !s.rows.more));
    for c in [Command::ChartKind(chart::Kind::Area), Command::ChartSeries(Some(1)), Command::ChartBy(Some(Period::Month)), Command::ChartStack(chart::Stack::Stacked), Command::ChartValue(chart::Measure::With(Aggregate::Sum))] { f.run(c); }
}

fn types(f: &mut Fixture, text: &str) {
    for edit in [FieldEdit::SelectAll, FieldEdit::Insert(text.into())] { f.sql.run(Command::Edit(edit), &mut f.editor).unwrap(); }
}

fn save(f: &mut Fixture, name: &str) {
    f.sql.run(Command::SaveChart, &mut f.editor).unwrap();
    types(f, name);
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
}

fn charts(f: &Fixture) -> Vec<String> { f.sql.panel().rows().iter().filter(|r| matches!(r.item, Item::Chart(_))).map(|r| r.label.clone()).collect() }

fn activate(f: &mut Fixture, label: &str) {
    let at = f.sql.panel().rows().iter().position(|r| r.label == label && matches!(r.item, Item::Chart(_))).unwrap();
    f.sql.run(Command::PanelActivate(at), &mut f.editor).unwrap();
}

#[test]
fn a_saved_chart_opens_as_it_was_and_its_file_runs_anywhere() {
    let mut f = fixture(&[("Shop", SALES)]);
    assert!(!f.sql.panel().rows().iter().any(|r| r.item == Item::Charts));
    charted(&mut f, &format!("{QUERY};\n"));
    let before = shown(&f).plot.clone().unwrap();
    save(&mut f, "Revenue by country");
    let file = f.sql.consoles().join("Shop/charts/Revenue by country.sql");
    let kept = std::fs::read_to_string(&file).unwrap();
    assert_eq!(kept, format!("-- chart: Revenue by country\n-- area, x placed_at by month, y sum total, series country, stacked\n{QUERY};\n"));
    let db = rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap();
    db.execute_batch(&kept).unwrap_or_else(|e| assert!(matches!(e, rusqlite::Error::ExecuteReturnedResults), "{e}"));

    // It is in the panel; opened there, it reads every row and draws the same.
    f.sql.sync(&mut f.editor);
    assert_eq!((charts(&f), f.sql.notice()), (vec!["Revenue by country".to_owned()], Some("Saved chart Revenue by country")));
    activate(&mut f, "Revenue by country");
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| s.plot.is_some() && !s.fetching && !s.rows.more));
    let s = shown(&f);
    assert_eq!((s.title().as_str(), s.rows.len(), f.sql.area()), ("Revenue by country", 1200, Area::Results));
    let plot = s.plot.clone().unwrap();
    assert_eq!((plot.kind, &plot.series, plot.y, plot.period), (before.kind, &before.series, before.y, before.period));

    // A change of the chart is an edit of its line, which Undo takes back; the marks of the run stay.
    f.run(Command::ChartKind(chart::Kind::Line));
    assert_eq!(text(&f), kept.replace("area, ", "line, ").replace(", stacked", ""));
    assert_eq!(text(&f).get(shown(&f).range.clone()), Some(QUERY));
    assert!(!gutter(&f).is_empty());
    f.run(Command::ChartBy(Some(Period::Week)));
    assert!(text(&f).contains("by week"));
    let tab = f.editor.state().active().unwrap().id();
    for _ in 0..2 { f.editor.dispatch(Code::Undo { tab }); }
    assert_eq!(text(&f), kept);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), kept, "nothing is written before the user saves");

    // The name is taken now, and one without letters or with a path in it stays in the folder.
    f.sql.run(Command::SaveChart, &mut f.editor).unwrap();
    assert_eq!(f.sql.prompt_ready(&f.editor), Err("There is a chart of this name"));
    types(&mut f, "  ");
    assert_eq!(f.sql.prompt_ready(&f.editor), Err("Give the chart a name"));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    save(&mut f, "../Other/x");
    assert!(f.sql.consoles().join("Shop/charts/-Other-x.sql").exists());

    // Its file goes to the trash, once its tab is closed.
    f.sql.sync(&mut f.editor);
    let at = f.sql.panel().rows().iter().position(|r| r.label == "Revenue by country").unwrap();
    f.sql.run(Command::PanelSelect(at), &mut f.editor).unwrap();
    assert!(f.sql.row_commands().contains(&Command::DeleteChart));
    if cfg!(target_os = "linux") {
        assert_eq!(f.sql.ready(&Command::DeleteChart, &f.editor), Err("Close its tab first"));
        let at = f.sql.panel().rows().iter().position(|r| r.label == "-Other-x").unwrap();
        f.sql.run(Command::PanelSelect(at), &mut f.editor).unwrap();
        f.sql.run(Command::DeleteChart, &mut f.editor).unwrap();
        f.sql.sync(&mut f.editor);
        assert_eq!((charts(&f), f.sql.notice()), (vec!["Revenue by country".to_owned()], Some("Moved chart -Other-x to the trash")));
    }
}

#[test]
fn chart_lines_that_do_not_fit_leave_the_table_and_the_file_and_say_why() {
    let mut f = fixture(&[("Shop", SALES)]);
    for (n, (lines, why)) in [("-- bars, x country", "“bars” is no setting of a chart."), ("-- bar, x land, y total", "There is no column `land`."), ("-- bar, x total, y country", "`country` as a Y column"), ("", "A setting is missing"),
        ("-- bar, x country by month, y total", "`by`: ")].into_iter().enumerate() {
        let sql = format!("-- chart: Odd\n{lines}{}select country, total from orders;\n", if lines.is_empty() { "" } else { "\n" });
        f.open(&f.console("Shop").with_file_name(format!("odd{n}.sql")), &sql);
        f.caret(sql.find("select").unwrap());
        f.run(Command::Run);
        let s = shown(&f);
        let (said, opens) = s.strip().unwrap_or_else(|| panic!("{lines}"));
        assert!(said.starts_with("The saved chart is not drawn: ") && said.contains(why) && opens.is_none() && s.plot.is_none() && !s.order.is_empty(), "{lines}: {said}");
        // Charted by hand, a line Lenz could not read stays; one that named what is gone is mended.
        f.run(Command::ShowChart);
        f.run(Command::ChartKind(chart::Kind::Donut));
        assert_eq!(text(&f) == sql, [0, 3].contains(&n), "{}", text(&f));
        assert_eq!(shown(&f).strip().is_none(), ![0, 3].contains(&n));
    }
    // Edited since it ran, its line is not guessed at.
    let sql = "-- chart: A\n-- bar, x country, y total\nselect country, total from orders;\n";
    f.open(&f.console("Shop").with_file_name("edited.sql"), sql);
    f.caret(sql.find("select").unwrap());
    f.run(Command::Run);
    f.editor.dispatch(Code::InsertText { text: "/* new */ ".into(), kind: code_core::text::EditKind::Typing });
    let now = text(&f);
    f.run(Command::ChartKind(chart::Kind::Pie));
    assert!(text(&f) == now && f.sql.notice().unwrap().contains("stays as it was"));
}

#[test]
fn a_chart_with_parameters_keeps_them_and_one_that_may_write_waits_for_the_user() {
    let mut f = fixture(&[("Shop", SALES)]);
    let sql = "select country, total from orders where total >= :least";
    f.open(&f.console("Shop").with_file_name("work.sql"), sql);
    f.caret(0);
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    types(&mut f, "1190");
    f.run(Command::MenuRun);
    f.run(Command::ShowChart);
    save(&mut f, "Large");
    let kept = std::fs::read_to_string(f.sql.consoles().join("Shop/charts/Large.sql")).unwrap();
    assert!(kept.contains(":least") && !kept.contains("1190"), "{kept}");
    f.sql.sync(&mut f.editor);
    activate(&mut f, "Large");
    f.settle(|s, _| s.dialog().is_some());
    assert!(matches!(f.sql.dialog(), Some(Dialog::Prompt(p)) if matches!(p.kind, PromptKind::Parameters(_))));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();

    let folder = f.sql.consoles().join("Shop/charts");
    std::fs::write(folder.join("Two.sql"), "delete from orders;\nselect 1;\n").unwrap();
    std::fs::write(folder.join("Write.sql"), "-- chart: W\n-- bar, x a\ndelete from orders returning id;\n").unwrap();
    f.sql.panel.read_consoles(&f.sql.consoles.clone());
    f.sql.panel_dirty = true;
    f.sql.sync(&mut f.editor);
    f.sql.links[0].writes = true;
    for name in ["Two", "Write"] {
        activate(&mut f, name);
        f.settle(|_, e| e.state().active().is_some_and(|t| t.loaded()));
        for _ in 0..3 { f.sql.sync(&mut f.editor); }
        assert!(f.sql.pending_run.is_none() && f.sql.results(&f.editor).is_none() && f.sql.notice().unwrap().starts_with("Run it to see its chart"));
    }
    let db = rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap();
    assert_eq!(db.query_row("select count(*) from orders", [], |r| r.get::<_, i64>(0)).unwrap(), 1200);
}
