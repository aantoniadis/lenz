//! SQLite through `rusqlite`: one read-only connection per Lenz SQL connection, on its own thread, so settings,
//! `ATTACH` and temporary tables carry from one statement to the next. Each statement runs on its own (autocommit
//! read transaction). A result with rows left keeps its cursor open for Fetch More: an open cursor borrows the
//! connection, so each one lives in a stack frame of the thread ([`serve`] recursing), and closing the newest frame
//! returns to the one before. Nothing here uses `unsafe`.
//!
//! An open cursor keeps its read transaction until its result is fetched to the end or closed (rerunning its cell,
//! another connection, quitting): meanwhile later statements on the connection read the same snapshot, and in
//! rollback-journal mode (not WAL) writers in other programs wait for SQLite's shared lock.
//!
//! Stop names the statements to stop, and a progress handler ends whichever of them runs, also one that has not
//! started yet; a fetch is stopped by its own number, so a late Stop never ends a later fetch. `sqlite3_interrupt`
//! would not do: it is lost when no statement has started, and it stays pending,
//! failing every other cursor, while any is open.
use std::{
    path::Path,
    ops::RangeInclusive,
    sync::{Arc, Mutex, atomic::{AtomicU64, Ordering}, mpsc},
    time::{Duration, Instant},
};

use rusqlite::{Connection, OpenFlags, Rows};

use crate::{db::{Event, READ_ROWS, Table}, export, result::{Column, PAGE, Value}};

/// Why `VACUUM INTO` is refused: a read-only connection still writes its new file.
pub const WRITES_FILE: &str = "VACUUM INTO writes a new file, which read-only mode does not allow";

/// Whether `sql` is `VACUUM … INTO`, by its words outside quotes and comments (lexically when the tokenizer refuses).
fn writes_file(sql: &str) -> bool {
    use sqlparser::tokenizer::{Token, Tokenizer};
    match Tokenizer::new(&sqlparser::dialect::SQLiteDialect {}, sql).tokenize() {
        Ok(tokens) => {
            let mut words = tokens.iter().filter_map(|t| match t { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None });
            words.next().as_deref() == Some("VACUUM") && words.any(|w| w == "INTO")
        }
        Err(_) => { let lower = sql.to_ascii_lowercase(); lower.contains("vacuum") && lower.contains("into") }
    }
}

/// Open cursors one connection keeps at most; a result past this many shows its first page only.
pub const MAX_OPEN: usize = 64;

/// Opens `path` read-only on a thread of its own and reads its schema once, as a connection would; the outcome
/// arrives as [`Event::Tested`]. Opening alone succeeds for any file: the read finds one that is not a database.
pub fn test(path: &Path, test: u64, events: async_channel::Sender<Event>) {
    let path = path.to_owned();
    let spawned = std::thread::Builder::new().name("lenz-sql-test".into()).spawn({
        let events = events.clone();
        move || {
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let outcome = Connection::open_with_flags(&path, flags)
                .and_then(|conn| conn.query_row("SELECT count(*) FROM sqlite_master WHERE type IN ('table', 'view')", [], |r| r.get::<_, i64>(0)))
                .map(|n| format!("Opened read-only: {n} {}", if n == 1 { "table or view" } else { "tables and views" }))
                .map_err(|e| e.to_string());
            let _ = events.send_blocking(Event::Tested { test, outcome });
        }
    });
    if let Err(e) = spawned { let _ = events.send_blocking(Event::Tested { test, outcome: Err(e.to_string()) }); }
}

enum Request {
    Run { statement: u64, sql: String },
    Fetch { statement: u64, fetch: u64 },
    Close { statement: u64 },
    CloseAll,
    Catalog { request: u64 },
    Export { export: u64, sql: String, format: export::Format, target: std::path::PathBuf },
    Read { request: u64, queries: Vec<String> },
}

/// A connection's thread and how to reach it. Dropping it stops any query and ends the thread.
pub struct Sqlite {
    requests: mpsc::Sender<Request>,
    /// Statements to stop when they run.
    stop: Arc<Mutex<RangeInclusive<u64>>>,
    /// The fetch to stop, by the number the core gave it.
    halt: Arc<AtomicU64>,
}

/// Marks a fetch's number in the running value, apart from statement ids.
const FETCH: u64 = 1 << 63;

/// Virtual machine steps between checks for Stop: a few microseconds.
const CHECK_EVERY: std::ffi::c_int = 1000;

impl Sqlite {
    /// Opens `path` read-only on a new thread; [`Event::Opened`] says how that went.
    pub fn open(path: &Path, connection: u64, events: async_channel::Sender<Event>) -> Result<Self, String> {
        let (requests, rx) = mpsc::channel();
        #[expect(clippy::reversed_empty_ranges, reason = "no statement is to stop yet")]
        let stop = Arc::new(Mutex::new(1..=0));
        let halt = Arc::new(AtomicU64::new(0));
        let (path, window, halted) = (path.to_owned(), stop.clone(), halt.clone());
        std::thread::Builder::new().name("lenz-sql-sqlite".into()).spawn(move || {
            // Read-only: SQLite refuses every write, and the file's bytes stay as they are.
            let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_EXRESCODE;
            let conn = match Connection::open_with_flags(&path, flags) {
                Ok(conn) => conn,
                Err(e) => { let _ = events.send_blocking(Event::Opened { connection, catalog: Err(e.to_string()) }); return; }
            };
            // The statement running, or the fetch with FETCH set; 0 between them.
            let current = Arc::new(AtomicU64::new(0));
            let running = current.clone();
            conn.progress_handler(CHECK_EVERY, Some(move || match running.load(Ordering::Relaxed) {
                0 => false,
                fetch if fetch & FETCH != 0 => halted.load(Ordering::Relaxed) == fetch & !FETCH,
                id => window.lock().is_ok_and(|w| w.contains(&id)),
            }));
            let _ = events.send_blocking(Event::Opened { connection, catalog: catalog(&conn).map(Arc::new).map_err(|e| e.to_string()) });
            let link = Link { conn: &conn, rx: &rx, events: &events, connection, current: &current };
            serve(&link, &mut Root, 0);
        }).map_err(|e| e.to_string())?;
        Ok(Self { requests, stop, halt })
    }

    /// Runs `sql`, one statement; its first page or failure arrives as an event tagged `statement`.
    pub fn run(&self, statement: u64, sql: String) { let _ = self.requests.send(Request::Run { statement, sql }); }
    /// The next page of `statement`'s result; `fetch` numbers this request for [`Sqlite::stop_fetch`] (never 0).
    pub fn fetch(&self, statement: u64, fetch: u64) { let _ = self.requests.send(Request::Fetch { statement, fetch }); }

    /// Stops fetch `fetch` (sent or running); it fails as interrupted and its cursor ends. Another fetch, even of the
    /// same result, is not stopped.
    pub fn stop_fetch(&self, fetch: u64) { self.halt.store(fetch, Ordering::Relaxed); }
    /// Ends `statement`'s cursor; its fetched rows stay with the core.
    pub fn close(&self, statement: u64) { let _ = self.requests.send(Request::Close { statement }); }
    /// Ends every open cursor.
    pub fn close_all(&self) { let _ = self.requests.send(Request::CloseAll); }
    /// Reads the schema again; it arrives as [`Event::Catalog`] numbered `request`, after the requests sent before it.
    /// An open cursor's read transaction still shows its snapshot.
    pub fn catalog(&self, request: u64) { let _ = self.requests.send(Request::Catalog { request }); }
    /// Runs the catalog `queries`; their rows arrive as [`Event::Read`] numbered `request`.
    pub fn read(&self, request: u64, queries: Vec<String>) { let _ = self.requests.send(Request::Read { request, queries }); }
    /// Runs `sql` again and writes every row to `target` in `format`, through a temporary file; the outcome arrives as
    /// [`Event::Exported`]. [`Sqlite::stop`] with `export` ends it, leaving no file. The connection is read-only, so
    /// the statement reads only.
    pub fn export(&self, export: u64, sql: String, format: export::Format, target: std::path::PathBuf) {
        let _ = self.requests.send(Request::Export { export, sql, format, target });
    }

    /// Stops statements `ids` when they run, the running one and any sent but not started; each fails as
    /// interrupted. Other results' cursors stay open.
    pub fn stop(&self, ids: RangeInclusive<u64>) {
        if let Ok(mut window) = self.stop.lock() { *window = ids; }
    }
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        // The running statement ends; the thread ends when its request channel closes.
        self.stop(0..=u64::MAX);
    }
}

/// Each query's rows as text, a blob as hexadecimal; at most [`READ_ROWS`] rows a query.
fn read(conn: &Connection, queries: &[String]) -> Result<Vec<Table>, String> {
    use rusqlite::types::ValueRef;
    let text = |v: ValueRef<'_>| match v {
        ValueRef::Null => None,
        ValueRef::Integer(n) => Some(n.to_string()),
        ValueRef::Real(r) => Some(r.to_string()),
        ValueRef::Text(t) => Some(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Some(b.iter().map(|b| format!("{b:02x}")).collect()),
    };
    queries.iter().map(|sql| {
        let mut statement = conn.prepare(sql).map_err(|e| e.to_string())?;
        let width = statement.column_count();
        let mut rows = statement.query([]).map_err(|e| e.to_string())?;
        let mut table = Table::new();
        while let Some(row) = rows.next().map_err(|e| e.to_string())? {
            if table.len() == READ_ROWS { return Err(format!("The schema has more than {READ_ROWS} rows to compare")); }
            table.push((0..width).map(|i| row.get_ref(i).ok().and_then(text)).collect());
        }
        Ok(table)
    }).collect()
}

/// The schema's tables and views with their columns, for completion. Bounded: a huge schema completes partly.
fn catalog(conn: &Connection) -> rusqlite::Result<code_core::sql_metadata::Catalog> {
    use code_core::sql_metadata::{Catalog, Column as Named, Relation};
    let mut names = conn.prepare("SELECT name FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name LIMIT 2000")?;
    let names: Vec<String> = names.query_map([], |row| row.get(0))?.collect::<Result<_, _>>()?;
    let mut columns = conn.prepare("SELECT name, type FROM pragma_table_info(?1)")?;
    let mut relations = Vec::with_capacity(names.len());
    for name in names {
        let found = columns.query_map([&name], |row| Ok(Named { name: row.get(0)?, data_type: row.get(1)? }))?.collect::<Result<_, _>>()?;
        relations.push(Relation { name, columns: found });
    }
    Ok(Catalog { relations, functions: Vec::new(), file: None })
}

struct Link<'a> {
    conn: &'a Connection,
    rx: &'a mpsc::Receiver<Request>,
    events: &'a async_channel::Sender<Event>,
    connection: u64,
    current: &'a AtomicU64,
}

/// The open cursors, newest first along the chain of frames.
trait Open {
    /// Fetches a page of `statement` if one of these frames holds it.
    fn fetch(&mut self, statement: u64, fetch: u64, link: &Link<'_>) -> bool;
    fn close(&mut self, statement: u64);
    fn close_all(&mut self);
    /// This frame's own cursor is closed: its `serve` returns.
    fn ended(&self) -> bool;
}

struct Root;
impl Open for Root {
    fn fetch(&mut self, _: u64, _: u64, _: &Link<'_>) -> bool { false }
    fn close(&mut self, _: u64) {}
    fn close_all(&mut self) {}
    fn ended(&self) -> bool { false }
}

struct Frame<'r, 'p> {
    statement: u64,
    rows: Option<Rows<'r>>,
    width: usize,
    parent: &'p mut dyn Open,
}

impl Open for Frame<'_, '_> {
    fn fetch(&mut self, statement: u64, fetch: u64, link: &Link<'_>) -> bool {
        if statement != self.statement { return self.parent.fetch(statement, fetch, link); }
        let Some(rows) = self.rows.as_mut() else { return false };
        let started = Instant::now();
        link.current.store(fetch | FETCH, Ordering::Relaxed);
        let page = page(rows, self.width);
        link.current.store(0, Ordering::Relaxed);
        match page {
            Ok((rows, more)) => {
                if !more { self.rows = None; }
                let _ = link.events.send_blocking(Event::Page { connection: link.connection, statement, columns: None, rows, more, changes: None, elapsed: started.elapsed() });
            }
            Err(e) => {
                self.rows = None;
                let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: e.to_string(), elapsed: started.elapsed() });
            }
        }
        true
    }
    fn close(&mut self, statement: u64) {
        if statement == self.statement { self.rows = None; } else { self.parent.close(statement); }
    }
    fn close_all(&mut self) {
        self.rows = None;
        self.parent.close_all();
    }
    fn ended(&self) -> bool { self.rows.is_none() }
}

/// Up to a page of rows, and whether more remain.
fn page(rows: &mut Rows<'_>, width: usize) -> rusqlite::Result<(Vec<Vec<Value>>, bool)> {
    let mut out = Vec::with_capacity(PAGE.min(64));
    while out.len() < PAGE {
        let Some(row) = rows.next()? else { return Ok((out, false)) };
        out.push(values(row, width)?);
    }
    Ok((out, true))
}

fn values(row: &rusqlite::Row<'_>, width: usize) -> rusqlite::Result<Vec<Value>> {
    use rusqlite::types::ValueRef;
    (0..width).map(|i| Ok(match row.get_ref(i)? {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::Integer(n),
        ValueRef::Real(r) => Value::Real(r),
        ValueRef::Text(t) => Value::Text(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::Blob(b.to_vec()),
    })).collect()
}

/// Every row of `sql` to `target`; the temporary file goes on any error, a stop included.
fn export_all(conn: &Connection, sql: &str, format: export::Format, target: &Path) -> Result<usize, String> {
    let mut prepared = conn.prepare(sql).map_err(|e| e.to_string())?;
    let names: Vec<String> = prepared.column_names().into_iter().map(str::to_owned).collect();
    let (pending, file) = export::Pending::create(target).map_err(|e| e.to_string())?;
    let mut writer = export::Writer::new(file, format, &names).map_err(|e| e.to_string())?;
    let mut rows = prepared.query([]).map_err(|e| e.to_string())?;
    while let Some(row) = rows.next().map_err(|e| e.to_string())? {
        writer.row(&values(row, names.len()).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    let (n, file) = writer.finish().map_err(|e| e.to_string())?;
    pending.keep(file).map_err(|e| e.to_string())?;
    Ok(n)
}

/// Serves requests until the channel closes or this frame's cursor ends; `depth`: cursors open below.
fn serve(link: &Link<'_>, open: &mut dyn Open, depth: usize) {
    while !open.ended() {
        let Ok(request) = link.rx.recv() else { return };
        match request {
            Request::Fetch { statement, fetch } => {
                if !open.fetch(statement, fetch, link) {
                    let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: "This result fetches no more rows".into(), elapsed: Duration::ZERO });
                }
            }
            Request::Close { statement } => open.close(statement),
            Request::CloseAll => open.close_all(),
            Request::Catalog { request } => {
                let catalog = catalog(link.conn).map(Arc::new).map_err(|e| e.to_string());
                let _ = link.events.send_blocking(Event::Catalog { connection: link.connection, request, catalog });
            }
            Request::Read { request, queries } => {
                let tables = read(link.conn, &queries);
                let _ = link.events.send_blocking(Event::Read { connection: link.connection, request, tables });
            }
            Request::Export { export, sql, format, target } => {
                link.current.store(export, Ordering::Relaxed);
                let outcome = export_all(link.conn, &sql, format, &target);
                link.current.store(0, Ordering::Relaxed);
                let _ = link.events.send_blocking(Event::Exported { connection: link.connection, export, outcome });
            }
            Request::Run { statement, sql } => {
                let started = Instant::now();
                if writes_file(&sql) {
                    let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: WRITES_FILE.into(), elapsed: Duration::ZERO });
                    continue;
                }
                link.current.store(statement, Ordering::Relaxed);
                let fail = |e: rusqlite::Error| {
                    link.current.store(0, Ordering::Relaxed);
                    let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: e.to_string(), elapsed: started.elapsed() });
                };
                let mut prepared = match link.conn.prepare(&sql) { Ok(p) => p, Err(e) => { fail(e); continue } };
                let columns: Vec<Column> = prepared.columns().iter().map(|c| Column { name: c.name().to_owned(), declared: c.decl_type().map(str::to_owned) }).collect();
                let width = columns.len();
                let mut rows = match prepared.query([]) { Ok(rows) => rows, Err(e) => { fail(e); continue } };
                let (first, more) = match page(&mut rows, width) { Ok(page) => page, Err(e) => { fail(e); continue } };
                link.current.store(0, Ordering::Relaxed);
                let changes = (width == 0).then(|| link.conn.changes());
                let keep = more && depth < MAX_OPEN;
                let _ = link.events.send_blocking(Event::Page { connection: link.connection, statement, columns: Some(columns), rows: first, more: keep, changes, elapsed: started.elapsed() });
                if keep {
                    let mut frame = Frame { statement, rows: Some(rows), width, parent: &mut *open };
                    serve(link, &mut frame, depth + 1);
                    // The channel closed or the frame's cursor ended: either way the frame is done.
                    if frame.rows.is_some() { return; }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(dir: &Path, name: &str, sql: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        Connection::open(&path).unwrap().execute_batch(sql).unwrap();
        path
    }

    fn next(events: &async_channel::Receiver<Event>) -> Event {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Ok(event) = events.try_recv() { return event; }
            assert!(Instant::now() < deadline, "no event");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn opened(path: &Path) -> (Sqlite, async_channel::Receiver<Event>) {
        let (tx, rx) = async_channel::unbounded();
        let sqlite = Sqlite::open(path, 7, tx).unwrap();
        match next(&rx) {
            Event::Opened { connection: 7, catalog: Ok(_) } => {}
            other => panic!("{other:?}"),
        }
        (sqlite, rx)
    }

    fn page(event: Event) -> (u64, usize, bool) {
        match event {
            Event::Page { statement, rows, more, .. } => (statement, rows.len(), more),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn open_cursors_page_while_later_statements_share_the_connection() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), "a.db", "create table t(x integer); with recursive n(i) as (select 1 union all select i + 1 from n where i < 1200) insert into t select i from n;");
        database(dir.path(), "b.db", "create table u(y text); insert into u values ('other');");
        let (sqlite, rx) = opened(&path);
        sqlite.run(1, "select x from t".into());
        assert_eq!(page(next(&rx)), (1, PAGE, true));
        sqlite.run(2, format!("attach '{}' as b", dir.path().join("b.db").display()));
        assert_eq!(page(next(&rx)), (2, 0, false));
        sqlite.run(3, "select y from b.u".into());
        assert_eq!(page(next(&rx)), (3, 1, false), "an attachment carries to the next statement");
        sqlite.fetch(1, 10);
        assert_eq!(page(next(&rx)), (1, PAGE, true));
        sqlite.fetch(1, 11);
        assert_eq!(page(next(&rx)), (1, 200, false));
        sqlite.fetch(1, 12);
        assert!(matches!(next(&rx), Event::Failed { statement: 1, .. }), "an ended cursor fetches no more");
    }

    #[test]
    fn writes_are_refused_and_the_files_bytes_stay() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), "a.db", "pragma journal_mode = wal; create table t(x); insert into t values (1);");
        let before = std::fs::read(&path).unwrap();
        let (sqlite, rx) = opened(&path);
        sqlite.run(1, "insert into t values (2)".into());
        match next(&rx) {
            Event::Failed { error, .. } => assert!(error.contains("readonly"), "{error}"),
            other => panic!("{other:?}"),
        }
        sqlite.run(2, format!("attach '{}' as fresh", dir.path().join("fresh.db").display()));
        assert!(matches!(next(&rx), Event::Failed { statement: 2, .. }), "no new database file");
        assert!(!dir.path().join("fresh.db").exists());
        sqlite.run(3, "select count(*) from t".into());
        assert_eq!(page(next(&rx)), (3, 1, false));
        sqlite.run(4, format!("vacuum into '{}'", dir.path().join("copy.db").display()));
        match next(&rx) {
            Event::Failed { statement: 4, error, .. } => assert_eq!(error, WRITES_FILE),
            other => panic!("{other:?}"),
        }
        assert!(!dir.path().join("copy.db").exists(), "read-only SQLite would still write VACUUM INTO's file");
        drop(sqlite);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn stop_interrupts_a_long_query_and_the_connection_runs_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), "a.db", "create table t(x);");
        let (sqlite, rx) = opened(&path);
        let long = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";
        sqlite.run(1, "with recursive n(i) as (select 1 union all select i + 1 from n where i < 2000) select i from n".into());
        assert_eq!(page(next(&rx)), (1, PAGE, true));
        sqlite.run(2, long.into());
        std::thread::sleep(Duration::from_millis(200));
        let stopped = Instant::now();
        sqlite.stop(2..=2);
        match next(&rx) {
            Event::Failed { statement: 2, error, .. } => assert!(error.contains("interrupt"), "{error}"),
            other => panic!("{other:?}"),
        }
        assert!(stopped.elapsed() < Duration::from_secs(1), "{:?}", stopped.elapsed());
        // Stopped before it started: the statement still ends.
        sqlite.run(3, long.into());
        sqlite.stop(3..=3);
        assert!(matches!(next(&rx), Event::Failed { statement: 3, .. }));
        sqlite.fetch(1, 13);
        assert_eq!(page(next(&rx)), (1, PAGE, true), "another result's cursor still fetches");
        sqlite.run(4, "select 1".into());
        assert_eq!(page(next(&rx)), (4, 1, false));
    }
}
