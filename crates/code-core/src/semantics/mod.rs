//! Semantic providers: language servers launched off the UI thread when a relevant source opens, keyed by
//! provider and resolved workspace root, kept in sync with the documents the reader shows, and asked for
//! definitions. Every server event re-enters the session as a completion tagged with its server session, so
//! replies from a replaced or stopped server are ignored.

pub mod diagnostics;
pub mod erb;
pub mod hierarchy;
pub mod hover;
pub mod lsp;
pub mod java;
pub mod java_debug;
pub mod maven;
pub mod python;
pub mod runtime;
pub mod provider;
pub mod installer;
pub mod shell;

use std::{
    collections::{HashMap, VecDeque},
    io::BufReader,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
};

use serde_json::{Value, json};

use crate::{decor::{Decor, Legend}, document::Document, run_config::environment, session::Completion};
use lsp::Encoding;
use provider::{Chosen, Launch, PROVIDERS, Provider, Settings};

/// What the reader's clock says now; tests drive it.
pub type Clock = Arc<dyn Fn() -> std::time::Instant + Send + Sync>;

/// How long a server with no open documents and nothing pending stays warm before it is stopped.
pub const IDLE: std::time::Duration = std::time::Duration::from_secs(600);
/// Usages and symbols kept at most (the panel's limit).
pub const USAGE_LIMIT: usize = crate::search::RESULT_LIMIT;
/// Usages a type-hierarchy level reads at most (and children it shows).
pub const TYPE_LEVEL_LIMIT: usize = 200;

/// What the reader asks a provider.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// The definition at a position (also for a peek).
    Definition,
    /// Every reference to the symbol at a position, its declaration excluded.
    Usages,
    /// Workspace symbols matching a query.
    Symbols,
    /// One document's symbols, nested.
    FileSymbols,
    /// The implementations of the trait, interface or abstract member at a position.
    Implementation,
    /// The definition of the type of the symbol at a position.
    TypeDefinition,
    /// The call-hierarchy item at a position (the root of a hierarchy).
    PrepareCallHierarchy,
    /// The callers of a call-hierarchy item.
    IncomingCalls,
    /// What a call-hierarchy item calls.
    OutgoingCalls,
    /// The type-hierarchy item at a position (the root of a hierarchy from the server).
    PrepareTypeHierarchy,
    /// A type-hierarchy item's supertypes.
    Supertypes,
    /// A type-hierarchy item's subtypes.
    Subtypes,
    /// Usages of a type, its declaration included: a level of a type hierarchy built from syntax.
    TypeUsages,
    /// Documentation of the symbol at a position.
    Hover,
    /// The occurrences in its document of the symbol at a position.
    Highlight,
    /// Suggestions for the name being typed at a position.
    Completion,
    /// The rest of one accepted suggestion (its import edits): asked about the item itself, in the completion lane.
    ResolveCompletion,
    /// The documentation of the suggestion being browsed: asked about the item itself, in its own lane.
    DescribeCompletion,
    /// The signatures of the call around a position, with its active parameter.
    SignatureHelp,
    /// The fixes and refactorings offered at a position, given the diagnostics there.
    CodeAction,
    /// Edits that format a whole document, with the file's indentation as options.
    Formatting,
    /// The `source.organizeImports` actions for a document.
    OrganizeImports,
    /// A workspace edit renaming the symbol at the caret.
    Rename,
    /// What the server inserts at a position after a typed character (its provider's `auto_insert` request). Not in
    /// [`Question::ALL`]: no protocol capability declares it, so only a server that has it lists it as offered.
    AutoInsert,
    /// The edits a server makes after Enter (`textDocument/onTypeFormatting` with `\n`): Ruby LSP closes the block
    /// just opened with `end`. Asked only of providers that allow it ([`provider::Provider::formats_on_enter`]).
    OnTypeFormatting,
}

/// Which of a server's requests a question replaces: each lane has at most one pending, so a background question
/// (documentation on a pointer rest, occurrences at the caret, a hierarchy level) never cancels the user's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lane {
    Foreground,
    Hover,
    Highlight,
    Hierarchy,
    /// Suggestions while typing: never cancelled by documentation or the user's navigation.
    Completion,
    /// The browsed suggestion's documentation: replaced as the selection moves, never cancelling the suggestions.
    CompletionDetail,
    /// Parameter information for the call at the caret.
    Signature,
    /// The quick fixes offered at the caret.
    CodeAction,
    /// Formatting or organizing a document's imports, explicitly or before a save.
    Format,
    /// An explicit rename request, independent of other semantic work.
    Rename,
    /// Text inserted after a typed character (a closing tag): never cancelled by completion or documentation.
    AutoInsert,
    /// A program's debugger, by the request that opened it: each program's is its own.
    Debugger(u64),
}

impl Question {
    fn method(self) -> &'static str {
        match self {
            Question::Definition => "textDocument/definition",
            Question::Usages => "textDocument/references",
            Question::Symbols => "workspace/symbol",
            Question::FileSymbols => "textDocument/documentSymbol",
            Question::Implementation => "textDocument/implementation",
            Question::TypeDefinition => "textDocument/typeDefinition",
            Question::PrepareCallHierarchy => "textDocument/prepareCallHierarchy",
            Question::IncomingCalls => "callHierarchy/incomingCalls",
            Question::OutgoingCalls => "callHierarchy/outgoingCalls",
            Question::PrepareTypeHierarchy => "textDocument/prepareTypeHierarchy",
            Question::Supertypes => "typeHierarchy/supertypes",
            Question::Subtypes => "typeHierarchy/subtypes",
            Question::TypeUsages => "textDocument/references",
            Question::Hover => "textDocument/hover",
            Question::Highlight => "textDocument/documentHighlight",
            Question::Completion => "textDocument/completion",
            Question::ResolveCompletion | Question::DescribeCompletion => "completionItem/resolve",
            Question::SignatureHelp => "textDocument/signatureHelp",
            Question::CodeAction | Question::OrganizeImports => "textDocument/codeAction",
            Question::Formatting => "textDocument/formatting",
            Question::Rename => "textDocument/rename",
            // Its provider's own request (see `ask_with`).
            Question::AutoInsert => "",
            Question::OnTypeFormatting => "textDocument/onTypeFormatting",
        }
    }

    fn capability(self) -> &'static str {
        match self {
            Question::Definition => "definitionProvider",
            Question::Usages => "referencesProvider",
            Question::Symbols => "workspaceSymbolProvider",
            Question::FileSymbols => "documentSymbolProvider",
            Question::Implementation => "implementationProvider",
            Question::TypeDefinition => "typeDefinitionProvider",
            Question::PrepareCallHierarchy | Question::IncomingCalls | Question::OutgoingCalls => "callHierarchyProvider",
            Question::PrepareTypeHierarchy | Question::Supertypes | Question::Subtypes => "typeHierarchyProvider",
            Question::TypeUsages => "referencesProvider",
            Question::Hover => "hoverProvider",
            Question::Highlight => "documentHighlightProvider",
            Question::Completion | Question::ResolveCompletion | Question::DescribeCompletion => "completionProvider",
            Question::SignatureHelp => "signatureHelpProvider",
            Question::CodeAction | Question::OrganizeImports => "codeActionProvider",
            Question::Formatting => "documentFormattingProvider",
            Question::Rename => "renameProvider",
            // No protocol capability: its provider declares it (see `supports`).
            Question::AutoInsert => "",
            Question::OnTypeFormatting => "documentOnTypeFormattingProvider",
        }
    }

    /// What it finds, for messages.
    pub fn noun(self) -> &'static str {
        match self {
            Question::Definition => "definitions",
            Question::Usages => "usages",
            Question::Symbols => "workspace symbols",
            Question::FileSymbols => "file symbols",
            Question::Implementation => "implementations",
            Question::TypeDefinition => "type definitions",
            Question::PrepareCallHierarchy | Question::IncomingCalls | Question::OutgoingCalls => "call hierarchy",
            Question::PrepareTypeHierarchy | Question::Supertypes | Question::Subtypes => "type hierarchy",
            Question::TypeUsages => "usages",
            Question::Hover => "documentation",
            Question::Highlight => "occurrence highlighting",
            Question::Completion => "completion",
            Question::ResolveCompletion => "completion details",
            Question::DescribeCompletion => "suggestion documentation",
            Question::SignatureHelp => "parameter information",
            Question::CodeAction => "quick fixes",
            Question::Formatting => "formatting",
            Question::OrganizeImports => "organize imports",
            Question::Rename => "symbol rename",
            Question::AutoInsert => "automatic closing tags",
            Question::OnTypeFormatting => "formatting on Enter",
        }
    }

    /// The lane its request goes in.
    pub fn lane(self) -> Lane {
        match self {
            Question::Hover => Lane::Hover,
            Question::Highlight => Lane::Highlight,
            Question::Completion | Question::ResolveCompletion => Lane::Completion,
            Question::DescribeCompletion => Lane::CompletionDetail,
            Question::SignatureHelp => Lane::Signature,
            Question::CodeAction => Lane::CodeAction,
            Question::Formatting | Question::OrganizeImports => Lane::Format,
            Question::Rename => Lane::Rename,
            // Both insert after a typed character, fenced to the same caret: one is pending at a time.
            Question::AutoInsert | Question::OnTypeFormatting => Lane::AutoInsert,
            // A hierarchy's root is the user's own request; its levels load in the background.
            Question::IncomingCalls | Question::OutgoingCalls | Question::Supertypes | Question::Subtypes | Question::TypeUsages => Lane::Hierarchy,
            Question::Definition | Question::Usages | Question::Symbols | Question::FileSymbols | Question::Implementation | Question::TypeDefinition | Question::PrepareCallHierarchy | Question::PrepareTypeHierarchy => Lane::Foreground,
        }
    }

    /// Every question, for capability views.
    pub const ALL: [Question; 22] = [
        Question::Definition,
        Question::Usages,
        Question::Symbols,
        Question::FileSymbols,
        Question::Implementation,
        Question::TypeDefinition,
        Question::PrepareCallHierarchy,
        Question::IncomingCalls,
        Question::OutgoingCalls,
        Question::Hover,
        Question::Highlight,
        Question::PrepareTypeHierarchy,
        Question::Supertypes,
        Question::Subtypes,
        Question::TypeUsages,
        Question::Completion,
        Question::SignatureHelp,
        Question::CodeAction,
        Question::Formatting,
        Question::OrganizeImports,
        Question::Rename,
        Question::OnTypeFormatting,
    ];
}

/// Servers that may be starting (launched, not yet initialized) at once; more wait their turn. Not a cap on
/// running servers.
pub const MAX_STARTING: usize = 2;
/// Messages queued for a server's input at most; a server that stops reading is reported, never waited for.
pub const OUTBOX: usize = 1024;
/// Historical source payload awaiting a completed writer flush, per server. Desired live documents and
/// the last written snapshots are separate owners; serialization scratch belongs to the writer alone.
const TEXT_FRAMES: usize = 3;
const TEXT_BYTES: usize = 3 * crate::document::LARGE_BYTES;
/// How long a stopping server gets to exit after `shutdown`/`exit` before its process group is killed.
pub const STOP_GRACE: std::time::Duration = std::time::Duration::from_secs(3);
/// After initializing, a server without a readiness status (progress reports do not say the workspace is
/// loaded) may still be loading it for about this long: its answers meanwhile are marked possibly incomplete.
pub const UNREPORTED_WARMUP: std::time::Duration = std::time::Duration::from_secs(10);
/// How long a ready server may index again (servers do briefly for each opened file) before the status bar says so.
pub const REINDEX_QUIET: std::time::Duration = std::time::Duration::from_secs(1);
/// Ticks (see `session::TICK`) questions wait for a sync barrier's answer before the text counts as applied.
const SETTLE_TICKS: u8 = 2;
/// Definition targets kept at most.
pub const TARGET_LIMIT: usize = 200;
/// How long a server may take to answer `initialize` before it is given up on (its startup slot freed).
/// How the status of a template none of whose embedded languages can be mapped begins (the reason follows).
pub const UNMAPPED_TEMPLATE: &str = "not used for this template";
pub const START_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// A server: which provider, for which workspace root, launched how.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub provider: usize,
    pub root: PathBuf,
    pub launch: Launch,
}

/// What a provider is doing for a workspace, as the user is told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Finding the workspace root, or waiting for a free startup slot.
    Queued,
    /// Checking the executable, launching and initializing it.
    Starting,
    /// Initialized; still loading or indexing (what it reports, if anything).
    Indexing(String),
    /// Initialized and reporting no work in progress.
    Ready,
    /// Not installed, unusable, or no workspace: with setup guidance.
    Missing(String),
    /// Stopped by itself, or unusable after start; never restarted automatically.
    Failed(String),
    /// Turned off for this folder by the user.
    Disabled,
    /// Not started: it runs the project's code (what it would run, as [`provider::Provider::runs`] says it), and the
    /// folder is not trusted (Restricted mode).
    Restricted(&'static str),
}

/// A file a server checks for syntax only, because it is outside the server's build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outside {
    /// The server's own words.
    pub message: String,
    /// In no project at all, rather than outside the project's source folders.
    pub no_project: bool,
}

/// A provider's state for one workspace, for presentation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderView {
    pub name: &'static str,
    pub root: Option<PathBuf>,
    pub status: Status,
    /// The version it reported, and whether it is one the reader was tested with.
    pub version: Option<String>,
    pub untested: bool,
    pub limits: &'static str,
    /// Resident memory of the server and, separately, of the helpers in its process group, when last sampled.
    pub memory: Option<(u64, u64)>,
    /// What it offers, once initialized (empty until then).
    pub supports: Vec<Question>,
    /// The last error it logged or showed (`window/logMessage`, `window/showMessage`); it may keep working.
    pub error: Option<String>,
    /// The project environment it analyses with (Pyright's Python environment), once checked at launch; `Err`: it
    /// was not started because that environment is missing (the reason is its status).
    pub environment: Option<Result<String, String>>,
    /// Indexing again after being ready, for less than [`REINDEX_QUIET`]: the status bar still says ready.
    pub quiet: bool,
}

impl ProviderView {
    /// Short, persistent status control; full errors and recovery actions live in the status dialog.
    pub fn status_label(&self) -> String {
        match &self.status {
            Status::Queued => "LSP waiting",
            Status::Starting => "LSP starting",
            Status::Indexing(_) if self.quiet => "LSP ready",
            Status::Indexing(what) if !what.is_empty() => return format!("LSP indexing {what}"),
            Status::Indexing(_) => "LSP indexing",
            Status::Ready => "LSP ready",
            Status::Missing(_) => "LSP unavailable",
            Status::Failed(_) => "LSP stopped",
            Status::Disabled => "LSP off",
            Status::Restricted(_) => "LSP off until trusted",
        }.to_owned()
    }

    /// Whether it offers `question` (false until it has initialized).
    pub fn offers(&self, question: Question) -> bool {
        self.supports.contains(&question)
    }

    /// One line for a status bar.
    pub fn summary(&self) -> String {
        let state = match &self.status {
            Status::Queued => "waiting to start".to_string(),
            Status::Starting => "starting…".to_string(),
            Status::Indexing(what) => format!("indexing: {what}"),
            Status::Ready => "ready".to_string(),
            Status::Missing(why) => format!("unavailable: {why}"),
            Status::Failed(why) => format!("stopped: {why}"),
            Status::Disabled => "disabled for this folder".to_string(),
            Status::Restricted(_) => provider::RESTRICTED.to_lowercase(),
        };
        let untested = match (&self.version, self.untested) {
            (Some(v), true) => format!(" (untested version {v})"),
            (None, true) => " (version unknown: untested)".to_string(),
            _ => String::new(),
        };
        let mib = |b: u64| b >> 20;
        let memory = match self.memory {
            Some((server, 0)) => format!(", {} MiB", mib(server)),
            Some((server, helpers)) => format!(", {} MiB + {} MiB helpers", mib(server), mib(helpers)),
            None => String::new(),
        };
        format!("{}{untested}: {state}{memory}", self.name)
    }
}

/// The name of the file that `uri` stands for: its path's last segment, without a query. A class's (`Thread$State.class`)
/// is that of its Java source, whose text and lines the server gives.
pub(crate) fn virtual_name(uri: &str) -> String {
    let path = uri.split(['?', '#']).next().unwrap_or_default();
    let name = path.rsplit('/').next().unwrap_or_default();
    let Some(class) = name.strip_suffix(".class") else { return name.to_owned() };
    format!("{}.java", class.split('$').next().filter(|outer| !outer.is_empty()).unwrap_or(class))
}

/// A target a provider named outside the file system: its opaque URI, kept with the provider and server
/// session that produced it (meaningless to any other).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualSource {
    pub uri: Arc<str>,
    pub provider: &'static str,
    pub session: u64,
}

impl VirtualSource {
    /// Why it cannot be shown when its provider has no retrieval method the reader implements. The reader never
    /// guesses commands or fetches arbitrary schemes.
    pub fn unavailable(&self) -> String {
        format!("{} offers no documented way for the reader to show {}", self.provider, self.uri)
    }

    /// The name of the file it stands for, for titles and language detection.
    pub fn name(&self) -> String { virtual_name(&self.uri) }

    /// Whether `provider` implements retrieving it.
    pub fn retrievable(&self) -> bool {
        PROVIDERS.iter().any(|p| p.name == self.provider && p.virtual_contents.is_some())
    }
}

/// A target outside the file system, with the range the provider named in it.
#[derive(Clone, Debug)]
pub struct VirtualTarget {
    pub source: VirtualSource,
    pub range: Value,
}

/// Server events, delivered through the session's completion channel.
/// A workspace root and the provider serving it.
type Served = (usize, PathBuf);

pub enum Event {
    /// The workspace root for sources in `dir` by provider `provider`'s rules (or the override), or none.
    /// `provider` is the language's; `serve` the provider serving `root` ([`provider::serving`]).
    /// `real`: the root with its links resolved, which folder trust is decided on; `trusted`: where the project's own
    /// programs may be found for it ([`provider::trusted_bound`]; `None`: not trusted).
    Resolved { root_epoch: u64, provider: usize, dir: PathBuf, root: Option<PathBuf>, serve: usize, real: Option<PathBuf>, trusted: Option<PathBuf> },
    /// The server would run the project's own code (`runs` says what) in a folder that is not trusted: `held`, it was
    /// not started (its executable was found); else it runs without that program.
    Restricted { session: u64, runs: &'static str, held: bool },
    /// The executable answered `--version` (or could not be run).
    Detected { session: u64, version: Result<String, String> },
    /// The project environment it analyses with, as Server Details says it, or why it must not start with it
    /// ([`provider::Provider::environment`]).
    Environment { session: u64, line: Result<String, String> },
    Message { session: u64, message: Value },
    /// The answer to decoration request `id` (`failed`: an error), as its bytes: decoded off the UI thread.
    Decoration { session: u64, id: i64, failed: bool, body: Vec<u8> },
    Exited { session: u64, reason: String },
    /// A complete text frame was flushed before the writer advanced to the following message.
    Written { session: u64, token: u64 },
    /// [`START_TIMEOUT`] passed since launch.
    StartTimeout { session: u64 },
    /// Time passed: idle servers may stop.
    Tick,
    /// A quiet moment passed ([`REINDEX_QUIET`] since a ready server started indexing again, or
    /// [`crate::session::LOADING_QUIET`] since a load began): the status bar may say so now.
    Quiet,
    /// Resident bytes per server session: the server's own, and its process group's other members'.
    Memory(Vec<(u64, u64, u64)>),
    /// Lenz's own check of a shell script finished ([`shell::Lint`]).
    Linted { path: PathBuf, lint: Arc<shell::Lint> },
}

/// Exact admitted text identity without retaining its decoded text.
#[derive(Clone, Debug)]
pub struct SourceVersion { version: u64, metadata: std::sync::Weak<crate::document::SourceMeta> }
impl SourceVersion {
    pub(crate) fn new(doc: &Document) -> Self { Self { version: doc.version(), metadata: Arc::downgrade(doc.source_meta()) } }
    pub(crate) fn matches(&self, doc: &Document) -> bool { self.version == doc.version() && self.metadata.ptr_eq(&Arc::downgrade(doc.source_meta())) }
    pub(crate) fn matches_snapshot(&self, source: &crate::text::TextSnapshot) -> bool { self.version == source.key().version && self.metadata.ptr_eq(&Arc::downgrade(source.source_meta())) }
}
impl PartialEq for SourceVersion { fn eq(&self, other: &Self) -> bool { self.version == other.version && self.metadata.ptr_eq(&other.metadata) } }
impl Eq for SourceVersion {}

/// Freeze both admitted URI names. An ambiguous alias is a nonmatching tombstone, not an
/// insertion-order choice. Contexts retain weak metadata only, within the existing request lanes.
fn source_context(open: &HashMap<PathBuf, Arc<Document>>) -> HashMap<PathBuf, SourceVersion> {
    let mut sources = HashMap::new();
    for (path, doc) in open {
        let source = SourceVersion::new(doc);
        for path in std::iter::once(path.as_path()).chain(doc.source_meta().canonical()) {
            sources.entry(path.to_owned()).and_modify(|existing| {
                if *existing != source { *existing = SourceVersion { version: 0, metadata: Default::default() }; }
            }).or_insert_with(|| source.clone());
        }
    }
    sources
}

/// Resolve only exact written identities, preserving every captured obsolete name as blocked.
/// Current aliases cannot erase a retired canonical-name tombstone after a rename.
pub(crate) fn target_sources(written: HashMap<PathBuf, Arc<Document>>, captured: &HashMap<PathBuf, SourceVersion>)
    -> (HashMap<PathBuf, Arc<Document>>, std::collections::HashSet<PathBuf>)
{
    let identities = source_context(&written);
    let mut blocked: std::collections::HashSet<_> = captured.keys().cloned().collect();
    let mut open = HashMap::new();
    for (path, doc) in written {
        for alias in std::iter::once(path.as_path()).chain(doc.source_meta().canonical()) {
            if captured.get(alias).is_some_and(|source| source.matches(&doc))
                && identities.get(alias).is_some_and(|source| source.matches(&doc)) {
                blocked.remove(alias);
                open.insert(alias.to_owned(), doc.clone());
            } else { blocked.insert(alias.to_owned()); }
        }
    }
    (open, blocked)
}

pub struct Reply {
    /// The lane it was asked in.
    pub lane: Lane,
    pub request: u64,
    pub session: u64,
    pub encoding: Encoding,
    pub provider: &'static str,
    pub result: Result<Value, String>,
    /// The server was still indexing when it answered.
    pub indexing: bool,
    /// Compact identities of provider-open targets when the request entered its text-ordered FIFO.
    pub sources: HashMap<PathBuf, SourceVersion>,
}

struct PendingRequest { request: u64, id: i64, sources: HashMap<PathBuf, SourceVersion> }

/// What the session must do after an event.
#[derive(Default)]
pub struct Outcome {
    pub repaint: bool,
    /// Answers: one per request a message completes, or each request still pending when a server exits.
    pub replies: Vec<Reply>,
    /// A server became ready: documents can be opened and a waiting request sent.
    pub ready: bool,
    /// Decoration replies to decode.
    pub decorations: Vec<Decoration>,
}

/// A decoration reply for the session to decode, about the version it was asked about.
pub struct Decoration {
    pub session: u64,
    /// The request it answers: applied only while it is the latest asked about its document and kind.
    pub id: i64,
    pub path: PathBuf,
    pub version: u64,
    pub kind: Decor,
    pub encoding: Encoding,
    pub legend: Arc<Legend>,
    /// The response's bytes.
    pub body: Vec<u8>,
}

struct Server {
    key: Key,
    /// The lane and request of the server command running for the user's pick: an edit it sends back goes to
    /// that request's owner, never applied here.
    applying: Option<(Lane, u64)>,
    /// The document whose opening started it (JDT LS imports a plain folder from it).
    trigger: PathBuf,
    session: u64,
    status: Status,
    version: Option<String>,
    /// The last error-level message it logged or showed.
    error: Option<String>,
    /// Its project environment, once checked at launch.
    environment: Option<Result<String, String>>,
    capabilities: Value,
    encoding: Encoding,
    outbox: async_channel::Sender<Outgoing>,
    /// The outbox's other end, until the server launches and its writer takes it.
    inbox: Option<async_channel::Receiver<Outgoing>>,
    process: Arc<Mutex<Process>>,
    next_id: i64,
    /// The initialize request's id, until it is answered.
    initializing: Option<i64>,
    /// Documents the server has open, with the snapshot it was sent.
    open: HashMap<PathBuf, Arc<Document>>,
    /// Latest live demand, coalesced while the writer has no text credit.
    desired: HashMap<PathBuf, Arc<Document>>,
    /// Exact fully written snapshots used to interpret replies.
    written: HashMap<PathBuf, Arc<Document>>,
    /// The diagnostics last published for each open document, for the version they describe.
    diagnostics: HashMap<PathBuf, Arc<diagnostics::FileDiagnostics>>,
    published_problems: HashMap<PathBuf, (Option<u64>, Vec<diagnostics::PublishedDiagnostic>)>,
    /// Files it checks for syntax only, being outside its build (JDT LS): what it said, and whether the file is in no
    /// project at all rather than outside the project's source folders.
    outside: HashMap<PathBuf, Outside>,
    /// `textDocument/diagnostic` requests in flight (a server that is asked rather than publishing), by id, with the
    /// exact text each asks about.
    pulls: HashMap<i64, Arc<Document>>,
    /// A server that applies text on another thread than it parses requests on ([`provider::Provider::sync_barrier`]):
    /// the id of the barrier request sent behind the latest text. Until it is answered the text counts as still on
    /// its way, so no question about it is sent yet.
    settling: Option<i64>,
    /// Ticks the barrier has gone unanswered; the text counts as applied after [`SETTLE_TICKS`].
    settle_waits: u8,
    /// Documents whose problems are asked once the barrier is answered.
    unpulled: std::collections::HashSet<PathBuf>,
    /// The id of the request for its bundle's gems (see [`provider::Provider::dependencies`]), and their folders.
    gems_request: Option<i64>,
    gems: Option<Arc<Vec<PathBuf>>>,
    /// Their macro declarations by name, built by the first definition that needs them (off the UI thread).
    gem_index: crate::ruby_declarations::SharedIndex,
    /// Credits survive close/reopen and rename until their writer acknowledgement arrives.
    flights: HashMap<u64, TextFlight>,
    open_epoch: HashMap<PathBuf, u64>,
    next_text: u64,
    text_bytes: usize,
    desired_epoch: u64,
    deferred: HashMap<Lane, Deferred>,
    failed: HashMap<Lane, Reply>,
    refresh: std::collections::HashSet<PathBuf>,
    /// External changes a client-watched server may defer while it holds the document open.
    dirty_open: HashMap<PathBuf, bool>,
    /// The definition request in flight: the session's request id and the protocol id.
    /// Each lane's pending request: the session request and its JSON-RPC id.
    pending: HashMap<Lane, PendingRequest>,
    /// Work-done progress in progress, by token.
    progress: HashMap<String, Progress>,
    /// rust-analyzer's `experimental/serverStatus`: not quiescent while loading the workspace.
    busy: bool,
    /// A tab holds one of its documents (shown or released).
    held: bool,
    /// The programs whose debuggers it holds, by their requests.
    debugged: std::collections::HashSet<u64>,
    /// Since when no tab has held its documents and nothing has been pending.
    idle_since: Option<std::time::Instant>,
    /// When it answered `initialize`.
    initialized_at: Option<std::time::Instant>,
    /// Since when it has been indexing again after being ready.
    reindexing: Option<std::time::Instant>,
    /// JDT LS is re-importing its project: open documents are reopened once it ends.
    reimporting: bool,
    memory: Option<(u64, u64)>,
    /// The server's semantic token legend (empty without one).
    legend: Arc<Legend>,
    /// Per decoration kind: the version each document was last asked about, that request's id, and whether the
    /// answer is provisional (asked while the server was loading, or refused): asked again once it is ready.
    asked: [HashMap<PathBuf, (u64, i64, bool)>; 2],
    /// Decoration requests in flight, by id: the document, its version and the kind.
    decor: HashMap<i64, (PathBuf, u64, Decor)>,
}

struct TextFlight { path: PathBuf, document: Arc<Document>, epoch: u64 }
struct Deferred { method: &'static str, params: Value, request: u64, epoch: u64 }

#[derive(Default)]
struct Progress {
    title: String,
    message: String,
    percentage: Option<u64>,
}

impl Progress {
    fn update(&mut self, value: &Value) {
        if let Some(message) = value["message"].as_str() { self.message = message.to_owned(); }
        if let Some(percentage) = value["percentage"].as_u64().filter(|p| *p <= 100) { self.percentage = Some(percentage); }
    }

    fn summary(&self) -> String {
        let percentage = self.percentage.map_or(String::new(), |p| format!("{p}% "));
        format!("{percentage}{}{}{}", self.title, if self.message.is_empty() { "" } else { " " }, self.message)
    }
}

/// A message for a server's input. Document text travels shared and is encoded by the writer thread, so the UI
/// thread never copies a document to send it.
enum Outgoing {
    Message(Value),
    /// `textDocument/didOpen` (with a language) or `didChange` (full text) for `uri` at `version`; `whole` is the
    /// range of the text sent before, for a server that applies only ranged changes.
    Text { token: u64, uri: String, language: Option<&'static str>, version: u64, text: Arc<str>, whole: Option<Value> },
}

impl Outgoing {
    fn write(self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        let message = match self {
            Outgoing::Message(m) => m,
            Outgoing::Text { uri, language: Some(language), version, text, .. } => json!({
                "jsonrpc": "2.0", "method": "textDocument/didOpen",
                "params": { "textDocument": { "uri": uri, "languageId": language, "version": version, "text": &*text } },
            }),
            Outgoing::Text { uri, language: None, version, text, whole, .. } => {
                let change = match whole { Some(range) => json!({ "range": range, "text": &*text }), None => json!({ "text": &*text }) };
                json!({
                    "jsonrpc": "2.0", "method": "textDocument/didChange",
                    "params": { "textDocument": { "uri": uri, "version": version }, "contentChanges": [change] },
                })
            }
        };
        lsp::write_message(out, &message)
    }
}

/// The launched process, shared with the threads that start and stop it.
#[derive(Default)]
///
/// Whoever takes `child` kills its process group, then reaps it: never the other way round, so a reaped
/// process's id (which the system may reuse) is never signalled.
struct Process {
    child: Option<Child>,
    stopped: bool,
    /// Its output closed (it exited, or is about to).
    closed: bool,
}

impl Process {
    /// Called under the ownership lock: never publish an empty slot before its group has been signalled.
    /// Final teardown can then finish even if another stopper was handing the child to its reaping thread.
    fn stop_child(&mut self) -> Option<Child> {
        if let Some(child) = &mut self.child { kill_group(child); }
        self.child.take()
    }
}

/// A request about a position, waiting for its server to start.
struct Waiting {
    request: u64,
    question: Question,
    path: PathBuf,
    offset: usize,
    version: u64,
}

/// Weak owners keep publication identities unique even after their contents are dropped. Raw addresses can
/// be reused between frames and would return a cached list for an older document version.
type Merged = (Vec<std::sync::Weak<diagnostics::FileDiagnostics>>, Arc<diagnostics::FileDiagnostics>);

pub struct Semantics {
    settings: Settings,
    settings_file: PathBuf,
    servers: Vec<Server>,
    /// Includes servers already removed for asynchronous shutdown. The final owner must finish their groups
    /// before the application can exit and lose its grace threads; weak handles retain no server content.
    processes: Vec<std::sync::Weak<Mutex<Process>>>,
    /// Servers waiting for a startup slot, in order.
    queued: VecDeque<u64>,
    /// Workspace roots, with the provider serving each, per (the language's provider, directory): `None` while
    /// resolving.
    roots: HashMap<(usize, PathBuf), Option<Option<Served>>>,
    /// Invalidating roots also invalidates every pending filesystem lookup's answer.
    root_epoch: u64,
    next_session: u64,
    waiting: Option<Waiting>,
    /// The browsing root, as of the last sync.
    browse: Option<PathBuf>,
    /// Workspace roots with their links resolved (as resolved), which trust is decided on, and where the project's
    /// own programs may be found for them when trusted ([`provider::trusted_bound`]).
    real: HashMap<PathBuf, (PathBuf, Option<PathBuf>)>,
    /// What servers held back in a folder that is not trusted would run, with their workspace roots' links resolved:
    /// for the session to ask about once.
    trust_wanted: Vec<(PathBuf, &'static str)>,
    /// The settings file's modification time and size when last read: another window's change shows in them.
    stamp: Option<(std::time::SystemTime, u64)>,
    /// The server session last sent a question of the user's: the one whose answer opened a dependency.
    last_asked: Option<u64>,
    /// Server-originated notices for the session to show (declined edits, server errors).
    pub(crate) notices: Vec<String>,
    /// For the activity log only: a server error's full text (Server Details shows its first line).
    pub(crate) logged: Vec<String>,
    idle: std::time::Duration,
    clock: Clock,
    /// The reader's cache folder, outside any checkout: servers' workspace data lives under it.
    cache: PathBuf,
    /// Shell scripts Lenz checks itself with ShellCheck.
    shell: shell::Linter,
    /// Templates shown whose embedded languages cannot be mapped (none is sent), with why, as of the last sync.
    unmapped: HashMap<PathBuf, String>,
    /// The templates themselves as of the last sync (their servers hold views of them): what [`Self::desired`] returns.
    templates: HashMap<PathBuf, Arc<Document>>,
    /// A template's problems from the servers of its views, shown together: the parts they were made of, and the
    /// merged list (built once per publication, never per frame).
    merged: std::sync::Mutex<HashMap<PathBuf, Merged>>,
}

impl Semantics {
    pub fn new(settings_file: PathBuf, cache: PathBuf, idle: std::time::Duration, clock: Clock) -> Self {
        Self {
            cache,
            idle,
            clock,
            settings: Settings::read(&settings_file),
            stamp: stamp(&settings_file),
            settings_file,
            servers: Vec::new(),
            processes: Vec::new(),
            queued: VecDeque::new(),
            roots: HashMap::new(),
            root_epoch: 0,
            next_session: 0,
            waiting: None,
            browse: None,
            real: HashMap::new(),
            trust_wanted: Vec::new(),
            last_asked: None,
            notices: Vec::new(),
            logged: Vec::new(),
            shell: shell::Linter::default(),
            unmapped: HashMap::new(),
            templates: HashMap::new(),
            merged: Default::default(),
        }
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn settings_file(&self) -> &Path {
        &self.settings_file
    }

    /// Eligibility can be checked before materializing a draft. Workspace resolution and executable
    /// detection remain downstream, on their existing paths.
    pub(crate) fn wants_text(&self, language: Option<lenz_content::highlight::Language>, large: bool, browse: Option<&Path>) -> bool {
        !large && language.and_then(provider::for_language).is_some_and(|(p, _)| !self.settings.disabled(&PROVIDERS[provider::primary(p)], browse))
    }

    /// [`Self::wants_text`] for a source: a template's when any of its embedded languages has a provider.
    pub(crate) fn wants_source(&self, source: &crate::document::SourceMeta, large: bool, browse: Option<&Path>) -> bool {
        if source.archive().is_some() { return false; }
        match crate::template::languages(source.source()) {
            [] => self.wants_text(source.language(), large, browse),
            languages => languages.iter().any(|l| self.wants_text(Some(*l), large, browse)),
        }
    }

    /// The provider for `doc`'s language (a template view's embedded one) and, once resolved, its workspace root and
    /// the provider serving it.
    pub(crate) fn resolved(&self, doc: &Document) -> Option<(usize, Option<Option<PathBuf>>)> {
        if doc.source_meta().archive().is_some() { return None; }
        match doc.served_language() {
            Some(language) => self.resolved_language(language, doc.source()),
            None => self.resolved_source(doc.source_meta()),
        }
    }
    /// A template's own source resolves as its primary embedded language (its Ruby).
    pub(crate) fn resolved_source(&self, source: &crate::document::SourceMeta) -> Option<(usize, Option<Option<PathBuf>>)> {
        let language = source.language().or_else(|| crate::template::languages(source.source()).first().copied())?;
        self.resolved_language(language, source.source())
    }
    fn resolved_language(&self, language: lenz_content::highlight::Language, source: &Path) -> Option<(usize, Option<Option<PathBuf>>)> {
        let (p, _) = provider::for_language(language)?;
        let dir = source.parent()?.to_owned();
        Some(match self.roots.get(&(p, dir)) {
            Some(Some(Some((q, root)))) => (*q, Some(Some(root.clone()))),
            Some(Some(None)) => (p, Some(None)),
            _ => (p, None),
        })
    }

    fn server(&self, provider: usize, root: &Path) -> Option<&Server> {
        self.servers.iter().find(|s| s.key.provider == provider && s.key.root == root)
    }

    /// The provider state for `doc`, for presentation; `None` when no provider serves its language.
    pub fn view(&self, doc: &Document) -> Option<ProviderView> {
        self.view_source(doc.source_meta(), doc.is_large())
    }
    pub(crate) fn view_source(&self, source: &crate::document::SourceMeta, large: bool) -> Option<ProviderView> {
        if source.archive().is_some() { return None; }
        self.view_at(source.source(), source.language(), large)
    }
    /// As [`Self::view_source`], from a file's path and language: a tab whose text is still loading.
    pub(crate) fn view_at(&self, path: &Path, language: Option<lenz_content::highlight::Language>, large: bool) -> Option<ProviderView> {
        let language = language.or_else(|| crate::template::languages(path).first().copied())?;
        let (p, root) = self.resolved_language(language, path)?;
        let provider = &PROVIDERS[p];
        let view = |root: Option<PathBuf>, status| ProviderView { name: provider.name, root, status, version: None, untested: false, limits: provider.limits, memory: None, supports: Vec::new(), error: None, environment: None, quiet: false };
        if large {
            return Some(view(None, Status::Missing("not used for large files".into())));
        }
        if self.disabled_for(p, path) {
            return Some(view(None, Status::Disabled));
        }
        if let Some(why) = self.unmapped.get(path) {
            return Some(view(None, Status::Missing(format!("{UNMAPPED_TEMPLATE}: {why}"))));
        }
        Some(match root {
            None => view(None, Status::Queued),
            Some(None) => view(None, Status::Missing(provider.no_root.into())),
            Some(Some(root)) => match self.server(p, &root) {
                None => view(Some(root), Status::Queued),
                Some(s) => s.view((self.clock)()),
            },
        })
    }

    /// Every server this session runs or has tried to run, in launch order.
    pub fn views(&self) -> Vec<ProviderView> {
        let now = (self.clock)();
        self.servers.iter().map(|s| s.view(now)).collect()
    }

    /// Workspace manifests changed: roots are resolved again for the next documents shown.
    pub fn manifests_changed(&mut self) {
        self.roots.clear();
        self.invalidate_root_lookups();
    }

    pub(crate) fn root_epoch(&self) -> u64 { self.root_epoch }

    fn invalidate_root_lookups(&mut self) {
        self.root_epoch += 1;
        // Other providers' pending lookups must be retried too; settled roots remain cached.
        self.roots.retain(|_, root| root.is_some());
    }

    /// Bring servers in line with `docs`, the documents shown: resolve roots (through `resolve`, off the UI
    /// thread), queue servers for new workspaces, launch at most [`MAX_STARTING`] at a time, and open, update or
    /// close documents in initialized servers. Large documents are never sent.
    /// `held` lists every tab's source and language (loaded or released): a server with any keeps warm. `files` lists
    /// every file tab's source: Lenz's checks of shell scripts are kept while a tab shows them.
    pub fn sync(&mut self, docs: &[Arc<Document>], held: &[(&Path, Option<lenz_content::highlight::Language>)], files: &[&Path], browse: Option<&Path>, resolve: &mut dyn FnMut(usize, PathBuf, PathBuf, Option<PathBuf>, Settings), events: &async_channel::Sender<Completion>) {
        self.browse = browse.map(Path::to_owned);
        let mut wanted: HashMap<u64, HashMap<PathBuf, Arc<Document>>> = HashMap::new();
        // A template is served as its views: its Ruby to the Ruby provider, an HTML template's markup to the HTML one.
        self.unmapped.clear();
        self.templates.clear();
        let mut served = Vec::with_capacity(docs.len());
        for doc in docs.iter().filter(|d| !d.is_large() && d.source_meta().archive().is_none()) {
            match doc.templates() {
                Some(views) => {
                    if let Some(why) = views.unmapped() { self.unmapped.insert(doc.source().to_owned(), why); }
                    self.templates.insert(doc.source().to_owned(), doc.clone());
                    served.extend(views.served().cloned());
                }
                None if doc.is_template() => {}
                None => served.push(doc.clone()),
            }
        }
        for doc in &served {
            let Some((p, _)) = doc.served_language().and_then(provider::for_language) else { continue };
            if self.disabled_for(p, doc.source()) {
                continue;
            }
            // Shell scripts: ShellCheck runs whether or not bash-language-server does.
            if doc.language() == Some(lenz_content::highlight::Language::Bash) {
                let (settings, browse) = (&self.settings, browse);
                self.shell.want(doc, || {
                    let root = provider::web_root(doc.source(), browse);
                    (settings.initialization(&PROVIDERS[p], root.as_deref()), settings.launch(&PROVIDERS[p]).path().map(std::ffi::OsStr::to_owned))
                }, events);
            }
            let Some(dir) = doc.source().parent().map(Path::to_owned) else { continue };
            let (q, root) = match self.roots.get(&(p, dir.clone())) {
                Some(Some(Some((q, root)))) => (*q, root.clone()),
                Some(_) => continue, // resolving, or no workspace
                None if let Some(joined) = self.joined(p, doc.source(), browse) => {
                    self.roots.insert((p, dir), Some(Some(joined.clone())));
                    joined
                }
                None => {
                    self.roots.insert((p, dir.clone()), None);
                    let over = self.settings.root_override(&PROVIDERS[p], browse, doc.source());
                    resolve(p, dir, doc.source().to_owned(), over, self.settings.clone());
                    continue;
                }
            };
            let session = match self.server(q, &root) {
                Some(s) => s.session,
                None => {
                    let launch = self.settings.launch_in(&PROVIDERS[q], &root, self.trusted(&root));
                    self.queue(Key { provider: q, root, launch }, doc.source().to_owned())
                }
            };
            wanted.entry(session).or_default().insert(doc.source().to_owned(), doc.clone());
        }
        self.shell.retain(files);
        self.start_queued(events);
        let now = (self.clock)();
        let roots: Vec<(usize, PathBuf)> = held
            .iter()
            .filter_map(|&(path, language)| {
                let (p, _) = language.and_then(provider::for_language)?;
                self.roots.get(&(p, path.parent()?.to_owned()))?.clone()?
            })
            .collect();
        for s in &mut self.servers {
            s.held = roots.iter().any(|(p, r)| *p == s.key.provider && *r == s.key.root);
            let docs = wanted.remove(&s.session).unwrap_or_default();
            if s.initialized() {
                s.reconcile(docs);
            }
            s.touch(now);
        }
        self.merged.get_mut().unwrap_or_else(|e|e.into_inner()).retain(|path,_|self.servers.iter().any(|s|s.diagnostics.contains_key(path)));
    }

    /// The workspace of a server of `provider` for `file`, when it is a dependency outside the browsing root and
    /// every such server's workspace: a server's project navigated there, and one of the dependency's own (its whole
    /// workspace) would cost as much memory again. The server last asked (whose answer opened it) first, then one
    /// whose workspace holds the browsing root, else the first started; none: the dependency resolves as any file.
    fn joined(&self, provider: usize, file: &Path, browse: Option<&Path>) -> Option<Served> {
        // Under the browsing root (a vendored checkout, a project's node_modules or virtualenv), or not a dependency:
        // its own rules apply.
        if browse.is_some_and(|b| file.starts_with(b)) || !PROVIDERS[provider].is_dependency(file) {
            return None;
        }
        let servers = || self.servers.iter().filter(|s| provider::primary(s.key.provider) == provider);
        if servers().any(|s| file.starts_with(&s.key.root)) {
            return None;
        }
        let asked = |s: &&Server| self.last_asked == Some(s.session);
        let holds = |s: &&Server| browse.is_some_and(|b| b.starts_with(&s.key.root));
        servers().find(asked).or_else(|| servers().find(holds)).or_else(|| servers().next()).map(|s| (s.key.provider, s.key.root.clone()))
    }

    /// Whether `provider` is turned off for this window's browsing root: for every file the window shows, its
    /// dependencies included.
    fn disabled_for(&self, provider: usize, _file: &Path) -> bool {
        self.settings.disabled(&PROVIDERS[provider::primary(provider)], self.browse.as_deref())
    }

    /// Stop servers idle for longer than the idle period (no open documents, nothing pending). Text whose barrier
    /// has gone unanswered too long counts as applied.
    pub fn expire(&mut self) -> bool {
        let mut repaint = false;
        for s in &mut self.servers { repaint |= s.settle_late(); }
        let now = (self.clock)();
        let idle = self.idle;
        let waiting = self.waiting.as_ref().map(|w| w.path.clone());
        let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers)
            .into_iter()
            .partition(|s| s.idle_since.is_some_and(|t| now.duration_since(t) >= idle) && !waiting.as_ref().is_some_and(|w| w.starts_with(&s.key.root)));
        self.servers = keep;
        let stopped = !stop.is_empty();
        stop.into_iter().for_each(Server::stop);
        stopped || repaint
    }

    /// A new server for `key`, waiting for a startup slot.
    fn queue(&mut self, key: Key, trigger: PathBuf) -> u64 {
        self.next_session += 1;
        let session = self.next_session;
        let (outbox, inbox) = async_channel::bounded(OUTBOX);
        let process = Arc::default();
        self.processes.retain(|p| p.strong_count() > 0);
        self.processes.push(Arc::downgrade(&process));
        self.servers.push(Server {
            key,
            trigger,
            session,
            status: Status::Queued,
            version: None,
            environment: None,
            capabilities: Value::Null,
            applying: None,
            encoding: Encoding::Utf16,
            outbox,
            inbox: Some(inbox),
            process,
            next_id: 0,
            initializing: None,
            open: HashMap::new(), desired: HashMap::new(), written: HashMap::new(), diagnostics: HashMap::new(), published_problems: HashMap::new(), outside: HashMap::new(), pulls: HashMap::new(), settling: None, settle_waits: 0, unpulled: Default::default(), gems_request: None, gems: None, gem_index: Default::default(),
            flights: HashMap::new(), open_epoch: HashMap::new(), next_text: 0, text_bytes: 0,
            desired_epoch: 0, deferred: HashMap::new(), failed: HashMap::new(), refresh: Default::default(),
            dirty_open: HashMap::new(),
            pending: HashMap::new(),
            progress: HashMap::new(),
            error: None,
            busy: false,
            held: true,
            debugged: Default::default(),
            idle_since: None,
            initialized_at: None,
            reindexing: None,
            reimporting: false,
            memory: None,
            legend: Default::default(),
            asked: Default::default(),
            decor: HashMap::new(),
        });
        self.queued.push_back(session);
        session
    }

    fn start_queued(&mut self, events: &async_channel::Sender<Completion>) {
        while self.servers.iter().filter(|s| s.status == Status::Starting).count() < MAX_STARTING {
            let Some(session) = self.queued.pop_front() else { return };
            let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { continue };
            let Some(inbox) = s.inbox.take() else { continue };
            s.status = Status::Starting;
            let provider = &PROVIDERS[s.key.provider];
            // Initialize is the first message the server reads, whenever it starts.
            s.next_id += 1;
            s.initializing = Some(s.next_id);
            let name = s.key.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mut initialize = json!({
                "jsonrpc": "2.0", "id": s.next_id, "method": "initialize",
                "params": {
                    "processId": std::process::id(),
                    "clientInfo": { "name": crate::chrome::APP_NAME },
                    "rootUri": lsp::file_uri(&s.key.root),
                    "workspaceFolders": [{ "uri": lsp::file_uri(&s.key.root), "name": name }],
                    "initializationOptions": sent(&s.key, (provider.withheld)(self.settings.initialization(provider, Some(&s.key.root)))),
                    "capabilities": {
                        "general": { "positionEncodings": if provider.utf8 { json!(["utf-8", "utf-16"]) } else { json!(["utf-16"]) } },
                        "textDocument": {
                            "synchronization": { "dynamicRegistration": false },
                            "definition": { "linkSupport": true },
                            "references": {},
                            // Snippet bodies are expanded (their placeholders visited by Tab); resolved additional
                            // edits are still refused (ticket 39).
                            "publishDiagnostics": { "relatedInformation": false, "versionSupport": true },
                            "formatting": { "dynamicRegistration": false },
                            "diagnostic": { "dynamicRegistration": false, "relatedDocumentSupport": false },
                            "codeAction": { "dynamicRegistration": false, "isPreferredSupport": true, "codeActionLiteralSupport": { "codeActionKind": { "valueSet": ["quickfix", "refactor", "source"] } } },
                            "signatureHelp": { "dynamicRegistration": false, "signatureInformation": { "documentationFormat": ["markdown", "plaintext"], "parameterInformation": { "labelOffsetSupport": true }, "activeParameterSupport": true } },
                            "completion": { "dynamicRegistration": false, "contextSupport": true, "completionItem": { "snippetSupport": true, "resolveSupport": { "properties": ["additionalTextEdits", "documentation", "detail"] }, "documentationFormat": ["markdown", "plaintext"] } },
                            "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                            "typeHierarchy": { "dynamicRegistration": false },
                            // typescript-language-server offers call hierarchy only to a client that declares it.
                            "callHierarchy": { "dynamicRegistration": false },
                            "inlayHint": { "dynamicRegistration": false },
                            "semanticTokens": {
                                "dynamicRegistration": false, "requests": { "full": true }, "formats": ["relative"],
                                "tokenTypes": crate::decor::TOKEN_TYPES, "tokenModifiers": crate::decor::TOKEN_MODIFIERS,
                                "overlappingTokenSupport": false, "multilineTokenSupport": false,
                            },
                        },
                        "workspace": {
                            "applyEdit": true, "configuration": true, "workspaceFolders": true, "symbol": {},
                            "inlayHint": { "refreshSupport": true }, "semanticTokens": { "refreshSupport": true }, "diagnostics": { "refreshSupport": true },
                        },
                        "window": { "workDoneProgress": true },
                        "experimental": (provider.experimental)(),
                    },
                },
            });
            // A folder without project files: JDT LS imports it (an invisible project, kept in its `-data` folder) from
            // the files that triggered it.
            if provider.id == "jdtls" {
                add_trigger_file(&mut initialize["params"]["initializationOptions"], &lsp::file_uri(&s.trigger));
            }
            let debugger = java_debug::set(provider, &self.settings);
            if let Some(jar) = &debugger {
                java_debug::add_bundles(&mut initialize["params"]["initializationOptions"], jar, &self.cache.join(provider.id));
            }
            // Changed files are reported only to a server that relies on the client for them.
            if provider.watched_files {
                initialize["params"]["capabilities"]["workspace"]["didChangeWatchedFiles"] = json!({ "dynamicRegistration": false });
            }
            let _ = s.send(initialize);
            // A server workspace-data folder of its own, per project and launch, in the reader's cache.
            let data = provider.workspace_data.map(|flag| (flag, self.cache.join(provider.id).join(provider::data_folder(&s.key.root, &s.key.launch))));
            let options = provider.environment.map(|_| self.settings.initialization(provider, Some(&s.key.root))).unwrap_or_default();
            spawn_server(s.key.clone(), provider, data, debugger, self.cache.join(provider.id), options, session, inbox, s.process.clone(), events.clone());
        }
    }

    /// Ask `question` (definition or usages) about `offset` of `doc`, already synchronized. A server still
    /// starting (or a root still resolving) keeps the request until it is ready; `Err` says why it cannot be
    /// asked at all.
    pub fn ask(&mut self, doc: &Arc<Document>, offset: usize, request: u64, question: Question) -> Result<(), String> {
        self.ask_with(doc, offset, request, question, Value::Null)
    }

    /// [`Self::ask`], with `extra` fields merged into the request's parameters (a formatting request's options).
    /// A template is asked through the view the caret is in (its Ruby, else an HTML template's markup), and
    /// whole-document questions through its Ruby; a caret no view maps says why instead.
    pub fn ask_with(&mut self, doc: &Arc<Document>, offset: usize, request: u64, question: Question, extra: Value) -> Result<(), String> {
        if doc.source_meta().archive().is_some() { return Err("Language-server actions require a standalone file; archive entries can be exported with Save As".into()); }
        self.cancel_lane(question.lane());
        let routed;
        let doc = match doc.templates() {
            Some(views) => {
                let whole = matches!(question, Question::Formatting | Question::OrganizeImports | Question::FileSymbols);
                routed = if whole { views.primary() } else { views.at(offset) }?.clone();
                &routed
            }
            None if doc.is_template() => return Err("Large file: no language server is used for it".into()),
            None => doc,
        };
        let Some((p, root)) = self.resolved(doc) else {
            return Err(match doc.language() {
                Some(l) => format!("No semantic provider for {l:?}"),
                None => "No semantic provider for this file".into(),
            });
        };
        let name = PROVIDERS[p].name;
        if doc.is_large() {
            return Err(format!("Large file: {name} is not used for it"));
        }
        if self.disabled_for(p, doc.source()) {
            return Err(format!("{name} is disabled for this folder"));
        }
        let wait = Waiting { request, question, path: doc.source().to_owned(), offset, version: doc.version() };
        // Only the user's own request waits for a server to start; a background one is simply not asked.
        let background = question.lane() != Lane::Foreground;
        let not_ready = || format!("{name} is not ready yet");
        let root = match root {
            Some(Some(root)) => root,
            Some(None) => return Err(format!("{name}: {}", PROVIDERS[p].no_root)),
            None if background => return Err(not_ready()),
            None => {
                self.waiting = Some(wait);
                return Ok(());
            }
        };
        let Some(s) = self.servers.iter_mut().find(|s| s.key.provider == p && s.key.root == root) else {
            if background {
                return Err(not_ready());
            }
            self.waiting = Some(wait);
            return Ok(());
        };
        match &s.status {
            Status::Missing(why) => return Err(format!("{name} is unavailable: {why}")),
            Status::Restricted(_) => return Err(format!("{name}: {}", provider::RESTRICTED)),
            Status::Failed(why) => return Err(format!("{name} stopped: {why}")),
            _ if !s.initialized() && background => return Err(not_ready()),
            _ if !s.initialized() => {
                self.waiting = Some(wait);
                return Ok(());
            }
            _ => {}
        }
        if !s.supports(question) {
            return Err(format!("{name} does not provide {}", question.noun()));
        }
        if !s.desired.get(doc.source()).is_some_and(|d| same_document(d, doc)) {
            return Err(format!("{name} has not been sent this version of the file"));
        }
        let mut params = json!({ "textDocument": { "uri": lsp::file_uri(doc.source()) }, "position": lsp::position(doc, offset, s.encoding) });
        match question {
            Question::Usages => params["context"] = json!({ "includeDeclaration": false }),
            Question::FileSymbols => params = json!({ "textDocument": { "uri": lsp::file_uri(doc.source()) } }),
            Question::IncomingCalls | Question::OutgoingCalls => return Err("a call-hierarchy level is asked about its item".into()),
            Question::Supertypes | Question::Subtypes => return Err("a type-hierarchy level is asked about its item".into()),
            Question::TypeUsages => return Err("type usages are asked at a location".into()),
            Question::Completion => params["context"] = json!({ "triggerKind": 1 }),
            Question::ResolveCompletion | Question::DescribeCompletion => return Err("a suggestion is resolved about its item".into()),
            Question::SignatureHelp => params["context"] = json!({ "triggerKind": 1, "isRetrigger": false }),
            Question::CodeAction => {
                // An empty range at the caret, with the diagnostics there that the server published for this version.
                let here = params["position"].take();
                let touching: Vec<Value> = s.diagnostics.get(doc.source()).filter(|d| d.describes_doc(doc))
                    .map(|d| d.at(offset).into_iter().map(|d| d.raw.clone()).collect()).unwrap_or_default();
                params["range"] = json!({ "start": here, "end": here });
                params["context"] = json!({ "diagnostics": touching, "triggerKind": 1 });
            }
            Question::Formatting => params = json!({ "textDocument": { "uri": lsp::file_uri(doc.source()) } }),
            Question::OrganizeImports => {
                let end = lsp::end(doc, s.encoding);
                params = json!({ "textDocument": { "uri": lsp::file_uri(doc.source()) }, "range": { "start": { "line": 0, "character": 0 }, "end": end },
                    "context": { "diagnostics": [], "only": ["source.organizeImports"], "triggerKind": 1 } });
            }
            Question::Definition | Question::Symbols | Question::Implementation | Question::TypeDefinition | Question::PrepareCallHierarchy | Question::PrepareTypeHierarchy | Question::Hover | Question::Highlight | Question::Rename | Question::AutoInsert | Question::OnTypeFormatting => {}
        }
        if let (Value::Object(params), Value::Object(extra)) = (&mut params, extra) { params.extend(extra); }
        if !background {
            self.last_asked = Some(s.session);
        }
        if let (Question::AutoInsert, Some(auto)) = (question, &PROVIDERS[p].auto_insert) {
            params["kind"] = json!(auto.kind);
            return s.request_method(question.lane(), auto.method, params, request);
        }
        s.request(question, params, request)
    }

    /// The document server session `session` was asked about for `doc`'s version, which its answers are converted
    /// against: a template's view of the language that server serves (its positions are about that projection),
    /// otherwise `doc` itself. `None`: a template none of whose views that server serves.
    pub fn served(&self, doc: &Arc<Document>, session: u64) -> Option<Arc<Document>> {
        let Some(views) = doc.templates() else { return (!doc.is_template()).then(|| doc.clone()) };
        let s = self.servers.iter().find(|s| s.session == session)?;
        PROVIDERS[s.key.provider].languages.iter().find_map(|l| views.language(*l)).cloned()
    }

    /// Whether server session `session` is running and initialized (can be asked).
    pub fn can_ask(&self, session: u64) -> bool {
        self.servers.iter().any(|s| s.session == session && s.initialized())
    }

    /// Ask server session `session` about one of its call-hierarchy items (`question`: its callers or callees).
    pub fn ask_item(&mut self, session: u64, item: Value, request: u64, question: Question) -> Result<(), String> {
        self.cancel_lane(question.lane());
        let s = self.servers.iter_mut().find(|s| s.session == session && s.initialized()).ok_or("the language server stopped or restarted; run Call Hierarchy again")?;
        if !s.supports(question) {
            return Err(format!("{} does not provide {}", PROVIDERS[s.key.provider].name, question.noun()));
        }
        if question.lane() == Lane::Foreground {
            self.last_asked = Some(session);
        }
        s.request(question, json!({ "item": item }), request)
    }

    /// Ask server session `session` about `position` in `uri` (a file it need not have open): a level of a type
    /// hierarchy built from usages.
    pub fn ask_at(&mut self, session: u64, uri: &str, position: Value, request: u64, question: Question) -> Result<(), String> {
        self.cancel_lane(question.lane());
        let s = self.servers.iter_mut().find(|s| s.session == session && s.initialized()).ok_or("the language server stopped or restarted; run Type Hierarchy again")?;
        if !s.supports(question) {
            return Err(format!("{} does not provide type hierarchy", PROVIDERS[s.key.provider].name));
        }
        let mut params = json!({ "textDocument": { "uri": uri }, "position": position });
        if question == Question::TypeUsages {
            params["context"] = json!({ "includeDeclaration": true });
        }
        if question.lane() == Lane::Foreground {
            self.last_asked = Some(session);
        }
        s.request(question, params, request)
    }

    /// The diagnostics an initialized server last published for `path`, for the version they describe.
    /// Whether a server checks `path` for syntax only, being outside its build (see [`Outside`]).
    pub fn outside_build(&self, path: &Path) -> Option<&Outside> {
        self.servers.iter().filter(|s| s.initialized()).find_map(|s| s.outside.get(path))
    }

    pub fn diagnostics(&self, path: &Path) -> Option<Arc<diagnostics::FileDiagnostics>> {
        // A shell script's problems are ShellCheck's, as Lenz runs it; never bash-language-server's.
        if self.shell.checks(path) { return self.shell.latest(path)?.diagnostics.clone(); }
        let parts: Vec<&Arc<diagnostics::FileDiagnostics>> = self.servers.iter().filter(|s| s.initialized()).filter_map(|s| s.diagnostics.get(path)).collect();
        match parts.as_slice() {
            [] => None,
            [one] => Some((*one).clone()),
            // A template's views: each server's problems, together, for the newest version they describe.
            _ => {
                let key: Vec<_> = parts.iter().map(|d| Arc::downgrade(d)).collect();
                let Ok(mut merged) = self.merged.lock() else { return parts.first().map(|d| (*d).clone()) };
                if let Some((built, found)) = merged.get(path) && built.len() == key.len() && built.iter().zip(&key).all(|(a,b)| a.ptr_eq(b)) { return Some(found.clone()); }
                let found = Arc::new(diagnostics::FileDiagnostics::merged(&parts));
                merged.insert(path.to_owned(), (key, found.clone()));
                Some(found)
            }
        }
    }

    /// Known workspace publications only: no files are loaded and no extra servers are started.
    pub fn published_problems(&self) -> impl Iterator<Item = (&Path, &[diagnostics::PublishedDiagnostic])> {
        self.servers.iter().filter(|s| s.initialized()).flat_map(|s| s.published_problems.iter().filter(|(_, items)| !items.1.is_empty()).map(|(path, items)| (path.as_path(), items.1.as_slice())))
    }

    /// Lenz's latest check of shell script `path` (its shell, tools and ShellCheck's problems), while a tab shows it.
    pub fn shell_lint(&self, path: &Path) -> Option<&Arc<shell::Lint>> {
        self.shell.latest(path)
    }

    /// Whether server session `session` may run `command` for the user: Lenz allows it for that provider and the
    /// server declares it.
    pub fn runs_command(&self, session: u64, command: &str) -> bool {
        self.servers.iter().any(|s| s.session == session && s.initialized() && provider::runs_command(PROVIDERS[s.key.provider].id, command)
            && s.capabilities["executeCommandProvider"]["commands"].as_array().is_some_and(|c| c.iter().any(|c| c.as_str() == Some(command))))
    }

    /// Run `command` (`{command, arguments}`) on server session `session` in `lane`; an edit it sends back arrives
    /// as a reply to `request` carrying `edit` and `editId`, answered with [`Self::answer_edit`].
    pub fn execute_command(&mut self, session: u64, command: &Value, lane: Lane, request: u64) -> Result<(), String> {
        self.cancel_lane(lane);
        let name = command["command"].as_str().unwrap_or_default();
        if !self.runs_command(session, name) { return Err(format!("Lenz does not run the language server's `{name}` command")); }
        let s = self.servers.iter_mut().find(|s| s.session == session && s.initialized()).ok_or("the language server stopped or restarted")?;
        s.applying = Some((lane, request));
        let params = json!({ "command": name, "arguments": command.get("arguments").cloned().unwrap_or_else(|| json!([])) });
        s.request_method(lane, "workspace/executeCommand", params, request)
    }

    /// Answer the edit `id` a command sent back: applied, or refused with `reason`.
    pub fn answer_edit(&mut self, session: u64, id: Value, applied: bool, reason: &str) {
        let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return };
        let result = if applied { json!({ "applied": true }) } else { json!({ "applied": false, "failureReason": reason }) };
        let _ = s.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Whether server session `session` fills in suggestions on request (their import edits, for one).
    pub fn resolves_completion(&self, session: u64) -> bool {
        self.servers.iter().any(|s| s.session == session && s.initialized() && s.supports(Question::ResolveCompletion))
    }

    /// Ask server session `session` for the rest of one of its suggestions, `item` as it sent it.
    pub fn resolve_completion(&mut self, session: u64, item: Value, request: u64) -> Result<(), String> {
        self.cancel_lane(Lane::Completion);
        let s = self.servers.iter_mut().find(|s| s.session == session && s.initialized()).ok_or("the language server stopped or restarted; ask for completion again")?;
        if !s.supports(Question::ResolveCompletion) {
            return Err(format!("{} does not fill in suggestions", PROVIDERS[s.key.provider].name));
        }
        s.request(Question::ResolveCompletion, item, request)
    }

    /// Ask server session `session` for the documentation of one of its suggestions, `item` as it sent it.
    pub fn describe_completion(&mut self, session: u64, item: Value, request: u64) -> Result<(), String> {
        self.cancel_lane(Lane::CompletionDetail);
        let s = self.servers.iter_mut().find(|s| s.session == session && s.initialized()).ok_or("the language server stopped or restarted")?;
        if !s.supports(Question::DescribeCompletion) { return Err(format!("{} does not fill in suggestions", PROVIDERS[s.key.provider].name)); }
        s.request(Question::DescribeCompletion, item, request)
    }

    /// The characters after which the initialized server holding `path` shows parameter information unasked, and
    /// those that ask again while it is shown.
    pub fn signature_triggers(&self, path: &Path) -> (Vec<char>, Vec<char>) {
        // A template's views are held by one server each: the characters of any of them (asking routes by caret).
        let chars = |v: &Value| v.as_array().map(|t| t.iter().filter_map(|c| c.as_str()?.chars().next()).collect::<Vec<char>>()).unwrap_or_default();
        self.servers.iter().filter(|s| s.initialized() && s.open.contains_key(path))
            .fold((Vec::new(), Vec::new()), |(mut open, mut again), s| {
                open.extend(chars(&s.capabilities["signatureHelpProvider"]["triggerCharacters"]));
                again.extend(chars(&s.capabilities["signatureHelpProvider"]["retriggerCharacters"]));
                (open, again)
            })
    }

    /// Whether typing `typed` in `path` asks the initialized server holding it what to insert (its provider's
    /// `auto_insert`, unless that provider's settings for its root turn it off).
    pub fn auto_inserts(&self, path: &Path, typed: char) -> bool {
        self.servers.iter().filter(|s| s.initialized() && s.open.contains_key(path)).any(|s| {
            let provider = &PROVIDERS[s.key.provider];
            let Some(auto) = provider.auto_insert.as_ref().filter(|a| a.triggers.contains(&typed)) else { return false };
            self.settings.configuration(provider, Some(&s.key.root), Some(&format!("{}.{}", provider.config_section, auto.setting))) != Value::Bool(false)
        })
    }

    /// Whether Enter in `path` asks the initialized server holding it for its on-type edits: its provider allows it
    /// and the server lists `\n` among its on-type formatting triggers.
    pub fn formats_on_enter(&self, path: &Path) -> bool {
        self.servers.iter().filter(|s| s.initialized() && s.open.contains_key(path)).any(|s| {
            let options = &s.capabilities["documentOnTypeFormattingProvider"];
            let triggers = std::iter::once(&options["firstTriggerCharacter"]).chain(options["moreTriggerCharacter"].as_array().into_iter().flatten());
            PROVIDERS[s.key.provider].formats_on_enter && s.supports(Question::OnTypeFormatting) && triggers.into_iter().any(|t| t.as_str() == Some("\n"))
        })
    }

    /// The gem folders of server session `session`'s bundle, once it has listed them (see
    /// [`provider::Provider::dependencies`]).
    pub(crate) fn gem_roots(&self, session: u64) -> Option<(Arc<Vec<PathBuf>>, crate::ruby_declarations::SharedIndex)> {
        let server = self.servers.iter().find(|s| s.session == session)?;
        Some((server.gems.clone()?, server.gem_index.clone()))
    }

    /// The characters after which the initialized server holding `path` offers completion unasked.
    pub fn completion_triggers(&self, path: &Path) -> Vec<char> {
        self.servers.iter().filter(|s| s.initialized() && s.open.contains_key(path))
            .filter_map(|s| s.capabilities["completionProvider"]["triggerCharacters"].as_array())
            .flat_map(|t| t.iter().filter_map(|c| c.as_str()?.chars().next())).collect()
    }

    /// The initialized server holding `doc` at its version: its session.
    pub fn session_of(&self, doc: &Document) -> Option<u64> {
        self.servers.iter().find(|s| s.initialized() && s.open.get(doc.source()).is_some_and(|d| same_document(d, doc))).map(|s| s.session)
    }

    /// Ask every initialized server under browsing root `browse` (all, without one) for workspace symbols
    /// matching `query`. Returns the providers asked; `Err` when none can answer.
    pub fn symbols(&mut self, query: &str, request: u64, browse: Option<&Path>) -> Result<Vec<&'static str>, String> {
        self.cancel();
        let mut asked = Vec::new();
        let mut why = "No language server is running for this folder yet; open one of its source files first".to_string();
        for s in &mut self.servers {
            if !browse.is_none_or(|b| s.key.root.starts_with(b) || b.starts_with(&s.key.root)) || !s.initialized() {
                continue;
            }
            if !s.supports(Question::Symbols) {
                why = format!("{} does not provide workspace symbols", PROVIDERS[s.key.provider].name);
                continue;
            }
            if s.request(Question::Symbols, json!({ "query": query }), request).is_ok() {
                asked.push(PROVIDERS[s.key.provider].name);
            }
        }
        if asked.is_empty() { Err(why) } else { Ok(asked) }
    }

    /// A request waiting for its server, if `doc` is its document as it was asked about (else it is dropped).
    pub fn take_waiting(&mut self, doc: &Document) -> Option<(u64, usize, Question)> {
        let w = self.waiting.take()?;
        (w.path == doc.source() && w.version == doc.version()).then_some((w.request, w.offset, w.question))
    }

    /// The request waiting for its server to start, if any.
    pub fn waiting(&self) -> Option<u64> {
        self.waiting.as_ref().map(|w| w.request)
    }

    /// Stop waiting for or asking about the current request (best effort at the protocol level: replies are
    /// still checked against the current request).
    pub fn cancel(&mut self) {
        self.cancel_lane(Lane::Foreground);
    }

    /// Stop asking about `lane`'s request (for the foreground, also stop waiting for a server to start).
    pub fn cancel_lane(&mut self, lane: Lane) {
        if lane == Lane::Foreground {
            self.waiting = None;
        }
        let now = (self.clock)();
        for s in &mut self.servers {
            s.deferred.remove(&lane);
            if s.applying.is_some_and(|(l, _)| l == lane) { s.applying = None; }
            if let Some(PendingRequest { id, .. }) = s.pending.remove(&lane) {
                s.notify("$/cancelRequest", json!({ "id": id }));
            }
            s.touch(now);
        }
    }

    /// Restart the server for `doc`'s workspace (also one that failed or was not found): the old session's
    /// requests and virtual sources become obsolete; documents reopen in the new one.
    pub fn restart(&mut self, doc: &Document) -> bool {
        self.restart_source(doc.source_meta())
    }
    pub(crate) fn restart_source(&mut self, source: &crate::document::SourceMeta) -> bool {
        self.reload();
        let Some((p, resolved)) = self.resolved_source(source) else { return false };
        let Some(dir) = source.source().parent() else { return false };
        let key = (provider::primary(p), dir.to_owned());
        let Some(Some(root)) = resolved else {
            let removed = self.roots.remove(&key).is_some();
            if removed { self.invalidate_root_lookups(); }
            return removed;
        };
        let Some(i) = self.servers.iter().position(|s| s.key.provider == p && s.key.root == root) else {
            let removed = self.roots.remove(&key).is_some();
            if removed { self.invalidate_root_lookups(); }
            return removed;
        };
        let s = self.servers.remove(i);
        self.queued.retain(|q| *q != s.session);
        // Resolved again: which server serves the root may have changed (TypeScript 7 installed or removed).
        let primary = provider::primary(p);
        self.roots.retain(|(q, _), r| !(*q == primary && r.as_ref().is_some_and(|r| r.as_ref().is_some_and(|(_, at)| *at == root))));
        self.invalidate_root_lookups();
        if self.waiting.as_ref().is_some_and(|w| w.path.starts_with(&root)) {
            self.waiting = None;
        }
        s.stop();
        true
    }

    /// Trust `folder` (a canonical path: the browsing root, or the folder holding it), or keep it restricted,
    /// remembered across restarts: the servers of browsing root `browse`, those held back and those of workspaces in
    /// `folder` stop, and every workspace's server is chosen again (typescript-go depends on it), so held-back servers
    /// start (or trusted ones stay stopped) without reopening anything. Returns the settings to save.
    /// `inner` keeps the answers for folders inside `folder` (the dialog's Stay Restricted); else they are replaced.
    pub fn set_trust(&mut self, folder: PathBuf, trusted: bool, inner: bool, browse: Option<&Path>) -> Settings {
        self.reload();
        if !trusted && inner { self.settings.stay_restricted(folder.clone()); } else { self.settings.set_trust(folder.clone(), trusted); }
        self.restart_where(|me, s| browse.is_some_and(|b| s.key.root.starts_with(b)) || matches!(s.status, Status::Restricted(_))
            || me.real.get(&s.key.root).is_some_and(|r| r.0.starts_with(&folder)));
        self.settings.clone()
    }

    /// Another window (or the user) changed the settings file: its folder trust and the tools chosen for projects are
    /// taken over, and the servers whose trust or tools it changes stop and are chosen again (Stop Trusting in one window
    /// stops them in every window). Only the file's time and size are read unless it changed. Returns whether either
    /// changed.
    pub fn settings_changed(&mut self) -> bool {
        let now = stamp(&self.settings_file);
        if now == self.stamp { return false; }
        self.stamp = now;
        let disk = Settings::read(&self.settings_file);
        if disk.trusted == self.settings.trusted && disk.declined == self.settings.declined && disk.tools == self.settings.tools { return false; }
        let before = Settings {
            trusted: std::mem::replace(&mut self.settings.trusted, disk.trusted), declined: std::mem::replace(&mut self.settings.declined, disk.declined),
            tools: std::mem::replace(&mut self.settings.tools, disk.tools), ..Settings::default()
        };
        self.restart_where(|me, s| {
            let real = me.real.get(&s.key.root).map_or(s.key.root.as_path(), |r| r.0.as_path());
            before.trusted_folder(real) != me.settings.trusted_folder(real) || me.chosen_otherwise(&before, s)
        });
        true
    }

    /// The tools chosen for projects were saved: the servers that run on another one now start again.
    pub fn tools_changed(&mut self) {
        let before = Settings { tools: self.settings.tools.clone(), ..Settings::default() };
        self.reload();
        self.restart_where(|me, s| me.chosen_otherwise(&before, s));
    }

    /// Whether `server` runs on another environment than with the tools of `before`.
    fn chosen_otherwise(&self, before: &Settings, server: &Server) -> bool {
        let at = |settings: &Settings, language| match settings.environment(language, &server.key.root) { Some((_, Chosen::At(path))) => Some(path), _ => None };
        environment::of_server(PROVIDERS[server.key.provider].id).is_some_and(|(e, _)| at(before, e.key) != at(&self.settings, e.key))
    }

    /// Stop the servers `affected` picks and choose every workspace's server again (typescript-go depends on trust).
    fn restart_where(&mut self, affected: impl Fn(&Self, &Server) -> bool) {
        let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers).into_iter().partition(|s| affected(self, s));
        self.servers = keep;
        let servers = &self.servers;
        self.queued.retain(|q| servers.iter().any(|s| s.session == *q));
        self.waiting = None;
        self.roots.clear();
        self.invalidate_root_lookups();
        stop.into_iter().for_each(Server::stop);
    }

    /// Where the project's own programs for workspace `root` may be found, while the user trusts the folder deciding
    /// it (decided on its links resolved, once known): see [`provider::trusted_bound`].
    fn trusted(&self, root: &Path) -> Option<&Path> {
        let (real, bound) = self.real.get(root)?;
        bound.as_deref().filter(|_| self.settings.trust(real) == provider::Trust::Trusted)
    }

    /// What servers held back in a folder that is not trusted would run, since last asked, with their workspace roots'
    /// links resolved.
    pub fn take_trust_wanted(&mut self) -> Vec<(PathBuf, &'static str)> {
        std::mem::take(&mut self.trust_wanted)
    }

    /// Turn `provider` off (or on again) for browsing root `browse`, remembered across restarts. Turning it off
    /// stops its servers there. Returns the settings to save.
    pub fn set_enabled(&mut self, provider: usize, browse: PathBuf, enabled: bool) -> Settings {
        self.reload();
        let disabled = &mut self.settings.providers.entry(PROVIDERS[provider].id.into()).or_default().disabled;
        if enabled {
            disabled.remove(&browse);
        } else {
            disabled.insert(browse.clone());
            // Every server of this provider the window started (dependencies' workspaces too).
            let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers).into_iter().partition(|s| provider::primary(s.key.provider) == provider);
            self.servers = keep;
            let servers = &self.servers;
            self.queued.retain(|q| servers.iter().any(|s| s.session == *q));
            self.waiting = None;
            stop.into_iter().for_each(Server::stop);
        }
        self.settings.clone()
    }

    pub fn reload_runtime(&mut self, provider: &str) {
        self.reload();
        let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers).into_iter().partition(|s| PROVIDERS[s.key.provider].id == provider);
        self.servers = keep;
        self.queued.retain(|id| self.servers.iter().any(|s| s.session == *id));
        self.roots.retain(|(p, _), _| PROVIDERS[*p].id != provider);
        self.invalidate_root_lookups();
        stop.into_iter().for_each(Server::stop);
    }

    /// Reload saved overrides and stop only the affected workspace/provider; other projects keep running.
    pub fn reload_project(&mut self, provider: usize, root: &Path) {
        self.reload();
        let primary = provider::primary(provider);
        if self.waiting.as_ref().is_some_and(|w| w.path.parent().is_some_and(|dir|
            self.roots.get(&(primary, dir.to_owned())).is_some_and(|r|
                r.as_ref().is_some_and(|r| r.as_ref().is_some_and(|(p, at)| *p == provider && at == root))))) {
            self.waiting = None;
        }
        self.roots.retain(|_, r| !r.as_ref().is_some_and(|r| r.as_ref().is_some_and(|(p, at)| *p == provider && at == root)));
        self.invalidate_root_lookups();
        let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers).into_iter().partition(|s| s.key.provider == provider && s.key.root == root);
        self.servers = keep;
        self.queued.retain(|id| self.servers.iter().any(|s| s.session == *id));
        stop.into_iter().for_each(Server::stop);
    }

    /// Process groups of running servers, for memory sampling.
    pub fn groups(&self) -> Vec<(u64, u32)> {
        self.servers.iter().filter_map(|s| Some((s.session, s.process.lock().ok()?.child.as_ref()?.id()))).collect()
    }

    /// Combined resident memory of every server's process group, when sampled.
    pub fn memory(&self) -> u64 {
        self.servers.iter().filter_map(|s| s.memory).map(|(a, b)| a + b).sum()
    }

    /// Whether any server exists (running, starting or failed).
    pub fn running(&self) -> bool {
        !self.servers.is_empty()
    }

    /// What the clock says now.
    pub fn now(&self) -> std::time::Instant {
        (self.clock)()
    }

    /// Re-read the settings file (the user may have edited it) before acting on or saving settings.
    fn reload(&mut self) {
        self.settings = Settings::read(&self.settings_file);
        self.stamp = stamp(&self.settings_file);
        // Shell scripts are checked again with the settings as they are now.
        self.shell.again();
    }

    /// The display name of server session `session`: its provider and project (workspace root's name).
    pub fn origin(&self, session: u64) -> Option<String> {
        let s = self.servers.iter().find(|s| s.session == session)?;
        let root = s.key.root.file_name().map_or_else(|| s.key.root.display().to_string(), |n| n.to_string_lossy().into_owned());
        Some(format!("{} · {root}", PROVIDERS[s.key.provider].name))
    }

    /// Initializing/restarting servers have no settled baseline for content-based watch recovery.
    pub(crate) fn can_filter_changes(&self) -> bool {
        let mut found = false;
        for s in self.servers.iter().filter(|s| PROVIDERS[s.key.provider].watched_files) {
            if s.status != Status::Ready { return false; }
            found = true;
        }
        found
    }

    /// Tell client-watched servers about files under their root: true means changed/present, false deleted.
    /// Ruby LSP also indexes previously unknown files on Changed. Directory events are expanded by the session.
    pub fn files_changed(&mut self, changes: &[(PathBuf, bool)]) {
        for s in &mut self.servers {
            for (path, exists) in changes { if !exists { s.published_problems.remove(path); s.diagnostics.remove(path); s.outside.remove(path); } }
        }
        // Build files reach a server that re-imports from them (JDT LS) though it watches nothing else through Lenz.
        for s in self.servers.iter_mut().filter(|s| s.initialized() && !PROVIDERS[s.key.provider].watched_files && !PROVIDERS[s.key.provider].build_files.is_empty()) {
            let builds = PROVIDERS[s.key.provider].build_files;
            let events: Vec<Value> = changes.iter()
                .filter(|(p, _)| p.starts_with(&s.key.root) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| builds.contains(&n)))
                .map(|(p, exists)| json!({ "uri": lsp::file_uri(p), "type": if *exists { 2 } else { 3 } })).collect();
            if !events.is_empty() { s.notify("workspace/didChangeWatchedFiles", json!({ "changes": events })); }
        }
        for s in self.servers.iter_mut().filter(|s| s.initialized() && PROVIDERS[s.key.provider].watched_files) {
            let events: Vec<Value> = changes.iter().filter(|(p, _)| p.starts_with(&s.key.root)).map(|(p, exists)| json!({ "uri": lsp::file_uri(p), "type": if *exists { 2 } else { 3 } })).collect();
            if !events.is_empty() {
                s.notify("workspace/didChangeWatchedFiles", json!({ "changes": events }));
            }
            for (path, exists) in changes {
                if path.starts_with(&s.key.root) && s.open.contains_key(path) {
                    s.dirty_open.insert(path.clone(), *exists);
                    if *exists { s.refresh_index(path); }
                }
            }
        }
    }

    /// Why no initialized server under browsing root `browse` can be asked for workspace symbols, if none can.
    pub fn symbols_unavailable(&self, browse: Option<&Path>) -> Option<&'static str> {
        let running = || self.servers.iter().filter(|s| s.initialized() && browse.is_none_or(|b| s.key.root.starts_with(b) || b.starts_with(&s.key.root)));
        match running().next() {
            None => Some("No language server is running for this folder yet; open one of its source files"),
            Some(_) if running().any(|s| s.supports(Question::Symbols)) => None,
            Some(_) => Some("The language servers running for this folder do not provide workspace symbols; find declarations instead"),
        }
    }

    pub fn event(&mut self, event: Event, events: &async_channel::Sender<Completion>) -> Outcome {
        let mut outcome = match event {
            Event::Resolved { root_epoch, provider, dir, root, serve, real, trusted } => {
                if root_epoch != self.root_epoch {
                    Outcome::default()
                } else {
                    if let (Some(root), Some(real)) = (&root, real) { self.real.insert(root.clone(), (real, trusted)); }
                    // One choice per root: a server of the language already there keeps serving it.
                    let serve = root.as_ref().and_then(|r| self.servers.iter().find(|s| provider::primary(s.key.provider) == provider && s.key.root == *r)).map_or(serve, |s| s.key.provider);
                    self.roots.insert((provider, dir), Some(root.map(|r| (serve, r))));
                    Outcome { repaint: true, ready: true, ..Outcome::default() }
                }
            }
            Event::Detected { session, version } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                match version {
                    Ok(v) => s.version = Some(v).filter(|v| !v.is_empty()),
                    Err(why) => {
                        // The chosen version's own words say what installs it there.
                        s.status = Status::Missing(if s.key.launch.lacks.is_some() { why } else { format!("{why}. {}", PROVIDERS[s.key.provider].setup) });
                        s.initializing = None;
                    }
                }
                Outcome { repaint: true, ..Outcome::default() }
            }
            Event::Restricted { session, runs, held } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                if held {
                    s.status = Status::Restricted(runs);
                    s.initializing = None;
                }
                let real = self.real.get(&s.key.root).map_or_else(|| s.key.root.clone(), |r| r.0.clone());
                self.trust_wanted.push((real, runs));
                Outcome { repaint: true, ..Outcome::default() }
            }
            Event::Environment { session, line } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                s.environment = Some(line);
                Outcome { repaint: true, ..Outcome::default() }
            }
            Event::Exited { session, reason } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                if !matches!(s.status, Status::Missing(_)) {
                    s.status = Status::Failed(reason);
                }
                s.initializing = None;
                // A failed input writer can leave stdout held by a helper; do not rely on output EOF
                // to stop and reap the owned group.
                s.halt();
                s.open.clear(); s.desired.clear(); s.written.clear(); s.open_epoch.clear();
                s.flights.clear(); s.text_bytes = 0; s.refresh.clear();
                s.asked = Default::default();
                s.decor.clear();
                s.memory = None;
                let name = PROVIDERS[s.key.provider].name;
                // Every request still pending fails, in its own lane.
                let mut replies: Vec<_> = s
                    .pending
                    .drain()
                    .map(|(lane, pending)| Reply { lane, request: pending.request, session, encoding: s.encoding, provider: name, result: Err(format!("{name} stopped before answering")), indexing: false, sources: pending.sources })
                    .collect();
                replies.extend(s.deferred.drain().map(|(lane, d)| Reply { lane, request: d.request, session, encoding: s.encoding, provider: name, result: Err(format!("{name} stopped before answering")), indexing: false, sources: Default::default() }));
                Outcome { repaint: true, replies, ready: false, ..Outcome::default() }
            }
            Event::Written { session, token } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                if let Some(frame) = s.flights.remove(&token) {
                    s.text_bytes -= frame.document.wire_text().len();
                    if s.open_epoch.get(&frame.path) == Some(&frame.epoch) { s.written.insert(frame.path, frame.document); }
                    s.pump_text();
                }
                Outcome { ready: true, ..Outcome::default() }
            }
            Event::StartTimeout { session } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session && s.initializing.is_some()) else { return Outcome::default() };
                // It never finished initializing: stop it and say so; its slot goes to the next server.
                s.initializing = None;
                s.status = Status::Failed(format!("did not finish starting within {} s", START_TIMEOUT.as_secs()));
                s.halt();
                Outcome { repaint: true, ..Outcome::default() }
            }
            Event::Decoration { session, id, failed, body } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                s.decorated(id, failed, body)
            }
            Event::Message { session, message } => {
                let Some(s) = self.servers.iter_mut().find(|s| s.session == session) else { return Outcome::default() };
                let quiet = s.reindexing.is_some();
                let outcome = s.message(message, &self.settings, (self.clock)(), &mut self.notices, &mut self.logged);
                s.touch((self.clock)());
                if !quiet && s.reindexing.is_some() {
                    let events = events.clone();
                    let _ = std::thread::Builder::new().name("reader-quiet".into()).spawn(move || {
                        std::thread::sleep(REINDEX_QUIET);
                        let _ = events.send_blocking(Completion::Semantic(Event::Quiet));
                    });
                }
                outcome
            }
            // The session handles ticks (expiry and sampling); nothing else sends them here.
            Event::Tick => Outcome::default(),
            Event::Quiet => Outcome { repaint: true, ..Outcome::default() },
            Event::Memory(samples) => {
                for (session, server, helpers) in samples {
                    if let Some(s) = self.servers.iter_mut().find(|s| s.session == session) {
                        s.memory = Some((server, helpers));
                    }
                }
                Outcome { repaint: true, ..Outcome::default() }
            }
            Event::Linted { path, lint } => Outcome { repaint: self.shell.finished(path, lint), ..Outcome::default() },
        };
        for s in &mut self.servers { outcome.replies.extend(s.failed.drain().map(|(_, reply)| reply)); }
        self.start_queued(events);
        outcome
    }

    /// Set (or clear) the workspace root for `provider`'s files under browsing root `browse`. Its servers stop;
    /// documents reopen under the new root on the next sync. Returns the settings to save.
    pub fn set_root(&mut self, provider: usize, browse: PathBuf, root: Option<PathBuf>) -> Settings {
        self.reload();
        let roots = &mut self.settings.providers.entry(PROVIDERS[provider].id.into()).or_default().roots;
        match root {
            Some(r) => roots.insert(browse, r),
            None => roots.remove(&browse),
        };
        self.roots.retain(|(p, _), _| *p != provider);
        self.invalidate_root_lookups();
        let (stop, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.servers).into_iter().partition(|s| provider::primary(s.key.provider) == provider);
        self.servers = keep;
        let servers = &self.servers;
        self.queued.retain(|q| servers.iter().any(|s| s.session == *q));
        stop.into_iter().for_each(Server::stop);
        self.settings.clone()
    }

    pub fn restart_project(&mut self, browse: &Path) {
        let targets: Vec<_> = self.servers.iter().filter(|s| s.key.root.starts_with(browse) || browse.starts_with(&s.key.root))
            .map(|s| (s.key.provider, s.key.root.clone())).collect();
        for (provider, root) in targets { self.reload_project(provider, &root); }
    }

    /// Stop every server now (project closure): `shutdown` and `exit`, then the process group is killed if it
    /// lingers. Nothing waits on the UI thread.
    pub fn stop_all(&mut self) {
        self.waiting = None;
        self.queued.clear();
        self.roots.clear();
        self.invalidate_root_lookups();
        self.merged.get_mut().unwrap_or_else(|e|e.into_inner()).clear();
        std::mem::take(&mut self.servers).into_iter().for_each(Server::stop);
    }

    /// Ask `source`'s server (its very session) for the text of that virtual source, through the provider's
    /// documented method. `Err` when its session has ended or the provider has none.
    pub fn retrieve(&mut self, source: &VirtualSource, request: u64) -> Result<(), String> {
        let s = self.servers.iter_mut().find(|s| s.session == source.session).ok_or_else(|| format!("the {} session that named it has ended; ask again", source.provider))?;
        let method = PROVIDERS[s.key.provider].virtual_contents.ok_or_else(|| source.unavailable())?;
        if !s.initialized() { return Err(format!("{} is not ready", source.provider)); }
        // Now, whatever text is still to be sent: a library's source does not depend on it.
        s.request_now(Lane::Foreground, method, json!({ "uri": &*source.uri }), request)
    }

    /// The encoding of server session `session` (how positions in its answers count).
    pub fn encoding(&self, session: u64) -> Encoding {
        self.servers.iter().find(|s| s.session == session).map_or(Encoding::Utf16, |s| s.encoding)
    }

    /// Whether server session `session` is still this session's (not stopped or replaced).
    pub fn has_session(&self, session: u64) -> bool {
        self.servers.iter().any(|s| s.session == session)
    }

    pub(crate) fn take_failures(&mut self) -> Vec<Reply> {
        self.servers.iter_mut().flat_map(|s| s.failed.drain().map(|(_, reply)| reply)).collect()
    }

    /// The last desired documents, retained while a replacement is being prepared off the UI thread.
    /// The documents servers hold, by path: a template itself (as of the last sync) rather than one of its views, so
    /// passing these back to [`Self::sync`] sends each view to its own server again.
    pub(crate) fn desired(&self) -> HashMap<PathBuf, Arc<Document>> {
        self.servers.iter().flat_map(|s| s.desired.iter().map(|(p, d)| {
            let original = d.embedded().and_then(|_| self.templates.get(p)).filter(|t| same_document(t, d));
            (p.clone(), original.unwrap_or(d).clone())
        })).collect()
    }

    /// Whether a server has been sent this version of the document (what [`Semantics::ask`] requires).
    pub(crate) fn holds(&self, doc: &Document) -> bool {
        self.servers.iter().any(|s| s.desired.get(doc.source()).is_some_and(|d| same_document(d, doc)))
    }

    /// The snapshots server session `session` has open: what its positions are about.
    pub fn sent(&self, session: u64) -> HashMap<PathBuf, Arc<Document>> {
        self.servers.iter().find(|s| s.session == session).map(|s| s.written.clone()).unwrap_or_default()
    }

    /// Ask the servers holding `docs` (at their versions) for the decorations `wanted` they offer and were not
    /// asked about these versions.
    pub fn decorate(&mut self, docs: &[Arc<Document>], wanted: &[Decor]) {
        for doc in docs {
            // Decorations are not mapped through a template's projections: none is asked for.
            if doc.is_template() { continue; }
            let Some(s) = self.servers.iter_mut().find(|s| s.initialized() && s.open.get(doc.source()).is_some_and(|d| same_document(d, doc))) else { continue };
            for &kind in wanted {
                s.decorate(doc, kind);
            }
        }
    }

    /// The latest request asked about `path` for `kind` (`None`: none is current, e.g. after a refresh).
    pub fn latest(&self, path: &Path, kind: Decor) -> Option<i64> {
        self.servers.iter().find_map(|s| s.asked[kind as usize].get(path).map(|&(_, id, _)| id))
    }

    /// Forget every request about `kind` (its setting changed): pending ones are cancelled; the next sync asks again.
    pub fn forget(&mut self, kind: Decor) {
        for s in &mut self.servers {
            let pending: Vec<i64> = s.decor.iter().filter(|(_, d)| d.2 == kind).map(|(id, _)| *id).collect();
            for id in pending {
                s.decor.remove(&id);
                s.notify("$/cancelRequest", json!({ "id": format!("{}{id}", lsp::DECORATION) }));
            }
            s.asked[kind as usize].clear();
        }
    }

    /// Forget every decoration request about `path` (its view dropped what they gave, or would have given): pending
    /// ones are cancelled, and showing it again asks afresh even when its version is the one already asked about.
    pub fn forget_path(&mut self, path: &Path) {
        for s in &mut self.servers {
            let pending: Vec<i64> = s.decor.iter().filter(|(_, d)| d.0 == path).map(|(id, _)| *id).collect();
            for id in pending {
                s.decor.remove(&id);
                s.notify("$/cancelRequest", json!({ "id": format!("{}{id}", lsp::DECORATION) }));
            }
            for asked in &mut s.asked { asked.remove(path); }
        }
    }

    /// The name of `doc`'s running server when it does not offer `kind` (`None`: it does, or none runs for it).
    pub fn lacks(&self, doc: &Document, kind: Decor) -> Option<&'static str> {
        self.lacks_source(doc.source(), kind)
    }
    pub(crate) fn lacks_source(&self, source: &Path, kind: Decor) -> Option<&'static str> {
        let s = self.servers.iter().find(|s| s.initialized() && s.open.contains_key(source))?;
        (!s.offers(kind)).then_some(PROVIDERS[s.key.provider].name)
    }

    /// Process ids of launched servers.
    pub fn pids(&self) -> Vec<u32> {
        self.servers.iter().filter_map(|s| s.process.lock().ok()?.child.as_ref().map(Child::id)).collect()
    }
}

impl Drop for Semantics {
    fn drop(&mut self) {
        self.stop_all();
        // A process cannot rely on detached Rust shutdown threads once its last session owner is gone.
        for process in self.processes.iter().filter_map(std::sync::Weak::upgrade) {
            let child = process.lock().ok().and_then(|mut p| { p.stopped = true; p.stop_child() });
            if let Some(mut child) = child { let _ = child.wait(); }
        }
    }
}

fn same_document(a: &Document, b: &Document) -> bool {
    a.version() == b.version() && Arc::ptr_eq(a.source_meta(), b.source_meta())
}

impl Server {
    fn view(&self, now: std::time::Instant) -> ProviderView {
        let p = &PROVIDERS[self.key.provider];
        ProviderView {
            name: p.name,
            root: Some(self.key.root.clone()),
            status: self.status.clone(),
            version: self.version.clone(),
            // An unknown version is as untested as an unexpected one.
            untested: self.initialized() && self.version.as_ref().is_none_or(|v| p.tested.is_none_or(|t| !provider::is_tested(v, t))),
            limits: p.limits,
            memory: self.memory,
            // Its provider's own insertion request after them: no protocol capability declares it.
            supports: Question::ALL.into_iter().chain([Question::AutoInsert]).filter(|q| self.initialized() && self.supports(*q)).collect(),
            error: self.error.clone(),
            environment: self.environment.clone(),
            quiet: self.reindexing.is_some_and(|t| now.duration_since(t) < REINDEX_QUIET),
        }
    }

    /// Whether its capabilities include `question`'s operation.
    fn supports(&self, question: Question) -> bool {
        if PROVIDERS[self.key.provider].ignores.contains(&question.capability()) { return false; }
        if matches!(question, Question::ResolveCompletion | Question::DescribeCompletion) { return self.capabilities["completionProvider"]["resolveProvider"] == Value::Bool(true); }
        if question == Question::AutoInsert { return PROVIDERS[self.key.provider].auto_insert.is_some(); }
        self.capabilities.get(question.capability()).is_some_and(|v| !v.is_null() && *v != Value::Bool(false))
    }

    /// The answer to decoration request `id`: to decode, unless it failed (then asked again once the server has
    /// loaded) or was cancelled.
    fn decorated(&mut self, id: i64, failed: bool, body: Vec<u8>) -> Outcome {
        let Some((path, version, kind)) = self.decor.remove(&id) else { return Outcome::default() };
        if failed {
            if let Some(asked) = self.asked[kind as usize].get_mut(&path).filter(|(v, ..)| *v == version) {
                asked.2 = true;
            }
            return Outcome::default();
        }
        Outcome { decorations: vec![Decoration { session: self.session, id, path, version, kind, encoding: self.encoding, legend: self.legend.clone(), body }], ..Outcome::default() }
    }

    /// Whether its capabilities include `kind`.
    fn offers(&self, kind: Decor) -> bool {
        self.capabilities.get(kind.capability()).is_some_and(|v| !v.is_null() && *v != Value::Bool(false))
    }

    /// Ask for `kind` about `doc` (open at this version) unless asked already; an older request is cancelled.
    fn decorate(&mut self, doc: &Document, kind: Decor) {
        if !self.offers(kind) || self.text_pending() {
            return;
        }
        match self.asked[kind as usize].get(doc.source()) {
            Some(&(version, ..)) if version == doc.version() => return,
            Some(&(_, id, _)) if self.decor.remove(&id).is_some() => self.notify("$/cancelRequest", json!({ "id": format!("{}{id}", lsp::DECORATION) })),
            _ => {}
        }
        let uri = lsp::file_uri(doc.source());
        let params = match kind {
            Decor::Hints => json!({ "textDocument": { "uri": uri }, "range": { "start": { "line": 0, "character": 0 }, "end": lsp::position(doc, doc.text().len(), self.encoding) } }),
            Decor::Tokens => json!({ "textDocument": { "uri": uri } }),
        };
        self.next_id += 1;
        let id = self.next_id;
        if self.send(json!({ "jsonrpc": "2.0", "id": format!("{}{id}", lsp::DECORATION), "method": kind.method(), "params": params })).is_ok() {
            let early = self.status != Status::Ready;
            self.asked[kind as usize].insert(doc.source().to_owned(), (doc.version(), id, early));
            self.decor.insert(id, (doc.source().to_owned(), doc.version(), kind));
            self.idle_since = None;
        }
    }

    /// Send `question`'s request for session request `request`.
    fn request(&mut self, question: Question, params: Value, request: u64) -> Result<(), String> {
        self.request_method(question.lane(), question.method(), params, request)
    }

    fn request_method(&mut self, lane: Lane, method: &'static str, params: Value, request: u64) -> Result<(), String> {
        // Workspace and hierarchy questions also depend on preceding cross-file updates. Preserve the
        // old FIFO barrier while coalescing text, with one replaceable intent per existing lane.
        if self.text_pending() {
            self.deferred.insert(lane, Deferred { method, params, request, epoch: self.desired_epoch });
            self.idle_since = None;
            return Ok(());
        }
        self.request_now(lane, method, params, request)
    }

    /// As [`Self::request_method`], for what does not depend on the text sent before it.
    fn request_now(&mut self, lane: Lane, method: &'static str, params: Value, request: u64) -> Result<(), String> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let sources = if matches!(lane, Lane::Foreground | Lane::Hierarchy | Lane::Rename) {
            source_context(&self.open)
        } else { Default::default() };
        self.pending.insert(lane, PendingRequest { request, id, sources });
        self.idle_since = None;
        Ok(())
    }

    /// Idle when no tab holds its documents and nothing is pending, from the first moment that is so.
    fn touch(&mut self, now: std::time::Instant) {
        let idle = !self.held && self.debugged.is_empty() && self.open.is_empty() && self.pending.is_empty() && self.deferred.is_empty() && self.flights.is_empty() && self.initializing.is_none();
        self.idle_since = if idle { Some(self.idle_since.unwrap_or(now)) } else { None };
    }

    fn initialized(&self) -> bool {
        self.initializing.is_none() && matches!(self.status, Status::Indexing(_) | Status::Ready)
    }

    fn send(&self, message: Value) -> Result<(), String> {
        self.queue(Outgoing::Message(message))
    }

    fn queue(&self, message: Outgoing) -> Result<(), String> {
        self.outbox.try_send(message).map_err(|_| format!("{} is not reading its input", PROVIDERS[self.key.provider].name))
    }

    fn notify(&self, method: &str, params: Value) {
        let _ = self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Forget `path` as open and tell the server it closed.
    fn close_document(&mut self, path: &Path) {
        self.open.remove(path);
        self.written.remove(path);
        self.diagnostics.remove(path);
        self.open_epoch.remove(path);
        self.refresh.remove(path);
        self.asked.iter_mut().for_each(|a| { a.remove(path); });
        self.decor.retain(|_, d| d.0 != path);
        // The close stays after any in-flight old text and before a future reopen. Its credit
        // remains outstanding, including when the same URI returns before the acknowledgement.
        self.notify("textDocument/didClose", json!({ "textDocument": { "uri": lsp::file_uri(path) } }));
    }

    /// After JDT LS re-imported its project, open files keep their old project's errors (a wrong package, unresolved
    /// types) until reopened: close each, then open the wanted ones again.
    fn reopen_documents(&mut self) {
        let open: Vec<PathBuf> = self.open.keys().cloned().collect();
        for path in open { self.close_document(&path); }
        self.pump_text();
    }

    fn refresh_index(&mut self, path: &Path) {
        // Ruby LSP indexes open-file changes during document requests; watcher reports alone are ignored.
        if PROVIDERS[self.key.provider].id != "ruby-lsp" || !self.supports(Question::FileSymbols) { return; }
        if self.text_pending() { self.refresh.insert(path.to_owned()); return; }
        self.index_now(path);
    }

    /// Ask Ruby LSP for `path`'s symbols now, which makes it index the text it holds (the reply is discarded).
    fn index_now(&mut self, path: &Path) {
        if PROVIDERS[self.key.provider].id != "ruby-lsp" || !self.supports(Question::FileSymbols) { return; }
        self.next_id += 1;
        // No pending lane: the reply is intentionally discarded and cannot replace a user's navigation.
        if let Err(why) = self.send(json!({ "jsonrpc": "2.0", "id": self.next_id, "method": Question::FileSymbols.method(), "params": { "textDocument": { "uri": lsp::file_uri(path) } } })) {
            self.status = Status::Failed(why);
            self.halt();
        }
    }

    /// Open, update or close documents so the server eventually holds exactly the live desired set.
    fn reconcile(&mut self, docs: HashMap<PathBuf, Arc<Document>>) {
        if docs.len() != self.desired.len() || docs.iter().any(|(p, d)| self.desired.get(p).is_none_or(|old| !same_document(old, d))) {
            self.desired_epoch += 1;
            let deferred = std::mem::take(&mut self.deferred);
            for (lane, d) in deferred { self.failed.insert(lane, self.failed_reply(lane, d.request, "the source changed before the request was sent")); }
        }
        let gone: Vec<PathBuf> = self.open.keys().filter(|p| !docs.contains_key(*p)).cloned().collect();
        for path in gone {
            self.close_document(&path);
            if let Some(exists) = self.dirty_open.remove(&path) {
                self.notify("workspace/didChangeWatchedFiles", json!({ "changes": [{ "uri": lsp::file_uri(&path), "type": if exists { 2 } else { 3 } }] }));
            }
        }
        self.desired = docs;
        self.refresh.retain(|p| self.desired.contains_key(p));
        self.pump_text();
    }

    /// The server has applied the text sent before its barrier: the questions, problem pulls and refreshes held
    /// for it go now.
    fn settled(&mut self) {
        self.settling = None;
        self.settle_waits = 0;
        for path in std::mem::take(&mut self.unpulled) {
            if let Some(doc) = self.open.get(&path).cloned() { self.pull_diagnostics(&path, &doc); }
        }
        self.pump_text();
    }

    /// Called each tick: a barrier unanswered for [`SETTLE_TICKS`] ticks is given up on, so a server that never
    /// answers it cannot hold every question back.
    fn settle_late(&mut self) -> bool {
        if self.settling.is_none() { return false; }
        self.settle_waits += 1;
        if self.settle_waits < SETTLE_TICKS { return false; }
        self.settled();
        true
    }

    fn text_pending(&self) -> bool {
        self.settling.is_some() || self.desired.iter().any(|(path, doc)| self.open.get(path).is_none_or(|sent| !same_document(sent, doc)))
    }

    fn failed_reply(&self, lane: Lane, request: u64, why: &str) -> Reply {
        Reply { lane, request, session: self.session, encoding: self.encoding, provider: PROVIDERS[self.key.provider].name, result: Err(why.to_owned()), indexing: false, sources: Default::default() }
    }

    fn pump_text(&mut self) {
        if !self.initialized() { return; }
        let mut sent = false;
        let wanted: Vec<_> = self.desired.iter().filter(|(path, doc)| self.open.get(*path).is_none_or(|sent| !same_document(sent, doc)))
            .map(|(path, doc)| (path.clone(), doc.clone())).collect();
        for (path, doc) in wanted {
            if self.flights.len() == TEXT_FRAMES { break; }
            if self.flights.values().any(|f| f.path == path) || doc.wire_text().len() > TEXT_BYTES.saturating_sub(self.text_bytes) { continue; }
            self.next_text += 1;
            let token = self.next_text;
            // A template's view is sent as its embedded language (`ruby`, `html`), its projection as the text.
            let language = (!self.open.contains_key(&path)).then(|| doc.served_language().map_or("plaintext", |l| (PROVIDERS[self.key.provider].language_id)(l, &path)));
            let epoch = *self.open_epoch.entry(path.clone()).or_insert(token);
            // A server asking for incremental changes is sent one change replacing the whole text it holds: Ruby LSP
            // 0.26.11 cannot apply a change without a range, and the spec's full-text form leaves it on the old text.
            let incremental = matches!(&self.capabilities["textDocumentSync"], Value::Number(n) if n.as_u64() == Some(2)) || self.capabilities["textDocumentSync"]["change"] == 2;
            let whole = (language.is_none() && incremental).then(|| self.open.get(&path)).flatten()
                .map(|before| json!({ "start": { "line": 0, "character": 0 }, "end": lsp::end(before, self.encoding) }));
            if let Err(why) = self.queue(Outgoing::Text { token, uri: lsp::file_uri(&path), language, version: doc.version(), text: doc.wire_text().clone(), whole }) {
                self.status = Status::Failed(why);
                self.halt();
                return;
            }
            self.text_bytes += doc.wire_text().len();
            // A Rails view's Ruby declares its context (see `template::Projection::indexed`): asked for its symbols
            // right behind its opening, before any edit or question, so Ruby LSP indexes it first.
            if language.is_some() && doc.embedded().is_some_and(|p| p.indexed()) { self.index_now(&path); }
            self.flights.insert(token, TextFlight { path: path.clone(), document: doc.clone(), epoch });
            // A server that answers problems when asked (Kotlin LSP stops publishing after the first versions): ask
            // about this text, queued behind it so the server has it first (behind its barrier, for one that has one).
            if PROVIDERS[self.key.provider].sync_barrier.is_some() { self.unpulled.insert(path.clone()); } else { self.pull_diagnostics(&path, &doc); }
            sent = true;
            self.open.insert(path.clone(), doc);
            if language.is_none() && PROVIDERS[self.key.provider].watched_files {
                self.dirty_open.insert(path.clone(), true);
                self.refresh.insert(path);
            }
        }
        // Ruby LSP 0.26.11 applies `didChange` on its worker thread but parses a document on its reader thread as soon
        // as a request about it arrives: a request right behind an edit was parsed on the text before it, answered
        // from that parse on the worker, and the answer cached under the edited text (a deletion undone at once left
        // the old text's syntax errors at the restored text's offsets until the file was reopened). Its worker answers
        // in order, so a document-free request's answer means every text before it has been applied.
        if sent && let Some(method) = PROVIDERS[self.key.provider].sync_barrier {
            self.next_id += 1;
            let id = self.next_id;
            if self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": {} })).is_ok() {
                self.settling = Some(id);
                self.settle_waits = 0;
            }
        }
        if self.text_pending() { return; }
        for (lane, d) in std::mem::take(&mut self.deferred) {
            if d.epoch != self.desired_epoch { self.failed.insert(lane, self.failed_reply(lane, d.request, "the source changed before the request was sent")); }
            else if let Err(why) = self.request_method(lane, d.method, d.params, d.request) { self.failed.insert(lane, self.failed_reply(lane, d.request, &why)); }
        }
        for path in std::mem::take(&mut self.refresh) { self.refresh_index(&path); }
    }

    /// Ask a server that declares `diagnosticProvider` for the problems of `doc`, the text it was last sent for `path`.
    fn pull_diagnostics(&mut self, path: &Path, doc: &Arc<Document>) {
        if self.capabilities.get("diagnosticProvider").is_none_or(Value::is_null) { return; }
        self.next_id += 1;
        let id = self.next_id;
        if self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "textDocument/diagnostic", "params": { "textDocument": { "uri": lsp::file_uri(path) } } })).is_ok() {
            self.pulls.retain(|_, d| d.source() != path);
            self.pulls.insert(id, doc.clone());
        }
    }

    fn message(&mut self, m: Value, settings: &Settings, now: std::time::Instant, notices: &mut Vec<String>, logged: &mut Vec<String>) -> Outcome {
        let name = PROVIDERS[self.key.provider].name;
        match (m.get("method").and_then(Value::as_str), m.get("id").cloned()) {
            (Some(method), Some(id)) => {
                // A request from the server: the reader never applies edits; configuration is the user's settings.
                let result = match method {
                    // An edit sent back by a command the user picked: its owner decides, then answers it.
                    "workspace/applyEdit" if self.applying.is_some() => {
                        let Some((lane, request)) = self.applying else { return Outcome::default() };
                        let result = Ok(json!({ "edit": m["params"]["edit"], "editId": id }));
                        return Outcome { repaint: true, replies: vec![Reply { lane, request, session: self.session, encoding: self.encoding, provider: name, result, indexing: false, sources: Default::default() }], ..Outcome::default() };
                    }
                    "workspace/applyEdit" => {
                        notices.push(format!("{name} asked to edit files on its own; declined: a language server's edits apply only as part of an action you choose"));
                        Ok(json!({ "applied": false, "failureReason": "Lenz applies language-server edits only within actions the user chooses" }))
                    }
                    "workspace/configuration" => {
                        let provider = &PROVIDERS[self.key.provider];
                        let items = m["params"]["items"].as_array().map_or(&[][..], Vec::as_slice);
                        Ok(Value::Array(items.iter().map(|i| match i["section"].as_str() {
                            // A relative interpreter is withheld whichever way it is asked.
                            Some("python.pythonPath") => sent(&self.key, json!({ "pythonPath": settings.configuration(provider, Some(&self.key.root), Some("python.pythonPath")) }))["pythonPath"].clone(),
                            section => sent(&self.key, settings.configuration(provider, Some(&self.key.root), section)),
                        }).collect()))
                    }
                    "window/workDoneProgress/create" | "client/registerCapability" | "client/unregisterCapability" | "window/showMessageRequest" => Ok(Value::Null),
                    // Its results changed: forget what was asked; the next sync asks again.
                    "workspace/inlayHint/refresh" => {
                        self.asked[Decor::Hints as usize].clear();
                        self.decor.retain(|_, d| d.2 != Decor::Hints); // their answers are superseded
                        Ok(Value::Null)
                    }
                    // Its problems changed (rust-analyzer once its workspace has loaded): ask again about each open text.
                    "workspace/diagnostic/refresh" => {
                        for (path, doc) in self.open.clone() { self.pull_diagnostics(&path, &doc); }
                        Ok(Value::Null)
                    }
                    "workspace/semanticTokens/refresh" => {
                        self.asked[Decor::Tokens as usize].clear();
                        self.decor.retain(|_, d| d.2 != Decor::Tokens);
                        Ok(Value::Null)
                    }
                    "workspace/workspaceFolders" => Ok(json!([{ "uri": lsp::file_uri(&self.key.root), "name": "" }])),
                    // A remote schema yaml-language-server asks Lenz for (it was told to, unless the user allows downloads):
                    // never fetched. Its answer becomes the file's problem.
                    "vscode/content" => Err(json!({ "code": -32803, "message": "Lenz does not download schemas; use a local schema file, or set `remoteSchemas` to true in this provider's settings" })),
                    _ => Err(json!({ "code": -32601, "message": format!("{method} is not supported by the reader") })),
                };
                let _ = self.send(match result {
                    Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
                    Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }),
                });
                Outcome::default()
            }
            (Some(method), None) => self.notification(method, &m["params"], now, notices, logged),
            (None, Some(id)) => {
                let id = id.as_i64();
                // Problems asked about one version: kept as a publication for exactly that text would be.
                if id.is_some() && id == self.gems_request {
                    self.gems_request = None;
                    let paths = m["result"].as_array().map(|gems| gems.iter().filter_map(|g| g["path"].as_str()).map(PathBuf::from).collect()).unwrap_or_default();
                    self.gems = Some(Arc::new(paths));
                    return Outcome::default();
                }
                if id.is_some() && id == self.settling {
                    self.settled();
                    return Outcome { ready: true, repaint: true, ..Outcome::default() };
                }
                if let Some(doc) = id.and_then(|id| self.pulls.remove(&id)) {
                    if m["result"]["kind"] != "full" { return Outcome::default(); }
                    let params = json!({ "diagnostics": m["result"]["items"] });
                    let Some(found) = diagnostics::parse(&params, &doc, self.encoding) else { return Outcome::default() };
                    self.diagnostics.insert(doc.source().to_owned(), Arc::new(found));
                    return Outcome { repaint: true, ..Outcome::default() };
                }
                if id.is_some() && id == self.initializing {
                    self.initializing = None;
                    if let Some(e) = m.get("error") {
                        self.status = Status::Failed(format!("initialization failed: {}", e["message"].as_str().unwrap_or("unknown error")));
                        return Outcome { repaint: true, ..Outcome::default() };
                    }
                    self.capabilities = m["result"]["capabilities"].clone();
                    self.legend = Arc::new(Legend::new(&self.capabilities["semanticTokensProvider"]["legend"]));
                    self.initialized_at = Some(now);
                    if self.version.is_none() {
                        // Its own name and version, for providers without a version flag.
                        let info = &m["result"]["serverInfo"];
                        self.version = info["version"].as_str().map(|v| match info["name"].as_str() {
                            Some(n) => format!("{n} {v}"),
                            None => v.to_owned(),
                        });
                    }
                    self.encoding = Encoding::negotiated(&self.capabilities);
                    self.notify("initialized", json!({}));
                    if let Some(method) = PROVIDERS[self.key.provider].dependencies {
                        self.next_id += 1;
                        if self.send(json!({ "jsonrpc": "2.0", "id": self.next_id, "method": method, "params": {} })).is_ok() { self.gems_request = Some(self.next_id); }
                    }
                    let provider = &PROVIDERS[self.key.provider];
                    for (method, params) in (provider.registrations)(&settings.initialization(provider, Some(&self.key.root))) {
                        self.notify(method, params);
                    }
                    // A server that reports its own status is busy until it first says otherwise.
                    self.busy = PROVIDERS[self.key.provider].reports_status;
                    self.status = Status::Indexing(String::new());
                    self.update_status(now);
                    return Outcome { repaint: true, ready: true, ..Outcome::default() };
                }
                let Some(lane) = self.pending.iter().find(|(_, pending)| Some(pending.id) == id).map(|(l, _)| *l) else { return Outcome::default() };
                let Some(PendingRequest { request, sources, .. }) = self.pending.remove(&lane) else { return Outcome::default() };
                if self.applying == Some((lane, request)) { self.applying = None; }
                let result = match m.get("error") {
                    Some(e) => Err(format!("{name} failed: {}", e["message"].as_str().unwrap_or("unknown error"))),
                    None => Ok(m.get("result").cloned().unwrap_or(Value::Null)),
                };
                // Still indexing, or (for a server that never says) just started.
                let no_status = !PROVIDERS[self.key.provider].reports_status;
                // A ready server's brief indexing (jdtls validates documents around requests) is not loading.
                let brief = self.reindexing.is_some_and(|t| now.duration_since(t) < REINDEX_QUIET);
                let indexing = matches!(self.status, Status::Indexing(_)) && !brief || no_status && self.initialized_at.is_some_and(|t| now.duration_since(t) < UNREPORTED_WARMUP);
                Outcome { repaint: true, replies: vec![Reply { lane, request, session: self.session, encoding: self.encoding, provider: name, result, indexing, sources }], ready: false, ..Outcome::default() }
            }
            (None, None) => Outcome::default(),
        }
    }

    fn notification(&mut self, method: &str, params: &Value, now: std::time::Instant, notices: &mut Vec<String>, logged: &mut Vec<String>) -> Outcome {
        match method {
            "$/progress" => {
                let token = match &params["token"] {
                    Value::String(s) => s.clone(),
                    t => t.to_string(),
                };
                let value = &params["value"];
                match value["kind"].as_str() {
                    Some("end") => {
                        self.progress.remove(&token);
                    }
                    Some("begin") => {
                        let mut progress = Progress { title: value["title"].as_str().unwrap_or_default().to_owned(), ..Progress::default() };
                        progress.update(value);
                        self.progress.insert(token, progress);
                    }
                    Some("report") => {
                        if let Some(progress) = self.progress.get_mut(&token) { progress.update(value); }
                    }
                    _ => return Outcome::default(),
                }
            }
            // Kept only for the exact text the server was sent; a version it was not sent is dropped, not misplaced.
            "textDocument/publishDiagnostics" => {
                let Some(path) = params["uri"].as_str().and_then(lsp::uri_path) else { return Outcome::default() };
                // JDT LS 1.63: code "32" "X is not on the classpath of project P, only syntax errors are reported",
                // code "16" "X is a non-project file, only syntax errors are reported" (source "Java", line 0).
                let outside = params["diagnostics"].as_array().into_iter().flatten().find_map(|d| {
                    let code = d["code"].as_str().or(None).map(str::to_owned).or_else(|| d["code"].as_u64().map(|c| c.to_string()))?;
                    (d["source"].as_str() == Some("Java") && matches!(code.as_str(), "32" | "16"))
                        .then(|| Outside { message: d["message"].as_str().unwrap_or_default().chars().take(300).collect(), no_project: code == "16" })
                });
                match outside { Some(o) => { self.outside.insert(path.clone(), o); } None => { self.outside.remove(&path); } }
                // Its reply can be read before the writer reports the text written: the frame still in flight is it.
                let version = params["version"].as_u64();
                if params.get("version").filter(|v| !v.is_null()).is_some_and(|_| version.is_none()) { return Outcome::default(); }
                if self.published_problems.get(&path).is_some_and(|(old, _)| version.zip(*old).is_some_and(|(new, old)| new < old)) { return Outcome::default(); }
                let flying = self.flights.values().find(|f| f.path == path && version == Some(f.document.version())).map(|f| &f.document);
                let doc = flying.or_else(|| self.written.get(&path));
                // A server may validate unopened workspace files. Retain compact, bounded publications; they
                // are listed as server locations, never interpreted as offsets into unobserved text.
                let Some(doc) = doc else {
                    if path.starts_with(&self.key.root) && (self.published_problems.len() < 1024 || self.published_problems.contains_key(&path)) {
                        let items = diagnostics::publication(params);
                        self.published_problems.insert(path, (version, items));
                    }
                    return Outcome { repaint: true, ..Outcome::default() };
                };
                if self.diagnostics.get(&path).is_some_and(|found| found.newer_than(doc)) { return Outcome::default(); }
                match diagnostics::parse(params, doc, self.encoding) {
                    Some(found) => {
                        let items = diagnostics::publication(params);
                        if self.published_problems.len() < 1024 || self.published_problems.contains_key(&path) { self.published_problems.insert(path.clone(), (version, items)); }
                        self.diagnostics.insert(path, Arc::new(found));
                    }
                    None => return Outcome::default(),
                }
                return Outcome { repaint: true, ..Outcome::default() };
            }
            "experimental/serverStatus" => self.busy = params["quiescent"] == Value::Bool(false),
            // JDT LS: `Starting` … `ServiceReady`; `Error` says what went wrong.
            "language/status" => match params["type"].as_str() {
                Some("ServiceReady" | "Started") => self.busy = false,
                Some("Starting") => self.busy = true,
                // "Updating demo configuration" / "Updating project configurations...": a re-import, which the next
                // ProjectStatus OK ends (one also comes at every start, which reopens nothing).
                Some("Message") if params["message"].as_str().is_some_and(|m| m.starts_with("Updating")) => { self.reimporting = true; return Outcome::default(); }
                Some("ProjectStatus") if self.reimporting => {
                    self.reimporting = false;
                    self.reopen_documents();
                    return Outcome { repaint: true, ..Outcome::default() };
                }
                Some("Error") => {
                    notices.push(format!("{}: {}", PROVIDERS[self.key.provider].name, params["message"].as_str().unwrap_or_default()));
                    return Outcome { repaint: true, ..Outcome::default() };
                }
                _ => return Outcome::default(),
            },
            // An error it reports (Ruby LSP 0.26.11 logs a failed `initialized` and keeps running): kept to be shown.
            "window/logMessage" if params["type"].as_u64() == Some(1) => {
                let message = params["message"].as_str().unwrap_or_default();
                self.error = Some(error_text(message));
                logged.push(format!("{} error: {message}", PROVIDERS[self.key.provider].name));
                return Outcome { repaint: true, ..Outcome::default() };
            }
            "window/showMessage" if params["type"].as_u64().is_some_and(|t| t <= 2) => {
                if params["type"].as_u64() == Some(1) {
                    let message = params["message"].as_str().unwrap_or_default();
                    self.error = Some(error_text(message));
                    logged.push(format!("{} error: {message}", PROVIDERS[self.key.provider].name));
                }
                notices.push(format!("{}: {}", PROVIDERS[self.key.provider].name, params["message"].as_str().unwrap_or_default()));
                return Outcome { repaint: true, ..Outcome::default() };
            }
            _ => return Outcome::default(),
        }
        let before = self.status.clone();
        self.update_status(now);
        if matches!(before, Status::Indexing(_)) && self.status == Status::Ready {
            // What was asked while loading may be empty (rust-analyzer) or refused (`ContentModified`): asked again
            // (the answer still to come is dropped).
            for a in &mut self.asked {
                let decor = &mut self.decor;
                a.retain(|_, (_, id, early)| {
                    if *early {
                        decor.remove(id); // superseded by the answer asked for next
                    }
                    !*early
                });
            }
        }
        Outcome { repaint: before != self.status, ..Outcome::default() }
    }

    /// Initialization is not readiness: reported work in progress (or rust-analyzer's own status) keeps it
    /// indexing.
    fn update_status(&mut self, now: std::time::Instant) {
        if !self.initialized() {
            return;
        }
        let was_ready = self.status == Status::Ready;
        self.status = match (self.progress.iter().min_by(|a, b| a.0.cmp(b.0)), self.busy) {
            (Some((_, w)), _) => Status::Indexing(w.summary()),
            (None, true) => Status::Indexing("loading the workspace".into()),
            (None, false) => Status::Ready,
        };
        match &self.status {
            Status::Indexing(_) if was_ready => self.reindexing = Some(now),
            Status::Indexing(_) => {}
            _ => self.reindexing = None,
        }
    }

    fn stop(self) {
        self.halt();
    }

    /// `shutdown` and `exit`, then (off the UI thread) wait briefly and kill the process group if it lingers.
    fn halt(&self) {
        let _ = self.send(json!({ "jsonrpc": "2.0", "id": self.next_id + 1, "method": "shutdown" }));
        self.notify("exit", Value::Null);
        self.outbox.close(); // the writer sends what is queued, then closes the server's input
        let process = self.process.clone();
        if let Ok(mut p) = process.lock() {
            p.stopped = true; // a launch still in progress kills what it starts; its output reader leaves it to us
            if p.child.is_none() {
                return;
            }
        }
        let _ = std::thread::Builder::new().name("reader-server-stop".into()).spawn(move || {
            let deadline = std::time::Instant::now() + STOP_GRACE;
            // Its output closing means it exited (unreaped, so its id is still reserved) or is about to.
            while std::time::Instant::now() < deadline && process.lock().is_ok_and(|p| !p.closed && p.child.is_some()) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let child = process.lock().ok().and_then(|mut p| p.stop_child());
            if let Some(mut child) = child {
                let _ = child.wait();
            }
        });
    }
}

/// Kill the server and anything it started in its process group (build helpers, proc-macro servers).
pub(crate) fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        // `--` keeps the negative group id an operand: procps-ng 4.0.4 reads `-423` as group 4 (and a group id
        // starting with 1 as -1, every process the user may signal).
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{}", child.id())]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

/// A server's error message as shown: its first lines, displayable and bounded.
fn error_text(message: &str) -> String {
    let mut text = message.lines().take(12).map(|l| lenz_content::display::display_line(l).0).collect::<Vec<_>>().join("\n");
    let mut end = text.len().min(2000);
    while !text.is_char_boundary(end) { end -= 1; }
    if end < text.len() { text.truncate(end); text.push('…'); }
    text
}

/// Keep the start and end of stderr, including unterminated lines, within 8 KiB of raw bytes.
#[derive(Default)]
struct Stderr {
    head: Vec<u8>,
    tail: VecDeque<u8>,
    omitted: usize,
}

impl Stderr {
    fn push(&mut self, bytes: &[u8]) {
        const HALF: usize = 4096;
        let first = bytes.len().min(HALF - self.head.len());
        self.head.extend_from_slice(&bytes[..first]);
        let bytes = &bytes[first..];
        let overflow = (self.tail.len() + bytes.len()).saturating_sub(HALF);
        self.omitted = self.omitted.saturating_add(overflow);
        self.tail.drain(..overflow.min(self.tail.len()));
        self.tail.extend(&bytes[bytes.len().saturating_sub(HALF)..]);
    }

    fn summary(&self) -> String {
        let mut bytes = self.head.clone();
        if self.omitted > 0 {
            bytes.extend_from_slice(format!(" | [stderr truncated: {} bytes omitted] | ", self.omitted).as_bytes());
        }
        bytes.extend(self.tail.iter());
        String::from_utf8_lossy(&bytes).lines().map(str::trim).filter(|s| !s.is_empty())
            .map(|line| lenz_content::display::expand_tabs(line).0).collect::<Vec<_>>().join(" | ")
    }
}

/// Runtime evidence is gathered only after a failure, with the launch's own executable search path.
fn runtime_failure(key: &Key, provider: &Provider, exe: &Path) -> String {
    let (label, flag, runtime) = match provider.id {
        "pyright" => ("Node.js", "--version", provider::find_executable(Path::new("node"), key.launch.path())),
        "jdtls" => {
            let home = key.launch.env.iter().find(|(k, _)| k == "JAVA_HOME").map(|(_, v)| std::ffi::OsString::from(v))
                .or_else(|| std::env::var_os("JAVA_HOME"));
            let java = java::configured(&key.launch.args)
                .or_else(|| home.map(|home| PathBuf::from(home).join("bin").join(if cfg!(windows) { "java.exe" } else { "java" })))
                .map(|p| provider::find_executable(&p, key.launch.path()).unwrap_or(p))
                .or_else(|| provider::find_executable(Path::new("java"), key.launch.path()));
            ("Java", "-version", java)
        }
        _ => return String::new(),
    };
    let details = match runtime {
        Some(path) => {
            let version = runtime::version_in(&path, flag, &key.launch.env, Some(probe_dir(key))).unwrap_or_else(|e| format!("version unavailable: {e}"));
            let version = version.lines().collect::<Vec<_>>().join(" | ");
            format!("; {label}: {} ({version})", path.display())
        }
        None => format!("; {label}: executable not found on the launch PATH"),
    };
    let requirement = (provider.id == "pyright").then(|| exe.canonicalize().ok()).flatten().and_then(|real| {
        real.ancestors().skip(1).take(4).find_map(|dir| {
            let json: Value = serde_json::from_slice(&lenz_content::theme::read_bounded(&dir.join("package.json")).ok()?).ok()?;
            (json["name"] == "pyright").then(|| json["engines"]["node"].as_str().map(str::to_owned)).flatten()
        })
    });
    // Settings, executable paths and manifests are external text too.
    lenz_content::display::expand_tabs(&format!("{details}{}", requirement.map(|r| format!("; Pyright package engines.node: {r}")).unwrap_or_default())).0
}

/// A settings file's modification time and size (`None`: it cannot be read).
fn stamp(file: &Path) -> Option<(std::time::SystemTime, u64)> {
    std::fs::metadata(file).ok().and_then(|m| Some((m.modified().ok()?, m.len())))
}

/// A provider's settings as server `key` receives them: Pyright's leave out a project's interpreter outside the folder
/// where the project's own programs may run ([`python::sent`]).
fn sent(key: &Key, settings: Value) -> Value {
    if PROVIDERS[key.provider].id == "pyright" { python::sent(settings, &key.root, key.launch.trusted.as_deref()) } else { settings }
}

/// Where a server's version (and its runtime's) is asked: its workspace in a folder the user trusts, else outside any
/// project, so that a version manager's shim does not read the project's toolchain files.
fn probe_dir(key: &Key) -> &Path {
    if key.launch.trusted.is_some() { &key.root } else { Path::new(runtime::NEUTRAL) }
}

/// Launch a server off the UI thread: check `--version`, start the process in its own process group, then pump
/// its input from `inbox` and its output into `events` until it exits.
#[allow(clippy::too_many_arguments)]
fn spawn_server(key: Key, provider: &'static Provider, data: Option<(&'static str, PathBuf)>, debugger: Option<PathBuf>, cache: PathBuf, options: Value, session: u64, inbox: async_channel::Receiver<Outgoing>, process: Arc<Mutex<Process>>, events: async_channel::Sender<Completion>) {
    let send = move |e: Event| events.send_blocking(Completion::Semantic(e)).is_ok();
    let _ = std::thread::Builder::new().name(format!("reader-{}", provider.id)).spawn(move || {
        if let Some(why) = &key.launch.lacks {
            send(Event::Detected { session, version: Err(why.clone()) });
            return;
        }
        // A project program it would run in a folder the user trusts (typescript-go's own `tsc`): the session asks.
        if key.launch.trusted.is_none() && let Some(runs) = provider::untrusted_program(provider, &key.root) {
            send(Event::Restricted { session, runs, held: false });
        }
        // Not on PATH and not named in the settings: the server an installed VS Code ships, run with `node`.
        let mut args: Vec<String> = provider.fixed_args.iter().map(|a| a.to_string()).chain(key.launch.args.iter().cloned()).collect();
        let mut bundled_version = None;
        let fallback = provider.bundled.filter(|_| key.launch.executable == Path::new(provider.executable)).and_then(|s| provider::bundled_server(&provider::VSCODE_EXTENSIONS, s));
        // Its own lookup for this workspace (typescript-go: the project's tsc, in a trusted folder) when the settings
        // name none.
        let locate = provider.locate.filter(|_| key.launch.executable == Path::new(provider.executable));
        let found = match locate {
            // Its own lookup decides (it searches PATH too, for a version it can run).
            Some(locate) => match locate(&key.root, &key.launch) {
                Ok(found) => Some(found),
                Err(why) => {
                    send(Event::Detected { session, version: Err(why) });
                    return;
                }
            },
            None => provider::find_executable(&key.launch.executable, key.launch.path()),
        };
        let found = found.or_else(|| {
            let (script, version) = fallback.clone()?;
            let node = provider::find_executable(Path::new("node"), key.launch.path())?;
            args.insert(0, script.display().to_string());
            bundled_version = Some(version);
            Some(node)
        });
        if found.is_none()
            && let Some((script, _)) = &fallback
        {
            send(Event::Detected { session, version: Err(format!("VS Code's built-in server ({}) needs Node.js, and `node` was not found on PATH (set `env.PATH` for it in providers.json if your shell adds it)", script.display())) });
            return;
        }
        let Some(exe) = found else {
            let path = key.launch.path().map_or_else(|| std::env::var_os("PATH").unwrap_or_default(), |p| p.to_owned());
            let searched = std::env::split_paths(&path).count();
            send(Event::Detected {
                session,
                version: Err(format!(
                    "`{}` was not found on PATH ({searched} directories searched; the reader does not read shell startup files, so set `executable` or `env.PATH` for it in providers.json if your shell adds it)",
                    key.launch.executable.display()
                )),
            });
            return;
        };
        // A server that runs the project's code starts only in a folder the user trusts: nothing of it runs, not even
        // its version. (Not installed, it says so above, as anywhere.)
        if !provider.runs.is_empty() && key.launch.trusted.is_none() {
            send(Event::Restricted { session, runs: provider.runs, held: true });
            return;
        }
        // The version, as the provider says it can be found (else its `initialize` answer names it).
        // A version flag that fails means it cannot run; a version that cannot be read is only unknown.
        let version = match provider.version {
            _ if let Some(v) = &bundled_version => Ok(if v.is_empty() { String::new() } else { format!("{v} (its built-in server)") }),
            provider::Version::Flag(args) => runtime::version_args_in(&exe, args, &key.launch.env, Some(probe_dir(&key)))
                .map(|v| v.lines().next().unwrap_or_default().trim().to_owned())
                .map_err(|e| lenz_content::display::expand_tabs(&format!("`{} {}` failed: {}", exe.display(), args.join(" "), e.lines().collect::<Vec<_>>().join(" | "))).0),
            provider::Version::Package(name) => Ok(provider::package_version(&exe, name).map(|v| format!("{name} {v}")).unwrap_or_default()),
            provider::Version::Initialize => Ok(String::new()),
        };
        let ok = version.is_ok();
        if !send(Event::Detected { session, version }) || !ok {
            return;
        }
        // The project environment it would analyse with: a configured one that is missing stops the launch, since
        // the server would otherwise use another without saying so.
        if let Some(environment) = provider.environment {
            match environment(&key.root, &options, key.launch.path(), key.launch.trusted.as_deref()) {
                Ok(line) => if !send(Event::Environment { session, line: Ok(lenz_content::display::expand_tabs(&line).0) }) { return; },
                Err(reason) => {
                    let reason = lenz_content::display::expand_tabs(&reason).0;
                    send(Event::Environment { session, line: Err(reason.clone()) });
                    send(Event::Exited { session, reason });
                    return;
                }
            }
        }
        let mut command = Command::new(&exe);
        command.args(&args);
        if let Some((flag, folder)) = &data {
            let _ = std::fs::create_dir_all(folder);
            command.arg(flag).arg(folder);
        }
        // Without its folder the server runs as ever and has no debugger, which debugging then says.
        if let Some(jar) = &debugger && !args.iter().any(|a| a.starts_with("-configuration")) && let Ok(folder) = java_debug::prepare(jar, &cache) {
            command.arg("-configuration").arg(folder);
        }
        // The provider's own variables for this root first; the user's `env` wins.
        let within = key.launch.trusted.as_deref().unwrap_or(&key.root);
        let root_env = match (provider.root_env)(&key.root, &cache, &exe, &key.launch.env, within) {
            Ok(env) => env,
            Err(reason) => {
                send(Event::Exited { session, reason: lenz_content::display::expand_tabs(&reason).0 });
                return;
            }
        };
        command.envs(root_env).envs(key.launch.env.iter().map(|(k, v)| (k, v))).current_dir(&key.root).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        // Serialize only the OS spawn and ownership publication with final teardown. A launch still checking
        // versions or composing its environment sees `stopped` and cannot start an unowned server afterward.
        let spawned = {
            let Ok(mut p) = process.lock() else { return };
            if p.stopped { return; }
            runtime::spawn(&mut command).map(|mut child| {
                let pipes = (child.stdin.take(), child.stdout.take(), child.stderr.take());
                p.child = Some(child);
                pipes
            })
        };
        let (stdin, stdout, stderr) = match spawned {
            Ok(pipes) => pipes,
            Err(e) => {
                let reason = format!("could not start `{}`: {e}{}", exe.display(), runtime_failure(&key, provider, &exe));
                send(Event::Exited { session, reason: lenz_content::display::expand_tabs(&reason).0 });
                return;
            }
        };
        {
            let send = send.clone();
            let _ = std::thread::Builder::new().name(format!("reader-{}-timer", provider.id)).spawn(move || {
                std::thread::sleep(START_TIMEOUT); // ignored once it is initialized
                send(Event::StartTimeout { session });
            });
        }
        let stderr_log: Arc<Mutex<Stderr>> = Arc::default();
        let (stderr_done, stderr_eof) = std::sync::mpsc::sync_channel(1);
        let stderr_eof = Arc::new(Mutex::new(stderr_eof));
        if let Some(stderr) = stderr {
            let stderr_log = stderr_log.clone();
            let _ = std::thread::Builder::new().name(format!("reader-{}-err", provider.id)).spawn(move || {
                use std::io::Read;
                let mut stderr = stderr;
                let mut chunk = [0; 2048];
                loop {
                    match stderr.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => if let Ok(mut log) = stderr_log.lock() { log.push(&chunk[..n]); },
                    }
                }
                let _ = stderr_done.send(());
            });
        }
        if let Some(mut stdin) = stdin {
            let send = send.clone();
            let (process, key, exe, stderr_log, stderr_eof) = (process.clone(), key.clone(), exe.clone(), stderr_log.clone(), stderr_eof.clone());
            let _ = std::thread::Builder::new().name(format!("reader-{}-in", provider.id)).spawn(move || {
                while let Ok(m) = inbox.recv_blocking() {
                    let token = match &m { Outgoing::Text { token, .. } => Some(*token), Outgoing::Message(_) => None };
                    if let Err(error) = m.write(&mut stdin) {
                        inbox.close();
                        while inbox.try_recv().is_ok() {}
                        // Whichever I/O thread takes the child owns shutdown and its final details.
                        // This also terminates a helper holding stdout open after stdin fails.
                        let child = process.lock().ok().and_then(|mut p| { p.closed = true; if p.stopped { None } else { p.stop_child() } });
                        if let Some(child) = child {
                            let details = finish_server(child, &key, provider, &exe, &stderr_log, &stderr_eof);
                            send(Event::Exited { session, reason: format!("could not write to server: {error}; {details}") });
                        }
                        return;
                    }
                    // Publish before advancing: any reply to the following request is enqueued after
                    // this acknowledgement and therefore sees the exact last-written snapshot.
                    if let Some(token) = token && !send(Event::Written { session, token }) { return; }
                }
            });
        }
        let Some(stdout) = stdout else { return };
        let mut reader = BufReader::new(stdout);
        while let Some(body) = lsp::read_frame(&mut reader) {
            // Decoration answers stay bytes (they can be megabytes of JSON); everything else is parsed here.
            let event = match lsp::decoration_id(&body) {
                Some((id, failed)) => Event::Decoration { session, id, failed, body },
                None => match serde_json::from_slice(&body) {
                    Ok(message) => Event::Message { session, message },
                    Err(_) => break, // as before: a malformed message ends the connection
                },
            };
            if !send(event) {
                break; // the session is gone: its stopper takes the process
            }
        }
        // End of output: it exited, or is unusable. Unless it is being stopped (the stopper reaps it), take it:
        // kill what is left of its group, then reap it for its exit status.
        let child = process.lock().ok().and_then(|mut p| {
            p.closed = true;
            if p.stopped { None } else { p.stop_child() }
        });
        let Some(child) = child else { return };
        let reason = finish_server(child, &key, provider, &exe, &stderr_log, &stderr_eof);
        send(Event::Exited { session, reason });
    });
}


/// The I/O thread reaps the child already signalled under its ownership lock, preserving status and stderr.
fn finish_server(mut child: Child, key: &Key, provider: &Provider, exe: &Path, stderr_log: &Mutex<Stderr>, stderr_eof: &Mutex<std::sync::mpsc::Receiver<()>>) -> String {
    let status = child.wait().map_or_else(|e| e.to_string(), |s| s.to_string());
    // A descendant can inherit stderr: never wait indefinitely for its EOF.
    if let Ok(eof) = stderr_eof.lock() { let _ = eof.recv_timeout(std::time::Duration::from_millis(100)); }
    let stderr = stderr_log.lock().map(|log| log.summary()).unwrap_or_default();
    let reason = format!("`{}` exited ({status}){}{}", exe.display(), if stderr.is_empty() { String::new() } else { format!(": {stderr}") }, runtime_failure(key, provider, exe));
    lenz_content::display::expand_tabs(&reason).0
}


/// A definition target in a file, read and located: the snapshot it was located in (with its stamp when read
/// from disk), and the result row.
pub struct Target {
    /// Decoded disk identity computed once while resolving this file.
    pub decoded_digest: Option<[u8; 32]>,
    pub path: PathBuf,
    pub stamp: Option<crate::cache::Stamp>,
    pub doc: Arc<Document>,
    pub hit: crate::search::Hit,
    /// Where it starts in `doc` (the row's snippet stops at [`crate::search::SNIPPET_CHARS`] characters).
    pub at: usize,
}

/// What a definition reply named.
#[derive(Default)]
pub struct Targets {
    pub found: Vec<Target>,
    /// Targets outside the file system: shown only through their provider's retrieval method.
    pub unavailable: Vec<VirtualTarget>,
    /// Targets whose files could not be read or whose positions do not exist there.
    pub failed: Vec<String>,
    /// More targets than the limit: the rest are not shown.
    pub limited: bool,
}

/// Capture disk identities once per file after this admitted resolution batch, before publication.
pub(crate) fn capture_target_digests<'a>(targets: impl Iterator<Item = &'a mut Target>) {
    let mut digests = HashMap::new();
    for target in targets.filter(|target| target.stamp.is_some()) {
        target.decoded_digest = Some(*digests.entry(target.path.clone()).or_insert_with(|| crate::search::decoded_digest(target.doc.text().as_bytes())));
    }
}

/// A target file's snapshot, and its stamp when it was read from disk.
type Snapshot = (Option<crate::cache::Stamp>, Arc<Document>);

/// Reads a file target from disk: its stamp and snapshot.
pub type ReadFile<'a> = &'a dyn Fn(&Path) -> Result<(crate::cache::Stamp, Arc<Document>), String>;

/// Locate the targets of a reply: locations, location links or symbols (a symbol without a range is its
/// file's start), at most `limit`. Files are taken from `open` (the snapshots the server was sent) or read once
/// each by `read`; positions convert in `encoding`.
pub fn targets(reply: &Value, limit: usize, encoding: Encoding, provider: &'static str, session: u64, open: &HashMap<PathBuf, Arc<Document>>, read: ReadFile) -> Targets {
    targets_while(reply, limit, encoding, provider, session, open, read, &|| true)
}

#[expect(clippy::too_many_arguments, reason = "the existing target resolver plus its admission cancellation predicate")]
pub(crate) fn targets_while(reply: &Value, limit: usize, encoding: Encoding, provider: &'static str, session: u64, open: &HashMap<PathBuf, Arc<Document>>, read: ReadFile, current: &dyn Fn() -> bool) -> Targets {
    let start = json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } });
    let mut files: HashMap<PathBuf, Result<Snapshot, String>> = HashMap::new();
    let items = match reply {
        Value::Array(items) => items.as_slice(),
        Value::Object(_) => std::slice::from_ref(reply),
        _ => &[],
    };
    let mut out = Targets::default();
    let mut seen = std::collections::HashSet::new();
    for item in items {
        if !current() { break; }
        // A template projection's own class and method (Ruby LSP indexes open templates): never a result.
        if item["name"].as_str().is_some_and(crate::template::scaffolding) || item["containerName"].as_str().is_some_and(crate::template::scaffolding) { continue; }
        // A link's selection range is the name; its full range is the whole declaration. A symbol has a location.
        let (uri, range) = match (item.get("targetUri"), item.get("location")) {
            (Some(uri), _) => (uri, item.get("targetSelectionRange").or(item.get("targetRange"))),
            (None, Some(l)) => (&l["uri"], l.get("range").or(Some(&start))),
            (None, None) => (&item["uri"], item.get("range")),
        };
        let (Some(uri), Some(range)) = (uri.as_str(), range) else { continue };
        if !seen.insert((uri.to_owned(), range["start"].to_string())) {
            continue;
        }
        if out.found.len() + out.unavailable.len() + out.failed.len() == limit {
            out.limited = true;
            break;
        }
        let Some(path) = lsp::uri_path(uri) else {
            out.unavailable.push(VirtualTarget { source: VirtualSource { uri: uri.into(), provider, session }, range: range.clone() });
            continue;
        };
        let file = files.entry(path.clone()).or_insert_with(|| match open.get(&path) {
            Some(doc) => Ok((None, doc.clone())),
            None => read(&path).map(|(stamp, doc)| (Some(stamp), doc)),
        });
        let (stamp, doc) = match file {
            Ok((stamp, doc)) => (*stamp, doc.clone()),
            Err(e) => {
                out.failed.push(format!("{}: {e}", path.display()));
                continue;
            }
        };
        let (Some(start), Some(end)) = (lsp::offset(&doc, &range["start"], encoding), lsp::offset(&doc, &range["end"], encoding)) else {
            out.failed.push(format!("{}: the position is not in the file as read", path.display()));
            continue;
        };
        let hit = hit_at(&path, &doc, start, end);
        out.found.push(Target { path, stamp, doc, hit, at: start, decoded_digest: None });
    }
    out
}

/// The result row for bytes `start..end` of `doc` (read from `path`): its line, the range within the whole line (as
/// text search gives it; it may lie past the shown text), the line's text.
pub fn hit_at(path: &Path, doc: &Document, start: usize, end: usize) -> crate::search::Hit {
    let line = doc.line_of(start);
    let bounds = doc.line_range(line);
    let text: Box<str> = doc.line(line).chars().take(crate::search::SNIPPET_CHARS).collect::<String>().into();
    let range = start - bounds.start..end.clamp(start, bounds.end) - bounds.start;
    crate::search::Hit { path: path.to_string_lossy().into(), line, range, text, decl: None, origin: None }
}

/// Resident bytes of each server session: the server process itself (whose id is its group's), and the other
/// members of its process group (the build helpers and proc-macro servers it started), from `ps` (Linux and
/// macOS; on macOS resident size, not physical footprint). Groups `ps` does not list are left out.
pub fn sample_memory(groups: &[(u64, u32)]) -> Vec<(u64, u64, u64)> {
    let Ok(out) = Command::new("ps").args(["-A", "-o", "pid=,pgid=,rss="]).stdin(Stdio::null()).stderr(Stdio::null()).output() else { return Vec::new() };
    let mut kib: HashMap<u32, (u64, u64)> = HashMap::new();
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let f: Vec<Option<u64>> = line.split_whitespace().map(|x| x.parse().ok()).collect();
        if let [Some(pid), Some(pgid), Some(rss)] = f[..] {
            let e = kib.entry(pgid as u32).or_default();
            if pid == pgid { e.0 += rss } else { e.1 += rss }
        }
    }
    groups.iter().filter_map(|&(session, pgid)| kib.get(&pgid).map(|&(s, h)| (session, s * 1024, h * 1024))).collect()
}

/// A document's symbols as outline rows, in source order with their nesting depth: from nested
/// `DocumentSymbol`s or flat `SymbolInformation`s. Each row shows the source text at the symbol's name (so it
/// is validated like a declaration); at most `limit`.
pub fn file_symbols(reply: &Value, doc: &Arc<Document>, encoding: Encoding, limit: usize) -> Targets {
    file_symbols_while(reply, doc, encoding, limit, &|| true)
}

pub(crate) fn file_symbols_while(reply: &Value, doc: &Arc<Document>, encoding: Encoding, limit: usize, current: &dyn Fn() -> bool) -> Targets {
    fn walk(items: &[Value], depth: u16, doc: &Arc<Document>, encoding: Encoding, limit: usize, out: &mut Targets, current: &dyn Fn() -> bool) {
        for item in items {
            if !current() { return; }
            if out.found.len() == limit {
                out.limited = true;
                return;
            }
            // A template projection's own class and method: its symbols stand where they are, a level up.
            if item["name"].as_str().is_some_and(crate::template::scaffolding) {
                if let Some(children) = item["children"].as_array() { walk(children, depth, doc, encoding, limit, out, current); }
                continue;
            }
            let range = item.get("selectionRange").or(item.get("range")).or(item["location"].get("range"));
            let located = range.and_then(|r| Some((lsp::offset(doc, &r["start"], encoding)?, lsp::offset(doc, &r["end"], encoding)?)));
            match located {
                Some((start, end)) => {
                    let line = doc.line_of(start);
                    let bounds = doc.line_range(line);
                    let name = &doc.text()[start..end.clamp(start, bounds.end)];
                    let kind = decl_kind(item["kind"].as_u64().unwrap_or(0));
                    let (a, b) = (start - bounds.start, end.clamp(start, bounds.end) - bounds.start);
                    let hit = crate::search::Hit { path: doc.source().to_string_lossy().into(), line, range: a..b, text: name.into(), decl: Some((kind, depth)), origin: None };
                    out.found.push(Target { path: doc.source().to_owned(), stamp: None, doc: doc.clone(), hit, at: start, decoded_digest: None });
                }
                None if doc.embedded().is_some() => {} // Generated template context has no source symbol.
                None => out.failed.push(format!("{}: a symbol outside the file as sent", item["name"].as_str().unwrap_or("?"))),
            }
            if let Some(children) = item["children"].as_array() {
                walk(children, depth + u16::from(located.is_some() || doc.embedded().is_none()), doc, encoding, limit, out, current);
            }
        }
    }
    let mut out = Targets::default();
    walk(reply.as_array().map_or(&[][..], Vec::as_slice), 0, doc, encoding, limit, &mut out, current);
    out.found.sort_by_key(|t| (t.hit.line, t.hit.range.start));
    out
}

/// The outline kind for a protocol `SymbolKind`.
/// The declaration kind a language server's symbol kind stands for.
pub fn decl_kind(kind: u64) -> lenz_content::highlight::DeclKind {
    use lenz_content::highlight::DeclKind;
    match kind {
        1..=4 => DeclKind::Module,
        5 | 10 | 23 | 26 => DeclKind::Type,
        11 => DeclKind::Interface,
        6 | 9 => DeclKind::Method,
        12 | 25 => DeclKind::Function,
        _ => DeclKind::Constant,
    }
}

/// A declaration kind as a row names it. Lenz has one kind for traits and interfaces: in Rust it is a trait.
pub fn kind_label(kind: lenz_content::highlight::DeclKind, path: &str) -> &'static str {
    match kind {
        lenz_content::highlight::DeclKind::Interface if path.ends_with(".rs") => "trait",
        _ => kind.label(),
    }
}

/// JDT LS's `triggerFiles` in its initialization options, unless the user set their own; options that are not an
/// object (the user's, as written) are sent unchanged.
fn add_trigger_file(options: &mut Value, uri: &str) {
    if options.is_null() {
        *options = json!({});
    }
    if let Some(o) = options.as_object_mut() {
        o.entry("triggerFiles").or_insert_with(|| json!([uri]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_during_root_resolution_discards_the_pending_provider_choice() {
        let dir=tempfile::tempdir().unwrap();
        let mut semantics=Semantics::new(dir.path().join("providers.json"),dir.path().join("cache"),IDLE,Arc::new(std::time::Instant::now));
        let doc=Document::decode(dir.path().join("file.ts"),1,b"const value = 1;\n");
        let (provider, _)=provider::for_language(doc.source_meta().language().unwrap()).unwrap();
        let key=(provider,dir.path().to_owned());
        semantics.roots.insert(key.clone(),None);
        let old_epoch=semantics.root_epoch();
        assert!(semantics.restart(&doc),"a pending lookup can be restarted");
        let (tx,_rx)=async_channel::bounded(32);
        assert!(!semantics.roots.contains_key(&key),"the obsolete choice cannot start a server");
        semantics.roots.insert(key.clone(),None);
        let root_epoch=semantics.root_epoch();
        semantics.event(Event::Resolved{root_epoch,provider,dir:dir.path().to_owned(),root:None,serve:provider,real:None,trusted:None},&tx);
        assert!(matches!(semantics.roots.get(&key),Some(Some(None))),"the next lookup is accepted");
        let outcome=semantics.event(Event::Resolved{root_epoch:old_epoch,provider,dir:dir.path().to_owned(),root:Some(dir.path().to_owned()),serve:provider,real:None,trusted:None},&tx);
        assert!(!outcome.ready);
        assert!(matches!(semantics.roots.get(&key),Some(Some(None))),"an old answer arriving last cannot replace the new result");
    }

    #[test]
    fn manifest_invalidation_drops_a_pending_root_lookup_answer() {
        let dir=tempfile::tempdir().unwrap();
        let mut semantics=Semantics::new(dir.path().join("providers.json"),dir.path().join("cache"),IDLE,Arc::new(std::time::Instant::now));
        let key=(0,dir.path().to_owned());semantics.roots.insert(key.clone(),None);
        let root_epoch=semantics.root_epoch();
        semantics.manifests_changed();
        let (tx,_rx)=async_channel::bounded(32);
        semantics.event(Event::Resolved{root_epoch,provider:0,dir:dir.path().to_owned(),root:Some(dir.path().to_owned()),serve:0,real:None,trusted:None},&tx);
        assert!(!semantics.roots.contains_key(&key),"a lookup invalidated by a manifest change cannot restore its old workspace");
    }

    #[test]
    fn a_choice_restarts_the_servers_of_its_language_and_folder() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("providers.json");
        let mut semantics = Semantics::new(file.clone(), dir.path().join("cache"), IDLE, Arc::new(std::time::Instant::now));
        let start = |semantics: &mut Semantics| {
            semantics.stop_all();
            for (id, root) in [("gopls", "/p"), ("gopls", "/p/api"), ("gopls", "/q"), ("rust-analyzer", "/p"), ("jdtls", "/p")] {
                let provider = PROVIDERS.iter().position(|p| p.id == id).unwrap();
                semantics.queue(Key { provider, root: root.into(), launch: semantics.settings().launch(&PROVIDERS[provider]) }, Path::new(root).join("file"));
            }
        };
        let left = |semantics: &Semantics| semantics.servers.iter().map(|s| format!("{} {}", PROVIDERS[s.key.provider].id, s.key.root.display())).collect::<Vec<_>>();
        start(&mut semantics);
        let on = |chosen| provider::Tools { environment: Some(chosen), ..provider::Tools::default() };
        provider::save_tools(&file, &[("/p".into(), "go", provider::Tools::default(), on(Chosen::At("/g/1.26.0".into()))), ("/p/api".into(), "go", provider::Tools::default(), on(Chosen::Automatic)), ("/p".into(), "java", provider::Tools::default(), on(Chosen::At("/j/21".into())))]).unwrap();
        semantics.tools_changed();
        assert_eq!(left(&semantics), ["gopls /p/api", "gopls /q", "rust-analyzer /p", "jdtls /p"], "Automatic is what it had, and JDT LS runs on a Java of its own");
        // The same from another window.
        start(&mut semantics);
        assert!(!semantics.settings_changed(), "this window's own save is known");
        provider::save_tools(&file, &[("/p".into(), "rust", provider::Tools::default(), on(Chosen::At("/r/stable".into())))]).unwrap();
        assert!(semantics.settings_changed());
        assert_eq!(left(&semantics), ["gopls /p", "gopls /p/api", "gopls /q", "jdtls /p"]);
        assert_eq!(semantics.settings().environment("rust", Path::new("/p")).unwrap().1, Chosen::At("/r/stable".into()));
    }

    #[test]
    fn a_server_that_the_chosen_version_lacks_is_missing_with_what_installs_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut semantics = Semantics::new(dir.path().join("providers.json"), dir.path().join("cache"), IDLE, Arc::new(std::time::Instant::now));
        let provider = PROVIDERS.iter().position(|p| p.id == "ruby-lsp").unwrap();
        let why = "Ruby 3.3.1 has no ruby-lsp: run /r/bin/gem install ruby-lsp";
        let launch = Launch { lacks: Some(why.into()), ..semantics.settings().launch(&PROVIDERS[provider]) };
        semantics.queue(Key { provider, root: dir.path().to_owned(), launch }, dir.path().join("a.rb"));
        let (tx, rx) = async_channel::bounded(8);
        semantics.start_queued(&tx);
        let Ok(Completion::Semantic(event)) = rx.recv_blocking() else { panic!("an event") };
        semantics.event(event, &tx);
        assert_eq!(semantics.servers[0].status, Status::Missing(why.into()), "without the setup of a server on the PATH");
    }

    #[cfg(unix)]
    #[test]
    fn kill_group_kills_the_servers_own_group_and_nothing_else() {
        let mut command = Command::new("sh");
        command.args(["-c", "sleep 30 & echo $!; wait"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn().unwrap();
        let mut line = String::new();
        std::io::BufRead::read_line(&mut std::io::BufReader::new(child.stdout.take().unwrap()), &mut line).unwrap();
        let helper: u32 = line.trim().parse().unwrap();
        assert!(helper >= 10, "a multi-digit group member, so a misread group id would miss it");
        let mut bystander = Command::new("sleep").arg("30").spawn().unwrap();
        kill_group(&mut child);
        let _ = child.wait();
        // Dead, or a zombie awaiting its new parent's reaping.
        let alive = |pid: u32| std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while alive(helper) && std::time::Instant::now() < deadline { std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(!alive(helper), "the server's helper in its group is killed");
        assert!(bystander.try_wait().unwrap().is_none(), "a process outside the group survives");
        let _ = bystander.kill(); let _ = bystander.wait();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dropping_the_session_owner_finishes_active_and_already_stopping_processes() {
        for stopped_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut semantics = Semantics::new(dir.path().join("providers.json"), dir.path().join("cache"), IDLE, Arc::new(std::time::Instant::now));
            semantics.queue(Key { provider: 0, root: dir.path().to_owned(), launch: Launch { executable: "unused".into(), args: vec![], env: vec![], trusted: None, lacks: None } }, dir.path().join("file.rs"));
            let process = semantics.servers[0].process.clone();
            let mut command = Command::new("sleep"); command.arg("30").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
            std::os::unix::process::CommandExt::process_group(&mut command, 0);
            let child = command.spawn().unwrap(); let pid = child.id();
            process.lock().unwrap().child = Some(child);
            if stopped_first { semantics.stop_all(); }
            drop(semantics);
            let alive = std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| !s.rsplit(')').next().unwrap_or("").trim_start().starts_with('Z'));
            // Always clean the owned child before an assertion can end this test process and its grace thread.
            if let Some(mut child) = process.lock().unwrap().child.take() { kill_group(&mut child); let _ = child.wait(); }
            assert!(!alive, "an owner ending cannot rely on a background grace thread to outlive the application; already stopping: {stopped_first}");
        }
    }

    #[test]
    fn workspace_problem_publications_survive_closed_files_and_clear_on_empty_or_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut semantics = Semantics::new(dir.path().join("providers.json"), dir.path().join("cache"), IDLE, Arc::new(std::time::Instant::now));
        let root = dir.path().to_path_buf();
        let file = root.join("App space λ.java");
        semantics.queue(Key { provider: 0, root, launch: Launch { executable: "/nonexistent".into(), args: vec![], env: vec![], trusted: None, lacks: None } }, file.clone());
        semantics.servers[0].status = Status::Ready;
        semantics.queued.clear();
        let session = semantics.servers[0].session;
        let (tx, _rx) = async_channel::bounded(32);
        let publication = |items| Event::Message { session, message: json!({ "method": "textDocument/publishDiagnostics", "params": { "uri": lsp::file_uri(&file), "diagnostics": items } }) };
        let error = json!([{ "range": { "start": { "line": 4, "character": 2 }, "end": { "line": 4, "character": 3 } }, "message": "Syntax error", "severity": 1 }]);
        semantics.event(publication(error.clone()), &tx);
        let newer = |version, items| Event::Message { session, message: json!({ "method": "textDocument/publishDiagnostics", "params": { "uri": lsp::file_uri(&file), "version": version, "diagnostics": items } }) };
        semantics.event(newer(7, error.clone()), &tx);
        semantics.event(newer(6, json!([])), &tx);
        let known: Vec<_> = semantics.published_problems().collect();
        assert_eq!(known.len(), 1);
        assert_eq!(known[0].0, file);
        assert_eq!(known[0].1[0].line, 4);
        assert!(semantics.diagnostics(&file).is_none(), "unknown file coordinates never become byte diagnostics");
        semantics.event(publication(json!([])), &tx);
        assert_eq!(semantics.published_problems().count(), 0);
        semantics.event(publication(error), &tx);
        semantics.files_changed(&[(file, false)]);
        assert_eq!(semantics.published_problems().count(), 0);
    }

    #[test]
    fn merged_diagnostics_follow_republished_versions_after_old_inputs_are_dropped() {
        let dir=tempfile::tempdir().unwrap();
        let mut semantics=Semantics::new(dir.path().join("providers.json"),dir.path().join("cache"),IDLE,Arc::new(std::time::Instant::now));
        let original=Document::decode("/project/diagnostics.rb".into(),1,b"bad_name\n");
        for provider in 0..2 {
            semantics.queue(Key{provider,root:"/project".into(),launch:Launch{executable:"/nonexistent".into(),args:vec![],env:vec![],trusted:None,lacks:None}},original.source().to_path_buf());
            semantics.servers[provider].status=Status::Ready;
        }
        for version in 1..=128 {
            let doc=Document::from_snapshot_parts(original.source_meta().clone(),version,original.text().clone());
            // Two servers can replace every intermediate publication before a frame reads their merged list.
            for server in semantics.servers.iter_mut().rev(){server.diagnostics.clear();}
            for server in &mut semantics.servers {
                let found=diagnostics::parse(&json!({"version":version,"diagnostics":[{"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":8}},"severity":1,"message":"bad name"}]}),&doc,Encoding::Utf16).unwrap();
                server.diagnostics.insert(doc.source().to_path_buf(),Arc::new(found));
            }
            let merged=semantics.diagnostics(doc.source()).unwrap();
            assert!(merged.describes(&crate::text::TextSnapshot::from_document(crate::text::BufferId(1),&doc)),"cached diagnostics must describe publication {version}");
            assert_eq!(merged.items.len(),2);
        }
    }

    #[test]
    fn closing_diagnostic_sources_releases_the_cached_merged_publication() {
        let dir=tempfile::tempdir().unwrap();let mut semantics=Semantics::new(dir.path().join("providers.json"),dir.path().join("cache"),IDLE,Arc::new(std::time::Instant::now));
        let doc=Arc::new(Document::decode("/project/diagnostics.rb".into(),1,b"bad_name\n"));
        for provider in 0..2 { semantics.queue(Key{provider,root:"/project".into(),launch:Launch{executable:"/nonexistent".into(),args:vec![],env:vec![],trusted:None,lacks:None}},doc.source().to_path_buf());let server=&mut semantics.servers[provider];server.status=Status::Ready;server.open.insert(doc.source().to_owned(),doc.clone());server.diagnostics.insert(doc.source().to_owned(),Arc::new(diagnostics::FileDiagnostics::new(&doc,vec![]))); }
        semantics.queued.clear();
        let published=semantics.diagnostics(doc.source()).unwrap();let observed=Arc::downgrade(&published);drop(published);
        let (tx,_rx)=async_channel::bounded(32);semantics.sync(&[],&[],&[],None,&mut|_,_,_,_,_|panic!("no documents to resolve"),&tx);
        assert!(semantics.diagnostics(doc.source()).is_none());assert!(observed.upgrade().is_none(),"closed files cannot retain their merged diagnostics");
    }

    #[test]
    fn an_old_diagnostic_publication_cannot_replace_a_new_one_before_the_writer_acknowledges_it() {
        let dir=tempfile::tempdir().unwrap();
        let mut semantics=Semantics::new(dir.path().join("providers.json"),dir.path().join("cache"),IDLE,Arc::new(std::time::Instant::now));
        let old=Arc::new(Document::decode("/project/diagnostics.rb".into(),1,b"bad_name\n"));
        let new=Arc::new(Document::from_snapshot_parts(old.source_meta().clone(),2,old.text().clone()));
        let session=semantics.queue(Key{provider:0,root:"/project".into(),launch:Launch{executable:"/nonexistent".into(),args:vec![],env:vec![],trusted:None,lacks:None}},old.source().to_path_buf());
        let server=&mut semantics.servers[0];server.status=Status::Ready;server.written.insert(old.source().to_owned(),old.clone());
        server.flights.insert(1,TextFlight{path:new.source().to_owned(),document:new.clone(),epoch:1});
        semantics.queued.clear();
        let (tx,_rx)=async_channel::bounded(32);
        for version in [2,1] {
            let message=json!({"method":"textDocument/publishDiagnostics","params":{"uri":lsp::file_uri(old.source()),"version":version,"diagnostics":[]}});
            semantics.event(Event::Message{session,message},&tx);
        }
        assert!(semantics.diagnostics(new.source()).unwrap().describes_doc(&new),"late old publications cannot hide the current version's problems");
    }

    #[test]
    fn canonical_target_aliases_preserve_snapshot_identity_and_refuse_collisions() {
        let mut doc = Document::decode("/project/link.rs".into(), 7, b"fn target() {}\n");
        doc.set_canonical("/outside/actual.rs".into());
        let snapshot = crate::text::TextSnapshot::from_document(crate::text::BufferId(1), &doc);
        let draft = snapshot.apply_edits(8, &[crate::text::TextEdit { range: 0..0, text: "// draft\n".into() }]).unwrap();
        let doc = Arc::new(draft.materialize());
        assert_eq!(doc.source_meta().canonical(), Some(Path::new("/outside/actual.rs")));
        let written = HashMap::from([(doc.source().to_path_buf(), doc.clone())]);
        let captured = source_context(&written);
        let (open, blocked) = target_sources(written.clone(), &captured);
        assert!(blocked.is_empty()); assert!(Arc::ptr_eq(&open[Path::new("/outside/actual.rs")], &doc));
        let renamed = Arc::new(doc.renamed("/project/new.rs".into()));
        assert!(renamed.source_meta().canonical().is_none(), "unknown rename identity cannot inherit the old canonical name");
        let (open, blocked) = target_sources(HashMap::from([(renamed.source().to_path_buf(), renamed)]), &captured);
        assert!(open.is_empty()); assert!(blocked.contains(Path::new("/outside/actual.rs")));
        let mut other = Document::decode("/project/other.rs".into(), 8, b"fn other() {}\n");
        other.set_canonical("/outside/actual.rs".into());
        let mut collision = written; collision.insert(other.source().to_path_buf(), Arc::new(other));
        let ambiguous = source_context(&collision);
        let (open, blocked) = target_sources(collision.clone(), &captured);
        assert!(!open.contains_key(Path::new("/outside/actual.rs")));
        assert!(blocked.contains(Path::new("/outside/actual.rs")));
        let (open, blocked) = target_sources(collision, &ambiguous);
        assert!(!open.contains_key(Path::new("/outside/actual.rs")));
        assert!(blocked.contains(Path::new("/outside/actual.rs")));
    }

    #[test]
    fn request_target_contexts_replace_per_lane_and_retire_on_cancel_reply_and_exit() {
        let dir = tempfile::tempdir().unwrap();
        let mut semantics = Semantics::new(dir.path().join("providers.json"), dir.path().join("cache"), IDLE, Arc::new(std::time::Instant::now));
        let doc = Arc::new(Document::decode(PathBuf::from("/project/b.rs"), 1, b"fn target() {}\n"));
        let session = semantics.queue(Key { provider: 0, root: "/project".into(), launch: Launch { executable: "/nonexistent".into(), args: Vec::new(), env: Vec::new(), trusted: None, lacks: None } }, doc.source().to_path_buf());
        // the fixture is a running server: not launched by a later event, whose failed `/nonexistent` would close its
        // input mid-test (a race that load can lose)
        semantics.queued.clear();
        let server = &mut semantics.servers[0];
        server.status = Status::Ready;
        server.open.insert(doc.source().to_path_buf(), doc.clone());
        server.desired = server.open.clone();
        let weak = Arc::weak_count(doc.source_meta());
        for request in 1..=32 {
            semantics.cancel_lane(Lane::Foreground);
            semantics.servers[0].request(Question::Definition, json!({}), request).unwrap();
            assert_eq!(semantics.servers[0].pending.len(), 1);
            assert_eq!(Arc::weak_count(doc.source_meta()), weak + 1, "unanswered replaced requests cannot accumulate identity maps");
        }
        semantics.servers[0].request(Question::IncomingCalls, json!({}), 40).unwrap();
        semantics.servers[0].request(Question::Hover, json!({}), 41).unwrap();
        assert_eq!(Arc::weak_count(doc.source_meta()), weak + 2, "only foreground and hierarchy retain target contexts");
        assert!(semantics.servers[0].pending[&Lane::Hover].sources.is_empty());
        semantics.cancel_lane(Lane::Foreground);
        assert_eq!(Arc::weak_count(doc.source_meta()), weak + 1);
        semantics.cancel_lane(Lane::Hierarchy);
        semantics.cancel_lane(Lane::Hover);
        assert_eq!(Arc::weak_count(doc.source_meta()), weak);
        let next = Arc::new(Document::decode(doc.source().to_path_buf(), 2, b"fn newer() {}\n"));
        semantics.servers[0].desired.insert(next.source().to_path_buf(), next.clone());
        for request in 50..=81 { semantics.servers[0].request(Question::Definition, json!({}), request).unwrap(); }
        assert_eq!(semantics.servers[0].deferred.len(), 1);
        assert!(semantics.servers[0].pending.is_empty());
        assert_eq!(Arc::weak_count(next.source_meta()), 0, "deferred requests capture no pre-admission context");
        semantics.cancel_lane(Lane::Foreground);
        semantics.servers[0].desired = semantics.servers[0].open.clone();
        semantics.servers[0].request(Question::Definition, json!({}), 90).unwrap();
        let id = semantics.servers[0].next_id;
        let (tx, _) = async_channel::bounded(8);
        let outcome = semantics.event(Event::Message { session, message: json!({ "jsonrpc": "2.0", "id": id, "result": null }) }, &tx);
        assert!(semantics.servers[0].pending.is_empty());
        assert_eq!(outcome.replies[0].sources.len(), 1);
        assert_eq!(Arc::weak_count(doc.source_meta()), weak + 1, "the reply owns the original map once");
        drop(outcome);
        assert_eq!(Arc::weak_count(doc.source_meta()), weak);
        semantics.servers[0].request(Question::Definition, json!({}), 91).unwrap();
        drop(semantics.event(Event::Exited { session, reason: "fixture stopped".into() }, &tx));
        assert!(semantics.servers[0].pending.is_empty() && semantics.servers[0].deferred.is_empty());
        assert_eq!(Arc::weak_count(doc.source_meta()), weak);
    }

    #[test]
    fn stderr_retains_bounded_raw_head_and_tail_across_arbitrary_chunks() {
        let mut log = Stderr::default();
        log.push(b"root cause\nrecovery hint\n");
        for _ in 0..20_000 {
            log.push("é𝄞\x1b\u{202e}".as_bytes());
            assert!(log.head.len() + log.tail.len() <= 8192);
        }
        log.push(b"final recovery hint");
        let shown = log.summary();
        assert!(shown.starts_with("root cause | recovery hint | "));
        assert!(shown.ends_with("final recovery hint"));
        assert!(shown.contains("stderr truncated"));
        assert!(!shown.chars().any(lenz_content::display::hides_text));
        assert!(shown.len() < 25_000);
    }

    #[test]
    fn trigger_files_join_object_options_and_leave_others_alone() {
        let uri = "file:///p/A.java";
        let mut none = serde_json::Value::Null;
        add_trigger_file(&mut none, uri);
        assert_eq!(none, serde_json::json!({ "triggerFiles": [uri] }));
        let mut theirs = serde_json::json!({ "triggerFiles": ["file:///p/B.java"], "x": 1 });
        add_trigger_file(&mut theirs, uri);
        assert_eq!(theirs, serde_json::json!({ "triggerFiles": ["file:///p/B.java"], "x": 1 }), "the user's own stand");
        for odd in [serde_json::json!([1]), serde_json::json!("s"), serde_json::json!(3)] {
            let mut v = odd.clone();
            add_trigger_file(&mut v, uri);
            assert_eq!(v, odd, "not an object: sent as the user wrote it");
        }
    }

    #[test]
    fn flat_file_symbols_are_rows_at_their_names_first_line() {
        let doc = Arc::new(Document::decode(PathBuf::from("/t.py"), 1, "class Ä:\n    def f(self):\n        pass\n".as_bytes()));
        // Flat `SymbolInformation`: whole-statement ranges, no nesting.
        let reply = json!([
            { "name": "f", "kind": 6, "location": { "uri": "file:///t.py", "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 2, "character": 12 } } } },
            { "name": "Ä", "kind": 5, "location": { "uri": "file:///t.py", "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 2, "character": 12 } } } },
        ]);
        let t = file_symbols(&reply, &doc, Encoding::Utf16, 10);
        let rows: Vec<(usize, &str, u16)> = t.found.iter().map(|t| (t.hit.line, &*t.hit.text, t.hit.decl.unwrap().1)).collect();
        assert_eq!(rows, [(0, "class Ä:", 0), (1, "def f(self):", 0)], "source order, the first line of each range");
        assert!(file_symbols(&json!([{ "name": "x", "location": { "range": { "start": { "line": 9, "character": 0 }, "end": { "line": 9, "character": 1 } } } }]), &doc, Encoding::Utf16, 10).failed.len() == 1);
    }

    #[test]
    fn target_and_symbol_resolution_stop_after_cancellation_even_for_open_documents() {
        let doc = Arc::new(Document::decode(PathBuf::from("/cancel.rs"), 1, b"abcdef\n"));
        let open = HashMap::from([(doc.source().to_owned(), doc.clone())]);
        let values = Value::Array((0..6).map(|column| json!({ "uri": "file:///cancel.rs", "range": { "start": {"line":0,"character":column}, "end": {"line":0,"character":column+1} } })).collect());
        let steps = std::cell::Cell::new(0);
        let current = || { let step = steps.get() + 1; steps.set(step); step <= 2 };
        let targets = targets_while(&values, 20, Encoding::Utf16, "test", 1, &open, &|_| panic!("already open"), &current);
        assert_eq!(targets.found.len(), 2);
        steps.set(0);
        let symbols = file_symbols_while(&values, &doc, Encoding::Utf16, 20, &current);
        assert_eq!(symbols.found.len(), 2);
    }

}
