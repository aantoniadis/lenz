//! The DuckDB contract clauses against the installed `duckdb` CLI (PATH); each test says so and returns when there is
//! none.
use std::{path::{Path, PathBuf}, time::{Duration, Instant}};

use super::*;

/// The CLI on PATH, or why these tests do not run.
fn cli() -> Option<PathBuf> {
    match executable(None, Path::new("settings.json")) {
        Ok(cli) => Some(cli),
        Err(e) => { eprintln!("skipped: {e}"); None }
    }
}

/// A database file made by the CLI itself, with `sql` run in it.
fn database(cli: &Path, dir: &Path, sql: &str) -> PathBuf {
    let path = dir.join("d.duckdb");
    let status = std::process::Command::new(cli).args(["-no-agent", "-init", NO_INIT]).arg(&path).arg(sql).status().unwrap();
    assert!(status.success());
    path
}

fn next(events: &async_channel::Receiver<Event>) -> Event {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(event) = events.try_recv() { return event; }
        assert!(Instant::now() < deadline, "no event");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn opened(cli: PathBuf, path: &Path) -> (Duckdb, async_channel::Receiver<Event>, Arc<Catalog>) {
    let (tx, rx) = async_channel::unbounded();
    let db = Duckdb::open(cli, path, 7, false, tx).unwrap();
    match next(&rx) {
        Event::Opened { connection: 7, catalog: Ok(catalog) } => (db, rx, catalog),
        other => panic!("{other:?}"),
    }
}

type Page = (Option<Vec<Column>>, Vec<Vec<Value>>, bool);

fn ran(db: &Duckdb, rx: &async_channel::Receiver<Event>, statement: u64, sql: &str) -> Result<Page, String> {
    db.run(statement, sql.into());
    match next(rx) {
        Event::Page { statement: s, columns, rows, more, .. } if s == statement => Ok((columns, rows, more)),
        Event::Failed { statement: s, error, .. } if s == statement => Err(error),
        other => panic!("{other:?}"),
    }
}

/// Decimal literals and sums, integers past 64 bits and TIMESTAMPTZ: exact numbers keep their digits and sort by
/// value; the timestamp's text reads as a date in UTC.
#[test]
fn exact_numbers_and_timestamps_with_an_offset() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "select 1");
    let (db, rx, _) = opened(cli, &path);
    ran(&db, &rx, 1, "set timezone = 'Europe/Oslo'").unwrap();
    let (_, rows, _) = ran(&db, &rx, 2, "select 1.5, sum(x), 170141183460469231731687303715884105727::hugeint, \
        18446744073709551615::ubigint, '2024-01-15 10:00:00+00'::timestamptz from (values (9.59), (100.01)) v(x)").unwrap();
    let row = &rows[rows.len() - 1];
    assert_eq!(row[..4], [Value::Decimal("1.5".into()), Value::Decimal("109.60".into()), Value::Decimal("170141183460469231731687303715884105727".into()),
        Value::Decimal("18446744073709551615".into())], "{rows:?}");
    assert!(row[1].compare(&Value::Decimal("9.59".into())).is_gt() && row[2].compare(&row[3]).is_gt());
    let Value::Text(at) = &row[4] else { panic!("{rows:?}") };
    assert_eq!(crate::dates::date(at), crate::dates::date("2024-01-15T10:00:00Z"), "{at}");
}

#[test]
fn values_keep_types_null_and_empty_text_apart_and_survive_quotes_and_line_breaks() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(a int, b varchar, c double, d boolean, e decimal(10,2), f blob); \
        insert into t values (1, 'x,y', 1.5, true, 3.14, '\\x5C\\x00A'::blob), (2, '', null, false, null, ''::blob), (3, e'line\\n\"q\" é', 2, null, 1, null); \
        create view v as select a from t;");
    let (db, rx, catalog) = opened(cli, &path);
    assert_eq!(catalog.relations.iter().map(|r| (r.name.as_str(), r.columns.len(), r.view)).collect::<Vec<_>>(), [("t", 6, false), ("v", 1, true)]);
    let (columns, rows, more) = ran(&db, &rx, 1, "select * from t order by a").unwrap();
    let columns = columns.unwrap();
    assert_eq!(columns.iter().map(|c| (c.name.as_str(), c.declared.as_deref())).collect::<Vec<_>>(),
        [("a", Some("INTEGER")), ("b", Some("VARCHAR")), ("c", Some("DOUBLE")), ("d", Some("BOOLEAN")), ("e", Some("DECIMAL(10,2)")), ("f", Some("BLOB"))]);
    assert!(!more);
    assert_eq!(rows, [
        vec![Value::Integer(1), Value::Text("x,y".into()), Value::Real(1.5), Value::Boolean(true), Value::Decimal("3.14".into()), Value::Blob(vec![b'\\', 0, b'A'])],
        vec![Value::Integer(2), Value::Text(String::new()), Value::Null, Value::Boolean(false), Value::Null, Value::Blob(Vec::new())],
        vec![Value::Integer(3), Value::Text("line\n\"q\" é".into()), Value::Real(2.0), Value::Null, Value::Decimal("1.00".into()), Value::Null],
    ]);
    // A statement with no result, then one whose session state carries.
    assert_eq!(ran(&db, &rx, 2, "create temp table k as select 42 as n").unwrap(), (Some(Vec::new()), Vec::new(), false));
    assert_eq!(ran(&db, &rx, 3, "select n from k").unwrap().1, [vec![Value::Integer(42)]]);
    // An error is the database's, and the next statement runs.
    assert!(ran(&db, &rx, 4, "select * from nowhere").unwrap_err().contains("nowhere"));
    assert!(ran(&db, &rx, 5, "select 1 where false").unwrap().1.is_empty());
}

#[test]
fn results_page_and_a_later_statement_closes_an_open_one() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t as select range as x from range(1200);");
    let (db, rx, _) = opened(cli, &path);
    let (_, rows, more) = ran(&db, &rx, 1, "select x from t order by x").unwrap();
    assert!(rows.len() == PAGE && more);
    db.fetch(1, 10);
    assert!(matches!(next(&rx), Event::Page { statement: 1, rows, more: true, .. } if rows[0] == vec![Value::Integer(500)]));
    db.fetch(1, 11);
    assert!(matches!(next(&rx), Event::Page { statement: 1, rows, more: false, .. } if rows.len() == 200));
    let (_, _, more) = ran(&db, &rx, 2, "select x from t").unwrap();
    assert!(more);
    assert_eq!(ran(&db, &rx, 3, "select 7").unwrap().1, [vec![Value::Integer(7)]], "the open result is read to its end first");
    db.fetch(2, 12);
    assert!(matches!(next(&rx), Event::Failed { statement: 2, .. }), "a closed result fetches no more");
}

#[test]
fn read_only_refuses_writes_attached_writes_and_file_writes_and_the_file_stays() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(x int); insert into t values (1);");
    let other = dir.path().join("other.duckdb");
    let status = std::process::Command::new(&cli).args(["-no-agent", "-init", NO_INIT]).arg(&other).arg("create table u(y int);").status().unwrap();
    assert!(status.success());
    let (before, other_before) = (std::fs::read(&path).unwrap(), std::fs::read(&other).unwrap());
    let (db, rx, _) = opened(cli, &path);
    assert!(ran(&db, &rx, 1, "insert into t values (2)").unwrap_err().contains("read-only"));
    ran(&db, &rx, 2, &format!("attach '{}' as o", other.display())).unwrap();
    assert!(ran(&db, &rx, 3, "insert into o.u values (1)").unwrap_err().contains("read-only"));
    let copied = dir.path().join("x.csv");
    assert_eq!(ran(&db, &rx, 4, &format!("COPY t TO '{}'", copied.display())).unwrap_err(), WRITES_FILE);
    assert_eq!(ran(&db, &rx, 5, &format!("export database '{}'", dir.path().join("out").display())).unwrap_err(), WRITES_FILE);
    assert!(!copied.exists() && !dir.path().join("out").exists());
    // Framing-breaking input is refused before it is sent, and the session stays.
    assert!(ran(&db, &rx, 6, ".shell touch x").unwrap_err().contains("Dot commands"));
    assert!(ran(&db, &rx, 7, "select 'unterminated").is_err());
    assert!(ran(&db, &rx, 8, "select 1; select 2").unwrap_err().contains("One statement"));
    assert_eq!(ran(&db, &rx, 9, "select count(*) from t").unwrap().1, [vec![Value::Integer(1)]]);
    drop(db);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read(&other).unwrap(), other_before);
}

#[test]
fn stop_ends_a_long_query_within_a_second_and_the_session_restarts() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(x int);");
    let (db, rx, _) = opened(cli, &path);
    ran(&db, &rx, 1, "create temp table k(a int)").unwrap();
    db.run(2, "select sum(hash(i)) from range(100000000000) r(i)".into());
    std::thread::sleep(Duration::from_millis(300));
    let stopped = Instant::now();
    db.stop(2..=2);
    match next(&rx) {
        Event::Failed { statement: 2, error, .. } => assert!(error.contains("interrupt") && error.contains(RESTARTED), "{error}"),
        other => panic!("{other:?}"),
    }
    assert!(stopped.elapsed() < Duration::from_secs(2), "{:?}", stopped.elapsed());
    // Stopped before it started: no restart needed.
    db.run(3, "select 1".into());
    db.stop(3..=3);
    assert!(matches!(next(&rx), Event::Failed { statement: 3, .. }));
    assert!(ran(&db, &rx, 4, "select * from k").unwrap_err().contains('k'), "the temporary table went with the session");
    assert_eq!(ran(&db, &rx, 5, "select 2").unwrap().1, [vec![Value::Integer(2)]]);
}

#[test]
fn a_whole_result_exports_and_a_stopped_export_leaves_no_file() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t as select range as x, range % 2 = 0 as even from range(200100);");
    let (db, rx, _) = opened(cli, &path);
    let exported = |rx: &async_channel::Receiver<Event>, id: u64| match next(rx) {
        Event::Exported { export, outcome, .. } if export == id => outcome,
        other => panic!("{other:?}"),
    };
    let one = dir.path().join("one.json");
    db.export(1, "select 1 as a, true as b, null::varchar as c, 2.5::double as e".into(), export::Format::Json, one.clone());
    assert_eq!(exported(&rx, 1), Ok(1));
    assert_eq!(std::fs::read_to_string(&one).unwrap(), "[\n{\"a\":1,\"b\":true,\"c\":null,\"e\":2.5}\n]\n");
    let all = dir.path().join("all.csv");
    db.export(2, "select x, even from t order by x".into(), export::Format::Csv, all.clone());
    assert_eq!(exported(&rx, 2), Ok(200_100));
    let slow = dir.path().join("slow.csv");
    db.export(3, "select sum(hash(i)) from range(100000000000) r(i)".into(), export::Format::Csv, slow.clone());
    std::thread::sleep(Duration::from_millis(300));
    db.stop(3..=3);
    assert!(exported(&rx, 3).unwrap_err().contains(RESTARTED));
    assert!(!slow.exists());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3, "no temporary file stays");
    assert_eq!(ran(&db, &rx, 4, "select 3").unwrap().1, [vec![Value::Integer(3)]]);
}

/// A statement's outcome in write mode, with the transaction states told before it.
fn wrote(db: &Duckdb, rx: &async_channel::Receiver<Event>, statement: u64, sql: &str) -> (Vec<Tx>, Result<Vec<Vec<Value>>, String>) {
    db.run(statement, sql.into());
    let mut told = Vec::new();
    loop {
        match next(rx) {
            Event::Transaction { tx, done: None, .. } => told.push(tx),
            Event::Page { statement: s, rows, .. } if s == statement => return (told, Ok(rows)),
            Event::Failed { statement: s, error, .. } if s == statement => return (told, Err(error)),
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn only_queries_are_described() {
    for sql in ["select 1", " -- note\n(select 1)", "from t", "values (1)", "with a as (select 1) select * from a", "with a(x) as (values (1)) from a", "pivot t on x using count(*)", "summarize t"] { assert!(queries(sql), "{sql}"); }
    for sql in ["insert into t select 1", "update t set x = 1", "with a as (select 1) insert into t from a", "with a as (select 1) delete from t", "create table u as select 1", "explain select 1", "set threads = 2", "selec 1", ""] { assert!(!queries(sql), "{sql}"); }
}

/// Commit or Rollback's outcome and the transaction after it.
fn ended(db: &Duckdb, rx: &async_channel::Receiver<Event>, commit: bool) -> (Tx, Done) {
    db.end(commit);
    match next(rx) {
        Event::Transaction { tx, done: Some(done), .. } => (tx, done),
        other => panic!("{other:?}"),
    }
}

#[test]
fn write_mode_runs_in_a_transaction_that_errors_and_stop_abort_and_rollback_ends() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let (tx, rx) = async_channel::unbounded();
    let missing = dir.path().join("missing.duckdb");
    let _none = Duckdb::open(cli.clone(), &missing, 7, true, tx).unwrap();
    assert!(matches!(next(&rx), Event::Opened { catalog: Err(e), .. } if e.starts_with("No database file at")));
    assert!(!missing.exists(), "no database is made");
    let path = database(&cli, dir.path(), "create table t(x int primary key, label varchar); insert into t values (1, 'one');");
    let open = |cli: PathBuf| {
        let (tx, rx) = async_channel::unbounded();
        let db = Duckdb::open(cli, &path, 7, true, tx).unwrap();
        assert!(matches!(next(&rx), Event::Opened { catalog: Ok(_), .. }));
        (db, rx)
    };
    let (db, rx) = open(cli.clone());
    let one = || vec![vec![Value::Text("one".into())]];
    assert_eq!(wrote(&db, &rx, 1, "update t set label = 'x' where x = 1"), (vec![Tx::Open], Ok(vec![])));
    assert_eq!(wrote(&db, &rx, 2, "select label from t"), (vec![], Ok(vec![vec![Value::Text("x".into())]])), "seen inside the transaction");
    assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
    assert_eq!(wrote(&db, &rx, 3, "select label from t"), (vec![Tx::Open], Ok(one())), "Rollback restored it");
    // Every kind of write; what one returns is text, since DuckDB describes no write.
    assert_eq!(wrote(&db, &rx, 11, "insert into t values (2, 'two') returning x"), (vec![], Ok(vec![vec![Value::Text("2".into())]])));
    assert_eq!(wrote(&db, &rx, 12, "with a as (select 3 as x) insert into t select x, 'three' from a"), (vec![], Ok(vec![])));
    assert_eq!(wrote(&db, &rx, 13, "delete from t where x > 1"), (vec![], Ok(vec![])));
    assert_eq!(wrote(&db, &rx, 14, "create table u as select 1 as a"), (vec![], Ok(vec![])));
    // A parser error leaves the transaction before DuckDB 2 and aborts it since, which is told; a constraint error aborts it.
    let (told, outcome) = wrote(&db, &rx, 4, "selec 1");
    assert!(outcome.is_err());
    let mut again = vec![Tx::Aborted];
    if !told.is_empty() {
        assert_eq!(told, [Tx::Aborted]);
        assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
        again.insert(0, Tx::Open);
    }
    let (told, outcome) = wrote(&db, &rx, 5, "insert into t values (1, 'again')");
    assert_eq!(told, again);
    assert!(outcome.unwrap_err().contains("onstraint"));
    assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
    // A DESCRIBE that aborts stands for its statement.
    let (told, outcome) = wrote(&db, &rx, 6, "select * from missing");
    assert_eq!(told, [Tx::Open, Tx::Aborted]);
    assert!(outcome.unwrap_err().contains("missing"));
    assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
    // Stop restarts the CLI, which loses the transaction: aborted until Rollback, which has nothing left to do.
    assert_eq!(wrote(&db, &rx, 7, "update t set label = 'y'").0, [Tx::Open]);
    db.run(8, "select sum(hash(i)) from range(100000000000) r(i)".into());
    std::thread::sleep(Duration::from_millis(300));
    db.stop(8..=8);
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }));
    assert!(matches!(next(&rx), Event::Failed { statement: 8, error, .. } if error.contains(RESTARTED)));
    assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
    assert_eq!(wrote(&db, &rx, 9, "update t set label = 'z'").0, [Tx::Open]);
    assert_eq!(ended(&db, &rx, true), (Tx::None, Done::Committed));
    // Dropped, the CLI ends at once: the file opens again for writing.
    drop(db);
    let (db, rx) = open(cli);
    assert_eq!(wrote(&db, &rx, 10, "select label from t"), (vec![Tx::Open], Ok(vec![vec![Value::Text("z".into())]])));
    assert_eq!(refused("copy t to 'x.csv'", true), None, "files are written in write mode");
}

#[test]
fn an_error_late_in_a_fetched_or_dropped_result_aborts_the_transaction() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(x int)");
    let (tx, rx) = async_channel::unbounded();
    let db = Duckdb::open(cli, &path, 7, true, tx).unwrap();
    assert!(matches!(next(&rx), Event::Opened { catalog: Ok(_), .. }));
    // DuckDB streams the first rows, then fails.
    let late = "select case when i = 1500000 then error('late') else i end from range(2000000) r(i)";
    assert_eq!(wrote(&db, &rx, 1, late).0, [Tx::Open]);
    let mut fetch = 1;
    let told = loop {
        fetch += 1;
        db.fetch(1, fetch);
        match next(&rx) {
            Event::Page { more: true, .. } => {}
            Event::Transaction { tx, done: None, .. } => break tx,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(told, Tx::Aborted);
    assert!(matches!(next(&rx), Event::Failed { statement: 1, error, .. } if error.contains("late")));
    assert_eq!(ended(&db, &rx, false), (Tx::None, Done::RolledBack));
    // Read past by a schema refresh, the same.
    assert_eq!(wrote(&db, &rx, 2, late).0, [Tx::Open]);
    db.catalog(3);
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }));
    assert!(matches!(next(&rx), Event::Catalog { request: 3, .. }));
    assert_eq!(ended(&db, &rx, true), (Tx::None, Done::Failed("The transaction was aborted, so it rolled back".into())));
    // Read past by the Commit itself, the same: nothing is committed.
    assert_eq!(wrote(&db, &rx, 4, "insert into t values (1)").0, [Tx::Open]);
    assert_eq!(wrote(&db, &rx, 5, late).0, []);
    db.end(true);
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }));
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::None, done: Some(Done::Failed(_)), .. }));
    assert_eq!(wrote(&db, &rx, 6, "select count(*) from t").1, Ok(vec![vec![Value::Integer(0)]]));
}

#[test]
fn stop_ends_the_read_of_a_huge_open_result_before_a_refresh_or_rollback() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(x integer)");
    let (db, rx, _) = opened(cli.clone(), &path);
    let huge = "select i from range(10000000000) r(i)";
    assert!(ran(&db, &rx, 1, huge).unwrap().2);
    db.catalog(2);
    std::thread::sleep(Duration::from_millis(300));
    db.stop(0..=2);
    assert!(matches!(next(&rx), Event::Catalog { request: 2, catalog: Err(e), .. } if e.contains(RESTARTED)));
    assert_eq!(ran(&db, &rx, 3, "select 1").unwrap().1, [[Value::Integer(1)]], "the session started again");
    // Rolling back reads the rest first; Stop ends that too, and the transaction with the session.
    let (tx, rx) = async_channel::unbounded();
    drop(db);
    let db = Duckdb::open(cli, &path, 7, true, tx).unwrap();
    assert!(matches!(next(&rx), Event::Opened { catalog: Ok(_), .. }));
    assert_eq!(wrote(&db, &rx, 4, huge).0, [Tx::Open]);
    db.end(false);
    std::thread::sleep(Duration::from_millis(300));
    db.stop(0..=5);
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }));
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::None, done: Some(Done::Failed(e)), .. } if e.contains(RESTARTED)));
}

#[test]
fn a_stop_that_lands_as_a_statement_ends_never_fails_the_next_one() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(x integer)");
    let (db, rx, _) = opened(cli, &path);
    for i in 0..500_u64 {
        let id = 2 * i + 1;
        db.run(id, "select 1".into());
        // Sweeps the Stop across the statement's end.
        let at = Instant::now() + Duration::from_micros(i * 2);
        while Instant::now() < at {}
        db.stop(id..=id);
        let stopped = next(&rx);
        assert!(matches!(&stopped, Event::Page { statement, .. } | Event::Failed { statement, .. } if *statement == id), "{stopped:?}");
        assert!(ran(&db, &rx, id + 1, "select 2").is_ok(), "after a Stop at {} µs, {stopped:?}", i * 2);
    }
}

#[test]
fn a_missing_file_or_cli_says_why() {
    let dir = tempfile::tempdir().unwrap();
    assert!(executable(Some(&dir.path().join("nope")), Path::new("settings.json")).unwrap_err().contains("duckdb_executable"));
    let Some(cli) = cli() else { return };
    let (tx, rx) = async_channel::unbounded();
    let _db = Duckdb::open(cli.clone(), &dir.path().join("none.duckdb"), 7, false, tx.clone()).unwrap();
    match next(&rx) {
        Event::Opened { catalog: Err(e), .. } => assert!(e.contains("does not exist"), "{e}"),
        other => panic!("{other:?}"),
    }
    test(Ok(cli), &database(&executable(None, Path::new("s")).unwrap(), dir.path(), "create table a(x int); create view b as select 1;"), 9, tx);
    assert!(matches!(next(&rx), Event::Tested { test: 9, outcome: Ok(text), .. } if text == "Opened read-only: 2 tables and views"));
}

#[test]
fn blobs_and_refusals_without_the_cli() {
    assert_eq!(blob("\\x5C\\x00A\\xC3"), [b'\\', 0, b'A', 0xc3]);
    assert_eq!(refused("select ';' -- ; trailing\n;", false), None);
    assert_eq!(refused("  -- c\n.read x", false), Some("Dot commands belong to the DuckDB CLI: Lenz SQL sends SQL only".into()));
    assert_eq!(refused("copy (select 1) to 'x.parquet'", false), Some(WRITES_FILE.into()));
    assert_eq!(refused("copy t from 'x.csv'", false), None, "the database refuses it");
}

/// The schema as Compare Schemas writes it, read through `db` as request `request`.
fn objects(db: &Duckdb, rx: &async_channel::Receiver<Event>, request: u64) -> Vec<crate::compare::Object> {
    use crate::{compare, connections::Kind};
    db.read(request, compare::queries(Kind::Duckdb));
    match next(rx) {
        Event::Read { request: r, tables: Ok(tables), .. } if r == request => compare::objects(Kind::Duckdb, &tables),
        other => panic!("{other:?}"),
    }
}

#[test]
fn compare_schemas_reads_each_kind_of_object_the_same_twice_and_one_column_changes_one_table() {
    let Some(cli) = cli() else { return };
    let dir = tempfile::tempdir().unwrap();
    let path = database(&cli, dir.path(), "create table t(id integer primary key, name varchar not null default 'x', c double check (c > 0)); \
        create view v as select id from t where id > 1; create index ix on t(c); create sequence sq start 5; \
        create macro add2(a, b) as a + b; create schema s2; create table s2.w(a int);");
    let (db, rx, _) = opened(cli.clone(), &path);
    let first = objects(&db, &rx, 1);
    let names: Vec<String> = first.iter().map(|o| format!("{}/{}", o.folder, o.name)).collect();
    assert_eq!(names, ["functions/main.add2(a, b)", "indexes/main.ix", "sequences/main.sq", "tables/main.t", "tables/s2.w", "views/main.v"]);
    let t = first.iter().find(|o| o.name == "main.t").unwrap();
    assert_eq!(t.ddl, "CREATE TABLE t (\n  id INTEGER PRIMARY KEY,\n  \"name\" VARCHAR DEFAULT ('x') NOT NULL,\n  c DOUBLE,\n  CHECK ((c > 0))\n);\n");
    assert_eq!(objects(&db, &rx, 2), first, "the same schema reads the same");
    drop(db);
    let status = std::process::Command::new(&cli).args(["-no-agent", "-init", NO_INIT]).arg(&path).arg("alter table t add column note varchar").status().unwrap();
    assert!(status.success());
    let (db, rx, _) = opened(cli, &path);
    let after = objects(&db, &rx, 3);
    let changed: Vec<_> = after.iter().filter(|o| !first.contains(o)).map(|o| o.name.as_str()).collect();
    assert_eq!(changed, ["main.t"]);
}
