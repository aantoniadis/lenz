//! DuckDB through the user's own `duckdb` CLI: one long-lived process per connection, on a thread of its own, so
//! settings, `ATTACH` and temporary tables carry from one statement to the next. The CLI runs read-only
//! (`-readonly`, which also covers databases attached later) unless writes are allowed, and prints CSV; `DESCRIBE`
//! gives each result's column types.
//!
//! With writes allowed, the CLI opens an existing file only, and the first statement after a Commit or Rollback
//! begins a transaction the later ones run in. Errors that abort it (DuckDB's catalog and constraint errors) leave it
//! aborted until Rollback, as does a Stop, whose restart loses it. A `DESCRIBE` that fails that way stands for its
//! statement, which is not sent.
//!
//! Each statement goes down the CLI's input framed by two markers: `.print <mark>` with output sent to standard error
//! puts the mark there after any error of the statement, and `.print <mark>` on standard output after its rows. Dot
//! commands, unlike a query, leave an open transaction as it was. A result with rows
//! left waits in the pipe for Fetch More (the CLI blocks writing meanwhile); the next statement first reads the rest
//! of it and drops it.
//!
//! Stop sends `SIGINT` (ends the process on Windows). The piped CLI exits after an interrupted query, so the session
//! starts again and the stopped statement says what that discarded. A signal that lands as the query ends would end
//! the CLI at the next statement instead: the statement it was meant for fails with the restart. Stop also ends the
//! reading of an open result's rest that a Commit, Rollback or schema read waits on. A statement that would break the framing (an
//! unterminated string or comment, a dot command, a second statement) is refused before it is sent.
use std::{
    io::{BufRead, BufReader, Write},
    ops::RangeInclusive,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

use code_core::sql_metadata::{Catalog, Column as Named, Relation};

use crate::{db::{self, Done, Event, READ_ROWS, Tx}, export, result::{Column, PAGE, Value}};

/// What a stopped statement's session lost: the piped CLI exits after an interrupted query.
pub const RESTARTED: &str = "session restarted: temporary tables, settings and the open transaction were discarded";
/// Why `COPY … TO` and `EXPORT DATABASE` are refused: `-readonly` still writes their files.
pub const WRITES_FILE: &str = "COPY … TO and EXPORT DATABASE write files, which read-only mode does not allow: Allow \
     Writes first";
/// How the CLI prints NULL, apart from any text a database holds.
const NULL: &str = "\u{1}N";
/// Starts each framing mark; the statement's number follows.
const MARK: &str = "lenz-sql-sync-";
/// Marks a fetch's number in the running value, apart from statement ids.
const FETCH: u64 = 1 << 63;
/// The running value while the rest of an open result is read and dropped: any Stop ends that read.
const DRAIN: u64 = FETCH - 1;

#[cfg(unix)]
const NO_INIT: &str = "/dev/null";
#[cfg(not(unix))]
const NO_INIT: &str = "NUL";

/// The CLI to run: `setting` (Lenz Code's `duckdb_executable`), else `duckdb` on `PATH`; or how to get one, naming
/// the editor's `settings` file.
pub fn executable(setting: Option<&Path>, settings: &Path) -> Result<PathBuf, String> {
    let found = match setting {
        Some(path) => path.is_file().then(|| path.to_owned()),
        None => code_core::semantics::provider::find_executable(Path::new("duckdb"), None),
    };
    found.ok_or_else(|| match setting {
        Some(path) => format!("The DuckDB CLI {} does not exist: install DuckDB or fix \"duckdb_executable\" in {}", path.display(), settings.display()),
        None => format!("No DuckDB CLI: install DuckDB on PATH, or set \"duckdb_executable\" in {}", settings.display()),
    })
}

/// Why `sql` is not sent: it would break the framing, or write a file in read-only mode (`writes` off).
fn refused(sql: &str, writes: bool) -> Option<String> {
    use sqlparser::tokenizer::{Token, Tokenizer};
    let tokens = match Tokenizer::new(&sqlparser::dialect::DuckDbDialect {}, sql).tokenize() {
        Ok(tokens) => tokens,
        Err(e) => return Some(format!("Not sent to DuckDB: {e}")),
    };
    let significant: Vec<&Token> = tokens.iter().filter(|t| !matches!(t, Token::Whitespace(_))).collect();
    if matches!(significant.first(), Some(Token::Period)) { return Some("Dot commands belong to the DuckDB CLI: Lenz SQL sends SQL only".into()); }
    if significant.iter().rposition(|t| !matches!(t, Token::SemiColon)).is_some_and(|last| significant[..last].iter().any(|t| matches!(t, Token::SemiColon))) {
        return Some("One statement at a time: Lenz SQL sends each statement on its own".into());
    }
    let mut words = significant.iter().filter_map(|t| match t { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None });
    match words.next().as_deref() {
        _ if writes => None,
        Some("COPY") if words.any(|w| w == "TO") => Some(WRITES_FILE.into()),
        Some("EXPORT") if words.next().as_deref() == Some("DATABASE") => Some(WRITES_FILE.into()),
        _ => None,
    }
}

/// Whether `sql` is a query, which `DESCRIBE` takes: by its first word, and after WITH by what follows the tables.
fn queries(sql: &str) -> bool {
    use sqlparser::tokenizer::{Token, Tokenizer};
    let Ok(tokens) = Tokenizer::new(&sqlparser::dialect::DuckDbDialect {}, sql).tokenize() else { return false };
    let mut depth = 0_usize;
    let mut with = false;
    for token in &tokens {
        match token {
            Token::LParen => depth += 1,
            Token::RParen => depth = depth.saturating_sub(1),
            Token::Word(w) if w.quote_style.is_none() => match w.value.to_ascii_uppercase().as_str() {
                "WITH" if !with => with = true,
                "INSERT" | "UPDATE" | "DELETE" | "MERGE" if with && depth == 0 => return false,
                _ if with => {}
                word => return matches!(word, "SELECT" | "FROM" | "VALUES" | "TABLE" | "SHOW" | "DESCRIBE" | "DESC" | "SUMMARIZE" | "PIVOT" | "UNPIVOT"),
            },
            _ => {}
        }
    }
    with
}

/// Whether `sql` is an EXPLAIN, whose text the CLI prints as it is, whatever form its rows have.
fn explains(sql: &str) -> bool {
    use sqlparser::tokenizer::{Token, Tokenizer};
    Tokenizer::new(&sqlparser::dialect::DuckDbDialect {}, sql).tokenize().is_ok_and(|all| matches!(all.iter().find(|t| !matches!(t, Token::Whitespace(_))), Some(Token::Word(w)) if w.value.eq_ignore_ascii_case("EXPLAIN")))
}

/// The one column of an EXPLAIN's rows.
const PLAN: &str = "plan";
/// The header of an EXPLAIN's rows where the CLI prints them as rows.
const PLAN_ROWS: &str = "explain_key,explain_value";

/// What the core and the connection's thread share for Stop.
struct Shared {
    /// Statements and exports to stop when they run.
    window: RangeInclusive<u64>,
    /// The fetch to stop, by the number the core gave it.
    halt: u64,
    /// The statement or export running, the fetch with FETCH set, or [`DRAIN`]; 0 between them.
    current: u64,
    /// Stop signalled the CLI since `current` was set. Once its query ended, the signal still ends the CLI at its next
    /// input.
    signaled: bool,
    /// The CLI, which Stop signals.
    child: Option<Child>,
    /// The connection closed: no CLI starts again, so its file is free once [`Duckdb`] is dropped.
    closed: bool,
}

impl Shared {
    fn stopped(&self, id: u64) -> bool {
        if id & FETCH != 0 { self.halt == id & !FETCH } else { self.window.contains(&id) }
    }

    /// Interrupts the query running in the CLI; the process then exits. Returns its id.
    fn interrupt(&mut self) -> Option<u32> {
        let child = self.child.as_mut()?;
        self.signaled = true;
        #[cfg(unix)]
        if let Some(pid) = i32::try_from(child.id()).ok().and_then(rustix::process::Pid::from_raw) {
            let _ = rustix::process::kill_process(pid, rustix::process::Signal::INT);
        }
        #[cfg(not(unix))]
        let _ = child.kill();
        Some(child.id())
    }

    /// Ends and reaps the CLI.
    fn reap(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

type Stop = Arc<Mutex<Shared>>;

/// Interrupts the CLI's query if `interrupt`. A CLI interrupted just as its query ended drops the framing it was sent
/// and waits for input instead of exiting: it is killed after a moment.
fn interrupt(stop: &Stop, mut shared: std::sync::MutexGuard<'_, Shared>, interrupt: bool) {
    let Some(pid) = interrupt.then(|| shared.interrupt()).flatten() else { return };
    drop(shared);
    let stop = stop.clone();
    let _ = std::thread::Builder::new().name("lenz-sql-duckdb-stop".into()).spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        let mut shared = lock(&stop);
        if let Some(child) = shared.child.as_mut().filter(|c| c.id() == pid) && matches!(child.try_wait(), Ok(None)) { let _ = child.kill(); }
    });
}

fn lock(stop: &Stop) -> std::sync::MutexGuard<'_, Shared> { stop.lock().unwrap_or_else(|e| e.into_inner()) }

fn shared() -> Stop {
    #[expect(clippy::reversed_empty_ranges, reason = "no statement is to stop yet")]
    let window = 1..=0;
    Arc::new(Mutex::new(Shared { window, halt: 0, current: 0, signaled: false, child: None, closed: false }))
}

/// The CLI's process ended (interrupted, or failed): the session is gone.
struct Ended;

/// A result's header and rows as text, or its error.
type Table = Result<(Vec<String>, Vec<Vec<String>>), String>;
/// A page of rows, whether more remain, and the error a result ended with.
type Page = (Vec<Vec<Value>>, bool, Option<String>);

/// A running CLI and the framing on its pipes.
struct Cli {
    stdin: ChildStdin,
    out: BufReader<ChildStdout>,
    /// Standard error's lines, read on a thread of their own.
    errs: mpsc::Receiver<String>,
    sync: u64,
}

/// A record of output, or the end of a statement's rows.
enum Step {
    Row(Vec<String>),
    End,
}

impl Cli {
    /// Starts the CLI on `path`, read-only unless `writes`, its process in `stop` for Stop. A closed connection
    /// starts none. With `only`, SQL reads files in those folders alone and cannot change that.
    fn start(cli: &Path, path: &Path, writes: bool, only: Option<&[PathBuf]>, stop: &Stop) -> Result<Self, String> {
        let mut session = Self::spawn(cli, path, writes, stop)?;
        let Some(folders) = only else { return Ok(session) };
        // In this order: once access is off the folders cannot be set, and once locked nothing can.
        let folders: Vec<String> = folders.iter().map(|f| crate::meta::literal(&f.to_string_lossy())).collect();
        for sql in [format!("SET allowed_directories = [{}]", folders.join(", ")), "SET enable_external_access = false".into(), "SET lock_configuration = true".into()] {
            let set = session.query(&sql, 1).unwrap_or_else(|Ended| Err(session.last_words()));
            if let Err(e) = set {
                drop(session);
                lock(stop).reap();
                return Err(format!("DuckDB cannot keep an agent to its folders ({e}): it needs version 1.2 or later"));
            }
        }
        Ok(session)
    }

    fn spawn(cli: &Path, path: &Path, writes: bool, stop: &Stop) -> Result<Self, String> {
        // Held while spawning: a close waits for it, and none starts after.
        let mut shared = lock(stop);
        if shared.closed { return Err("The connection closed".into()); }
        // The CLI would make a database that is not there.
        if writes && !path.is_file() { return Err(format!("No database file at {}", path.display())); }
        let mut child = Command::new(cli)
            .args(["-no-agent", "-init", NO_INIT, "-csv", "-nullvalue", NULL])
            .args(if writes { None } else { Some("-readonly") })
            .arg(path)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("Cannot start {}: {e}", cli.display()))?;
        let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The DuckDB CLI has no pipes".into());
        };
        let (tx, errs) = mpsc::channel();
        let reader = std::thread::Builder::new().name("lenz-sql-duckdb-err".into()).spawn(move || {
            for line in BufReader::new(stderr).lines() {
                let Ok(line) = line else { return };
                if tx.send(line).is_err() { return; }
            }
        });
        if let Err(e) = reader {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.to_string());
        }
        shared.child = Some(child);
        Ok(Self { stdin, out: BufReader::new(stdout), errs, sync: 0 })
    }

    /// Sends `sql` framed by a new mark, which it returns.
    fn send(&mut self, sql: &str) -> Result<String, Ended> {
        self.sync += 1;
        let mark = format!("{MARK}{}", self.sync);
        let framed = format!("{sql}\n;\n.output stderr\n.print {mark}\n.output\n.print {mark}\n");
        self.stdin.write_all(framed.as_bytes()).and_then(|()| self.stdin.flush()).map_err(|_| Ended)?;
        Ok(mark)
    }

    /// The next CSV record, fields unquoted: a quoted field may span lines. `None` at the end of output.
    fn record(&mut self) -> Option<Vec<String>> {
        let (mut fields, mut field, mut quoted, mut line) = (Vec::new(), String::new(), false, Vec::new());
        loop {
            line.clear();
            if self.out.read_until(b'\n', &mut line).ok()? == 0 { return None; }
            let text = String::from_utf8_lossy(&line);
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                match (quoted, c) {
                    (true, '"') if chars.peek() == Some(&'"') => { chars.next(); field.push('"'); }
                    (true, '"') => quoted = false,
                    (true, c) => field.push(c),
                    (false, '"') => quoted = true,
                    (false, ',') => fields.push(std::mem::take(&mut field)),
                    (false, '\n' | '\r') => {}
                    (false, c) => field.push(c),
                }
            }
            if !quoted {
                fields.push(field);
                return Some(fields);
            }
        }
    }

    /// The next row of the statement framed by `mark`, or its end.
    fn step(&mut self, mark: &str) -> Result<Step, Ended> {
        let record = self.record().ok_or(Ended)?;
        match record.as_slice() {
            [only] if only == mark => Ok(Step::End),
            _ => Ok(Step::Row(record)),
        }
    }

    /// The rows of the EXPLAIN framed by `mark`: its JSON whole in one, else a line in each.
    fn plan(&mut self, mark: &str) -> Result<Vec<Vec<String>>, Ended> {
        let (mut text, mut line) = (String::new(), Vec::new());
        loop {
            line.clear();
            if self.out.read_until(b'\n', &mut line).map_err(|_| Ended)? == 0 { return Err(Ended); }
            let read = String::from_utf8_lossy(&line);
            if read.trim_end() == mark { break; }
            if text.is_empty() && read.trim_end() == PLAN_ROWS {
                while let Step::Row(mut row) = self.step(mark)? { text += &row.pop().unwrap_or_default(); text.push('\n'); }
                break;
            }
            text += &read;
        }
        if text.trim_start().starts_with(['[', '{']) { return Ok(vec![vec![text]]); }
        Ok(text.lines().map(|l| vec![l.to_owned()]).collect())
    }

    /// The error the statement framed by `mark` printed, if any; standard error up to the mark.
    fn error(&mut self, mark: &str) -> Option<String> {
        let mut lines = Vec::new();
        while let Ok(line) = self.errs.recv_timeout(Duration::from_secs(10)) {
            if line.contains(mark) { break; }
            lines.push(line);
        }
        let text = lines.join("\n");
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// What the CLI said before it ended: the rest of standard error.
    fn last_words(&mut self) -> String {
        let mut lines = Vec::new();
        while let Ok(line) = self.errs.recv_timeout(Duration::from_secs(2)) { lines.push(line); }
        lines.join("\n").trim().to_owned()
    }

    /// Every row of `sql` (at most `limit`) with its header, or its error.
    fn query(&mut self, sql: &str, limit: usize) -> Result<Table, Ended> {
        let mark = self.send(sql)?;
        let (mut header, mut rows) = (None, Vec::new());
        if explains(sql) { (header, rows) = (Some(vec![PLAN.to_owned()]), self.plan(&mark)?); }
        else { while let Step::Row(row) = self.step(&mark)? {
            if header.is_none() { header = Some(row); } else if rows.len() < limit { rows.push(row); }
        } }
        Ok(match self.error(&mark) {
            Some(e) => Err(e),
            None => Ok((header.unwrap_or_default(), rows)),
        })
    }

    /// `sql`'s column types, by position, or why `DESCRIBE` does not take it; none for a statement that is no query,
    /// which is not asked about: DuckDB 2.0 aborts the transaction where `DESCRIBE` meets a write.
    fn types(&mut self, sql: &str) -> Result<Result<Vec<String>, String>, Ended> {
        if !queries(sql) { return Ok(Ok(Vec::new())); }
        Ok(self.query(&format!("describe {sql}"), 10_000)?.map(|(_, rows)| rows.into_iter().map(|r| r.get(1).cloned().unwrap_or_default()).collect()))
    }

    /// Whether the open transaction is aborted: then every query fails until Rollback.
    fn aborted(&mut self) -> Result<bool, Ended> {
        Ok(self.query("select 1", 1)?.is_err_and(|e| e.contains("aborted")))
    }

    /// Each query's rows as text, at most [`READ_ROWS`] a query.
    fn read(&mut self, queries: &[String]) -> Result<Result<Vec<db::Table>, String>, Ended> {
        let mut tables = Vec::with_capacity(queries.len());
        for sql in queries {
            match self.query(sql, READ_ROWS + 1)? {
                Err(e) => return Ok(Err(e)),
                Ok((_, rows)) if rows.len() > READ_ROWS => return Ok(Err(format!("The schema has more than {READ_ROWS} rows to compare"))),
                Ok((_, rows)) => tables.push(rows.into_iter().map(|r| r.into_iter().map(|v| (v != NULL).then_some(v)).collect()).collect()),
            }
        }
        Ok(Ok(tables))
    }

    /// The schema's tables and views with their columns, for completion.
    fn catalog(&mut self) -> Result<Result<Catalog, String>, Ended> {
        let sql = "select c.table_schema, c.table_name, c.column_name, c.data_type, t.table_type from information_schema.columns c \
                   join information_schema.tables t on t.table_catalog = c.table_catalog and t.table_schema = c.table_schema and t.table_name = c.table_name \
                   where c.table_catalog = current_database() order by c.table_schema, c.table_name, c.ordinal_position";
        Ok(self.query(sql, usize::MAX)?.map(|(_, rows)| {
            let mut relations: Vec<Relation> = Vec::new();
            for row in rows {
                let [schema, table, column, data_type, view] = <[String; 5]>::try_from(row).unwrap_or_default();
                let name = if schema == "main" { table } else { format!("{schema}.{table}") };
                if relations.last().is_none_or(|r| r.name != name) {
                    relations.push(Relation { name, columns: Vec::new(), view: view == "VIEW" });
                }
                if let Some(r) = relations.last_mut() { r.columns.push(Named { name: column, data_type }); }
            }
            Catalog { relations, functions: Vec::new(), file: None }
        }))
    }
}

/// The value of CSV `field` in a column of type `ty`.
fn value(field: String, ty: Option<&str>) -> Value {
    if field == NULL { return Value::Null; }
    match ty.unwrap_or_default() {
        // An integer past 64 bits, or a DECIMAL, keeps its digits as an exact number.
        "TINYINT" | "SMALLINT" | "INTEGER" | "BIGINT" | "HUGEINT" | "UTINYINT" | "USMALLINT" | "UINTEGER" | "UBIGINT" | "UHUGEINT" => match field.parse() {
            Ok(n) => Value::Integer(n),
            Err(_) => Value::Decimal(field),
        },
        ty if ty.starts_with("DECIMAL") || ty.starts_with("NUMERIC") => Value::Decimal(field),
        "FLOAT" | "DOUBLE" => match field.parse() {
            Ok(r) => Value::Real(r),
            Err(_) => Value::Text(field),
        },
        "BOOLEAN" if field == "true" || field == "false" => Value::Boolean(field == "true"),
        "BLOB" => Value::Blob(blob(&field)),
        _ => Value::Text(field),
    }
}

/// A blob as the CLI prints it: printable ASCII as itself, every other byte (and `\`) as `\xHH`.
fn blob(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes.get(i..i + 4).filter(|b| b.starts_with(b"\\x")).and_then(|b| std::str::from_utf8(&b[2..]).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(byte) => { out.push(byte); i += 4; }
            None => { out.push(bytes[i]); i += 1; }
        }
    }
    out
}

fn values(row: Vec<String>, types: &[String]) -> Vec<Value> {
    row.into_iter().enumerate().map(|(i, field)| value(field, types.get(i).map(String::as_str))).collect()
}

/// Opens `path` read-only with `cli` on a thread of its own and reads its schema once, as a connection would; the
/// outcome arrives as [`Event::Tested`].
pub fn test(cli: Result<PathBuf, String>, path: &Path, test: u64, events: async_channel::Sender<Event>) {
    let path = path.to_owned();
    let spawned = std::thread::Builder::new().name("lenz-sql-test".into()).spawn({
        let events = events.clone();
        move || {
            let stop = shared();
            let outcome = cli.and_then(|cli| {
                let mut session = Cli::start(&cli, &path, false, None, &stop)?;
                let sql = "select count(*) from information_schema.tables where table_catalog = current_database()";
                let outcome = match session.query(sql, 1) {
                    Ok(Ok((_, rows))) => {
                        let n = rows.first().and_then(|r| r.first()).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0);
                        Ok(format!("Opened read-only: {n} {}", if n == 1 { "table or view" } else { "tables and views" }))
                    }
                    Ok(Err(e)) => Err(e),
                    Err(Ended) => Err(session.last_words()),
                };
                drop(session);
                lock(&stop).reap();
                outcome
            });
            let _ = events.send_blocking(Event::Tested { test, outcome, databases: Vec::new() });
        }
    });
    if let Err(e) = spawned { let _ = events.send_blocking(Event::Tested { test, outcome: Err(e.to_string()), databases: Vec::new() }); }
}

enum Request {
    Run { statement: u64, sql: String },
    Fetch { statement: u64, fetch: u64 },
    Close { statement: u64 },
    Catalog { request: u64 },
    Export { export: u64, sql: String, format: export::Format, target: PathBuf },
    Read { request: u64, queries: Vec<String> },
    End { commit: bool },
}

/// A connection's thread and how to reach it. Dropping it stops any query, ends the CLI (so its file is free) and
/// the thread.
pub struct Duckdb {
    requests: mpsc::Sender<Request>,
    stop: Stop,
}

impl Duckdb {
    /// Starts `cli` on `path` on a new thread, read-only unless `writes` (an existing file only); [`Event::Opened`]
    /// says how that went.
    pub fn open(cli: PathBuf, path: &Path, connection: u64, writes: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        Self::open_with(cli, path, connection, writes, None, events)
    }

    /// As [`Duckdb::open`], read-only, for SQL an agent wrote: it reads files in `folders` alone.
    #[cfg(all(feature = "ai", unix))]
    pub fn open_only(cli: PathBuf, path: &Path, connection: u64, folders: Vec<PathBuf>, events: async_channel::Sender<Event>) -> Result<Self, String> {
        Self::open_with(cli, path, connection, false, Some(folders), events)
    }

    fn open_with(cli: PathBuf, path: &Path, connection: u64, writes: bool, only: Option<Vec<PathBuf>>, events: async_channel::Sender<Event>) -> Result<Self, String> {
        let (requests, rx) = mpsc::channel();
        let stop = shared();
        let mut worker = Worker { cli, path: path.to_owned(), stop: stop.clone(), events, connection, session: None, open: None, writes, only, tx: Tx::None, began: false };
        std::thread::Builder::new().name("lenz-sql-duckdb".into()).spawn(move || {
            let catalog = match Cli::start(&worker.cli, &worker.path, writes, worker.only.as_deref(), &worker.stop) {
                Err(e) => Err(e),
                Ok(mut session) => match session.catalog() {
                    Ok(catalog) => { worker.session = Some(session); catalog.map(Arc::new) }
                    Err(Ended) => Err(session.last_words()),
                },
            };
            let opened = catalog.is_ok();
            let _ = worker.events.send_blocking(Event::Opened { connection, catalog });
            if opened { while let Ok(request) = rx.recv() { worker.serve(request); } }
            worker.session = None;
            lock(&worker.stop).reap();
        }).map_err(|e| e.to_string())?;
        Ok(Self { requests, stop })
    }

    /// Runs `sql`, one statement; its first page or failure arrives as an event tagged `statement`.
    pub fn run(&self, statement: u64, sql: String) { let _ = self.requests.send(Request::Run { statement, sql }); }
    /// The next page of `statement`'s result; `fetch` numbers this request for [`Duckdb::stop_fetch`] (never 0).
    pub fn fetch(&self, statement: u64, fetch: u64) { let _ = self.requests.send(Request::Fetch { statement, fetch }); }
    /// Ends `statement`'s cursor; its fetched rows stay with the core.
    pub fn close(&self, statement: u64) { let _ = self.requests.send(Request::Close { statement }); }
    /// Reads the schema again; it arrives as [`Event::Catalog`] numbered `request`.
    pub fn catalog(&self, request: u64) { let _ = self.requests.send(Request::Catalog { request }); }
    /// Runs the catalog `queries`; their rows arrive as [`Event::Read`] numbered `request`. The open result fetches no
    /// more, as before another statement.
    pub fn read(&self, request: u64, queries: Vec<String>) { let _ = self.requests.send(Request::Read { request, queries }); }
    /// Runs `sql` again and writes every row to `target` in `format`, through a temporary file; the outcome arrives as
    /// [`Event::Exported`]. [`Duckdb::stop`] with `export` ends it, leaving no file.
    pub fn export(&self, export: u64, sql: String, format: export::Format, target: PathBuf) {
        let _ = self.requests.send(Request::Export { export, sql, format, target });
    }

    /// Commits (`commit`) or rolls back the open transaction, after reading the rest of an open result.
    pub fn end(&self, commit: bool) { let _ = self.requests.send(Request::End { commit }); }

    /// Stops statements `ids` when they run, the running one and any sent but not started, and the reading of an
    /// open result's rest before a request. Interrupting either restarts the session.
    pub fn stop(&self, ids: RangeInclusive<u64>) {
        let mut shared = lock(&self.stop);
        shared.window = ids;
        let running = shared.current == DRAIN || shared.current != 0 && shared.stopped(shared.current);
        interrupt(&self.stop, shared, running);
    }

    /// Stops fetch `fetch`, sent or running; it fails and its cursor ends.
    pub fn stop_fetch(&self, fetch: u64) {
        let mut shared = lock(&self.stop);
        shared.halt = fetch;
        let running = shared.current != 0 && shared.stopped(shared.current);
        interrupt(&self.stop, shared, running);
    }
}

impl Drop for Duckdb {
    fn drop(&mut self) {
        // The running query ends, and the CLI now: its file's lock goes with it, for the next connection to it. The
        // thread ends when its request channel closes.
        self.stop(0..=u64::MAX);
        let mut shared = lock(&self.stop);
        shared.closed = true;
        shared.reap();
    }
}

/// A result whose rows wait in the CLI's pipe.
struct Open {
    statement: u64,
    mark: String,
    types: Vec<String>,
    /// The row read past the last page, to know whether more remain.
    ahead: Option<Vec<String>>,
    /// Closed by the core: its rest is read and dropped before the next statement.
    closed: bool,
}

/// The connection's thread.
struct Worker {
    cli: PathBuf,
    path: PathBuf,
    stop: Stop,
    events: async_channel::Sender<Event>,
    connection: u64,
    /// The CLI; none after a failed restart (each request tries again).
    session: Option<Cli>,
    open: Option<Open>,
    writes: bool,
    /// The folders alone whose files its SQL may read; none: any.
    only: Option<Vec<PathBuf>>,
    /// The write transaction, as last told to the core.
    tx: Tx,
    /// The CLI's session has a transaction begun (a restart loses it).
    began: bool,
}

impl Worker {
    fn send(&self, event: Event) { let _ = self.events.send_blocking(event); }

    fn failed(&self, statement: u64, error: String, started: Instant) { self.send(self.failure(statement, error, started)); }

    fn failure(&self, statement: u64, error: String, started: Instant) -> Event {
        Event::Failed { connection: self.connection, statement, error, elapsed: started.elapsed() }
    }

    /// Marks `id` running; false when it was stopped before it started.
    fn begin(&self, id: u64) -> bool {
        let mut shared = lock(&self.stop);
        let go = !shared.stopped(id);
        (shared.current, shared.signaled) = (if go { id } else { 0 }, false);
        go
    }

    /// Marks nothing running; whether Stop signalled the CLI meanwhile, which then exits at its next input even when
    /// the query had ended.
    fn end(&self) -> bool {
        let mut shared = lock(&self.stop);
        shared.current = 0;
        std::mem::take(&mut shared.signaled)
    }

    fn tell(&mut self, tx: Tx, done: Option<Done>) {
        if tx == self.tx && done.is_none() { return; }
        self.tx = tx;
        self.send(Event::Transaction { connection: self.connection, tx, done });
    }

    /// The CLI ended under `id`: why, and a new session. An open result went with it, and an open transaction, which
    /// is aborted until Rollback.
    fn ended(&mut self, id: u64) -> String {
        let words = self.session.as_mut().map(Cli::last_words).unwrap_or_default();
        let stopped = lock(&self.stop).stopped(id);
        self.session = None;
        self.open = None;
        self.began = false;
        if self.tx == Tx::Open { self.tell(Tx::Aborted, None); }
        lock(&self.stop).reap();
        let why = if stopped { "Query interrupted".to_owned() } else if words.is_empty() { "DuckDB exited".to_owned() } else { format!("DuckDB exited: {words}") };
        match Cli::start(&self.cli, &self.path, self.writes, self.only.as_deref(), &self.stop) {
            Ok(session) => { self.session = Some(session); format!("{why}; {RESTARTED}") }
            Err(e) => format!("{why}; the session did not start again: {e}"),
        }
    }

    /// The CLI, started again when an earlier restart failed; or why there is none.
    fn session(&mut self) -> Result<&mut Cli, String> {
        if self.session.is_none() {
            lock(&self.stop).reap();
            self.session = Some(Cli::start(&self.cli, &self.path, self.writes, self.only.as_deref(), &self.stop)?);
        }
        self.session.as_mut().ok_or_else(String::new)
    }

    /// Reads and drops the rest of the open result, so the CLI takes the next statement. A huge one takes long: Stop
    /// ends it instead, as `Ended`.
    fn settle(&mut self) -> Result<(), Ended> {
        let Some(open) = self.open.take() else { return Ok(()) };
        let Some(session) = self.session.as_mut() else { return Ok(()) };
        let running = std::mem::replace(&mut lock(&self.stop).current, DRAIN);
        let mut drain = || -> Result<Option<String>, Ended> {
            while let Step::Row(_) = session.step(&open.mark)? {}
            Ok(session.error(&open.mark))
        };
        let error = drain();
        let signaled = {
            let mut shared = lock(&self.stop);
            shared.current = running;
            std::mem::take(&mut shared.signaled)
        };
        if signaled { return Err(Ended); }
        // An error late in the rows can abort the transaction, as at any fetch.
        if error?.is_some() { self.settle_tx()?; }
        Ok(())
    }

    /// Up to a page of the open result, whether more remain, and its error when it ended with one.
    fn page(&mut self) -> Result<Page, Ended> {
        let (Some(open), Some(session)) = (self.open.as_mut(), self.session.as_mut()) else { return Ok((Vec::new(), false, None)) };
        let mut rows = Vec::with_capacity(PAGE.min(64));
        while rows.len() < PAGE {
            let row = match open.ahead.take() {
                Some(row) => row,
                None => match session.step(&open.mark)? {
                    Step::Row(row) => row,
                    Step::End => break,
                },
            };
            rows.push(values(row, &open.types));
        }
        if rows.len() == PAGE && let Step::Row(row) = session.step(&open.mark)? {
            open.ahead = Some(row);
            return Ok((rows, true, None));
        }
        let error = session.error(&open.mark);
        self.open = None;
        Ok((rows, false, error))
    }

    /// In write mode after a statement failed: whether DuckDB aborted the transaction.
    fn settle_tx(&mut self) -> Result<(), Ended> {
        if !self.writes || self.tx != Tx::Open { return Ok(()); }
        let Some(session) = self.session.as_mut() else { return Ok(()) };
        if session.aborted()? { self.tell(Tx::Aborted, None); }
        Ok(())
    }

    /// Commits or rolls back what the CLI's session has begun; nothing to do after a restart lost it.
    fn finish(&mut self, commit: bool) -> Result<Done, Ended> {
        self.settle()?;
        if !self.began { return Ok(if commit && self.tx == Tx::Open { Done::Committed } else { Done::RolledBack }); }
        // Found aborted while reading the open result: DuckDB's COMMIT would roll it back and say nothing.
        let aborted = commit && self.tx == Tx::Aborted;
        let session = match self.session() { Ok(session) => session, Err(e) => return Ok(Done::Failed(e)) };
        Ok(match session.query(if commit && !aborted { "commit" } else { "rollback" }, 0)? {
            Ok(_) if aborted => { self.began = false; Done::Failed("The transaction was aborted, so it rolled back".into()) }
            Ok(_) => { self.began = false; if commit { Done::Committed } else { Done::RolledBack } }
            Err(e) => {
                // A failed commit rolls back.
                self.began = !commit;
                Done::Failed(e)
            }
        })
    }

    fn serve(&mut self, request: Request) {
        match request {
            Request::End { commit } => {
                let done = match self.finish(commit) {
                    Ok(done) => done,
                    Err(Ended) => { let why = self.ended(0); self.began = false; Done::Failed(why) }
                };
                let tx = if self.began { self.tx } else { Tx::None };
                self.tell(tx, Some(done));
            }
            Request::Run { statement, sql } => {
                let started = Instant::now();
                if let Some(why) = refused(&sql, self.writes) { return self.failed(statement, why, started); }
                if !self.begin(statement) { return self.failed(statement, "interrupted".into(), started); }
                let reply = match self.run(statement, &sql, started) {
                    Ok(reply) if !self.end() => reply,
                    // Ended, or a Stop signalled the CLI as the statement ended: it would end at the next one.
                    _ => {
                        self.end();
                        let why = self.ended(statement);
                        self.failure(statement, why, started)
                    }
                };
                self.send(reply);
            }
            Request::Fetch { statement, fetch } => {
                let started = Instant::now();
                if self.open.as_ref().is_none_or(|o| o.statement != statement || o.closed) {
                    return self.failed(statement, "This result fetches no more rows".into(), started);
                }
                if !self.begin(fetch | FETCH) {
                    if let Some(open) = &mut self.open { open.closed = true; }
                    return self.failed(statement, "interrupted".into(), started);
                }
                let page = self.page();
                // A Stop that signalled the CLI as the page ended: it would end at the next statement.
                let page = if self.end() { Err(Ended) } else { page };
                match page {
                    Ok((_, _, Some(error))) => {
                        // An error late in the rows can abort the transaction.
                        let error = match self.settle_tx() { Ok(()) => error, Err(Ended) => self.ended(fetch | FETCH) };
                        self.failed(statement, error, started);
                    }
                    Ok((rows, more, None)) => self.send(Event::Page { connection: self.connection, statement, columns: None, rows, more, changes: None, elapsed: started.elapsed() }),
                    Err(Ended) => {
                        let why = self.ended(fetch | FETCH);
                        self.failed(statement, why, started);
                    }
                }
            }
            Request::Close { statement } => {
                if let Some(open) = self.open.as_mut().filter(|o| o.statement == statement) { open.closed = true; }
            }
            Request::Catalog { request } => {
                let catalog = match self.settle().and_then(|()| self.session().map_or_else(|e| Ok(Err(e)), Cli::catalog)) {
                    Ok(catalog) => catalog.map(Arc::new),
                    Err(Ended) => Err(self.ended(0)),
                };
                self.send(Event::Catalog { connection: self.connection, request, catalog });
            }
            Request::Read { request, queries } => {
                let tables = match self.settle().and_then(|()| self.session().map_or_else(|e| Ok(Err(e)), |cli| cli.read(&queries))) {
                    Ok(tables) => tables,
                    Err(Ended) => Err(self.ended(0)),
                };
                self.send(Event::Read { connection: self.connection, request, tables });
            }
            Request::Export { export, sql, format, target } => {
                let outcome = if let Some(why) = refused(&sql, self.writes) {
                    Err(why)
                } else if !self.begin(export) {
                    Err("interrupted".into())
                } else {
                    let outcome = self.export_all(&sql, format, &target);
                    match (outcome, self.end()) {
                        (Ok(outcome), false) => outcome,
                        // The file is whole; the CLI, signalled as it ended, would end at the next statement.
                        (Ok(outcome), true) => { self.ended(export); outcome }
                        (Err(Ended), _) => Err(self.ended(export)),
                    }
                };
                self.send(Event::Exported { connection: self.connection, export, outcome });
            }
        }
    }

    /// Sends `sql`, keeping its result's rest open: its first page or failure; `Ended` when the CLI exited meanwhile.
    fn run(&mut self, statement: u64, sql: &str, started: Instant) -> Result<Event, Ended> {
        self.settle()?;
        let (writes, began) = (self.writes, self.began);
        let session = match self.session() {
            Ok(session) => session,
            Err(e) => return Ok(self.failure(statement, e, started)),
        };
        if writes && !began {
            if let Err(e) = session.query("begin transaction", 0)? { return Ok(self.failure(statement, e, started)); }
            self.began = true;
            self.tell(Tx::Open, None);
        }
        let Some(session) = self.session.as_mut() else { return Ok(self.failure(statement, "DuckDB exited".into(), started)) };
        let types = match session.types(sql)? {
            Ok(types) => types,
            // A DESCRIBE that aborted the transaction: the statement would have failed the same way.
            Err(e) if writes && session.aborted()? => {
                self.tell(Tx::Aborted, None);
                return Ok(self.failure(statement, e, started));
            }
            Err(_) => Vec::new(),
        };
        let mark = session.send(sql)?;
        if explains(sql) {
            let rows = session.plan(&mark)?;
            return Ok(match session.error(&mark) {
                Some(error) => { self.settle_tx()?; self.failure(statement, error, started) }
                None => Event::Page { connection: self.connection, statement, columns: Some(vec![Column { name: PLAN.to_owned(), declared: None }]), rows: rows.into_iter().map(|r| r.into_iter().map(Value::Text).collect()).collect(),
                    more: false, changes: None, elapsed: started.elapsed() },
            });
        }
        let header = match session.step(&mark)? {
            Step::Row(header) => Some(header),
            Step::End => None,
        };
        let Some(header) = header else {
            // No result: a setting, an attachment, a temporary table.
            return Ok(match session.error(&mark) {
                Some(error) => { self.settle_tx()?; self.failure(statement, error, started) }
                None => Event::Page { connection: self.connection, statement, columns: Some(Vec::new()), rows: Vec::new(), more: false, changes: None, elapsed: started.elapsed() },
            });
        };
        let declared = |i: usize| types.get(i).filter(|_| types.len() == header.len()).cloned();
        let columns: Vec<Column> = header.iter().enumerate().map(|(i, name)| Column { name: name.clone(), declared: declared(i) }).collect();
        let types = if types.len() == header.len() { types } else { Vec::new() };
        self.open = Some(Open { statement, mark, types, ahead: None, closed: false });
        let (rows, more, error) = self.page()?;
        Ok(match error {
            Some(error) => { self.settle_tx()?; self.failure(statement, error, started) }
            None => Event::Page { connection: self.connection, statement, columns: Some(columns), rows, more, changes: None, elapsed: started.elapsed() },
        })
    }

    /// Every row of `sql` to `target`; the temporary file goes on any error, a stop included.
    fn export_all(&mut self, sql: &str, format: export::Format, target: &Path) -> Result<Result<usize, String>, Ended> {
        self.settle()?;
        let session = match self.session() {
            Ok(session) => session,
            Err(e) => return Ok(Err(e)),
        };
        let types = session.types(sql)?.unwrap_or_default();
        let mark = session.send(sql)?;
        let names = match session.step(&mark)? {
            Step::Row(header) => header,
            Step::End => Vec::new(),
        };
        let types = if types.len() == names.len() { types } else { Vec::new() };
        let written = export::Pending::create(target).and_then(|(pending, file)| Ok((pending, export::Writer::new(file, format, &names, &export::table_for(target))?)));
        let (pending, mut writer) = match written {
            Ok(written) => written,
            Err(e) => {
                // The CLI still prints the rows: they are read and dropped.
                while let Step::Row(_) = session.step(&mark)? {}
                session.error(&mark);
                return Ok(Err(e.to_string()));
            }
        };
        let mut failed = None;
        while let Step::Row(row) = session.step(&mark)? {
            if failed.is_none() && let Err(e) = writer.row(&values(row, &types)) { failed = Some(e.to_string()); }
        }
        if let Some(error) = session.error(&mark).or(failed) { return Ok(Err(error)); }
        Ok(writer.finish().and_then(|(n, file)| pending.keep(file).map(|()| n)).map_err(|e| e.to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests;
