//! PostgreSQL through `tokio-postgres`: one session per Lenz SQL connection, served on a thread of its own by a
//! current-thread runtime, so settings carry from one statement to the next.
//!
//! Read-only, enforced by the server: each statement runs in its own `READ ONLY` transaction. It is prepared first,
//! which refuses more than one statement (`42601`), so nothing can switch the transaction to read-write before a
//! write; `default_transaction_read_only` alone would not do, since user SQL can turn it off. A query's rows come
//! through a cursor in that transaction, a page at a time, so the first page arrives without the rest being read;
//! the transaction ends when the result is read to the end or closed. A statement no cursor can hold (`SHOW`,
//! `EXPLAIN`, …) runs as itself in the transaction and returns all its rows. `COPY … TO` is refused before it is
//! sent: a read-only transaction still writes its file or runs its program on the server.
//!
//! One result keeps its cursor open at a time: running another statement ends it, and its fetched rows stay.
//!
//! Stop sends the server's cancel request for the statement or fetch running (`57014`), again until it ends; a
//! statement not started yet is not sent.
//!
//! With writes allowed, the first statement after a Commit or Rollback begins a read-write transaction that every
//! later statement runs in, cursors included, until Commit or Rollback; any error in it, a Stop's cancel too, aborts
//! it on the server until Rollback. `COPY … TO` is allowed then.
//!
//! A whole-result export runs its statement again through a cursor of its own, a page at a time into a temporary
//! file renamed over the target at the end: in a `READ ONLY` transaction, or under a savepoint in the open cursor's
//! transaction so that cursor stays. Stop cancels it as a statement, and no file is left.
//!
//! Redshift speaks the same protocol, built from AWS's documentation without a cluster to try it on (see
//! `docs/tui.md`). It has no savepoints: a query, by its first word, goes through a cursor, anything else runs as
//! itself; a schema read or whole-result export ends the open result's cursor first and waits for Commit or Rollback.
//! Its schema comes from the `SVV_ALL_*` views, `UNLOAD` is refused like `COPY … TO`, and when cancel requests do not
//! end a query, a second session ends the first with `PG_TERMINATE_BACKEND` and Lenz SQL connects again.
use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

use code_core::sql_metadata::Catalog;
use rustls::{
    DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::CryptoProvider,
    pki_types::{CertificateDer, ServerName, UnixTime, pem::PemObject},
};
use tokio::sync::mpsc;
use tokio_postgres::{CancelToken, Client, SimpleQueryMessage, config::SslMode, types::Type};
use tokio_postgres_rustls::MakeRustlsConnect;

use crate::{
    compare::{REDSHIFT_TYPE, redshift_schemas},
    connections::{Secret, Server, Tls},
    db::{Done, Event, READ_ROWS, Table, Tx},
    export::{self, Format},
    result::{Column, PAGE, Value},
};

/// Why `COPY … TO` is refused.
pub const WRITES_FILE: &str = "COPY … TO writes a file or runs a program on the server, which read-only mode does not \
     allow: Allow Writes first";

/// Why `UNLOAD` is refused on a read-only Redshift connection.
pub const UNLOADS: &str = "UNLOAD writes files to Amazon S3, which read-only mode does not allow: Allow Writes first";

/// Why Redshift reads nothing beside a write transaction.
pub const NO_SAVEPOINTS: &str = "Redshift has no savepoints, so this read would end the write transaction: Commit or Rollback first";

/// What Stop did when Redshift did not cancel the query.
pub const RESTARTED: &str = "Redshift did not cancel the query, so Lenz SQL ended its session from a second one and connected \
     again: session settings and any open transaction were discarded";

/// Cancel requests sent to Redshift, 250 ms apart, before a second session ends the first.
const TERMINATE_AFTER: u32 = 8;

/// Why the schema is not read in an aborted transaction.
pub const ABORTED: &str = "The transaction was aborted: Rollback first";

/// Why a fetch finds no cursor: another statement ended it.
const ONE_CURSOR: &str = "PostgreSQL keeps one result open per connection, and a later statement ended this one: run it \
     again to read more";

/// The cursor a result's rows come through.
const CURSOR: &str = "lenz_cursor";

/// The cursor a whole-result export reads through, and the rows it reads at a time.
const EXPORT_CURSOR: &str = "lenz_export";
const EXPORT_PAGE: usize = 5000;

/// A statement, fetch or export stopped by Stop, as the server says it.
const CANCELED: &str = "canceling statement due to user request (57014)";

/// Marks a fetch's number in the running value, apart from statement ids.
const FETCH: u64 = 1 << 63;

/// How a connection signs in.
pub enum Password {
    /// Read on the connection's thread from the server's source: the connection's id and `secrets.toml`.
    Stored(String, PathBuf),
    /// Typed in the connection form.
    Given(Option<String>),
}

impl Password {
    /// The password itself, read from `source` when stored.
    fn read(self, source: Secret) -> Result<Option<String>, String> {
        match self {
            Password::Given(password) => Ok(password),
            Password::Stored(id, file) => crate::secrets::read(source, &id, &file),
        }
    }
}

enum Request {
    Run { statement: u64, sql: String },
    Fetch { statement: u64, fetch: u64 },
    Close { statement: u64 },
    Catalog { request: u64 },
    Export { export: u64, sql: String, format: Format, target: PathBuf },
    Read { request: u64, queries: Vec<String> },
    End { commit: bool },
}

/// A connection's thread and how to reach it. Dropping it stops any query and ends the thread.
pub struct Postgres {
    requests: mpsc::UnboundedSender<Request>,
    /// Statements to stop.
    stop: Arc<Mutex<RangeInclusive<u64>>>,
    /// The fetch to stop, by the number the core gave it.
    halt: Arc<AtomicU64>,
    /// The statement running, or the fetch with [`FETCH`] set; 0 between them.
    current: Arc<AtomicU64>,
    /// Asks the cancel task to cancel this running value.
    cancel: mpsc::UnboundedSender<u64>,
}

impl Postgres {
    /// Connects on a new thread, read-only unless `writes`, to PostgreSQL or `redshift`; [`Event::Opened`] says how
    /// that went.
    pub fn open(server: Server, password: Password, connection: u64, writes: bool, redshift: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        Self::start(server, password, connection, writes, redshift.then_some(TERMINATE_AFTER), false, events)
    }

    /// As [`Postgres::open`], read-only, for SQL an agent wrote: no setting, lock or temporary table outlasts a
    /// statement.
    #[cfg(all(feature = "ai", unix))]
    pub fn open_clean(server: Server, password: Password, connection: u64, redshift: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        Self::start(server, password, connection, false, redshift.then_some(TERMINATE_AFTER), true, events)
    }

    /// As [`Postgres::open`]; Redshift when `terminate` is set: the cancel requests sent before a second session ends
    /// the first.
    pub(crate) fn start(server: Server, password: Password, connection: u64, writes: bool, terminate: Option<u32>, clean: bool, events: async_channel::Sender<Event>) -> Result<Self, String> {
        let redshift = terminate.is_some();
        let (requests, mut rx) = mpsc::unbounded_channel();
        let (cancel, mut cancels) = mpsc::unbounded_channel::<u64>();
        #[expect(clippy::reversed_empty_ranges, reason = "no statement is to stop yet")]
        let stop = Arc::new(Mutex::new(1..=0));
        let (halt, current) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let (window, halted, running) = (stop.clone(), halt.clone(), current.clone());
        std::thread::Builder::new().name("lenz-sql-postgres".into()).spawn(move || {
            let fail = {
                let events = events.clone();
                move |e: String| { let _ = events.send_blocking(Event::Opened { connection, catalog: Err(e) }); }
            };
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(e) => return fail(e.to_string()),
            };
            runtime.block_on(async move {
                let password = match password.read(server.secret) {
                    Ok(password) => password,
                    Err(e) => return fail(e),
                };
                let (client, tls) = match connect(&server, password.as_deref(), redshift).await {
                    Ok(connected) => connected,
                    Err(e) => return fail(e),
                };
                // Cancel requests go on their own connection while the session waits for the server.
                let link = Arc::new(Mutex::new((client.cancel_token(), if redshift { backend(&client).await } else { 0 })));
                let terminated = Arc::new(AtomicBool::new(false));
                let session = Session { client, events: events.clone(), connection, stop: window, halt: halted, current: running.clone(), open: None, writes, tx: Tx::None,
                    redshift, clean, server: server.clone(), password: password.clone(), link: link.clone(), terminated: terminated.clone() };
                tokio::spawn(async move {
                    while let Some(id) = cancels.recv().await {
                        // A request that reaches the server before the statement does is lost: send it again.
                        for attempt in 0..20 {
                            if running.load(Ordering::SeqCst) != id { break; }
                            let Ok((token, pid)) = link.lock().map(|l| (*l).clone()) else { break };
                            if terminate == Some(attempt) {
                                terminated.store(true, Ordering::SeqCst);
                                end_backend(&server, password.as_deref(), pid).await;
                                break;
                            }
                            let _ = token.cancel_query(tls.clone()).await;
                            tokio::time::sleep(Duration::from_millis(250)).await;
                        }
                    }
                });
                let mut session = session;
                let catalog = session.catalog().await.map(Arc::new);
                let _ = session.events.send(Event::Opened { connection, catalog }).await;
                while let Some(request) = rx.recv().await { session.serve(request).await; }
            });
        }).map_err(|e| e.to_string())?;
        Ok(Self { requests, stop, halt, current, cancel })
    }

    /// Runs `sql`, one statement; its first page or failure arrives as an event tagged `statement`.
    pub fn run(&self, statement: u64, sql: String) { let _ = self.requests.send(Request::Run { statement, sql }); }
    /// The next page of `statement`'s result; `fetch` numbers this request for [`Postgres::stop_fetch`].
    pub fn fetch(&self, statement: u64, fetch: u64) { let _ = self.requests.send(Request::Fetch { statement, fetch }); }
    /// Stops fetch `fetch`, sent or running; it fails and its cursor ends.
    pub fn stop_fetch(&self, fetch: u64) {
        self.halt.store(fetch, Ordering::SeqCst);
        if self.current.load(Ordering::SeqCst) == fetch | FETCH { let _ = self.cancel.send(fetch | FETCH); }
    }
    /// Ends `statement`'s cursor and its transaction.
    pub fn close(&self, statement: u64) { let _ = self.requests.send(Request::Close { statement }); }
    /// Reads the schema again; it arrives as [`Event::Catalog`] numbered `request`.
    pub fn catalog(&self, request: u64) { let _ = self.requests.send(Request::Catalog { request }); }
    /// Runs the catalog `queries` read-only; their rows arrive as [`Event::Read`] numbered `request`.
    pub fn read(&self, request: u64, queries: Vec<String>) { let _ = self.requests.send(Request::Read { request, queries }); }
    /// Runs `sql` again and writes all its rows to `target`; [`Event::Exported`] numbered `export` says how many.
    /// [`Postgres::stop`] with `export` cancels it, and no file is written.
    pub fn export(&self, export: u64, sql: String, format: Format, target: PathBuf) {
        let _ = self.requests.send(Request::Export { export, sql, format, target });
    }
    /// Commits (`commit`) or rolls back the open transaction; its cursor ends with it.
    pub fn end(&self, commit: bool) { let _ = self.requests.send(Request::End { commit }); }
    /// Stops statements `ids`: the running one through the server's cancel request, those not started before they are
    /// sent.
    pub fn stop(&self, ids: RangeInclusive<u64>) {
        if let Ok(mut window) = self.stop.lock() { window.clone_from(&ids); }
        let running = self.current.load(Ordering::SeqCst);
        if running & FETCH == 0 && ids.contains(&running) { let _ = self.cancel.send(running); }
    }
}

impl Drop for Postgres {
    fn drop(&mut self) {
        // The running statement or page is cancelled; the thread ends when its request channel closes.
        self.stop(1..=u64::MAX >> 1);
        let running = self.current.load(Ordering::SeqCst);
        if running & FETCH != 0 { let _ = self.cancel.send(running); }
    }
}

/// Tests the form's connection on a thread of its own: the server's version and whether it is encrypted, or why it
/// did not connect. The outcome arrives as [`Event::Tested`].
pub fn test(server: Server, password: Password, redshift: bool, test: u64, events: async_channel::Sender<Event>) {
    let spawned = std::thread::Builder::new().name("lenz-sql-test".into()).spawn({
        let events = events.clone();
        move || {
            let outcome = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string()).and_then(|runtime| runtime.block_on(async {
                let password = password.read(server.secret)?;
                let (client, _) = connect(&server, password.as_deref(), redshift).await?;
                let rows = client.simple_query(if redshift { "SELECT version()" } else { "SHOW server_version" }).await.map_err(|e| error(&e))?;
                let version = rows.iter().find_map(|m| match m { SimpleQueryMessage::Row(r) => r.get(0).map(str::to_owned), _ => None }).unwrap_or_default();
                let tls = if server.tls == Tls::Disable { "not encrypted" } else { "encrypted" };
                let product = if redshift { format!("Redshift {}", redshift_version(&version)) } else { format!("PostgreSQL {version}") };
                // The databases the user may choose from; a server that will not say lists none.
                let databases = client.simple_query(DATABASES).await.map(|rows| rows.iter().filter_map(|m| match m {
                    SimpleQueryMessage::Row(r) => r.get(0).map(str::to_owned),
                    _ => None,
                }).collect()).unwrap_or_default();
                Ok((format!("Connected: {product}, {tls}, read-only"), databases))
            }));
            let (outcome, databases) = match outcome {
                Ok((text, databases)) => (Ok(text), databases),
                Err(e) => (Err(e), Vec::new()),
            };
            let _ = events.send_blocking(Event::Tested { test, outcome, databases });
        }
    });
    if let Err(e) = spawned { let _ = events.send_blocking(Event::Tested { test, outcome: Err(e.to_string()), databases: Vec::new() }); }
}

/// The server's databases a user can connect to, by name: PostgreSQL's and Redshift's `pg_database` alike.
const DATABASES: &str = "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY datname";

/// Redshift's version in `SELECT version()`'s text ("… Redshift 1.0.12103"), or that text.
fn redshift_version(text: &str) -> &str {
    text.split_once("Redshift ").map_or(text, |(_, v)| v.split_whitespace().next().unwrap_or(v))
}

/// The session's backend, which a second session ends when cancel requests do not end its query.
async fn backend(client: &Client) -> i32 {
    let rows = client.simple_query("SELECT pg_backend_pid()").await.unwrap_or_default();
    rows.iter().find_map(|m| match m { SimpleQueryMessage::Row(r) => r.get(0).and_then(|p| p.parse().ok()), _ => None }).unwrap_or(0)
}

/// Ends Redshift session `pid` from a second session, when its query did not end on cancel.
async fn end_backend(server: &Server, password: Option<&str>, pid: i32) {
    if let Ok((client, _)) = connect(server, password, true).await { let _ = client.simple_query(&format!("SELECT pg_terminate_backend({pid})")).await; }
}

/// Connects to `server`, with the TLS connector its cancel requests use. Redshift takes `statement_timeout` (in
/// milliseconds) by SET, not as a startup option.
async fn connect(server: &Server, password: Option<&str>, redshift: bool) -> Result<(Client, MakeRustlsConnect), String> {
    let tls = tls(server)?;
    // Through an SSH tunnel the session reaches 127.0.0.1 at the tunnel's port; TLS still checks the server's name.
    let tunnel = match &server.ssh { Some(ssh) => Some(crate::ssh::open(ssh, &server.host, server.port)?), None => None };
    let mut config = tokio_postgres::Config::new();
    config.host(&server.host).port(tunnel.as_ref().map_or(server.port, |t| t.port)).dbname(&server.database).user(&server.user).application_name("lenz-sql")
        .connect_timeout(Duration::from_secs(10))
        .ssl_mode(if server.tls == Tls::Disable { SslMode::Disable } else { SslMode::Require });
    if tunnel.is_some() { config.hostaddr(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)); }
    if let Some(password) = password { config.password(password); }
    if let Some(timeout) = server.statement_timeout.as_ref().filter(|_| !redshift) { config.options(format!("-c statement_timeout={timeout}")); }
    let (client, connection) = config.connect(tls.clone()).await.map_err(|e| {
        let why = error(&e);
        match (server.secret, password) {
            (Secret::Keyring | Secret::Plaintext, None) => format!("{why} (no password is stored for it: Edit Connection…)"),
            _ => why,
        }
    })?;
    // The tunnel lasts as long as the session.
    tokio::spawn(async move { let _ = connection.await; drop(tunnel); });
    // The list allows digits and letters only.
    if let Some(timeout) = server.statement_timeout.as_ref().filter(|_| redshift) {
        client.batch_execute(&format!("SET statement_timeout TO {timeout}")).await.map_err(|e| error(&e))?;
    }
    Ok((client, tls))
}

/// The TLS connector for `server`'s mode: verify-full checks the certificate against the OS's trusted ones and the CA
/// file, and the host name against the certificate; require encrypts without checking. Disable never uses it.
fn tls(server: &Server) -> Result<MakeRustlsConnect, String> {
    #[expect(deprecated, reason = "ring, which builds without a C toolchain; post-quantum key exchange needs aws-lc-rs")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?;
    let verifier: Arc<dyn ServerCertVerifier> = match server.tls {
        Tls::VerifyFull => {
            let roots = match &server.ca_file {
                None => Vec::new(),
                Some(file) => CertificateDer::pem_file_iter(file).and_then(Iterator::collect::<Result<Vec<_>, _>>)
                    .map_err(|e| format!("CA file {}: {e}", file.display()))?,
            };
            Arc::new(rustls_platform_verifier::Verifier::new_with_extra_roots(roots, provider).map_err(|e| e.to_string())?)
        }
        Tls::Require | Tls::Disable => Arc::new(Unchecked(provider)),
    };
    Ok(MakeRustlsConnect::new(builder.dangerous().with_custom_certificate_verifier(verifier).with_no_client_auth()))
}

/// TLS mode require: any certificate, as libpq's `sslmode=require`; the handshake's signatures are still checked.
#[derive(Debug)]
struct Unchecked(Arc<CryptoProvider>);

impl ServerCertVerifier for Unchecked {
    fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> { self.0.signature_verification_algorithms.supported_schemes() }
}

/// The server's message with its SQLSTATE, detail and hint, or the error and its causes.
fn error(e: &tokio_postgres::Error) -> String {
    if let Some(db) = e.as_db_error() {
        let mut out = format!("{} ({})", db.message(), db.code().code());
        if let Some(detail) = db.detail() { out = format!("{out}\n{detail}"); }
        if let Some(hint) = db.hint() { out = format!("{out}\nHint: {hint}"); }
        return out;
    }
    let mut out = e.to_string();
    let mut cause = std::error::Error::source(e);
    while let Some(c) = cause {
        out = format!("{out}: {c}");
        cause = c.source();
    }
    out
}

/// `sql`'s words outside quotes and comments, in upper case; split lexically when the tokenizer refuses.
fn words(sql: &str) -> Vec<String> {
    use sqlparser::tokenizer::{Token, Tokenizer};
    match Tokenizer::new(&sqlparser::dialect::PostgreSqlDialect {}, sql).tokenize() {
        Ok(tokens) => tokens.iter().filter_map(|t| match t { Token::Word(w) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None }).collect(),
        Err(_) => sql.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| !w.is_empty()).map(str::to_ascii_uppercase).collect(),
    }
}

/// Why `sql` writes outside the database, which read-only mode refuses: `COPY … TO`, and on Redshift `UNLOAD`.
fn writes_file(sql: &str, redshift: bool) -> Option<&'static str> {
    let words = words(sql);
    match words.first().map(String::as_str) {
        Some("COPY") if words.iter().any(|w| w == "TO") => Some(WRITES_FILE),
        Some("UNLOAD") if redshift => Some(UNLOADS),
        _ => None,
    }
}

/// Whether a Redshift cursor takes `sql`: a query, by its first word. Without savepoints a DECLARE cannot be tried.
fn cursor_holds(sql: &str) -> bool { matches!(words(sql).first().map(String::as_str), Some("SELECT" | "WITH")) }

/// The connection on its thread.
struct Session {
    client: Client,
    events: async_channel::Sender<Event>,
    connection: u64,
    stop: Arc<Mutex<RangeInclusive<u64>>>,
    halt: Arc<AtomicU64>,
    current: Arc<AtomicU64>,
    /// The statement whose cursor is open, in its transaction, and its columns' types.
    open: Option<(u64, Vec<Type>)>,
    writes: bool,
    /// The write transaction, as last told to the core.
    tx: Tx,
    redshift: bool,
    /// Leaves nothing of a statement behind for the next.
    clean: bool,
    /// How to connect again after Redshift's session is ended.
    server: Server,
    password: Option<String>,
    /// The session's cancel token and backend, which the cancel task reads.
    link: Arc<Mutex<(CancelToken, i32)>>,
    /// Set by the cancel task when it ended the session.
    terminated: Arc<AtomicBool>,
}

impl Session {
    fn client(&self) -> &Client { &self.client }

    /// A cursor's DECLARE word PostgreSQL takes; Redshift documents a plain `CURSOR`.
    fn no_scroll(&self) -> &'static str { if self.redshift { "" } else { "NO SCROLL " } }

    async fn send(&self, event: Event) { let _ = self.events.send(event).await; }

    async fn fail(&mut self, statement: u64, error: String, started: Instant) {
        let error = self.restarted(error).await;
        self.send(Event::Failed { connection: self.connection, statement, error, elapsed: started.elapsed() }).await;
    }

    /// `error`, and when Stop ended Redshift's session from a second one, a new session and the note that says so.
    async fn restarted(&mut self, error: String) -> String {
        if !self.terminated.swap(false, Ordering::SeqCst) { return error; }
        self.open = None;
        if self.tx != Tx::None { self.tell(Tx::None, Some(Done::RolledBack)).await; }
        match connect(&self.server, self.password.as_deref(), true).await {
            Ok((client, _)) => {
                let pid = backend(&client).await;
                if let Ok(mut link) = self.link.lock() { *link = (client.cancel_token(), pid); }
                self.client = client;
                format!("{error}\n{RESTARTED}")
            }
            Err(e) => format!("{error}\n{RESTARTED}, but connecting failed: {e}. Disconnect, then Connect to try again"),
        }
    }

    /// Redshift has no savepoints: a read beside the open result ends its cursor first, and one beside a write
    /// transaction waits for Commit or Rollback.
    async fn alone(&mut self) -> Result<(), String> {
        if !self.redshift { return Ok(()); }
        if self.tx == Tx::Open { return Err(NO_SAVEPOINTS.into()); }
        self.end().await;
        Ok(())
    }

    async fn tell(&mut self, tx: Tx, done: Option<Done>) {
        if tx == self.tx && done.is_none() { return; }
        self.tx = tx;
        self.send(Event::Transaction { connection: self.connection, tx, done }).await;
    }

    async fn serve(&mut self, request: Request) {
        match request {
            Request::End { commit } => {
                // The cursor ends with its transaction; an aborted one only rolls back.
                self.open = None;
                let done = match self.tx {
                    Tx::Aborted if commit => Done::Failed(ABORTED.into()),
                    Tx::None => if commit { Done::Committed } else { Done::RolledBack },
                    _ => match self.client().batch_execute(if commit { "COMMIT" } else { "ROLLBACK" }).await {
                        Ok(()) if commit => Done::Committed,
                        Ok(()) => Done::RolledBack,
                        Err(e) => Done::Failed(error(&e)),
                    },
                };
                // A failed COMMIT ends the transaction too, rolled back.
                let tx = if matches!(done, Done::Failed(_)) && self.tx == Tx::Aborted { Tx::Aborted } else { Tx::None };
                self.tell(tx, Some(done)).await;
            }
            Request::Run { statement, sql } => self.run(statement, &sql).await,
            Request::Fetch { statement, fetch } => self.fetch(statement, fetch).await,
            Request::Close { statement } => if self.open.as_ref().is_some_and(|(s, _)| *s == statement) { self.end().await; },
            Request::Catalog { request } => {
                let catalog = match self.alone().await { Ok(()) => self.catalog().await.map(Arc::new), Err(e) => Err(e) };
                self.send(Event::Catalog { connection: self.connection, request, catalog }).await;
            }
            Request::Read { request, queries } => {
                let tables = match self.alone().await { Ok(()) => self.read(&queries, READ_ROWS).await, Err(e) => Err(e) };
                self.send(Event::Read { connection: self.connection, request, tables }).await;
            }
            Request::Export { export, sql, format, target } => {
                let outcome = match self.alone().await { Ok(()) => self.export(export, &sql, format, &target).await, Err(e) => Err(e) };
                let outcome = match outcome { Err(e) => Err(self.restarted(e).await), written => written };
                self.send(Event::Exported { connection: self.connection, export, outcome }).await;
            }
        }
    }

    /// Whether Stop names `id`.
    fn stopped(&self, id: u64) -> bool { self.stop.lock().is_ok_and(|w| w.contains(&id)) }

    /// A whole-result export: in a read-only transaction of its own, or under a savepoint in the open cursor's, rolled
    /// back so the transaction keeps none of its locks.
    async fn export(&self, export: u64, sql: &str, format: Format, target: &Path) -> Result<usize, String> {
        if let Some(why) = writes_file(sql, self.redshift) { return Err(why.into()); }
        self.current.store(export, Ordering::SeqCst);
        if self.stopped(export) {
            self.current.store(0, Ordering::SeqCst);
            return Err(CANCELED.into());
        }
        if self.tx == Tx::Aborted { return Err(ABORTED.into()); }
        let (begin, ok, failed) = if self.open.is_some() || self.tx == Tx::Open {
            ("SAVEPOINT lenz_export", "ROLLBACK TO SAVEPOINT lenz_export; RELEASE SAVEPOINT lenz_export", "ROLLBACK TO SAVEPOINT lenz_export")
        } else {
            ("BEGIN READ ONLY", "COMMIT", "ROLLBACK")
        };
        let written = match self.client().batch_execute(begin).await {
            Ok(()) => self.export_rows(export, sql, format, target).await,
            Err(e) => Err(error(&e)),
        };
        self.current.store(0, Ordering::SeqCst);
        let _ = self.client().batch_execute(if written.is_ok() { ok } else { failed }).await;
        written
    }

    /// Writes `sql`'s rows to `target` through a temporary file, removed when this fails.
    async fn export_rows(&self, export: u64, sql: &str, format: Format, target: &Path) -> Result<usize, String> {
        let client = self.client();
        // Exactly one statement: the extended protocol refuses more.
        let prepared = client.prepare(sql).await.map_err(|e| error(&e))?;
        let names: Vec<String> = prepared.columns().iter().map(|c| c.name().to_owned()).collect();
        let types: Vec<Type> = prepared.columns().iter().map(|c| c.type_().clone()).collect();
        let (pending, file) = export::Pending::create(target).map_err(|e| e.to_string())?;
        let mut writer = export::Writer::new(file, format, &names, &export::table_for(target)).map_err(|e| e.to_string())?;
        let mut write = |messages: Vec<SimpleQueryMessage>| -> Result<usize, String> {
            let mut n = 0;
            for message in messages {
                let SimpleQueryMessage::Row(row) = message else { continue };
                let values: Vec<Value> = (0..row.len()).map(|i| value(row.get(i), types.get(i))).collect();
                writer.row(&values).map_err(|e| e.to_string())?;
                n += 1;
            }
            Ok(n)
        };
        let cursor = !self.redshift || cursor_holds(sql);
        if cursor && !self.redshift { client.batch_execute("SAVEPOINT lenz_declare").await.map_err(|e| error(&e))?; }
        let declared = if cursor { client.batch_execute(&format!("DECLARE {EXPORT_CURSOR} {}CURSOR FOR {sql}", self.no_scroll())).await.map(|()| true) } else { Ok(false) };
        match declared {
            Ok(true) => {
                loop {
                    // Between pages no query runs for the cancel request to end.
                    if self.stopped(export) { return Err(CANCELED.into()); }
                    let page = client.simple_query(&format!("FETCH FORWARD {EXPORT_PAGE} FROM {EXPORT_CURSOR}")).await.map_err(|e| error(&e))?;
                    if write(page)? < EXPORT_PAGE { break; }
                }
                // A savepoint's release keeps its cursors open.
                client.batch_execute(&format!("CLOSE {EXPORT_CURSOR}")).await.map_err(|e| error(&e))?;
            }
            // Not a query a cursor holds (SHOW, EXPLAIN, …): it runs as itself, its rows together.
            Ok(false) => { write(client.simple_query(sql).await.map_err(|e| error(&e))?)?; }
            Err(e) if !self.redshift && e.code() == Some(&tokio_postgres::error::SqlState::SYNTAX_ERROR) => {
                client.batch_execute("ROLLBACK TO SAVEPOINT lenz_declare").await.map_err(|e| error(&e))?;
                write(client.simple_query(sql).await.map_err(|e| error(&e))?)?;
            }
            Err(e) => return Err(error(&e)),
        }
        let (n, file) = writer.finish().map_err(|e| e.to_string())?;
        pending.keep(file).map_err(|e| e.to_string())?;
        Ok(n)
    }

    /// Ends the open cursor: with its read-only transaction, or alone in a write transaction. Its result keeps the
    /// rows fetched.
    async fn end(&mut self) {
        if self.open.take().is_none() { return; }
        let sql = match self.tx {
            _ if !self.writes => "COMMIT".to_owned(),
            Tx::Open => format!("CLOSE {CURSOR}"),
            // An aborted transaction keeps it until Rollback.
            Tx::Aborted | Tx::None => return,
        };
        let _ = self.client().batch_execute(&sql).await;
        self.wash().await;
    }

    /// Ends what a statement left in the session: settings, advisory locks, prepared statements and temporary tables.
    async fn wash(&self) {
        if !self.clean || self.open.is_some() { return; }
        // Redshift has no DISCARD; what an agent may send it leaves settings at most.
        let sql = if self.redshift { "RESET ALL" } else { "DISCARD ALL" };
        let _ = self.client().batch_execute(sql).await;
        if let Some(timeout) = self.server.statement_timeout.as_ref().filter(|_| self.redshift) {
            let _ = self.client().batch_execute(&format!("SET statement_timeout TO {timeout}")).await;
        }
    }

    /// In write mode after a server error: the transaction is aborted until Rollback.
    async fn aborted(&mut self) {
        if self.writes && self.tx == Tx::Open { self.tell(Tx::Aborted, None).await; }
    }

    async fn run(&mut self, statement: u64, sql: &str) {
        let started = Instant::now();
        self.end().await;
        if let Some(why) = writes_file(sql, self.redshift).filter(|_| !self.writes) { return self.fail(statement, why.into(), started).await; }
        self.current.store(statement, Ordering::SeqCst);
        if self.stop.lock().is_ok_and(|w| w.contains(&statement)) {
            self.current.store(0, Ordering::SeqCst);
            return self.fail(statement, CANCELED.into(), started).await;
        }
        if self.writes && self.tx == Tx::None {
            if let Err(e) = self.client().batch_execute("BEGIN").await {
                self.current.store(0, Ordering::SeqCst);
                return self.fail(statement, error(&e), started).await;
            }
            self.tell(Tx::Open, None).await;
        }
        let outcome = self.first_page(sql).await;
        self.current.store(0, Ordering::SeqCst);
        match outcome {
            Ok((columns, types, rows, more, changes)) => {
                if more { self.open = Some((statement, types)); } else if !self.writes { let _ = self.client().batch_execute("COMMIT").await; self.wash().await; }
                self.send(Event::Page { connection: self.connection, statement, columns: Some(columns), rows, more, changes, elapsed: started.elapsed() }).await;
            }
            Err(e) if self.writes => {
                self.aborted().await;
                self.fail(statement, e, started).await;
            }
            Err(e) => {
                let _ = self.client().batch_execute("ROLLBACK").await;
                self.wash().await;
                self.fail(statement, e, started).await;
            }
        }
    }

    /// Runs `sql`, in a new read-only transaction unless writes are allowed (then in the open write transaction): its
    /// columns, their types, the first page and whether more remain, or the rows changed by a statement without
    /// columns. The transaction stays open when more remain.
    async fn first_page(&self, sql: &str) -> Result<(Vec<Column>, Vec<Type>, Vec<Vec<Value>>, bool, Option<u64>), String> {
        let client = self.client();
        if !self.writes { client.batch_execute("BEGIN READ ONLY").await.map_err(|e| error(&e))?; }
        // Exactly one statement: the extended protocol refuses more.
        let prepared = client.prepare(sql).await.map_err(|e| error(&e))?;
        let columns: Vec<Column> = prepared.columns().iter().map(|c| Column { name: c.name().to_owned(), declared: Some(c.type_().name().to_owned()) }).collect();
        let types: Vec<Type> = prepared.columns().iter().map(|c| c.type_().clone()).collect();
        if !columns.is_empty() && (!self.redshift || cursor_holds(sql)) {
            // Its own message: a batch that does not parse runs none of its statements.
            if !self.redshift { client.batch_execute("SAVEPOINT lenz_declare").await.map_err(|e| error(&e))?; }
            // A write transaction keeps no savepoint behind: released, the cursor stays.
            let release = || async {
                if self.writes && !self.redshift { client.batch_execute("RELEASE SAVEPOINT lenz_declare").await.map_err(|e| error(&e)) } else { Ok(()) }
            };
            match client.batch_execute(&format!("DECLARE {CURSOR} {}CURSOR FOR {sql}", self.no_scroll())).await {
                Ok(()) => {
                    release().await?;
                    let (rows, more) = self.page(&types).await?;
                    // Read to its end, the cursor closes; read-only, its transaction ends with it.
                    if !more && self.writes { client.batch_execute(&format!("CLOSE {CURSOR}")).await.map_err(|e| error(&e))?; }
                    return Ok((columns, types, rows, more, None));
                }
                // Not a query a cursor holds (SHOW, EXPLAIN, UPDATE … RETURNING, a WITH that writes): it runs as
                // itself below.
                Err(e) if e.code().is_some_and(|c| [tokio_postgres::error::SqlState::SYNTAX_ERROR, tokio_postgres::error::SqlState::FEATURE_NOT_SUPPORTED].contains(c)) => {
                    if self.redshift {
                        // Without a savepoint the failed DECLARE aborted the transaction: read-only, the statement runs
                        // in a new one; a write transaction stays aborted.
                        if self.writes { return Err(error(&e)); }
                        client.batch_execute("ROLLBACK; BEGIN READ ONLY").await.map_err(|e| error(&e))?;
                    } else {
                        client.batch_execute("ROLLBACK TO SAVEPOINT lenz_declare").await.map_err(|e| error(&e))?;
                        release().await?;
                    }
                }
                Err(e) => return Err(error(&e)),
            }
        }
        let mut rows = Vec::new();
        let mut changes = None;
        for message in client.simple_query(sql).await.map_err(|e| error(&e))? {
            match message {
                SimpleQueryMessage::Row(row) => rows.push((0..row.len()).map(|i| value(row.get(i), types.get(i))).collect()),
                SimpleQueryMessage::CommandComplete(n) => changes = Some(n),
                _ => {}
            }
        }
        Ok((columns, types, rows, false, if prepared.columns().is_empty() { changes } else { None }))
    }

    /// The next page from the open cursor, and whether more remain.
    async fn page(&self, types: &[Type]) -> Result<(Vec<Vec<Value>>, bool), String> {
        let messages = self.client().simple_query(&format!("FETCH FORWARD {PAGE} FROM {CURSOR}")).await.map_err(|e| error(&e))?;
        let rows: Vec<Vec<Value>> = messages.iter().filter_map(|m| match m {
            SimpleQueryMessage::Row(row) => Some((0..row.len()).map(|i| value(row.get(i), types.get(i))).collect()),
            _ => None,
        }).collect();
        let more = rows.len() == PAGE;
        Ok((rows, more))
    }

    async fn fetch(&mut self, statement: u64, fetch: u64) {
        let started = Instant::now();
        let Some((_, types)) = self.open.as_ref().filter(|(s, _)| *s == statement) else {
            return self.fail(statement, ONE_CURSOR.into(), started).await;
        };
        let types = types.clone();
        self.current.store(fetch | FETCH, Ordering::SeqCst);
        let page = if self.halt.load(Ordering::SeqCst) == fetch { Err(CANCELED.to_owned()) } else { self.page(&types).await };
        self.current.store(0, Ordering::SeqCst);
        match page {
            Ok((rows, more)) => {
                if !more { self.end().await; }
                self.send(Event::Page { connection: self.connection, statement, columns: None, rows, more, changes: None, elapsed: started.elapsed() }).await;
            }
            Err(e) if self.writes => {
                self.open = None;
                self.aborted().await;
                self.fail(statement, e, started).await;
            }
            Err(e) => {
                self.open = None;
                let _ = self.client().batch_execute("ROLLBACK").await;
                self.wash().await;
                self.fail(statement, e, started).await;
            }
        }
    }

    /// Each query's rows as PostgreSQL prints them, in one read-only transaction (a savepoint in the open cursor's or
    /// write transaction, rolled back so its locks go). More than `most` rows of a query fail the read.
    async fn read(&self, queries: &[String], most: usize) -> Result<Vec<Table>, String> {
        let client = self.client();
        if self.tx == Tx::Aborted { return Err(ABORTED.into()); }
        // As the catalog's: rolled back even when it read, so the open transaction keeps none of its locks.
        let (begin, ok, failed) = if self.open.is_some() || self.tx == Tx::Open {
            ("SAVEPOINT lenz_read", "ROLLBACK TO SAVEPOINT lenz_read; RELEASE SAVEPOINT lenz_read", "ROLLBACK TO SAVEPOINT lenz_read")
        } else {
            ("BEGIN READ ONLY", "COMMIT", "ROLLBACK")
        };
        client.batch_execute(begin).await.map_err(|e| error(&e))?;
        let mut tables = Vec::with_capacity(queries.len());
        let mut outcome = Ok(());
        for sql in queries {
            match client.simple_query(sql).await {
                Ok(messages) => {
                    let table: Table = messages.into_iter().filter_map(|m| match m {
                        SimpleQueryMessage::Row(r) => Some((0..r.len()).map(|i| r.get(i).map(str::to_owned)).collect()),
                        _ => None,
                    }).collect();
                    if table.len() > most { outcome = Err(format!("The schema has more than {most} rows to compare")); break; }
                    tables.push(table);
                }
                Err(e) => { outcome = Err(error(&e)); break; }
            }
        }
        let _ = client.batch_execute(if outcome.is_ok() { ok } else { failed }).await;
        outcome.map(|()| tables)
    }

    /// The schema's relations and functions from the catalog, read-only; inside the open cursor's or write
    /// transaction when one is open, so it stays, under a savepoint rolled back so that transaction keeps none of the
    /// read's locks (a released one would hold them until it ends).
    async fn catalog(&self) -> Result<Catalog, String> {
        if self.redshift { return Ok(redshift_catalog(&self.read(&redshift_catalog_queries(), usize::MAX).await?)); }
        let query = &catalog_query();
        let client = self.client();
        if self.tx == Tx::Aborted { return Err(ABORTED.into()); }
        let (begin, ok, failed) = if self.open.is_some() || self.tx == Tx::Open {
            ("SAVEPOINT lenz_catalog", "ROLLBACK TO SAVEPOINT lenz_catalog; RELEASE SAVEPOINT lenz_catalog", "ROLLBACK TO SAVEPOINT lenz_catalog")
        } else {
            ("BEGIN READ ONLY", "COMMIT", "ROLLBACK")
        };
        client.batch_execute(begin).await.map_err(|e| error(&e))?;
        let read = client.simple_query(query).await;
        let _ = client.batch_execute(if read.is_ok() { ok } else { failed }).await;
        let text = read.map_err(|e| error(&e))?.into_iter().find_map(|m| match m { SimpleQueryMessage::Row(r) => r.get(0).map(str::to_owned), _ => None }).unwrap_or_default();
        serde_json::from_str(&text).map_err(|_| "PostgreSQL returned an unreadable catalog".to_owned())
    }
}

/// Redshift's relations and their columns, then its functions, from its `SVV_*` views.
fn redshift_catalog_queries() -> Vec<String> {
    vec![
        format!("SELECT quote_ident(schema_name) || '.' || quote_ident(table_name), table_type FROM svv_all_tables WHERE database_name = current_database() \
            AND {} ORDER BY schema_name, table_name", redshift_schemas("schema_name")),
        format!("WITH r AS (SELECT schema_name, table_name FROM svv_all_tables WHERE database_name = current_database() AND {}) \
            SELECT quote_ident(c.schema_name) || '.' || quote_ident(c.table_name), \
            quote_ident(c.column_name), {REDSHIFT_TYPE} FROM svv_all_columns c JOIN r ON r.schema_name = c.schema_name AND r.table_name = c.table_name \
            WHERE c.database_name = current_database() ORDER BY c.schema_name, c.table_name, c.ordinal_position", redshift_schemas("schema_name")),
        format!("SELECT quote_ident(schema_name) || '.' || quote_ident(function_name), argument_type, result_type FROM svv_redshift_functions \
            WHERE database_name = current_database() AND {} ORDER BY schema_name, function_name, argument_type", redshift_schemas("schema_name")),
    ]
}

/// The catalog from the rows of [`redshift_catalog_queries`].
fn redshift_catalog(tables: &[Table]) -> Catalog {
    use code_core::sql_metadata::{Column, Function, Relation};
    let cell = |row: &[Option<String>], i: usize| row.get(i).cloned().flatten().unwrap_or_default();
    let [relations, columns, functions] = [0, 1, 2].map(|i| tables.get(i).map_or(&[][..], Vec::as_slice));
    let mut catalog = Catalog {
        relations: relations.iter().map(|r| Relation { name: cell(r, 0), columns: Vec::new(), view: cell(r, 1) == "VIEW" }).collect(),
        functions: functions.iter().map(|r| Function { name: cell(r, 0), arguments: cell(r, 1), result: cell(r, 2) }).collect(),
        file: None,
    };
    let at: std::collections::HashMap<String, usize> = catalog.relations.iter().enumerate().map(|(i, r)| (r.name.clone(), i)).collect();
    for row in columns {
        if let Some(r) = at.get(&cell(row, 0)).and_then(|&i| catalog.relations.get_mut(i)) { r.columns.push(Column { name: cell(row, 1), data_type: cell(row, 2) }); }
    }
    catalog
}

/// The catalog query Lenz Code reads PostgreSQL's schema with, without its own transaction, settings and limit.
fn catalog_query() -> String {
    let query = code_core::sql_metadata::POSTGRES_QUERY;
    let start = query.find("WITH rels").unwrap_or(0);
    let end = query.rfind("COMMIT;").unwrap_or(query.len());
    query.get(start..end).unwrap_or(query).trim().trim_end_matches(';').replace(" LIMIT 513", "")
}

/// A value from its text form, typed by its column: whole numbers and floats as numbers, `numeric` as an exact
/// number in its printed digits, `bytea` as bytes, the rest as PostgreSQL prints it.
fn value(text: Option<&str>, ty: Option<&Type>) -> Value {
    let Some(text) = text else { return Value::Null };
    let text_value = || Value::Text(text.to_owned());
    let is = |types: &[Type]| ty.is_some_and(|t| types.contains(t));
    if is(&[Type::INT2, Type::INT4, Type::INT8, Type::OID]) { return text.parse().map_or_else(|_| text_value(), Value::Integer); }
    if is(&[Type::FLOAT4, Type::FLOAT8]) { return text.parse().map_or_else(|_| text_value(), Value::Real); }
    if is(&[Type::NUMERIC]) { return Value::Decimal(text.to_owned()); }
    if is(&[Type::BOOL]) { return Value::Boolean(text == "t"); }
    if is(&[Type::BYTEA]) { return text.strip_prefix("\\x").and_then(hex).map_or_else(text_value, Value::Blob); }
    text_value()
}

fn hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) { return None; }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
pub(crate) mod tests;
