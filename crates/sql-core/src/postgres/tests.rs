//! Against a disposable `postgres:18-alpine` container with `ssl=on` and a throwaway CA, run only with
//! `LENZ_PG_TESTS=1` (and Docker): `scripts/ci-local.sh` stays without a server. The container is named
//! `lenz-test-<pid>-…` and removed when the test ends, whatever its outcome; no other container is touched.
//! The agent's test also runs on a server of yours without Docker: `LENZ_PG_TESTS=5439`, its port on this machine, with the
//! user, database and password `lenz`, `lenz` and `pw`.
use std::{path::Path, process::Command};

use super::*;
use crate::connections::{Secret, Server, Tls};

pub(crate) struct Container {
    name: String,
    pub(crate) port: u16,
    /// The CA, its key and the server's certificate.
    certs: tempfile::TempDir,
}

impl Drop for Container {
    fn drop(&mut self) { if !self.name.is_empty() { let _ = Command::new("docker").args(["rm", "-f", &self.name]).output(); } }
}

fn run(program: &str, args: &[&str], dir: &Path) {
    let out = Command::new(program).args(args).current_dir(dir).output().unwrap();
    assert!(out.status.success(), "{program} {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

impl Container {
    /// A new server with a certificate for `localhost` signed by a new CA, or none without `LENZ_PG_TESTS`.
    pub(crate) fn start() -> Option<Self> {
        std::env::var_os("LENZ_PG_TESTS")?;
        let certs = tempfile::tempdir().unwrap();
        let dir = certs.path();
        run("openssl", &["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key", "-out", "ca.pem", "-days", "1", "-subj", "/CN=lenz-test-ca"], dir);
        run("openssl", &["req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key", "-out", "server.csr", "-subj", "/CN=localhost"], dir);
        std::fs::write(dir.join("ext"), "subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n").unwrap();
        run("openssl", &["x509", "-req", "-in", "server.csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", "server.pem", "-days", "1", "-extfile", "ext"], dir);
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let name = format!("lenz-test-{}-pg{}", std::process::id(), COUNT.fetch_add(1, Ordering::SeqCst));
        let mount = format!("{}:/certs:ro", dir.display());
        let start = "cp /certs/server.pem /certs/server.key /tmp/ && chown postgres /tmp/server.* && chmod 600 /tmp/server.key && \
            exec docker-entrypoint.sh postgres -c ssl=on -c ssl_cert_file=/tmp/server.pem -c ssl_key_file=/tmp/server.key";
        run("docker", &["run", "-d", "--rm", "--name", &name, "-e", "POSTGRES_USER=lenz", "-e", "POSTGRES_PASSWORD=pw", "-e", "POSTGRES_DB=lenz",
            "-p", "127.0.0.1::5432", "-v", &mount, "--entrypoint", "sh", "postgres:18-alpine", "-c", start], dir);
        let port = Command::new("docker").args(["port", &name, "5432/tcp"]).output().unwrap();
        let mut container = Container { name, port: 0, certs };
        container.port = String::from_utf8_lossy(&port.stdout).lines().next().and_then(|l| l.rsplit(':').next()).and_then(|p| p.trim().parse().ok()).unwrap();
        // The first server the image starts initializes the database without TCP: a TCP connection reaches the final one.
        let deadline = Instant::now() + Duration::from_secs(60);
        while container.sql("select 1").is_err() {
            assert!(Instant::now() < deadline, "the server did not start");
            std::thread::sleep(Duration::from_millis(300));
        }
        Some(container)
    }

    /// As [`Container::start`], or the server that already listens on the port `LENZ_PG_TESTS` gives.
    pub(crate) fn start_or_use() -> Option<Self> {
        match std::env::var("LENZ_PG_TESTS").ok()?.parse() {
            Ok(port) if port > 1 => Some(Container { name: String::new(), port, certs: tempfile::tempdir().unwrap() }),
            _ => Self::start(),
        }
    }

    fn server(&self, tls: Tls) -> Server {
        Server { host: "localhost".into(), port: self.port, database: "lenz".into(), user: "lenz".into(), tls, ca_file: None, secret: Secret::Plaintext, statement_timeout: None, ssh: None }
    }

    /// `sql` through `psql` in the container, as the owner: its output, unaligned.
    pub(crate) fn sql(&self, sql: &str) -> Result<String, String> {
        let port = self.port.to_string();
        let (program, first): (&str, &[&str]) = if self.name.is_empty() { ("psql", &["-p", &port]) } else { ("docker", &["exec", &self.name, "psql"]) };
        let out = Command::new(program).args(first).args(["-h", "127.0.0.1", "-U", "lenz", "-d", "lenz", "-XAtc", sql])
            .env("PGPASSWORD", "pw").output().map_err(|e| e.to_string())?;
        if out.status.success() { Ok(String::from_utf8_lossy(&out.stdout).trim().to_owned()) } else { Err(String::from_utf8_lossy(&out.stderr).into_owned()) }
    }
}

fn next(events: &async_channel::Receiver<Event>) -> Event {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(event) = events.try_recv() { return event; }
        assert!(Instant::now() < deadline, "no event");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn open(server: Server) -> (Postgres, async_channel::Receiver<Event>, Result<Arc<Catalog>, String>) { open_with(server, false) }

fn open_with(server: Server, writes: bool) -> (Postgres, async_channel::Receiver<Event>, Result<Arc<Catalog>, String>) {
    let (tx, rx) = async_channel::unbounded();
    let pg = Postgres::open(server, Password::Given(Some("pw".into())), 7, writes, false, tx).unwrap();
    match next(&rx) {
        Event::Opened { connection: 7, catalog } => (pg, rx, catalog),
        other => panic!("{other:?}"),
    }
}

/// A first page: its rows, whether more remain and the rows changed.
type Page = (Vec<Vec<Value>>, bool, Option<u64>);

/// A statement's first page, or its error.
fn ran(pg: &Postgres, rx: &async_channel::Receiver<Event>, id: u64, sql: &str) -> Result<Page, String> {
    pg.run(id, sql.into());
    match next(rx) {
        Event::Page { statement, rows, more, changes, .. } if statement == id => Ok((rows, more, changes)),
        Event::Failed { statement, error, .. } if statement == id => Err(error),
        other => panic!("{other:?}"),
    }
}

#[test]
fn postgres_in_a_disposable_container() {
    let Some(db) = Container::start() else { return };
    db.sql("create table t(a int, b float8, c boolean, d bytea, e numeric, f text); insert into t values (1, 1.5, true, '\\x0aff', 12.50, null); \
        create sequence s; create table big as select generate_series(1, 5000000) as x; create view tv as select a from t").unwrap();
    let (pg, rx, catalog) = open(db.server(Tls::Disable));
    let catalog = catalog.unwrap();
    assert!(catalog.relations.iter().any(|r| r.name == "public.t" && r.columns.len() == 6 && !r.view), "{:?}", catalog.relations);
    assert!(catalog.relations.iter().any(|r| r.name == "public.tv" && r.view), "a view is told from a table");
    db.sql("create schema many").unwrap();
    db.sql("do $$ begin for i in 1..3000 loop execute format('create table many.t%s(a int, b text)', i); \
        execute format('create function many.f%s() returns int language sql as $f$select 1$f$', i); if i % 500 = 0 then commit; end if; end loop; end $$").unwrap();
    pg.catalog(1);
    let Event::Catalog { catalog: Ok(many), .. } = next(&rx) else { panic!("a schema of any size is listed") };
    assert_eq!((many.relations.iter().filter(|r| r.name.starts_with("many.") && r.columns.len() == 2).count(), many.functions.len()), (3000, 3000));

    // Typed values from the text the server prints.
    let (rows, more, _) = ran(&pg, &rx, 1, "select * from t").unwrap();
    assert_eq!(rows, [vec![Value::Integer(1), Value::Real(1.5), Value::Boolean(true), Value::Blob(vec![0x0a, 0xff]), Value::Decimal("12.50".into()), Value::Null]]);
    assert!(!more);
    // Sums and averages over numeric are exact numbers; timestamptz prints an offset the chart reads as a date.
    let (rows, _, _) = ran(&pg, &rx, 1, "select sum(e), avg(e), round(1.5::numeric * 3, 2), 'NaN'::numeric, '2024-01-15 10:00:00+01'::timestamptz at time zone 'UTC', \
        '2024-01-15 10:00:00+01'::timestamptz, interval '1 day', point(1, 2) from t").unwrap();
    assert!(matches!(&rows[0][..4], [Value::Decimal(sum), Value::Decimal(_), Value::Decimal(round), Value::Decimal(nan)]
        if sum == "12.50" && round == "4.50" && nan == "NaN"), "{rows:?}");
    let Value::Text(at) = &rows[0][5] else { panic!("{rows:?}") };
    assert_eq!(crate::dates::date(at), crate::dates::date("2024-01-15T09:00:00Z"), "{at}");
    assert!(matches!(&rows[0][6..], [Value::Text(_), Value::Text(_)]), "interval and point stay text: {rows:?}");
    // A statement no cursor holds runs as itself.
    let (rows, _, _) = ran(&pg, &rx, 2, "show server_version").unwrap();
    assert!(matches!(&rows[0][0], Value::Text(v) if v.starts_with("18")), "{rows:?}");

    // Read-only: each escape attempt, then CREATE TABLE, leaves no table; each refusal is the server's.
    let escapes = ["set transaction read write", "commit", "set default_transaction_read_only = off",
        "do $$ begin perform set_config('transaction_read_only', 'off', true); create table e0(x int); end $$", "select nextval('s')", "create temp table e1(x int)"];
    let mut id = 10;
    for escape in escapes {
        id += 1;
        let _ = ran(&pg, &rx, id, escape);
        id += 1;
        let refused = ran(&pg, &rx, id, &format!("create table e{id}(x int)")).unwrap_err();
        assert!(refused.contains("read-only transaction") && refused.contains("25006"), "{escape}: {refused}");
    }
    assert!(ran(&pg, &rx, 30, "select nextval('s')").unwrap_err().contains("25006"));
    assert!(ran(&pg, &rx, 31, "set transaction read write; create table e2(x int)").unwrap_err().contains("42601"), "one statement only");
    assert_eq!(db.sql("select count(*) from pg_tables where tablename like 'e%'").unwrap(), "0");

    // COPY … TO is refused before it is sent: no file appears on the server.
    assert_eq!(ran(&pg, &rx, 32, "COPY t TO '/tmp/x.csv'"), Err(WRITES_FILE.into()));
    assert_eq!(ran(&pg, &rx, 33, "copy (select 1) to program 'touch /tmp/y'"), Err(WRITES_FILE.into()));
    assert!(Command::new("docker").args(["exec", &db.name, "test", "-e", "/tmp/x.csv"]).status().unwrap().code() == Some(1));

    // The first page of five million rows, without the rest; another statement ends its cursor and runs.
    let started = Instant::now();
    let (rows, more, _) = ran(&pg, &rx, 40, "select x from big").unwrap();
    assert!(rows.len() == PAGE && more && started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    pg.fetch(40, 1);
    assert!(matches!(next(&rx), Event::Page { statement: 40, more: true, .. }));
    assert_eq!(ran(&pg, &rx, 41, "select 1").unwrap().0, [vec![Value::Integer(1)]], "the connection stays usable");
    pg.fetch(40, 2);
    assert!(matches!(next(&rx), Event::Failed { statement: 40, error, .. } if error == ONE_CURSOR));
    // Paging to the end ends the transaction.
    let (rows, more, _) = ran(&pg, &rx, 42, "select x from generate_series(1, 1200) x").unwrap();
    assert!(rows.len() == PAGE && more);
    pg.fetch(42, 3);
    assert!(matches!(next(&rx), Event::Page { more: true, .. }));
    pg.fetch(42, 4);
    assert!(matches!(next(&rx), Event::Page { rows, more: false, .. } if rows.len() == 200));

    // Stop: the server's cancel request ends the query, and none of it stays active.
    pg.run(50, "select pg_sleep(30)".into());
    std::thread::sleep(Duration::from_millis(500));
    let stopped = Instant::now();
    pg.stop(50..=50);
    match next(&rx) {
        Event::Failed { statement: 50, error, .. } => assert!(error.contains("57014"), "{error}"),
        other => panic!("{other:?}"),
    }
    assert!(stopped.elapsed() < Duration::from_secs(3), "{:?}", stopped.elapsed());
    assert_eq!(db.sql("select count(*) from pg_stat_activity where query like 'select pg_sleep%' and state = 'active'").unwrap(), "0");
    // A fetch stopped while it runs, and a statement stopped before it starts.
    pg.stop(51..=51);
    assert!(ran(&pg, &rx, 51, "select 1").unwrap_err().contains("57014"));
    assert_eq!(ran(&pg, &rx, 52, "select 2").unwrap().0, [vec![Value::Integer(2)]]);
    pg.catalog(9);
    assert!(matches!(next(&rx), Event::Catalog { request: 9, catalog: Ok(_), .. }));
    drop(pg);

    // TLS: verify-full refuses a certificate no trusted CA signed, trusts the CA file, and checks the host name.
    let (_, _, refused) = open(db.server(Tls::VerifyFull));
    assert!(refused.unwrap_err().contains("UnknownIssuer"));
    let ca = Server { ca_file: Some(db.certs.path().join("ca.pem")), ..db.server(Tls::VerifyFull) };
    let (pg, rx, opened) = open(ca.clone());
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(ran(&pg, &rx, 60, "select ssl from pg_stat_ssl where pid = pg_backend_pid()").unwrap().0, [vec![Value::Boolean(true)]]);
    let (_, _, refused) = open(Server { host: "127.0.0.1".into(), ..ca });
    assert!(refused.unwrap_err().contains("not valid for name"));
    // require encrypts without checking.
    let (pg, rx, opened) = open(db.server(Tls::Require));
    assert!(opened.is_ok(), "{opened:?}");
    assert_eq!(ran(&pg, &rx, 61, "select ssl from pg_stat_ssl where pid = pg_backend_pid()").unwrap().0, [vec![Value::Boolean(true)]]);

    // statement_timeout through the startup options.
    let (pg, rx, _) = open(Server { statement_timeout: Some("300ms".into()), ..db.server(Tls::Disable) });
    assert!(ran(&pg, &rx, 70, "select pg_sleep(2)").unwrap_err().contains("57014"));

    // The form's Test, with a wrong password and the right one.
    let (tx, trx) = async_channel::unbounded();
    test(db.server(Tls::Disable), Password::Given(Some("wrong".into())), false, 1, tx.clone());
    assert!(matches!(next(&trx), Event::Tested { test: 1, outcome: Err(e), .. } if e.contains("28P01")));
    test(db.server(Tls::Require), Password::Given(Some("pw".into())), false, 2, tx);
    assert!(matches!(next(&trx), Event::Tested { test: 2, outcome: Ok(t), databases } if t.starts_with("Connected: PostgreSQL 18") && t.contains(", encrypted") && databases.iter().any(|d| d == "postgres")));
}

/// A statement's rows or error in write mode, with the transaction states told before it.
fn wrote(pg: &Postgres, rx: &async_channel::Receiver<Event>, id: u64, sql: &str) -> (Vec<Tx>, Result<Vec<Vec<Value>>, String>) {
    pg.run(id, sql.into());
    let mut told = Vec::new();
    loop {
        match next(rx) {
            Event::Transaction { tx, done: None, .. } => told.push(tx),
            Event::Page { statement, rows, .. } if statement == id => return (told, Ok(rows)),
            Event::Failed { statement, error, .. } if statement == id => return (told, Err(error)),
            other => panic!("{other:?}"),
        }
    }
}

fn ended(pg: &Postgres, rx: &async_channel::Receiver<Event>, commit: bool) -> (Tx, Done) {
    pg.end(commit);
    match next(rx) {
        Event::Transaction { tx, done: Some(done), .. } => (tx, done),
        other => panic!("{other:?}"),
    }
}

#[test]
fn write_mode_in_a_disposable_container() {
    let Some(db) = Container::start() else { return };
    db.sql("create table t(x int primary key, label text); insert into t values (1, 'one')").unwrap();
    let (pg, rx, opened) = open_with(db.server(Tls::Disable), true);
    assert!(opened.is_ok(), "{opened:?}");
    let label = || db.sql("select label from t where x = 1").unwrap();
    assert_eq!(wrote(&pg, &rx, 1, "update t set label = 'x' where x = 1"), (vec![Tx::Open], Ok(vec![])));
    assert_eq!(label(), "one", "another session sees nothing before Commit");
    assert_eq!(wrote(&pg, &rx, 2, "select label from t"), (vec![], Ok(vec![vec![Value::Text("x".into())]])));
    // A cursor in the transaction ends alone: the next statement runs in the same transaction.
    pg.run(3, "select g from generate_series(1, 1200) g".into());
    match next(&rx) { Event::Page { statement: 3, more: true, .. } => {} other => panic!("{other:?}") }
    assert_eq!(wrote(&pg, &rx, 4, "update t set label = 'y' where x = 1 returning x"), (vec![], Ok(vec![vec![Value::Integer(1)]])), "no cursor holds it");
    assert_eq!(wrote(&pg, &rx, 5, "with u as (update t set label = 'z' returning x) select x from u"), (vec![], Ok(vec![vec![Value::Integer(1)]])));
    pg.catalog(1);
    assert!(matches!(next(&rx), Event::Catalog { request: 1, catalog: Ok(_), .. }), "read under a savepoint");
    assert_eq!(ended(&pg, &rx, true), (Tx::None, Done::Committed));
    assert_eq!(label(), "z");
    // An error aborts the transaction on the server: only Rollback goes on.
    assert_eq!(wrote(&pg, &rx, 6, "update t set label = 'w'").0, [Tx::Open]);
    let (told, outcome) = wrote(&pg, &rx, 7, "insert into t values (1, 'again')");
    assert!(told == [Tx::Aborted] && outcome.unwrap_err().contains("23505"));
    pg.catalog(2);
    assert!(matches!(next(&rx), Event::Catalog { request: 2, catalog: Err(e), .. } if e == ABORTED));
    assert_eq!(ended(&pg, &rx, true), (Tx::Aborted, Done::Failed(ABORTED.into())), "Commit would only roll back");
    assert_eq!(ended(&pg, &rx, false), (Tx::None, Done::RolledBack));
    assert_eq!(label(), "z");
    // Stop cancels the statement, which aborts the transaction; Rollback ends it.
    assert_eq!(wrote(&pg, &rx, 8, "update t set label = 's'").0, [Tx::Open]);
    pg.run(9, "select pg_sleep(30)".into());
    std::thread::sleep(Duration::from_millis(500));
    pg.stop(9..=9);
    assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }));
    assert!(matches!(next(&rx), Event::Failed { statement: 9, error, .. } if error.contains("57014")));
    assert_eq!(ended(&pg, &rx, false), (Tx::None, Done::RolledBack));
    assert_eq!(label(), "z");
    assert_eq!(db.sql("select count(*) from pg_stat_activity where state like 'idle in transaction%'").unwrap(), "0");
}

/// The export's outcome numbered `id`.
fn exported(rx: &async_channel::Receiver<Event>, id: u64) -> Result<usize, String> {
    match next(rx) {
        Event::Exported { export, outcome, .. } if export == id => outcome,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_whole_result_exports_in_its_own_read_only_cursor_and_stops_leaving_no_file() {
    let Some(db) = Container::start() else { return };
    db.sql("create table big as select x, 'r' || x as label from generate_series(1, 200100) x").unwrap();
    let (pg, rx, _) = open(db.server(Tls::Disable));
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str| dir.path().join(name);
    // Typed by the column, a boolean too.
    pg.export(1, "select 1 as a, true as b, null::text as c, '\\x0aff'::bytea as d, 2.5::float8 as e".into(), Format::Json, file("one.json"));
    assert_eq!(exported(&rx, 1), Ok(1));
    assert_eq!(std::fs::read_to_string(file("one.json")).unwrap(), "[\n{\"a\":1,\"b\":true,\"c\":null,\"d\":\"x'0aff'\",\"e\":2.5}\n]\n");
    // Past the rows a result keeps, while another result's cursor is open: that cursor still fetches after.
    let (rows, more, _) = ran(&pg, &rx, 2, "select x from big").unwrap();
    assert!(rows.len() == PAGE && more);
    pg.export(3, "select x, label from big".into(), Format::JsonLines, file("all.jsonl"));
    assert_eq!(exported(&rx, 3), Ok(200_100));
    let all = std::fs::read_to_string(file("all.jsonl")).unwrap();
    assert_eq!((all.lines().count(), all.lines().last()), (200_100, Some("{\"x\":200100,\"label\":\"r200100\"}")));
    pg.fetch(2, 1);
    assert!(matches!(next(&rx), Event::Page { statement: 2, rows, more: true, .. } if rows[0] == [Value::Integer(501)]));
    // A statement no cursor holds runs as itself.
    pg.export(4, "show server_version".into(), Format::Csv, file("show.csv"));
    assert_eq!(exported(&rx, 4), Ok(1));
    // A write is refused by the server and leaves no file.
    pg.export(5, "with d as (delete from big returning x) select x from d".into(), Format::Csv, file("delete.csv"));
    assert!(exported(&rx, 5).is_err());
    assert!(!file("delete.csv").exists());
    assert_eq!(db.sql("select count(*) from big").unwrap(), "200100");
    // Stop: the cancel request ends the page being read; no file at the target, nor a temporary one.
    pg.export(6, "select x, pg_sleep(0.001) from generate_series(1, 100000) x".into(), Format::Csv, file("slow.csv"));
    std::thread::sleep(Duration::from_millis(500));
    let stopped = Instant::now();
    pg.stop(6..=6);
    assert!(exported(&rx, 6).unwrap_err().contains("57014"));
    assert!(stopped.elapsed() < Duration::from_secs(3), "{:?}", stopped.elapsed());
    assert!(!file("slow.csv").exists());
    assert!(std::fs::read_dir(dir.path()).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("lenz-export")));
    assert_eq!(db.sql("select count(*) from pg_stat_activity where query like 'FETCH%' and state = 'active'").unwrap(), "0");
    // An export stopped before it starts, then the connection runs again.
    pg.stop(7..=7);
    pg.export(7, "select 1".into(), Format::Csv, file("never.csv"));
    assert!(exported(&rx, 7).unwrap_err().contains("57014"));
    assert!(!file("never.csv").exists());
    assert_eq!(ran(&pg, &rx, 8, "select 2").unwrap().0, [vec![Value::Integer(2)]]);
}

#[test]
fn reads_beside_an_open_cursor_leave_no_lock_behind() {
    let Some(db) = Container::start() else { return };
    db.sql("create table big as select generate_series(1, 2000) as x; create table other(a int)").unwrap();
    // Another session's ALTER TABLE, given 2 s to take its lock.
    let alter = |column: &str| db.sql(&format!("set lock_timeout = '2s'; alter table other add column {column} int"));
    let (pg, rx, _) = open(db.server(Tls::Disable));
    let (_, more, _) = ran(&pg, &rx, 1, "select x from big").unwrap();
    assert!(more, "the result's cursor stays open");
    // The relation locks Lenz's session holds: those of the cursor's transaction.
    let locks = || db.sql("select count(*) from pg_locks l join pg_stat_activity a using (pid) where a.state = 'idle in transaction' \
        and l.locktype = 'relation'").unwrap();
    let held = locks();
    // The panel's schema, read under a savepoint in the cursor's transaction.
    pg.catalog(2);
    assert!(matches!(next(&rx), Event::Catalog { request: 2, catalog: Ok(c), .. } if c.relations.iter().any(|r| r.name == "public.other")));
    assert_eq!(locks(), held, "the schema read keeps no lock on the catalog");
    assert_eq!(alter("b"), Ok("SET\nALTER TABLE".into()));
    // A whole-result export of another table, under a savepoint too.
    let dir = tempfile::tempdir().unwrap();
    pg.export(3, "select * from other".into(), Format::Csv, dir.path().join("other.csv"));
    assert_eq!(exported(&rx, 3), Ok(0));
    assert_eq!(alter("c"), Ok("SET\nALTER TABLE".into()), "the export keeps no lock");
    // The cursor still fetches.
    pg.fetch(1, 4);
    assert!(matches!(next(&rx), Event::Page { statement: 1, rows, .. } if rows[0] == [Value::Integer(501)]));
}

#[test]
fn copy_to_is_found_by_its_words() {
    let writes = |sql| writes_file(sql, false).is_some();
    assert!(writes("COPY t TO '/tmp/x.csv'"));
    assert!(writes("copy (select 'to') to stdout"));
    assert!(writes("/* c */ copy t to program 'x'"));
    assert!(!writes("copy t from '/tmp/x'"));
    assert!(!writes("select 'copy t to x'"));
    assert!(!writes("select 1 as to_do"));
}

#[test]
fn redshift_refuses_unload_and_sends_only_queries_through_a_cursor() {
    assert_eq!(writes_file("unload ('select 1') to 's3://b/p'", true), Some(UNLOADS));
    assert_eq!(writes_file("unload ('select 1') to 's3://b/p'", false), None, "PostgreSQL has no UNLOAD");
    assert!(cursor_holds("/* c */ select 1") && cursor_holds("with a as (select 1) select * from a"));
    assert!(!cursor_holds("show search_path") && !cursor_holds("explain select 1") && !cursor_holds("insert into t select 1"));
    assert_eq!(redshift_version("PostgreSQL 8.0.2 on i686-pc-linux-gnu, compiled by GCC gcc (GCC) 3.4.2, Redshift 1.0.12103"), "1.0.12103");
    assert_eq!(redshift_version("PostgreSQL 18.1"), "PostgreSQL 18.1");
}

#[test]
fn redshift_catalog_rows_build_its_relations_and_functions() {
    let rows = |rows: &[&[&str]]| -> Table { rows.iter().map(|r| r.iter().map(|v| Some((*v).to_owned())).collect()).collect() };
    // As SVV_ALL_TABLES, SVV_ALL_COLUMNS and SVV_REDSHIFT_FUNCTIONS return them for the catalog queries.
    let catalog = redshift_catalog(&[rows(&[&["public.sales", "TABLE"], &["public.empty", "VIEW"]]),
        rows(&[&["public.sales", "id", "integer"], &["public.sales", "note", "character varying(256)"], &["public.gone", "x", "integer"]]),
        rows(&[&["public.f_add", "integer, integer", "integer"]])]);
    assert_eq!(catalog.relations.iter().map(|r| (r.name.as_str(), r.columns.len())).collect::<Vec<_>>(), [("public.sales", 2), ("public.empty", 0)]);
    assert_eq!(catalog.relations[0].columns[1].data_type, "character varying(256)");
    assert_eq!(catalog.relations.iter().map(|r| r.view).collect::<Vec<_>>(), [false, true], "a view is told from a table");
    assert_eq!((catalog.functions[0].name.as_str(), catalog.functions[0].arguments.as_str()), ("public.f_add", "integer, integer"));
    let many = |cells: &[&str]| -> Table { (0..5000).map(|i| std::iter::once(format!("public.t{i}")).chain(cells.iter().map(|c| (*c).to_owned())).map(Some).collect()).collect() };
    let catalog = redshift_catalog(&[many(&["TABLE"]), many(&["id", "integer"])]);
    assert!(catalog.relations.len() == 5000 && catalog.relations.iter().all(|r| r.columns.len() == 1), "a schema of any size is listed");
    assert!(redshift_catalog_queries().iter().all(|q| !q.contains("LIMIT")));
    assert!(redshift_catalog_queries().iter().all(|q| !q.to_ascii_lowercase().contains("json") && !q.contains("pg_class")));
}

#[test]
fn values_keep_their_types_from_text() {
    assert_eq!(value(Some("-7"), Some(&Type::INT8)), Value::Integer(-7));
    assert_eq!(value(Some("NaN"), Some(&Type::FLOAT8)).display(), "NaN");
    assert_eq!(value(Some("f"), Some(&Type::BOOL)), Value::Boolean(false));
    assert_eq!(value(Some("\\x00ff"), Some(&Type::BYTEA)), Value::Blob(vec![0, 255]));
    assert_eq!(value(Some("1.10"), Some(&Type::NUMERIC)), Value::Decimal("1.10".into()), "numeric keeps its digits");
    assert_eq!(value(None, Some(&Type::TEXT)), Value::Null);
    assert!(catalog_query().starts_with("WITH rels") && catalog_query().ends_with("::json))") && !catalog_query().contains("LIMIT"), "{}", catalog_query());
}

/// The schema as Compare Schemas writes it, read through `pg` as request `request`.
fn objects(pg: &Postgres, rx: &async_channel::Receiver<Event>, request: u64) -> Vec<crate::compare::Object> {
    use crate::{compare, connections::Kind};
    pg.read(request, compare::queries(Kind::Postgresql));
    match next(rx) {
        Event::Read { request: r, tables: Ok(tables), .. } if r == request => compare::objects(Kind::Postgresql, &tables),
        other => panic!("{other:?}"),
    }
}

#[test]
fn compare_schemas_reads_each_kind_of_object_the_same_twice_and_one_column_changes_one_table() {
    let Some(db) = Container::start() else { return };
    db.sql("create table p(id int generated always as identity primary key, code text unique); \
        create table t(id serial primary key, p int references p(id), n numeric(10,2) default 0 check (n >= 0), \"Mixed\" text not null); \
        create index t_n on t(n); create view v as select id, n from t where n > 1; create materialized view m as select count(*) from t; \
        create sequence s start 10 increment 5; create function f(a int) returns int language sql as $$ select a + 1 $$; \
        create table big as select x from generate_series(1, 2000) x").unwrap();
    let (pg, rx, _) = open(db.server(Tls::Disable));
    // An open cursor still fetches after the read: its transaction keeps it.
    assert!(ran(&pg, &rx, 1, "select x from big").unwrap().1);
    let first = objects(&pg, &rx, 2);
    pg.fetch(1, 3);
    assert!(matches!(next(&rx), Event::Page { statement: 1, .. }));
    let names: Vec<String> = first.iter().map(|o| format!("{}/{}", o.folder, o.name)).collect();
    assert_eq!(names, ["functions/public.f(a integer)", "indexes/public.t_n", "sequences/public.p_id_seq", "sequences/public.s", "sequences/public.t_id_seq",
        "tables/public.big", "tables/public.p", "tables/public.t", "views/public.m", "views/public.v"]);
    let table = |objects: &[crate::compare::Object]| objects.iter().find(|o| o.name == "public.t").unwrap().ddl.clone();
    assert_eq!(table(&first), "CREATE TABLE public.t (\n    id integer DEFAULT nextval('t_id_seq'::regclass) NOT NULL,\n    p integer,\n    \
        n numeric(10,2) DEFAULT 0,\n    \"Mixed\" text NOT NULL,\n    CONSTRAINT t_n_check CHECK (n >= 0::numeric),\n    \
        CONSTRAINT t_p_fkey FOREIGN KEY (p) REFERENCES p(id),\n    CONSTRAINT t_pkey PRIMARY KEY (id)\n);\n");
    assert!(first.iter().any(|o| o.name == "public.s" && o.ddl == "CREATE SEQUENCE public.s AS bigint START 10 MINVALUE 1 MAXVALUE 9223372036854775807 INCREMENT BY 5 NO CYCLE;\n"));
    assert_eq!(objects(&pg, &rx, 4), first, "the same schema reads the same");
    db.sql("alter table t add column note text").unwrap();
    let after = objects(&pg, &rx, 5);
    let changed: Vec<_> = after.iter().filter(|o| !first.contains(o)).map(|o| o.name.as_str()).collect();
    assert_eq!((changed, after.len()), (vec!["public.t"], first.len()));
}

/// Stand-ins for Redshift's `SVV_*` views over PostgreSQL's own catalog, in a schema Lenz SQL leaves out, so the
/// Redshift path runs against the container. Redshift itself is untested: these mimic the documented columns.
pub(crate) const SVV: &str = "create view information_schema.svv_all_tables as select table_catalog::text as database_name, table_schema::text as schema_name, \
    table_name::text, case table_type when 'BASE TABLE' then 'TABLE' else table_type end::text as table_type from information_schema.tables; \
    create view information_schema.svv_all_columns as select table_catalog::text as database_name, table_schema::text as schema_name, table_name::text, \
    column_name::text, ordinal_position::int, column_default::text, is_nullable::text, data_type::text, character_maximum_length::int, \
    numeric_precision::int, numeric_scale::int from information_schema.columns; \
    create view information_schema.svv_redshift_functions as select current_database()::text as database_name, n.nspname::text as schema_name, \
    p.proname::text as function_name, 'REGULAR FUNCTION'::text as function_type, pg_get_function_identity_arguments(p.oid) as argument_type, \
    pg_get_function_result(p.oid) as result_type from pg_proc p join pg_namespace n on n.oid = p.pronamespace where p.prokind = 'f'; \
    alter database lenz set search_path = \"$user\", public, information_schema";

/// A Redshift-path session on `db`: the cancel requests sent before a second session ends the first, `terminate`.
fn redshift(db: &Container, writes: bool, terminate: u32) -> (Postgres, async_channel::Receiver<Event>, Result<Arc<Catalog>, String>) {
    let (tx, rx) = async_channel::unbounded();
    let pg = Postgres::start(db.server(Tls::Disable), Password::Given(Some("pw".into())), 7, writes, Some(terminate), false, tx).unwrap();
    match next(&rx) {
        Event::Opened { connection: 7, catalog } => (pg, rx, catalog),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_redshift_path_reads_svv_views_without_savepoints_and_stop_ends_the_session() {
    use crate::{compare, connections::Kind};
    let Some(db) = Container::start() else { return };
    db.sql(SVV).unwrap();
    db.sql("create table sales(id int not null, note varchar(256) default 'x'); insert into sales select g, null from generate_series(1, 1200) g; \
        create view recent as select id from sales where id > 1000; create function f_add(a int, b int) returns int language sql as $$ select a + b $$").unwrap();
    let (pg, rx, catalog) = redshift(&db, false, 0);
    let catalog = catalog.unwrap();
    assert_eq!(catalog.relations.iter().map(|r| (r.name.as_str(), r.columns.len())).collect::<Vec<_>>(), [("public.recent", 1), ("public.sales", 2)]);
    assert_eq!(catalog.relations[1].columns[1].data_type, "character varying(256)");
    assert_eq!(catalog.relations.iter().map(|r| r.view).collect::<Vec<_>>(), [true, false], "SVV_ALL_TABLES tells a view");
    assert_eq!(catalog.functions.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["public.f_add"]);

    // Read-only, the database's refusal; a query pages through a cursor; anything else runs as itself.
    assert!(ran(&pg, &rx, 1, "create table e(x int)").unwrap_err().contains("25006"));
    assert_eq!(ran(&pg, &rx, 2, "unload ('select 1') to 's3://b/p'"), Err(UNLOADS.into()));
    assert!(matches!(ran(&pg, &rx, 3, "show search_path"), Ok((rows, false, _)) if rows.len() == 1));
    assert!(ran(&pg, &rx, 4, "select id from sales order by id").unwrap().1, "more rows remain in the cursor");
    // Without savepoints, a schema read ends the open result's cursor first.
    pg.catalog(1);
    assert!(matches!(next(&rx), Event::Catalog { request: 1, catalog: Ok(_), .. }));
    pg.fetch(4, 5);
    assert!(matches!(next(&rx), Event::Failed { statement: 4, error, .. } if error == ONE_CURSOR));
    pg.read(2, compare::queries(Kind::Redshift));
    let objects = match next(&rx) {
        Event::Read { request: 2, tables: Ok(tables), .. } => compare::objects(Kind::Redshift, &tables),
        other => panic!("{other:?}"),
    };
    assert_eq!(objects.iter().map(|o| format!("{}/{}", o.folder, o.name)).collect::<Vec<_>>(),
        ["functions/public.f_add(a integer, b integer)", "tables/public.sales", "views/public.recent"]);
    assert_eq!(objects[1].ddl, "CREATE TABLE public.sales (\n    id integer NOT NULL,\n    note character varying(256) DEFAULT 'x'::character varying\n);\n");

    // Stop: when cancel does not end the query (here at once), a second session ends the first and Lenz SQL connects
    // again.
    pg.run(6, "select pg_sleep(30)".into());
    std::thread::sleep(Duration::from_millis(500));
    let stopped = Instant::now();
    pg.stop(6..=6);
    assert!(matches!(next(&rx), Event::Failed { statement: 6, error, .. } if error.ends_with(RESTARTED)), "the session restarted");
    assert!(stopped.elapsed() < Duration::from_secs(5));
    assert_eq!(ran(&pg, &rx, 7, "select 1").unwrap().0, [vec![Value::Integer(1)]], "the new session works");
    assert_eq!(db.sql("select count(*) from pg_stat_activity where query like '%pg_sleep(30)%' and pid <> pg_backend_pid()").unwrap(), "0");

    // Write mode: reads beside the write transaction wait for Commit or Rollback.
    let (pg, rx, _) = redshift(&db, true, 8);
    assert_eq!(wrote(&pg, &rx, 1, "insert into sales values (0, 'w')"), (vec![Tx::Open], Ok(vec![])));
    pg.catalog(1);
    assert!(matches!(next(&rx), Event::Catalog { request: 1, catalog: Err(e), .. } if e == NO_SAVEPOINTS));
    assert_eq!(wrote(&pg, &rx, 2, "select id from sales where id = 0"), (vec![], Ok(vec![vec![Value::Integer(0)]])));
    assert_eq!(ended(&pg, &rx, true), (Tx::None, Done::Committed));
    assert_eq!(db.sql("select note from sales where id = 0").unwrap(), "w");
    let (tx, trx) = async_channel::unbounded();
    test(db.server(Tls::Disable), Password::Given(Some("pw".into())), true, 3, tx);
    assert!(matches!(next(&trx), Event::Tested { test: 3, outcome: Ok(t), .. } if t.starts_with("Connected: Redshift PostgreSQL 18")), "version() without Redshift's");
}

#[test]
fn closing_the_connection_cancels_a_running_page() {
    let Some(db) = Container::start() else { return };
    let (pg, rx, _) = open(db.server(Tls::Disable));
    // 500 rows at once, then a page that sleeps.
    let (_, more, _) = ran(&pg, &rx, 1, "select x, case when x > 500 then pg_sleep(100) end from generate_series(1, 600) x").unwrap();
    assert!(more);
    pg.fetch(1, 2);
    let sleeping = || db.sql("select count(*) from pg_stat_activity where wait_event = 'PgSleep'").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while sleeping() != "1" { assert!(Instant::now() < deadline, "the page never ran"); }
    drop(pg);
    let deadline = Instant::now() + Duration::from_secs(10);
    while sleeping() != "0" { assert!(Instant::now() < deadline, "the page still runs after its connection closed"); }
    assert!(matches!(next(&rx), Event::Failed { statement: 1, .. }));
}
