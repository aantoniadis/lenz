//! Comparing two results: against a database's own EXCEPT ALL, and the steps from a kept result to an exported file.
use super::*;
use std::sync::atomic::AtomicBool;
use lenz_content::field_edit::Command as FieldEdit;
use crate::{diff::{By, Diff, Side, Sign, Step, Wish}, result::{Column, Rows, Value, View}, table::Mark};

fn t(s: &str) -> Value { Value::Text(s.into()) }
fn d(s: &str) -> Value { Value::Decimal(s.into()) }
const N: fn(i64) -> Value = Value::Integer;

fn side(columns: &[&str], data: Vec<Vec<Value>>) -> Side {
    let mut rows = Rows::new(columns.iter().map(|c| Column { name: (*c).to_owned(), declared: None }).collect());
    rows.add(data, false);
    Side { statement: 0, title: "r".into(), connection: ("c".into(), "C".into()), sql: String::new(), rows: Arc::new(rows), ran: Instant::now(), key: Vec::new(), names: columns.iter().map(|c| *c == "id").collect() }
}

fn by(columns: &[&str]) -> By { By::Columns(columns.iter().map(|c| (*c).to_owned()).collect()) }

fn compared(before: Side, after: Side, wish: Wish) -> Diff {
    let mut diff = Diff::new([before, after], wish).unwrap();
    let made = diff.job().run(&AtomicBool::new(false)).unwrap();
    diff.take(made);
    diff
}

fn counts(diff: &Diff) -> [usize; 4] { Sign::ALL.map(|s| diff.count(s)) }

/// Every line shown as its sign and values, a changed one as `before→after`.
fn lines(diff: &Diff, width: usize) -> Vec<String> {
    diff.order(&View::default()).into_iter().map(|l| (0..width).map(|c| {
        let value = diff.value(l, c).unwrap().display().into_owned();
        diff.was(l, c).map_or(value.clone(), |w| format!("{}→{value}", w.display()))
    }).collect::<Vec<_>>().join(" ")).collect()
}

#[test]
fn what_differs_is_what_duckdbs_except_all_says_both_ways() {
    let Ok(cli) = crate::duckdb::executable(None, Path::new("settings.json")) else { return eprintln!("no duckdb: skipped") };
    let mut seed = 11u64;
    let mut next = |of: u64| { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) % of };
    // Few values, so that rows are there several times; the exact number has more digits in the later result.
    let mut make = |n: u64, places: usize| -> Vec<Vec<Value>> { (0..n).map(|_| vec![
        if next(12) == 0 { Value::Null } else { N(next(9) as i64) },
        if next(9) == 0 { Value::Null } else { d(&format!("{}{}.{}{}", if next(4) == 0 { "-" } else { "" }, next(2), next(3) * 5, "0".repeat(places - 1))) },
        match next(7) { 0 => Value::Null, 1 => Value::Real(f64::NAN), 2 => Value::Real(-0.0), 3 => Value::Real(0.0), n => Value::Real(n as f64 / 4.0) },
        match next(4) { 0 => Value::Null, 1 => t(""), 2 => t("a"), _ => t("NULL") },
    ]).collect() };
    let (before, after) = (make(900, 2), make(1_000, 4));
    let literal = |v: &Value| match v { Value::Null => "null".to_owned(), Value::Text(t) => format!("'{t}'"), Value::Real(r) => format!("'{r}'::double"), v => v.display().into_owned() };
    let values = |data: &[Vec<Value>]| data.iter().map(|r| format!("({})", r.iter().map(literal).collect::<Vec<_>>().join(","))).collect::<Vec<_>>().join(",");
    let said = |sql: &str| -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let text = "coalesce(id::text, '∅') || '|' || coalesce(amount::decimal(12, 4)::text, '∅') || '|' || case when x is null then '∅' when isnan(x) then 'nan' else (x * 4)::bigint::text end || '|' || coalesce(note, '∅')";
        std::fs::write(dir.path().join("q.sql"), format!("create table a(id integer, amount decimal(10, 2), x double, note text); insert into a values {}; create table b(id integer, amount decimal(12, 4), x double, note text); insert into b values {};\nselect {text} v from ({sql}) order by 1;", values(&before), values(&after))).unwrap();
        let out = std::process::Command::new(&cli).args(["-json", "-f"]).arg(dir.path().join("q.sql")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout).unwrap().into_iter().map(|r| r["v"].as_str().unwrap().to_owned()).collect()
    };
    let told = |values: [&Value; 4]| {
        let [id, amount, x, note] = values;
        let amount = match amount { Value::Decimal(d) => { let v: f64 = d.parse().unwrap(); format!("{:.4}", v + 0.0) } _ => "∅".into() };
        let x = match x { Value::Real(r) if r.is_nan() => "nan".into(), Value::Real(r) => format!("{}", (r * 4.0) as i64), _ => "∅".to_owned() };
        let text = |v: &Value| match v { Value::Null => "∅".to_owned(), v => v.display().into_owned() };
        format!("{}|{amount}|{x}|{}", text(id), text(note))
    };
    let (new, gone) = (said("select * from b except all select * from a"), said("select * from a except all select * from b"));
    assert!(new.len() > 100 && gone.len() > 100 && new.len() < 900);
    let columns = ["id", "amount", "x", "note"];
    for by in [by(&[]), by(&["id"]), by(&["id", "note"]), By::Itself] {
        let diff = compared(side(&columns, before.clone()), side(&columns, after.clone()), Wish { by: by.clone(), under: None });
        let (mut found, mut lost) = (Vec::new(), Vec::new());
        for l in diff.order(&View::default()) {
            let now = [1, 2, 3, 4].map(|c| diff.value(l, c).unwrap());
            match diff.sign(l).unwrap() {
                Sign::New => found.push(told(now)),
                Sign::Gone => lost.push(told(now)),
                Sign::Changed => { found.push(told(now)); lost.push(told([1, 2, 3, 4].map(|c| diff.was(l, c).unwrap_or_else(|| diff.value(l, c).unwrap())))); }
                Sign::Same => panic!("a row that is the same is no difference"),
            }
        }
        found.sort();
        lost.sort();
        assert_eq!((&found, &lost), (&new, &gone), "{by:?}");
        assert_eq!(diff.count(Sign::Same) + new.len(), after.len());
        if let By::Columns(c) = &by { assert_eq!(diff.count(Sign::Changed) > 0, !c.is_empty()); }
    }
}

#[test]
fn rows_find_each_other_by_key_and_columns_by_name() {
    let before = side(&["id", "city", "total", "old"], vec![vec![N(1), t("Athens"), d("1.0"), N(0)], vec![N(2), t("Volos"), N(20), N(0)], vec![N(3), Value::Null, N(30), N(0)], vec![N(4), t("Chania"), N(40), N(0)]]);
    // Another order of rows and columns, a number written otherwise, and columns only one of them has.
    let after = side(&["total", "id", "new", "City"], vec![vec![N(30), N(3), N(9), t("")], vec![N(25), N(2), N(9), t("Volos")], vec![N(5), N(5), N(9), t("Rome")], vec![d("1.00"), N(1), N(9), t("Athens")]]);
    let diff = compared(before.clone(), after.clone(), Wish::default());
    assert_eq!((diff.key_names(), counts(&diff)), (vec!["id".to_owned()], [2, 1, 1, 1]));
    assert_eq!(diff.verdict(), "2 changed · 1 new · 1 gone · 1 the same");
    // In the later one's order, a row that is gone after the one it followed. NULL is not empty text.
    assert_eq!(lines(&diff, 4), ["~ changed 30 3 NULL→", "− gone 40 4 Chania", "~ changed 20→25 2 Volos", "+ new 5 5 Rome"]);
    assert_eq!((diff.mark(0, 1), diff.mark(0, 3), diff.mark(1, 1)), (Mark::None, Mark::Edited, Mark::Deleted));
    let labels: Vec<String> = diff.chips().into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["2 changed", "1 new", "1 gone", "1 the same", "2 columns not compared", "Matched by id", "Every difference counts"]);
    assert!(diff.pages()[0].text.contains("Only in the one before, and not compared: old.\nOnly in the one after, and not compared: new."));

    // The rows of a filter hold it before or after; an export has both values, each as its own type.
    let found = |filter: &str| diff.order(&View { filter: filter.into(), ..View::default() }).len();
    assert_eq!((found("20"), found("25"), found("volos"), found("athens")), (1, 1, 1, 0));
    let (names, rows) = diff.table(&diff.order(&View::default()));
    assert_eq!(names, ["change", "total before", "total after", "id", "City before", "City after"]);
    assert_eq!(rows[1], [t("gone"), N(40), Value::Null, N(4), t("Chania"), Value::Null]);
    assert_eq!(rows[2], [t("changed"), N(20), N(25), N(2), t("Volos"), t("Volos")]);
    assert_eq!(diff.viewed(2, 1, |v| v.full()).as_deref(), Some("Before\n20\n\nAfter\n25\n\nDifference\n+5 (+25%)"));

    let real = |a: f64, b: f64| compared(side(&["id", "x"], vec![vec![N(1), Value::Real(a)]]), side(&["id", "x"], vec![vec![N(1), Value::Real(b)]]), Wish::default()).viewed(0, 2, |v| v.full()).unwrap();
    assert_eq!(real(242.83, 257.83000000000004), "Before\n242.83\n\nAfter\n257.83000000000004\n\nDifference\n+15.0 (+6.18%)");
    assert!(real(0.1, 0.30000000000000004).ends_with("\n+0.2 (+200%)") && real(1e300, 2e300).contains("\n+1") && real(1e-9, 3e-9).ends_with("(+200%)"));

    // A primary key both show wins over an id; whole rows know no change.
    let with = |mut s: Side, key: Vec<usize>| { s.key = key; s };
    assert_eq!(compared(with(before.clone(), vec![1]), with(after.clone(), vec![3]), Wish::default()).key_names(), ["City"]);
    assert_eq!(compared(with(before.clone(), vec![1]), with(after.clone(), vec![1]), Wish::default()).key_names(), ["id"], "another table's key");
    assert_eq!(counts(&compared(before, after, Wish { by: by(&[]), under: None })), [0, 3, 3, 1]);
}

#[test]
fn a_key_is_the_first_columns_that_name_each_row_and_never_a_measure() {
    let made = |rows: Vec<Vec<Value>>| compared(side(&["day", "city", "avg", "n"], rows.clone()), side(&["day", "city", "avg", "n"], rows), Wish::default());
    assert_eq!(made(vec![vec![N(1), t("a"), Value::Real(1.5), N(1)], vec![N(2), t("a"), Value::Real(2.5), N(2)]]).key_names(), ["day"]);
    assert_eq!(made(vec![vec![N(1), t("a"), Value::Real(1.5), N(1)], vec![N(1), t("b"), Value::Real(2.5), N(2)]]).key_names(), ["day", "city"]);
    let none = made(vec![vec![N(1), t("a"), Value::Real(1.5), N(1)], vec![N(1), t("a"), Value::Real(2.5), N(2)]]);
    assert_eq!((none.key_names().len(), none.verdict(), none.ready(Step::Under)), (0, "Same: 2 rows".to_owned(), Err("Whole rows are compared: choose what rows are matched by first")));
    assert!(Diff::new([side(&["a"], vec![]), side(&["b"], vec![])], Wish::default()).is_err());
    assert_eq!(compared(side(&["a", "b"], vec![]), side(&["a", "b"], vec![]), Wish::default()).verdict(), "Same: 0 rows");
}

#[test]
fn a_key_that_is_there_twice_is_told_and_its_same_rows_match_first() {
    let columns = ["id", "v"];
    let diff = compared(side(&columns, vec![vec![N(1), t("a")], vec![N(1), t("b")], vec![N(1), t("c")], vec![N(2), t("z")]]),
        side(&columns, vec![vec![N(1), t("c")], vec![N(1), t("x")], vec![N(1), t("a")], vec![N(2), t("z")]]), Wish { by: by(&["id"]), under: None });
    assert_eq!((counts(&diff), lines(&diff, 3)), ([1, 0, 0, 3], vec!["~ changed 1 b→x".to_owned()]));
    assert!(diff.chips().iter().any(|c| c.label == "1 key is there twice"));
}

#[test]
fn a_small_difference_is_none_when_asked_and_exact_numbers_stay_exact() {
    let columns = ["id", "v"];
    let of = |v: [Value; 4]| side(&columns, v.into_iter().enumerate().map(|(i, v)| vec![N(i as i64), v]).collect());
    let (before, after) = (of([d("0.10"), Value::Real(1.0), N(5), Value::Null]), of([d("0.11"), Value::Real(1.004), N(5), N(0)]));
    let with = |under: &str| compared(before.clone(), after.clone(), Wish { by: by(&["id"]), under: Some(under.into()) });
    assert_eq!((counts(&with("0.01")), counts(&with("0.0101"))), ([2, 0, 0, 2], [1, 0, 0, 3]), "less than it, and NULL is no number");
    assert_eq!(lines(&with("0.01"), 3), ["~ changed 0 0.10→0.11", "~ changed 3 NULL→0"]);
    // Past what a float tells apart.
    let long = |s: &str| side(&columns, vec![vec![N(1), d(s)]]);
    assert_eq!(counts(&compared(long("12345678901234567890.01"), long("12345678901234567890.02"), Wish { by: by(&["id"]), under: None })), [1, 0, 0, 0]);
}

const SETUP: &str = "create table orders(id integer primary key, city text, total real);
    with recursive k(i) as (select 1 union all select i + 1 from k where i < 860) insert into orders select i, 'city ' || (i % 7), i * 1.5 from k;";

fn shown(f: &Fixture) -> &Statement { f.results().shown().unwrap() }
fn diff(f: &Fixture) -> &Diff { shown(f).diff.as_ref().unwrap() }
fn do_(f: &mut Fixture, command: Command) { f.sql.run(command, &mut f.editor).unwrap(); f.settle(|s, _| !s.busy()); }
fn step(f: &mut Fixture, step: Step) { do_(f, Command::Diff(step)); }

fn rewrite(f: &mut Fixture, sql: &str) {
    f.editor.dispatch(Code::SelectAll);
    f.editor.dispatch(Code::InsertText { text: sql.into(), kind: code_core::text::EditKind::Paste });
    do_(f, Command::Run);
    do_(f, Command::FetchAll);
    f.settle(|s, e| s.results(e).unwrap().shown().is_some_and(|s| !s.fetching && !s.rows.more));
}

#[test]
fn a_kept_result_is_compared_with_the_next_run_in_a_tab_of_its_own() {
    let mut f = fixture(&[("Shop", SETUP)]);
    let console = f.console("Shop");
    f.open(&console, "");
    let compare = Command::Diff(Step::With);
    assert_eq!(f.sql.ready(&compare, f.editor.session()), Err("No result is shown"));
    rewrite(&mut f, "select * from orders");
    assert_eq!(f.sql.ready(&compare, f.editor.session()), Err("Keep a result first (k), then run again and compare"));
    assert_eq!(f.sql.ready(&Command::Diff(Step::Match), f.editor.session()), Err("No comparison is shown"));
    do_(&mut f, Command::KeepResult);
    rewrite(&mut f, "select id, city, case when id % 100 = 0 then total + 0.001 when id = 7 then 0 else total end total, 1 extra from orders where id > 3 union all select 1000, 'new', 1, 1 order by id desc");
    do_(&mut f, compare.clone());
    assert_eq!((f.results().statements.len(), f.results().shown, f.sql.area()), (3, 2, Area::Results));
    assert_eq!((diff(&f).key_names(), counts(diff(&f))), (vec!["id".to_owned()], [9, 1, 3, 848]));
    assert_eq!(shown(&f).order.len(), 13);
    assert_eq!(shown(&f).title(), "± orders → select id, city, case when id % 100 = 0 then total + 0.001 when id = 7 then 0 else total end total, 1 extra from orders where id > 3 union all select 1000, 'new', 1, 1 order by id desc");
    // It is a table only: nothing of it runs, charts, edits or fetches.
    for c in [Command::ShowChart, Command::ShowPivot, Command::CountRows, Command::FetchMore, Command::EditCell, Command::DeleteRows, compare.clone()] { assert!(f.sql.ready(&c, f.editor.session()).is_err(), "{c:?}"); }

    // Each count shows its rows; again, every difference.
    step(&mut f, Step::Show(Some(Sign::Gone)));
    assert_eq!((shown(&f).order.len(), shown(&f).copied_value(shown(&f).order[0], 1).unwrap().into_owned()), (3, N(1)));
    step(&mut f, Step::Show(Some(Sign::Gone)));
    assert_eq!(shown(&f).order.len(), 13);
    for n in [9, 1, 3, 848, 13] { step(&mut f, Step::Next); assert_eq!(shown(&f).order.len(), n); }

    // Sorting, copying and the viewer work on it as on any result.
    do_(&mut f, Command::Sort(1));
    do_(&mut f, Command::Sort(1));
    assert_eq!(shown(&f).copied_value(shown(&f).order[0], 1).unwrap().into_owned(), N(1000));
    do_(&mut f, Command::Sort(1));
    let at = shown(&f).order.iter().position(|&l| diff(&f).was(l, 3) == Some(&Value::Real(10.5))).unwrap();
    do_(&mut f, Command::SelectValue { row: at, column: 3 });
    do_(&mut f, Command::Copy);
    assert_eq!(f.sql.take_clipboard().as_deref(), Some("10.5 → 0"));
    do_(&mut f, Command::ViewValue);
    let Some(Dialog::Value { text, .. }) = f.sql.dialog() else { panic!() };
    assert_eq!(text, "Before\n10.5\n\nAfter\n0\n\nDifference\n-10.5 (-100%)");
    do_(&mut f, Command::Dismiss);

    // A small difference is none; whole rows know no change, and are asked for with every box empty.
    step(&mut f, Step::Under);
    for c in [Command::Edit(FieldEdit::SelectAll), Command::Edit(FieldEdit::Insert("x".into()))] { f.sql.run(c, &mut f.editor).unwrap(); }
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("Type a number such as 0.01, or 0"));
    for c in [Command::Edit(FieldEdit::SelectAll), Command::Edit(FieldEdit::Insert("0.01".into())), Command::MenuRun] { do_(&mut f, c); }
    assert_eq!(counts(diff(&f)), [1, 1, 3, 856]);
    step(&mut f, Step::Match);
    assert_eq!(f.sql.checklist(f.editor.session()).unwrap().1, [("id".to_owned(), Some(true)), ("city".to_owned(), Some(false)), ("total".to_owned(), Some(false)), ("Match by id".to_owned(), None)]);
    do_(&mut f, Command::MenuRun);
    assert_eq!(f.sql.checklist(f.editor.session()).unwrap().1[3].0, "Match whole rows");
    for c in [Command::MenuMove(Move::Last), Command::MenuRun] { do_(&mut f, c); }
    assert_eq!((f.sql.dialog(), counts(diff(&f))), (None, [0, 10, 12, 848]));

    // Comparing the same two again changes this tab; a later run is compared as this one was.
    do_(&mut f, Command::ShowResult(1));
    do_(&mut f, compare.clone());
    assert_eq!((f.results().statements.len(), counts(diff(&f))), (3, [0, 10, 12, 848]));
    step(&mut f, Step::Match);
    for c in [Command::MenuRun, Command::MenuMove(Move::Last), Command::MenuRun] { do_(&mut f, c); }
    rewrite(&mut f, "select total + 0.001 total, city, id from orders order by random()");
    assert_eq!(f.results().statements.len(), 2, "a comparison goes with the run it was of");
    do_(&mut f, compare);
    assert_eq!((diff(&f).verdict(), shown(&f).line().starts_with("Same: 860 rows")), ("Same: 860 rows".to_owned(), true));
}

#[test]
fn a_comparison_is_exported_holds_its_rows_and_asks_which_result_is_meant() {
    let mut f = fixture(&[("Staging", "create table t(k text, n integer); insert into t values ('a', 1), ('b', 2), ('c', 3);"), ("Production", "create table t(k text, n integer); insert into t values ('c', 3), ('a', 10), ('d, e', null);")]);
    let (staging, production) = (f.console("Staging"), f.console("Production"));
    f.open(&staging, "select * from t;\nselect 'a' k, 1 n;\n");
    do_(&mut f, Command::RunFile);
    f.open(&production, "select * from t;\n");
    do_(&mut f, Command::Run);
    // None is kept: the list has both, with where they are.
    step(&mut f, Step::With);
    let rows = f.sql.pick(f.editor.session()).unwrap().1;
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["select 'a' k, 1 n", "t"]);
    assert!(rows[1].detail.starts_with("console.sql · ran ") && rows[1].detail.ends_with(" · 3 rows · Staging"), "{}", rows[1].detail);
    do_(&mut f, Command::MenuPick(1));
    assert_eq!((shown(&f).title(), diff(&f).verdict()), ("± t: Staging → Production".to_owned(), "1 changed · 1 new · 1 gone · 1 the same".to_owned()));

    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    let path = f.dir.path().join("d.csv");
    for c in [Command::ExportPath(path.display().to_string()), Command::MenuMove(Move::Last), Command::MenuRun] { do_(&mut f, c); }
    assert_eq!(std::fs::read_to_string(&path).unwrap().replace('\r', ""), "change,k,n before,n after\nchanged,a,1,10\ngone,b,2,\nnew,\"d, e\",,\n");

    // Its rows are there after both tabs closed, counted once with those it shares.
    do_(&mut f, Command::KeepResult);
    let held = f.sql.kept_bytes();
    do_(&mut f, Command::CloseResult(0));
    do_(&mut f, Command::SelectAllValues);
    do_(&mut f, Command::Copy);
    assert_eq!((f.sql.take_clipboard().unwrap().lines().count(), f.sql.kept_bytes()), (3, held));
    let rows = Arc::downgrade(diff(&f).holds().last().unwrap());
    do_(&mut f, Command::CloseResult(0));
    assert_eq!((rows.upgrade().is_none(), f.sql.kept_bytes()), (true, 0), "the rows go with the last tab that has them");
}

#[test]
fn a_large_comparison_is_made_beside_the_frame_and_can_be_stopped() {
    let mut f = fixture(&[("Shop", NUMBERS)]);
    let console = f.console("Shop");
    f.open(&console, "");
    let many = "with recursive k(i) as (select 1 union all select i + 1 from k where i < 30000) select i id, 'name ' || i name, i * 2 n from k";
    rewrite(&mut f, many);
    do_(&mut f, Command::KeepResult);
    rewrite(&mut f, &many.replace("i * 2", "i * 2 + (i = 777)"));
    f.sql.run(Command::Diff(Step::With), &mut f.editor).unwrap();
    assert_eq!((&shown(&f).state, shown(&f).line().as_str(), f.sql.busy()), (&State::Running, "Running…", true));
    f.settle(|s, _| !s.busy());
    assert_eq!((counts(diff(&f)), &shown(&f).state), ([1, 0, 0, 29_999], &State::Done));
    // Stopped while it is made again, it stays as it was; stopped at first, it says so. A late answer changes nothing.
    f.sql.run(Command::Diff(Step::Match), &mut f.editor).unwrap();
    for c in [Command::MenuRun, Command::MenuMove(Move::Last), Command::MenuRun, Command::Stop] { f.sql.run(c, &mut f.editor).unwrap(); }
    assert_eq!((counts(diff(&f)), f.sql.busy()), ([1, 0, 0, 29_999], false));
    do_(&mut f, Command::CloseResult(2));
    do_(&mut f, Command::ShowResult(1));
    f.sql.run(Command::Diff(Step::With), &mut f.editor).unwrap();
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    f.settle(|s, _| !s.busy());
    assert_eq!((&shown(&f).state, shown(&f).order.len()), (&State::Stopped, 0));
}

/// Run with `--ignored --nocapture` in a release build.
#[test]
#[ignore = "a measurement"]
fn two_results_of_the_most_rows() {
    let data = |change: i64| (0..200_000i64).map(|i| (0..12).map(|c| match c { 0 => N(i), 1 => t(&format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 28)), 2 => t(&format!("country {}", i % 40)), 3 => t(&format!("city {}", i % 2_000)), 4 => d(&format!("{}.{:02}", i % 90_000, i % 100)), 5 => Value::Real(i as f64 / 3.0),
        c => N(i * c % 1_000 + i64::from(change > 0 && i % change == 0)) }).collect()).collect::<Vec<Vec<Value>>>();
    let columns = ["id", "at", "country", "city", "amount", "x", "a", "b", "c", "e", "f", "g"];
    let (before, mut other) = (side(&columns, data(0)), data(50));
    other.reverse();
    let after = side(&columns, other);
    for (name, wish) in [("by itself", Wish::default()), ("by id", Wish { by: by(&["id"]), under: None }), ("by three columns", Wish { by: by(&["at", "city", "id"]), under: None }), ("whole rows", Wish { by: by(&[]), under: None }), ("under 0.5", Wish { by: by(&["id"]), under: Some("0.5".into()) })] {
        let mut diff = Diff::new([before.clone(), after.clone()], wish).unwrap();
        let mut times: Vec<f64> = (0..5).map(|_| { let at = Instant::now(); let made = diff.job().run(&AtomicBool::new(false)).unwrap(); diff.take(made); at.elapsed().as_secs_f64() * 1000.0 }).collect();
        times.sort_by(f64::total_cmp);
        let at = Instant::now();
        let shown = std::hint::black_box(diff.order(&View::default())).len();
        println!("{name}: {:.0} ms (of 5: {:.0}–{:.0}), {}; its {shown} rows in order {:.1} ms", times[2], times[0], times[4], diff.verdict(), at.elapsed().as_secs_f64() * 1000.0);
    }
}
