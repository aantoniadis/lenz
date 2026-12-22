//! SQLite through `rusqlite`: one connection per Lenz SQL connection, on its own thread, so settings, `ATTACH` and
//! temporary tables carry from one statement to the next. Read-only, each statement runs on its own (autocommit read
//! transaction); with writes allowed, the file is opened for writing (never created) and statements run in one
//! explicit transaction until Commit or Rollback. A Stop inside it rolls it back, so the core shows it aborted. A result with rows left keeps its cursor open for Fetch More: an open cursor borrows the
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

use crate::{db::{Done, Event, READ_ROWS, Table, Tx}, export, result::{Column, PAGE, Value}};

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
            let _ = events.send_blocking(Event::Tested { test, outcome, databases: Vec::new() });
        }
    });
    if let Err(e) = spawned { let _ = events.send_blocking(Event::Tested { test, outcome: Err(e.to_string()), databases: Vec::new() }); }
}

enum Request {
    Run { statement: u64, sql: String },
    Fetch { statement: u64, fetch: u64 },
    Close { statement: u64 },
    CloseAll,
    Catalog { request: u64 },
    Export { export: u64, sql: String, format: export::Format, target: std::path::PathBuf },
    Read { request: u64, queries: Vec<String> },
    End { commit: bool },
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
/// The fetch to stop when the connection closes: any.
const EVERY_FETCH: u64 = u64::MAX;

/// Virtual machine steps between checks for Stop: a few microseconds.
const CHECK_EVERY: std::ffi::c_int = 1000;

impl Sqlite {
    /// Opens `path` on a new thread, read-only unless `writes` (an existing file only); [`Event::Opened`] says how
    /// that went.
    pub fn open(path: &Path, connection: u64, writes: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        let (requests, rx) = mpsc::channel();
        #[expect(clippy::reversed_empty_ranges, reason = "no statement is to stop yet")]
        let stop = Arc::new(Mutex::new(1..=0));
        let halt = Arc::new(AtomicU64::new(0));
        let (path, window, halted) = (path.to_owned(), stop.clone(), halt.clone());
        std::thread::Builder::new().name("lenz-sql-sqlite".into()).spawn(move || {
            // Read-only: SQLite refuses every write, and the file's bytes stay as they are. Without CREATE, a missing
            // file is never made, nor one ATTACH names.
            let mode = if writes { OpenFlags::SQLITE_OPEN_READ_WRITE } else { OpenFlags::SQLITE_OPEN_READ_ONLY };
            let flags = mode | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_EXRESCODE;
            let failed = |e: rusqlite::Error| { let _ = events.send_blocking(Event::Opened { connection, catalog: Err(e.to_string()) }); };
            let mut conn = match Connection::open_with_flags(&path, flags) { Ok(conn) => conn, Err(e) => return failed(e) };
            // The statement running, or the fetch with FETCH set; 0 between them.
            let current = Arc::new(AtomicU64::new(0));
            let running = current.clone();
            // Without it Stop would do nothing, so such a connection is not offered.
            let stops = conn.progress_handler(CHECK_EVERY, Some(move || match running.load(Ordering::Relaxed) {
                0 => false,
                fetch if fetch & FETCH != 0 => [EVERY_FETCH, fetch & !FETCH].contains(&halted.load(Ordering::Relaxed)),
                id => window.lock().is_ok_and(|w| w.contains(&id)),
            }));
            if let Err(e) = stops { return failed(e) }
            let _ = events.send_blocking(Event::Opened { connection, catalog: catalog(&conn).map(Arc::new).map_err(|e| e.to_string()) });
            let link = Link { conn: &conn, rx: &rx, events: &events, connection, current: &current, writes, tx: std::cell::Cell::new(Tx::None) };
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

    /// Commits (`commit`) or rolls back the open transaction after ending every open cursor.
    pub fn end(&self, commit: bool) { let _ = self.requests.send(Request::End { commit }); }

    /// Stops statements `ids` when they run, the running one and any sent but not started; each fails as
    /// interrupted. Other results' cursors stay open, unless a write transaction was open: it rolls back.
    pub fn stop(&self, ids: RangeInclusive<u64>) {
        if let Ok(mut window) = self.stop.lock() { *window = ids; }
    }
}

impl Drop for Sqlite {
    fn drop(&mut self) {
        // The running statement or page ends; the thread ends when its request channel closes, and a write
        // connection's lock with it.
        self.stop(0..=u64::MAX);
        self.halt.store(EVERY_FETCH, Ordering::Relaxed);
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

/// The schema's tables and views with their columns, for the panel and completion.
fn catalog(conn: &Connection) -> rusqlite::Result<code_core::sql_metadata::Catalog> {
    use code_core::sql_metadata::{Catalog, Column as Named, Relation};
    let mut names = conn.prepare("SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name")?;
    let names: Vec<(String, String)> = names.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<Result<_, _>>()?;
    let mut columns = conn.prepare("SELECT name, type FROM pragma_table_info(?1)")?;
    let mut relations = Vec::with_capacity(names.len());
    for (name, kind) in names {
        let found = columns.query_map([&name], |row| Ok(Named { name: row.get(0)?, data_type: row.get(1)? }))?.collect::<Result<_, _>>()?;
        relations.push(Relation { name, columns: found, view: kind == "view" });
    }
    Ok(Catalog { relations, functions: Vec::new(), file: None })
}

struct Link<'a> {
    conn: &'a Connection,
    rx: &'a mpsc::Receiver<Request>,
    events: &'a async_channel::Sender<Event>,
    connection: u64,
    current: &'a AtomicU64,
    writes: bool,
    /// The transaction as last told to the core.
    tx: std::cell::Cell<Tx>,
}

impl Link<'_> {
    fn tell(&self, tx: Tx, done: Option<Done>) {
        if tx == self.tx.get() && done.is_none() { return; }
        self.tx.set(tx);
        let _ = self.events.send_blocking(Event::Transaction { connection: self.connection, tx, done });
    }

    /// In write mode, a transaction for the next statement: SQLite's own `BEGIN` when none is open.
    fn begin(&self) -> rusqlite::Result<()> {
        if !self.writes || !self.conn.is_autocommit() { return Ok(()); }
        self.conn.execute_batch("BEGIN")?;
        self.tell(Tx::Open, None);
        Ok(())
    }

    /// In write mode, the transaction after a statement: a Stop (`stopped`) rolls it back, and SQLite rolls it back
    /// itself after some errors; either way it is aborted until Rollback.
    fn settle(&self, open: &mut dyn Open, stopped: bool) {
        if !self.writes || self.tx.get() != Tx::Open { return; }
        if stopped && !self.conn.is_autocommit() {
            open.close_all();
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        if self.conn.is_autocommit() { self.tell(Tx::Aborted, None); }
    }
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
                // A writing statement's cursor (`… RETURNING`) that fails or stops: SQLite rolls the transaction back.
                // A query's leaves it open.
                link.settle(self, false);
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
    let names: Vec<String> = prepared.column_names().map(str::to_owned).collect();
    let (pending, file) = export::Pending::create(target).map_err(|e| e.to_string())?;
    let mut writer = export::Writer::new(file, format, &names, &export::table_for(target)).map_err(|e| e.to_string())?;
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
            Request::End { commit } => {
                open.close_all();
                // An aborted transaction was rolled back already: nothing is committed then.
                let open_tx = !link.conn.is_autocommit();
                let outcome = if open_tx { link.conn.execute_batch(if commit { "COMMIT" } else { "ROLLBACK" }) } else { Ok(()) };
                let committed = commit && open_tx && link.tx.get() == Tx::Open;
                let tx = if link.conn.is_autocommit() { Tx::None } else { Tx::Open };
                link.tell(tx, Some(match outcome {
                    Ok(()) if committed => Done::Committed,
                    Ok(()) => Done::RolledBack,
                    Err(e) => Done::Failed(e.to_string()),
                }));
            }
            Request::Run { statement, sql } => {
                let started = Instant::now();
                if !link.writes && writes_file(&sql) {
                    let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: WRITES_FILE.into(), elapsed: Duration::ZERO });
                    continue;
                }
                link.current.store(statement, Ordering::Relaxed);
                let fail = |e: rusqlite::Error, open: &mut dyn Open| {
                    link.current.store(0, Ordering::Relaxed);
                    link.settle(open, e.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted));
                    let _ = link.events.send_blocking(Event::Failed { connection: link.connection, statement, error: e.to_string(), elapsed: started.elapsed() });
                };
                if let Err(e) = link.begin() { fail(e, open); continue }
                let mut prepared = match link.conn.prepare(&sql) { Ok(p) => p, Err(e) => { fail(e, open); continue } };
                let columns: Vec<Column> = prepared.columns().map(|c| Column { name: c.name().to_owned(), declared: c.decl_type().map(str::to_owned) }).collect();
                let width = columns.len();
                let mut rows = match prepared.query([]) { Ok(rows) => rows, Err(e) => { fail(e, open); continue } };
                let (first, more) = match page(&mut rows, width) { Ok(page) => page, Err(e) => { drop(rows); fail(e, open); continue } };
                link.current.store(0, Ordering::Relaxed);
                link.settle(open, false);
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

    #[test]
    fn the_catalog_lists_every_table() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(&(0..2500).map(|i| format!("create table t{i}(a);")).collect::<String>()).unwrap();
        assert_eq!(catalog(&conn).unwrap().relations.len(), 2500);
    }

    #[test]
    fn the_catalog_tells_views_from_tables() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("create table t(x integer, y text); create view v as select x from t;").unwrap();
        let found = catalog(&conn).unwrap();
        assert_eq!(found.relations.iter().map(|r| (r.name.as_str(), r.columns.len(), r.view)).collect::<Vec<_>>(), [("t", 2, false), ("v", 1, true)]);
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
        let sqlite = Sqlite::open(path, 7, false, tx).unwrap();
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
    fn a_stopped_fetch_of_a_writing_statement_aborts_the_transaction_and_commits_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), "a.db", "create table t(x integer); with recursive n(i) as (select 1 union all select i + 1 from n where i < 5000) insert into t select i from n;");
        let (tx, rx) = async_channel::unbounded();
        let s = Sqlite::open(&path, 7, true, tx).unwrap();
        let _ = next(&rx);
        let until = |statement: u64| loop {
            let e = next(&rx);
            if matches!(&e, Event::Page { statement: s, .. } | Event::Failed { statement: s, .. } if *s == statement) { return e; }
        };
        s.run(1, "insert into t values (-1)".into());
        until(1);
        s.run(2, "update t set x = x + 1 returning x".into());
        assert_eq!(page(until(2)), (2, PAGE, true));
        s.stop_fetch(10);
        s.fetch(2, 10);
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Aborted, done: None, .. }), "the core learns the writes are gone");
        assert!(matches!(next(&rx), Event::Failed { statement: 2, .. }));
        s.end(true);
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::None, done: Some(Done::RolledBack), .. }), "never Committed");
        // A query's page stopped leaves the writes before it to commit.
        s.run(3, "insert into t values (-2)".into());
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Open, .. }));
        until(3);
        s.run(4, "select x from t".into());
        assert_eq!(page(until(4)), (4, PAGE, true));
        s.stop_fetch(11);
        s.fetch(4, 11);
        assert!(matches!(next(&rx), Event::Failed { statement: 4, .. }));
        s.end(true);
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::None, done: Some(Done::Committed), .. }));
        drop(s);
        let count = |x: i64| -> i64 { Connection::open(&path).unwrap().query_row("select count(*) from t where x = ?1", [x], |r| r.get(0)).unwrap() };
        assert_eq!((count(-1), count(-2)), (0, 1));
    }

    #[test]
    fn closing_the_connection_stops_a_running_page_and_frees_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), "a.db", "create table t(x integer)");
        let (tx, rx) = async_channel::unbounded();
        let s = Sqlite::open(&path, 7, false, tx).unwrap();
        let _ = next(&rx);
        // 500 rows at once, then a page that would search for ever.
        s.run(1, "with recursive n(i) as (select 1 union all select i + 1 from n) select i from n where i < 600 or i % 1000000000000 = 0".into());
        assert_eq!(page(next(&rx)), (1, PAGE, true));
        s.fetch(1, 2);
        std::thread::sleep(Duration::from_millis(100));
        drop(s);
        assert!(matches!(next(&rx), Event::Failed { statement: 1, error, .. } if error.contains("interrupt")));
        let writer = Connection::open(&path).unwrap();
        writer.busy_timeout(Duration::from_secs(5)).unwrap();
        writer.execute_batch("insert into t values (1)").unwrap();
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
    fn write_mode_opens_an_existing_file_only_and_ends_its_transaction_on_commit() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.db");
        let (tx, rx) = async_channel::unbounded();
        let _sqlite = Sqlite::open(&missing, 7, true, tx).unwrap();
        assert!(matches!(next(&rx), Event::Opened { catalog: Err(_), .. }));
        assert!(!missing.exists(), "no database is made");
        let path = database(dir.path(), "a.db", "create table t(x);");
        let (tx, rx) = async_channel::unbounded();
        let sqlite = Sqlite::open(&path, 7, true, tx).unwrap();
        assert!(matches!(next(&rx), Event::Opened { catalog: Ok(_), .. }));
        sqlite.run(1, "insert into t values (1)".into());
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::Open, done: None, .. }), "told before the statement's page");
        assert_eq!(page(next(&rx)), (1, 0, false));
        sqlite.run(2, "insert into t values ('a', 'b')".into());
        assert!(matches!(next(&rx), Event::Failed { statement: 2, .. }), "an error leaves SQLite's transaction open");
        sqlite.end(true);
        assert!(matches!(next(&rx), Event::Transaction { tx: Tx::None, done: Some(Done::Committed), .. }));
        let count: i64 = Connection::open(&path).unwrap().query_row("select count(*) from t", [], |r| r.get(0)).unwrap();
        assert_eq!(count, 1);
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
