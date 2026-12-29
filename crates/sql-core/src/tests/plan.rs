//! Explain Plan and Run and Explain as the user has them: the tab, its place in the text, and what is refused.
use super::*;
use crate::plan::tab::Do;
use crate::connections::Kind;
use crate::result::Value;
use crate::plan_tab::measurable;

const SETUP: &str = "CREATE TABLE o (id INTEGER PRIMARY KEY, c INTEGER, note TEXT); CREATE TABLE c (id INTEGER PRIMARY KEY, name TEXT); CREATE INDEX oc ON o(c); CREATE VIEW big AS SELECT * FROM o WHERE id > 5; INSERT INTO c VALUES (1, 'a');";
const JOIN: &str = "select c.name, o.note\nfrom c\njoin o on o.c = c.id\nwhere o.note like '%x%'\norder by o.note";

fn planned(f: &mut Fixture, command: Command) {
    f.run(command);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| s.plan.is_some() && !matches!(s.state, State::Queued | State::Running)));
}
fn labels(f: &Fixture) -> Vec<String> { let s = f.shown(); s.order.iter().map(|r| s.shown_value(*r, 0).unwrap().display().into_owned()).collect() }
fn notes(f: &Fixture) -> Vec<(usize, String)> {
    let state = f.editor.state();
    state.host_notes(state.active().unwrap()).iter().map(|n| (n.line, n.text.clone())).collect()
}
fn mark(f: &Fixture) -> Option<Range<usize>> { let state = f.editor.state(); state.host_mark(state.active().unwrap()) }
fn sync(f: &mut Fixture) { f.sql.sync(&mut f.editor); }

#[test]
fn explain_opens_a_tab_and_marks_the_statement() {
    let mut f = fixture(&[("db", SETUP)]);
    let console = f.console("db");
    f.open(&console, &format!("select 1;\n\n{JOIN};\nselect 2;\n"));
    let start = f.text().find("select c.name").unwrap();
    f.caret(start + 3);
    planned(&mut f, Command::ExplainPlan);
    let s = f.shown();
    assert_eq!((s.state.clone(), s.title().starts_with("Plan · select c.name"), f.sql.area()), (State::Done, true, Area::Results));
    assert_eq!(f.sql.notice(), Some("Explained: nothing ran"));
    assert_eq!(s.rows.columns().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Step", "How", "Detail"], "no column without values");
    assert_eq!(labels(&f).iter().filter(|l| l.contains("Read")).count(), 2, "{:?}", labels(&f));
    // Each table's line says how it is read; the text is as it was.
    let said = notes(&f);
    assert_eq!(said.iter().map(|n| n.0).collect::<Vec<_>>(), [3, 4, 6], "{said:?}");
    assert!(said.iter().any(|n| n.1.contains("whole table")) && said.iter().any(|n| n.1.contains("by ")), "{said:?}");
    let state = f.editor.state();
    assert!(!state.view(state.active().unwrap().id()).unwrap().dirty());

    // A step lights its place, and the caret selects its step.
    let row = labels(&f).iter().position(|l| l.contains("Read o")).unwrap();
    f.run(Command::SelectValue { row, column: 0 });
    let lit = mark(&f).unwrap();
    assert!(f.text()[lit.clone()].starts_with('o') && lit.start > start, "{:?}", &f.text()[lit]);
    f.run(Command::Plan(Do::Place));
    assert_eq!((f.sql.area(), mark(&f), f.shown().cursor.0), (Area::Editor, None, row));
    f.caret(f.text().find("from c").unwrap() + 5);
    sync(&mut f);
    assert!(labels(&f)[f.shown().cursor.0].contains("Read c"));

    // Lines above may move it; an edit inside takes its notes away, and undoing brings them back.
    f.caret(0);
    f.editor.dispatch(Code::InsertText { text: "-- one\n".into(), kind: code_core::text::EditKind::Paste });
    sync(&mut f);
    assert_eq!(notes(&f).iter().map(|n| n.0).collect::<Vec<_>>(), [4, 5, 7]);
    let at = f.text().find("where").unwrap();
    f.caret(at);
    f.editor.dispatch(Code::InsertText { text: "/* */ ".into(), kind: code_core::text::EditKind::Paste });
    sync(&mut f);
    assert_eq!((notes(&f), mark(&f)), (Vec::new(), None));
    assert_eq!(f.sql.ready(&Command::Plan(Do::Place), &f.editor), Err("The statement changed since: explain it again"));
    let tab = f.editor.state().active().unwrap().id();
    f.editor.dispatch(Code::Undo { tab });
    sync(&mut f);
    assert_eq!(notes(&f).len(), 3);

    // Off and on, and gone with the tab.
    f.run(Command::Plan(Do::Notes));
    assert!(notes(&f).is_empty());
    f.run(Command::Plan(Do::Notes));
    assert_eq!(notes(&f).len(), 3);
    f.run(Command::Plan(Do::Text));
    assert!(matches!(f.sql.dialog(), Some(Dialog::Pages { title, pages, .. }) if title == "Query Plan" && pages[0].text.contains("SCAN ")), "{:?}", f.sql.dialog());
    f.run(Command::Dismiss);
    f.run(Command::CloseResult(0));
    assert!(f.sql.results(&f.editor).is_none() && notes(&f).is_empty());
}

#[test]
fn a_plan_is_a_tab_among_the_results() {
    let mut f = fixture(&[("db", SETUP)]);
    let console = f.console("db");
    f.open(&console, "select * from c;\nselect * from big where c = 1;\nselect nope from c;\n");
    f.caret(0);
    f.run(Command::Run);
    planned(&mut f, Command::ExplainPlan);
    let results = f.sql.results(&f.editor).unwrap();
    assert_eq!((results.statements.len(), results.shown), (2, 1), "the result stays");
    // The gutter tells of runs, not of plans.
    assert!(f.sql.gutters[&console].at(0).unwrap().1 == Some(0));
    for (command, why) in [(Command::ShowChart, "A plan has no chart: show a result first"), (Command::EditCell, statement::PLANNED), (Command::Diff(crate::diff::Step::With), "A plan is not compared: show a result first"),
        (Command::RunExplain, "SQLite does not count a plan's steps here")] {
        assert_eq!(f.sql.ready(&command, &f.editor), Err(why), "{command:?}");
    }
    // Another takes its place, a view's steps are its own; one that is kept stays.
    f.caret(20);
    planned(&mut f, Command::ExplainPlan);
    assert_eq!(f.sql.results(&f.editor).unwrap().statements.len(), 2);
    f.run(Command::KeepResult);
    f.caret(50);
    f.run(Command::ExplainPlan);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| matches!(s.state, State::Failed(_))));
    assert_eq!(f.sql.results(&f.editor).unwrap().statements.len(), 3);
    assert!(f.shown().lines(9).is_empty() && f.shown().chips().is_empty());
    assert_eq!(f.sql.ready(&Command::Plan(Do::Text), &f.editor), Err("The database gave no plan"));
    // A run drops those that are not kept, and an answer for one that is gone changes nothing.
    f.caret(0);
    f.run(Command::ExplainPlan);
    f.run(Command::CloseResult(2));
    f.settle(|s, _| !s.busy());
    f.run(Command::Run);
    let left: Vec<bool> = f.sql.results(&f.editor).unwrap().statements.iter().map(|s| s.plan.is_some()).collect();
    assert_eq!(left, [true, false]);
}

#[test]
fn a_plan_asks_for_parameters_and_sorts_without_its_tree() {
    let mut f = fixture(&[("db", SETUP)]);
    let console = f.console("db");
    f.open(&console, "select * from o\nwhere c = :who order by note");
    f.caret(0);
    f.run(Command::ExplainPlan);
    let Some(Dialog::Prompt(p)) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!(p.submit, "Explain");
    f.type_text("7");
    f.run(Command::MenuRun);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| s.state == State::Done));
    assert_eq!((f.text(), notes(&f).first().map(|n| n.0)), ("select * from o\nwhere c = :who order by note".to_owned(), Some(0)), "placed in the text as it is written");
    let tree = labels(&f);
    assert!(tree.iter().any(|l| l.starts_with(['└', '├'])) || tree.len() < 2, "{tree:?}");
    f.run(Command::Sort(0));
    assert!(labels(&f).iter().all(|l| !l.contains(['└', '├', '│'])), "{:?}", labels(&f));
    f.run(Command::Sort(0));
    f.run(Command::Sort(0));
    assert_eq!(labels(&f), tree);
}

#[test]
fn run_and_explain_refuses_what_writes() {
    let changes = "Run and Explain would carry out this change. Explain Plan shows its plan without running it";
    for sql in ["insert into t values (1)", "UPDATE t SET a = 1", "delete from t", "MERGE INTO t USING s ON true WHEN MATCHED THEN DELETE", "create table x as select 1", "with x as (delete from t returning *) select * from x",
        "with x as (select 1) insert into t select * from x", "with x as (select 1) delete from t", "WITH x AS (select 1), y as (UPDATE t SET a = 1 RETURNING a) SELECT * FROM y", "select 1 into x", "(select 1 into x)", "/* select */ drop table t", "truncate t", "copy t from 'x'", "call p()",
        "with recursive x as (select 1) search depth first by a set b delete from t", "vacuum"] {
        assert_eq!(measurable(sql, Kind::Postgresql), Err(changes), "{sql}");
    }
    for sql in ["select 1", "with x as (select 1) select * from x", "(select 1) union (select 2)", "values (1)", "table t", "select 'insert into t', \"delete\" from t for update", "select * from t for no key update", "select updated, deleted from t -- delete from t", "select * from (t) where a in (update)"] {
        assert_eq!(measurable(sql, Kind::Postgresql), Ok(()), "{sql}");
    }
    assert_eq!(measurable("from t", Kind::Duckdb), Ok(()));
    assert_eq!(measurable("explain select 1", Kind::Duckdb), Err("Only a query has a plan with real numbers"));
    assert!(measurable("select 'x", Kind::Postgresql).is_err());
    assert_eq!(measurable("select 1", Kind::Redshift), Err("Redshift has no real numbers in its plan"));
}

const ROWS: &str = "create table customers(id int primary key, name text); create table orders(id int primary key, customer_id int, total int, note text); \
    insert into customers select i, 'n' || i from generate_series(1, 2000) g(i); insert into orders select i, i % 2000 + 1, i % 97, case when i % 50 = 0 then 'gift' else 'x' end from generate_series(1, 60000) g(i); \
    create view gifts as select * from orders where note = 'gift'";
const SLOW: &str = "select c.name,\n  (select count(*)\n   from orders x where x.customer_id = c.id) as n\nfrom customers c\nwhere c.id <= 40\norder by c.name";

/// A DuckDB file and, with `LENZ_PG_TESTS`, a PostgreSQL server, each with the same tables.
fn live() -> Vec<(Kind, Fixture)> {
    let mut all = Vec::new();
    let with = |kind: Kind, entry: &dyn Fn(&Path) -> String| {
        let mut f = fixture(&[]);
        std::fs::write(f.list(), entry(f.dir.path())).unwrap();
        f.sql.run(Command::Reload, &mut f.editor).unwrap();
        (kind, f)
    };
    if let Ok(cli) = duckdb::executable(None, Path::new("settings.json")) {
        all.push(with(Kind::Duckdb, &|dir| {
            let path = dir.join("d.duckdb");
            assert!(std::process::Command::new(&cli).args(["-no-agent", "-init", "/dev/null"]).arg(&path).arg(ROWS).status().unwrap().success());
            format!("[[connection]]\nname = \"live\"\nkind = \"duckdb\"\npath = {:?}\n", path.display().to_string())
        }));
    } else { eprintln!("no duckdb: skipped"); }
    if let Some(db) = crate::postgres::tests::Container::start_or_use() {
        // The tests share it.
        static MADE: std::sync::OnceLock<()> = std::sync::OnceLock::new();
        MADE.get_or_init(|| {
            db.sql("drop table if exists customers, orders cascade").unwrap();
            for part in ROWS.split_inclusive("; ") { db.sql(part).unwrap(); }
            db.sql("analyze").unwrap();
        });
        all.push(with(Kind::Postgresql, &|_| format!("[[connection]]\nname = \"live\"\nkind = \"postgresql\"\nhost = \"localhost\"\nport = {}\ndatabase = \"lenz\"\nuser = \"lenz\"\nsecret = \"plaintext\"\npassword = \"pw\"\ntls = \"disable\"\n", db.port)));
        std::mem::forget(db);
    }
    all
}

#[test]
fn run_and_explain_measures_what_ran() {
    for (kind, mut f) in live() {
        let console = f.console("live");
        f.open(&console, &format!("{SLOW};\nselect * from gifts g join customers c on c.id = g.customer_id where c.id = 7;\ndelete from orders;\nselect count(*) from range(1, 3000000000) t(i);\nselect * from nowhere;\n"));
        // Expected first: nothing ran.
        f.caret(0);
        planned(&mut f, Command::ExplainPlan);
        assert_eq!(f.shown().state, State::Done, "{kind:?} {}", f.shown().summary());
        assert!(f.shown().summary().ends_with("Not run · expected numbers"), "{}", f.shown().summary());
        assert!(!f.shown().rows.columns().iter().any(|c| c.name == "Time ms"));

        planned(&mut f, Command::RunExplain);
        let s = f.shown();
        assert_eq!(s.state, State::Done, "{kind:?} {}", s.summary());
        assert_eq!(f.sql.results(&f.editor).unwrap().statements.len(), 1, "in the place of the last plan");
        assert!(s.chips()[0].label.starts_with("Run once · "), "{:?}", s.chips());
        let names: Vec<&str> = s.rows.columns().iter().map(|c| c.name.as_str()).collect();
        assert!(["Step", "%", "Time ms", "Rows", "Expected"].iter().all(|n| names.contains(n)), "{names:?}");
        let share: f64 = s.rows.rows().iter().filter_map(|r| match r[1] { Value::Real(x) => Some(x), _ => None }).sum();
        assert!((share - 100.0).abs() < 2.0, "{share}");
        assert!((0..s.rows.len()).any(|r| s.bar(r, 1).is_some_and(|b| b > 0.1)));
        assert_eq!(s.bar(0, 0), None);
        let said = notes(&f);
        assert!(said.iter().any(|n| n.0 == 3 && n.1.contains("40 rows") || n.0 == 3 && n.1.contains("kept 40")), "{kind:?} {said:?}");
        if kind == Kind::Postgresql {
            // It ran once for each customer, and its line says so.
            assert!(s.lines(9)[0].text.starts_with("A subquery ran 40 times and read all 60,000 rows of orders each time: "), "{:?}", s.lines(9));
            assert!(said.iter().any(|n| n.0 == 1 && n.1.starts_with("▲ 40 times · ")), "{said:?}");
            let opens = s.lines(9)[0].opens.clone().unwrap();
            f.run(opens);
            assert_eq!((f.sql.area(), f.editor.state().selection().unwrap().head), (Area::Results, SLOW.find("(select").unwrap()));
        }
        // A chart of it, a second look and the rest of the file still work on the same session.
        if kind == Kind::Duckdb {
            let folded = f.shown().rows.len();
            f.run(Command::Plan(Do::Every));
            assert!(f.shown().rows.len() > folded && f.shown().chips().iter().any(|c| c.on && c.label == "Every step"));
        }
        f.run(Command::Plan(Do::Text));
        assert!(matches!(f.sql.dialog(), Some(Dialog::Pages { pages, .. }) if pages.len() == 2 && pages[0].text.lines().count() > 10), "{:?}", f.sql.dialog());
        f.run(Command::Dismiss);
        let sent = f.sql.links[0].history.entries().next().unwrap();
        assert!(sent.sql.starts_with("EXPLAIN (ANALYZE") && sent.outcome == history::Outcome::Done, "{sent:?}");

        // A view's steps: which of them read what the statement names is known from its definition.
        f.caret(f.text().find("gifts g").unwrap());
        planned(&mut f, Command::RunExplain);
        assert!(notes(&f).iter().all(|n| n.1.contains("row") || n.1.contains("kept")), "{:?}", notes(&f));
        assert!(!notes(&f).is_empty(), "{kind:?} {:?}", labels(&f));

        // A change is refused, whatever the mode.
        f.caret(f.text().find("delete").unwrap());
        let refused = "Run and Explain would carry out this change. Explain Plan shows its plan without running it";
        assert_eq!(f.sql.ready(&Command::RunExplain, &f.editor), Err(refused));
        f.run(Command::AllowWrites);
        f.settle(|s, _| s.links.first().is_some_and(|l| l.writes && l.catalog.is_some()));
        assert_eq!(f.sql.ready(&Command::RunExplain, &f.editor), Err(refused));
        planned(&mut f, Command::ExplainPlan);
        assert_eq!(f.shown().state, State::Done, "{}", f.shown().summary());
        f.caret(0);
        planned(&mut f, Command::RunExplain);
        assert_eq!(f.shown().state, State::Done, "{kind:?} {:?}", f.shown().state);

        // An error, and a session that goes on after it once rolled back.
        f.run(Command::Rollback);
        f.settle(|s, _| !s.busy());
        f.run(Command::ReadOnly);
        f.settle(|s, _| s.links.first().is_some_and(|l| !l.writes && l.catalog.is_some()));
        f.caret(f.text().find("nowhere").unwrap());
        for command in [Command::ExplainPlan, Command::RunExplain] {
            planned(&mut f, command);
            assert!(matches!(&f.shown().state, State::Failed(e) if e.contains("nowhere")), "{:?}", f.shown().state);
        }
        f.open(&console.with_file_name("count.sql"), "select count(*) from orders");
        f.run(Command::Run);
        f.settle(|s, _| !s.busy());
        assert_eq!(f.shown().rows.rows(), [vec![Value::Integer(60000)]]);
    }
}

#[test]
fn stop_ends_run_and_explain() {
    for (kind, mut f) in live() {
        let console = f.console("live");
        let long = if kind == Kind::Duckdb { "select count(*) from range(300000000000) t(i)" } else { "select count(*) from generate_series(1, 3000) a, orders b, orders c" };
        f.open(&console, long);
        f.sql.run(Command::RunExplain, &mut f.editor).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        f.sql.drain(&mut f.editor);
        assert!(f.sql.busy() && f.shown().state == State::Running, "{kind:?}");
        f.sql.run(Command::Stop, &mut f.editor).unwrap();
        let stopped = Instant::now();
        f.settle(|s, _| !s.busy());
        assert!(stopped.elapsed() < Duration::from_secs(5));
        assert_eq!(f.shown().state, State::Stopped, "{kind:?}");
        assert!(f.sql.notice().unwrap().starts_with("Stopped after"), "{:?}", f.sql.notice());
        f.open(&console.with_file_name("next.sql"), "select 7 as n");
        f.run(Command::Run);
        f.settle(|s, _| !s.busy());
        assert_eq!(f.shown().rows.rows(), [vec![Value::Integer(7)]]);
    }
}

#[test]
fn a_plan_on_its_way_ends_with_its_connection() {
    for (kind, mut f) in live() {
        let console = f.console("live");
        f.open(&console, "select * from nowhere");
        f.sql.run(Command::ExplainPlan, &mut f.editor).unwrap();
        std::fs::write(f.list(), "").unwrap();
        f.sql.run(Command::Reload, &mut f.editor).unwrap();
        f.settle(|s, _| !s.busy());
        assert!(f.sql.results(&f.editor).is_none_or(|r| r.statements.iter().all(|s| matches!(s.state, State::Failed(_)))), "{kind:?}");
    }
}

/// In a write transaction an error in a plan says why, and the transaction goes on where the database lets it.
#[test]
fn a_plan_in_a_transaction_says_its_own_error() {
    for (kind, mut f) in live() {
        let console = f.console("live");
        f.open(&console, "insert into customers values (-1, 'x');\nselect * from customers c where c.id = -1;\nselect * from nowhere;\n");
        f.run(Command::AllowWrites);
        f.settle(|s, _| s.links.first().is_some_and(|l| l.writes && l.catalog.is_some()));
        f.run(Command::Run);
        f.settle(|s, _| !s.busy());
        assert_eq!(f.sql.links[0].tx, Tx::Open);
        f.caret(f.text().find("where c.id").unwrap());
        planned(&mut f, Command::RunExplain);
        let rows = f.shown().rows.columns().iter().position(|c| c.name == "Rows").unwrap();
        assert_eq!((f.shown().state.clone(), &f.shown().rows.rows()[0][rows]), (State::Done, &Value::Integer(1)), "{kind:?}: it sees the transaction's row");
        f.caret(f.text().find("nowhere").unwrap());
        planned(&mut f, Command::ExplainPlan);
        assert!(matches!(&f.shown().state, State::Failed(e) if e.contains("nowhere")), "{kind:?} {:?}", f.shown().state);
        f.run(Command::Rollback);
        f.settle(|s, _| !s.busy());
    }
}
