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

/// What a connection thread reports to the core, each tagged with the core's connection number.
#[derive(Debug)]
pub enum Event {
    /// Opened read-only, with the schema for completion; or why not.
    Opened { connection: u64, catalog: Result<Arc<Catalog>, String> },
    /// A statement's first page (`columns` set) or a later one; `more`: rows remain and the cursor stays open.
    Page { connection: u64, statement: u64, columns: Option<Vec<Column>>, rows: Vec<Vec<Value>>, more: bool, changes: Option<u64>, elapsed: Duration },
    /// A statement or fetch failed with the database's message.
    Failed { connection: u64, statement: u64, error: String, elapsed: Duration },
    /// A connection form's Test, numbered `test`: what it reached, or why it did not open.
    Tested { test: u64, outcome: Result<String, String> },
    /// The schema read again for Refresh, numbered `request`.
    Catalog { connection: u64, request: u64, catalog: Result<Arc<Catalog>, String> },
    /// A whole-result export, numbered `export`: the rows written, or why none were (the target unchanged).
    Exported { connection: u64, export: u64, outcome: Result<usize, String> },
    /// The rows of [`Db::read`]'s queries, numbered `request`, each value as text; or the first failure.
    Read { connection: u64, request: u64, tables: Result<Vec<Table>, String> },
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
    /// Opens `connection` read-only on a new thread; [`Event::Opened`] says how that went. A server's password is
    /// read on that thread from its source, `secrets` being `secrets.toml`; DuckDB runs the CLI `duckdb`.
    pub fn open(connection: &Connection, serial: u64, secrets: &Path, duckdb: Result<PathBuf, String>, events: async_channel::Sender<Event>) -> Result<Self, String> {
        match &connection.server {
            None if connection.kind == Kind::Duckdb => Duckdb::open(duckdb?, &connection.path, serial, events).map(Db::Duckdb),
            None => Sqlite::open(&connection.path, serial, events).map(Db::Sqlite),
            Some(server) => Postgres::open(server.clone(), crate::postgres::Password::Stored(connection.id.clone(), secrets.to_owned()), serial, events).map(Db::Postgres),
        }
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
