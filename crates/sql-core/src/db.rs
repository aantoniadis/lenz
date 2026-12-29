//! The drivers behind one connection handle. Each runs a connection on a thread of its own and reports through the
//! same [`Event`]s, tagged with the core's numbers; the core never waits on a database.
use std::{ops::RangeInclusive, path::{Path, PathBuf}, sync::Arc, time::Duration};

use code_core::sql_metadata::Catalog;

use crate::{
    connections::{Connection, Kind},
    duckdb::Duckdb,
    export::Format,
    postgres::Postgres,
    result::{Column, Value},
    sqlite::Sqlite,
};

/// A writable connection's transaction. Statements in write mode run in one explicit transaction, begun by the first
/// statement after the last Commit or Rollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tx {
    /// None open: the next statement begins one.
    None,
    Open,
    /// The database ended or aborted it (an error on PostgreSQL or DuckDB, a Stop): only Rollback goes on.
    Aborted,
}

/// How a Commit or Rollback ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    Committed,
    RolledBack,
    /// The database's message; the transaction is as [`Event::Transaction`]'s `tx` says.
    Failed(String),
}

/// What a connection thread reports to the core, each tagged with the core's connection number.
#[derive(Debug)]
pub enum Event {
    /// Opened (read-only unless writes were asked for), with the schema for completion; or why not.
    Opened { connection: u64, catalog: Result<Arc<Catalog>, String> },
    /// A statement's first page (`columns` set) or a later one; `more`: rows remain and the cursor stays open.
    Page { connection: u64, statement: u64, columns: Option<Vec<Column>>, rows: Vec<Vec<Value>>, more: bool, changes: Option<u64>, elapsed: Duration },
    /// A statement or fetch failed with the database's message.
    Failed { connection: u64, statement: u64, error: String, elapsed: Duration },
    /// A connection form's Test, numbered `test`: what it reached, or why it did not open; and a server's databases
    /// (none from a file, or when they could not be listed).
    Tested { test: u64, outcome: Result<String, String>, databases: Vec<String> },
    /// The schema read again for Refresh, numbered `request`.
    Catalog { connection: u64, request: u64, catalog: Result<Arc<Catalog>, String> },
    /// A whole-result export, numbered `export`: the rows written, or why none were (the target unchanged).
    Exported { connection: u64, export: u64, outcome: Result<usize, String> },
    /// The rows of [`Db::read`]'s queries, numbered `request`, each value as text; or the first failure.
    Read { connection: u64, request: u64, tables: Result<Vec<Table>, String> },
    /// Time passed that nobody waits on: the core looks for sessions to close.
    Woke,
    /// The comparison in result `statement`, numbered `request`, is made.
    Compared { statement: u64, request: u64, made: Box<crate::diff::Made>, elapsed: Duration },
    /// The plan in result tab `statement`, numbered `request`, is read and its steps have their places.
    Planned { statement: u64, request: u64, made: Box<crate::plan::tab::Made>, elapsed: Duration },
    /// A dashboard may be due to be read again.
    Due,
    /// A writable connection's transaction is now `tx`: sent before the Page or Failed of the statement that changed
    /// it, and with `done` set after a Commit or Rollback.
    Transaction { connection: u64, tx: Tx, done: Option<Done> },
}

/// Why a writable connection does not send `sql`: it would end Lenz SQL's transaction (`BEGIN`, `COMMIT`, `END`,
/// `ABORT`, `START TRANSACTION`, `PREPARE TRANSACTION`, `ROLLBACK` but not `ROLLBACK TO`), or attach another database
/// to write. Read by its words outside quotes and comments; lexically when the tokenizer refuses.
pub fn refused_in_writes(sql: &str) -> Option<&'static str> {
    use sqlparser::tokenizer::{Token, Tokenizer};
    let words: Vec<String> = match Tokenizer::new(&sqlparser::dialect::GenericDialect {}, sql).tokenize() {
        Ok(tokens) => tokens.iter().filter_map(|t| match t { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None }).collect(),
        Err(_) => sql.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect(),
    };
    let mut words = words.into_iter();
    match words.next()?.as_str() {
        "BEGIN" | "COMMIT" | "END" | "ABORT" | "START" => Some(crate::TX_CONTROL),
        "ROLLBACK" if !words.any(|w| w == "TO") => Some(crate::TX_CONTROL),
        "PREPARE" if words.next().as_deref() == Some("TRANSACTION") => Some(crate::TX_CONTROL),
        "ATTACH" => Some(crate::ATTACH),
        _ => None,
    }
}

/// A query's rows, each value as its text (`None`: NULL).
pub type Table = Vec<Vec<Option<String>>>;
/// The rows one [`Db::read`] query may return: a schema past it is refused rather than read in part.
pub const READ_ROWS: usize = 100_000;

/// An open connection of any kind. Dropping it stops its query and ends its thread.
pub enum Db {
    Sqlite(Sqlite),
    Postgres(Postgres),
    Duckdb(Duckdb),
}

impl Db {
    /// Opens `connection` on a new thread, read-only unless `writes`; [`Event::Opened`] says how that went. A
    /// server's password is read on that thread from its source, `secrets` being `secrets.toml`; DuckDB runs the CLI
    /// `duckdb`. A writable connection runs its statements in a transaction ([`Event::Transaction`]) and never makes a
    /// database file that is not there.
    pub fn open(connection: &Connection, serial: u64, secrets: &Path, duckdb: Result<PathBuf, String>, writes: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        match &connection.server {
            None if connection.kind == Kind::Duckdb => Duckdb::open(duckdb?, &connection.path, serial, writes, events).map(Db::Duckdb),
            None => Sqlite::open(&connection.path, serial, writes, events).map(Db::Sqlite),
            Some(server) => {
                let password = crate::postgres::Password::Stored(connection.id.clone(), secrets.to_owned());
                Postgres::open(server.clone(), password, serial, writes, connection.kind == Kind::Redshift, events).map(Db::Postgres)
            }
        }
    }

    /// Opens a second, read-only session on `connection` for SQL an agent wrote, apart from the user's: DuckDB reads
    /// only the files in the folders the user allowed, and a server's session keeps nothing from one statement to the
    /// next.
    #[cfg(all(feature = "ai", unix))]
    pub fn open_for_agent(connection: &Connection, serial: u64, secrets: &Path, duckdb: Result<PathBuf, String>, events: async_channel::Sender<Event>) -> Result<Self, String> {
        match &connection.server {
            None if connection.kind == Kind::Duckdb => Duckdb::open_only(duckdb?, &connection.path, serial, connection.agents.folders.clone(), events).map(Db::Duckdb),
            None => Self::open(connection, serial, secrets, duckdb, false, events),
            Some(server) => {
                let password = crate::postgres::Password::Stored(connection.id.clone(), secrets.to_owned());
                Postgres::open_clean(server.clone(), password, serial, connection.kind == Kind::Redshift, events).map(Db::Postgres)
            }
        }
    }

    /// Commits (`commit`) or rolls back the open transaction, ending the open cursors first; [`Event::Transaction`]
    /// with `done` says how it went.
    pub fn end(&self, commit: bool) {
        match self { Db::Sqlite(db) => db.end(commit), Db::Postgres(db) => db.end(commit), Db::Duckdb(db) => db.end(commit) }
    }

    /// Runs `sql`, one statement; its first page or failure arrives as an event tagged `statement`.
    pub fn run(&self, statement: u64, sql: String) {
        match self { Db::Sqlite(db) => db.run(statement, sql), Db::Postgres(db) => db.run(statement, sql), Db::Duckdb(db) => db.run(statement, sql) }
    }
    /// The next page of `statement`'s result; `fetch` numbers this request for [`Db::stop_fetch`] (never 0).
    pub fn fetch(&self, statement: u64, fetch: u64) {
        match self { Db::Sqlite(db) => db.fetch(statement, fetch), Db::Postgres(db) => db.fetch(statement, fetch), Db::Duckdb(db) => db.fetch(statement, fetch) }
    }
    /// Stops fetch `fetch`, sent or running; it fails and its cursor ends.
    pub fn stop_fetch(&self, fetch: u64) {
        match self { Db::Sqlite(db) => db.stop_fetch(fetch), Db::Postgres(db) => db.stop_fetch(fetch), Db::Duckdb(db) => db.stop_fetch(fetch) }
    }
    /// Ends `statement`'s cursor; its fetched rows stay with the core.
    pub fn close(&self, statement: u64) {
        match self { Db::Sqlite(db) => db.close(statement), Db::Postgres(db) => db.close(statement), Db::Duckdb(db) => db.close(statement) }
    }
    /// Reads the schema again; it arrives as [`Event::Catalog`] numbered `request`.
    pub fn catalog(&self, request: u64) {
        match self { Db::Sqlite(db) => db.catalog(request), Db::Postgres(db) => db.catalog(request), Db::Duckdb(db) => db.catalog(request) }
    }
    /// Runs `sql` again and writes all its rows to `target` in `format`, through a temporary file renamed over it at
    /// the end; [`Event::Exported`] numbered `export` says how many. [`Db::stop`] with `export` ends it, no file written.
    pub fn export(&self, export: u64, sql: String, format: Format, target: PathBuf) {
        match self { Db::Sqlite(db) => db.export(export, sql, format, target), Db::Postgres(db) => db.export(export, sql, format, target), Db::Duckdb(db) => db.export(export, sql, format, target) }
    }
    /// Runs the catalog `queries` read-only, in order; their rows arrive as [`Event::Read`] numbered `request`. A query
    /// past [`READ_ROWS`] rows fails the read.
    pub fn read(&self, request: u64, queries: Vec<String>) {
        match self { Db::Sqlite(db) => db.read(request, queries), Db::Postgres(db) => db.read(request, queries), Db::Duckdb(db) => db.read(request, queries) }
    }
    /// Stops statements `ids` when they run, the running one and any sent but not started.
    pub fn stop(&self, ids: RangeInclusive<u64>) {
        match self { Db::Sqlite(db) => db.stop(ids), Db::Postgres(db) => db.stop(ids), Db::Duckdb(db) => db.stop(ids) }
    }
}
