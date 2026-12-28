//! A debug session's state, kept from the adapter's messages: whether the program runs, where it stopped, its
//! frames, scopes and variables, the console and watches, and each breakpoint's verification.
//!
//! It does no I/O. Its owner feeds it every message ([`Debugger::handle`]) and sends what [`Debugger::take_outbox`]
//! returns, so the whole protocol is testable without an adapter. What it shows after a stop is fetched lazily:
//! the top frame's scopes, the first scope's variables and the children of nodes the user opened. Answers that
//! belong to an earlier stop are dropped by generation: a `variablesReference` is only valid while stopped.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// Console entries kept; older ones are dropped first.
pub const CONSOLE_LIMIT: usize = 2000;
/// The longest value or console text kept in one entry, in bytes (on a character boundary).
pub const TEXT_LIMIT: usize = 4096;
/// Children shown under one node; the rest are counted in a final row.
pub const CHILD_LIMIT: usize = 500;
/// Lazy values read at once under one node; the others are read when they are opened.
const LAZY_LIMIT: usize = 100;
/// Frames asked for at a stop; more are asked for on request.
pub const FRAME_PAGE: usize = 64;
/// The most frames of one stack fetched: past this the stack ends with a note of the rest.
pub const FRAME_LIMIT: usize = 1024;
/// The most values read quietly (hover, inline values) at one stop and frame.
pub const QUIET_LIMIT: usize = 64;

/// What a breakpoint asks for: a line (1-based), and optionally a condition, a hit count or a log message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    pub line: u32,
    pub condition: Option<String>,
    pub hit_condition: Option<String>,
    /// A logpoint: print this (with `{expressions}`) instead of stopping.
    pub log_message: Option<String>,
}

/// A breakpoint as the adapter reported it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Breakpoint {
    pub spec: Spec,
    pub id: Option<i64>,
    /// `None` before the adapter answered; `Some(false)` while its file is not loaded yet (the debug gem verifies
    /// it with a `breakpoint` event once the file loads) or when it cannot be set.
    pub verified: Option<bool>,
    /// The line the adapter actually placed it on, when different.
    pub line: Option<u32>,
    pub message: Option<String>,
}

/// Whether the program runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Connected; the handshake and configuration are under way.
    Starting,
    Running,
    Stopped,
    /// The session is over: the program exited, the adapter terminated it, or the connection closed.
    Ended,
}

/// Where and why the program stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stop {
    pub thread: i64,
    /// `breakpoint`, `step`, `exception`, `pause`, `entry`…
    pub reason: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub id: i64,
    pub name: String,
    pub path: Option<PathBuf>,
    /// 1-based, as the adapter counts (`linesStartAt1`).
    pub line: u32,
    /// Not the program's own (Go's runtime, a Python library): a stop that no line of it asked for shows the first frame
    /// that is.
    pub subtle: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

/// How a variable row folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Leaf,
    Closed,
    Open,
    Loading,
}

/// One row of the variables tree: a scope at depth 0, its variables below.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VariableRow {
    pub depth: u16,
    pub name: String,
    pub value: String,
    pub kind: Option<String>,
    pub fold: Fold,
    /// Names from the scope down to this row: what [`Debugger::toggle`] takes, kept across stops.
    pub key: Vec<String>,
    /// What reads it again, when the adapter says (`evaluateName`): `v.tags["a"]`.
    pub expression: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleKind {
    /// What the user evaluated.
    Input,
    /// Its value.
    Result,
    /// An evaluation's error, or a request the adapter refused.
    Error,
    /// The program's or the adapter's output.
    Output,
    /// What Lenz says about the session.
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleLine {
    pub kind: ConsoleKind,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub expression: String,
    /// `None` until evaluated at the current stop; `Err` holds the adapter's message.
    pub value: Option<Result<String, String>>,
    /// Its value's type, when the adapter says.
    pub kind: Option<String>,
    /// Its value's children, while stopped (0: none); [`Debugger::watch_rows`] opens them.
    pub reference: i64,
}

/// Where an evaluation's answer goes: the debug view's evaluate line, or the Evaluate window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Line,
    Window,
}

impl Slot {
    /// The first part of its rows' keys.
    fn root(self) -> &'static str {
        match self { Self::Line => "\u{1}evaluate", Self::Window => "\u{1}window" }
    }
}

/// What an evaluation answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Asking,
    Value { value: String, kind: Option<String>, reference: i64 },
    Failed(String),
}

/// An expression evaluated into a [`Slot`], and its answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspected {
    pub expression: String,
    pub answer: Answer,
}

/// The first part of a watch's rows' keys.
const WATCH_ROOT: &str = "\u{1}watch";

/// What the adapter said it can do with breakpoints (absent means no, as DAP has it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub conditions: bool,
    pub hits: bool,
    pub logs: bool,
}

/// A step command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Over,
    Into,
    Out,
}

#[derive(Clone, Debug)]
enum Pending {
    Initialize,
    Launch,
    /// `sent`: the indices of the file's breakpoints the request holds, in its order.
    Breakpoints { path: PathBuf, version: u64, sent: Vec<usize> },
    Exceptions,
    /// [`Adapter::settle`].
    Settle,
    /// Sets or removes [`Adapter::exceptions`].
    Command,
    ConfigurationDone,
    Threads,
    ExceptionInfo { generation: u64 },
    StackTrace { generation: u64, start: usize, thread: i64 },
    Scopes { generation: u64, frame: i64 },
    Variables { generation: u64, reference: i64 },
    Evaluate { generation: u64, purpose: Purpose },
    Control,
    Disconnect,
}

#[derive(Clone, Debug)]
enum Purpose {
    Console,
    Watch(usize),
    /// An evaluation into a slot, kept while `seq` is that slot's latest.
    Inspect { slot: Slot, seq: u64 },
    /// A value read for hover or inline values, kept under its expression while `epoch` is current.
    Quiet { expression: String, epoch: u64 },
}

/// The `kind` of a row whose expression failed, its value the reason. No language has a type of this name (Go has `error`).
pub const FAILED: &str = "!";

/// A value read quietly ([`Debugger::ask_quietly`]): nothing goes to the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Peek<'a> {
    /// Not asked at this stop and frame.
    Unasked,
    Asking,
    Value(&'a str),
    Failed(&'a str),
}

#[derive(Clone, Debug)]
struct Scope {
    name: String,
    reference: i64,
    /// It holds variables of the frame itself.
    own: bool,
}

#[derive(Clone, Debug)]
struct Variable {
    name: String,
    value: String,
    kind: Option<String>,
    reference: i64,
    expression: Option<String>,
    /// Its whole value is in its only child, which has no name.
    lazy: bool,
}

#[derive(Clone, Debug)]
enum Children {
    Loading,
    Loaded(Vec<Variable>),
    Failed(String),
}

/// What holds a pointer's or a lazy value's own children: Delve gives a pointer one child without a name, which is what it
/// points to, and java-debug a lazy value, which is the whole one.
fn pointed_to(children: &[Variable]) -> Option<i64> {
    match children { [only] if only.name.is_empty() && only.reference > 0 => Some(only.reference), _ => None }
}

struct Breakpoints {
    list: Vec<Breakpoint>,
    /// Bumped on every change, so an answer to an older request is not applied to the newer list.
    version: u64,
}

/// One debug session's state.
pub struct Debugger {
    adapter: &'static Adapter,
    /// The request after `initialize`, and its arguments.
    begin: (&'static str, Value),
    seq: i64,
    outbox: Vec<Value>,
    pending: HashMap<i64, Pending>,
    status: Status,
    /// The adapter sent `initialized`: breakpoints may be set.
    initialized: bool,
    configured: bool,
    generation: u64,
    breakpoints: BTreeMap<PathBuf, Breakpoints>,
    exception_filters: Vec<String>,
    /// Mute Breakpoints: none is sent (nor are exceptions stopped on) while the program runs on.
    muted: bool,
    /// Run to Cursor's line, still stopped at while the breakpoints are muted.
    pass: Option<(PathBuf, u32)>,
    supported_filters: Vec<(String, String)>,
    /// Breakpoints were sent since [`Adapter::settle`].
    unsettled: bool,
    /// The adapter does not know that command, which was said.
    unscripted: bool,
    /// The stop of [`Adapter::exceptions`] is set.
    catching: bool,
    /// The adapter's breakpoints that are stops on exceptions.
    caught: Vec<i64>,
    /// Pause was asked, and no stop came since.
    pausing: bool,
    threads: Vec<Thread>,
    stop: Option<Stop>,
    /// Stops of other threads, behind the one shown: the first is the next. With [`Adapter::one_thread`] each came by
    /// itself; elsewhere they came with the one shown, and Resume lets nothing go on before each was shown.
    waiting: Vec<Stop>,
    /// The adapter would not show the thread of the stop shown, but another's of the same moment.
    beside: bool,
    /// Pause held every thread, and Resume has not let them go.
    held: bool,
    /// The thread that a step runs, whose stop is shown before those that wait.
    stepping: Option<i64>,
    frames: Vec<Frame>,
    total_frames: Option<usize>,
    selected: usize,
    scopes: Vec<Scope>,
    nodes: HashMap<i64, Children>,
    expanded: HashSet<Vec<String>>,
    /// The scopes that Lenz opened itself, once each: one that the user closes stays closed.
    opened: HashSet<String>,
    console: VecDeque<ConsoleLine>,
    watches: Vec<Watch>,
    exit_code: Option<i64>,
    /// The project's real folder and the one it was opened as, when that is a link.
    linked: Option<(PathBuf, PathBuf)>,
    revision: u64,
    /// Console lines ever added (the console keeps the last [`CONSOLE_LIMIT`]).
    said: u64,
    capabilities: Capabilities,
    /// The thread chosen at this stop, when not the one that stopped.
    thread: Option<i64>,
    /// The chosen thread's stack could not be read (see [`Adapter::threads`]).
    unreadable: Option<i64>,
    /// The program was already running: `attach` to it (it pauses on connecting, then goes on) instead of `launch`.
    attached: bool,
    /// Values read quietly at this stop and frame: `None` while asked.
    quiet: HashMap<String, Option<Result<String, String>>>,
    /// Bumped whenever `quiet` is cleared, so an answer to an earlier ask is dropped.
    quiet_epoch: u64,
    /// The evaluate line's and the Evaluate window's latest evaluation.
    inspected: HashMap<Slot, Inspected>,
    inspect_seq: u64,
    /// The latest evaluation's number per slot.
    inspect_latest: HashMap<Slot, u64>,
    /// How many indexed children (an Array's elements) a node has, at this stop: they are asked for apart.
    indexed: HashMap<i64, i64>,
    /// What the adapter asks to run, until it is taken, and the number of its request, until it is answered.
    run: Option<RunRequest>,
    run_asked: Option<i64>,
    failure: Option<&'static str>,
}

/// `text` cut to [`TEXT_LIMIT`] bytes on a character boundary, with `…` when cut.
fn bounded(text: &str) -> String {
    if text.len() <= TEXT_LIMIT { return text.to_owned() }
    let mut end = TEXT_LIMIT;
    while !text.is_char_boundary(end) { end -= 1 }
    format!("{}…", text.get(..end).unwrap_or_default())
}

fn string(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// The error a Python traceback ends with, without the frames that led there.
fn untraced(text: String) -> String {
    match text.rsplit_once("Traceback (most recent call last):") {
        Some((_, frames)) => match frames.trim().lines().skip_while(|l| l.starts_with(' ') || l.starts_with("File ")).collect::<Vec<_>>() {
            error if error.is_empty() => text,
            error => error.join("\n"),
        },
        None => text,
    }
}

/// An error's own words: what `body.error` says, its `{name}` places filled, without the summary (`message`) it repeats.
fn error_words(m: &Value) -> String {
    let message = string(m, "message").filter(|s| !s.is_empty()).map(untraced);
    let Some(error) = m.pointer("/body/error") else { return message.unwrap_or_else(|| "Failed".into()) };
    let Some(format) = string(error, "format").filter(|s| !s.is_empty()) else { return message.unwrap_or_else(|| "Failed".into()) };
    let mut words = String::new();
    let mut rest = format.as_str();
    while let Some((before, after)) = rest.split_once('{') {
        words.push_str(before);
        let filled = after.split_once('}').and_then(|(name, after)| Some((error.get("variables")?.get(name)?.as_str()?, after)));
        match filled {
            Some((value, after)) => { words.push_str(value); rest = after }
            None => { words.push('{'); rest = after }
        }
    }
    words.push_str(rest);
    match message.and_then(|m| words.strip_prefix(&m)?.strip_prefix(": ").map(str::to_owned)) { Some(own) => own, None => words }
}

/// The project's folder as it was opened, and with its links resolved: what a debugger that reads real paths is told.
pub struct Paths {
    pub opened: PathBuf,
    pub real: PathBuf,
}

/// The one stop that an adapter has in place of exception filters.
pub struct Caught {
    /// The commands that set and remove it. The first answers `Breakpoint 2: …`.
    pub set: &'static str,
    pub remove: &'static str,
    /// What the stop is called.
    pub name: &'static str,
}

/// What stands for a variable's name, value and type: its value and type.
pub type Written = fn(&str, &str, &str) -> Option<(String, String)>;

/// What a session is told of its debug adapter, and what its messages call it.
pub struct Adapter {
    /// `initialize`'s `adapterID`.
    pub id: &'static str,
    /// The request that begins a session with a program Lenz started: `launch`, or `attach` for an adapter that started
    /// the program itself.
    pub begin: &'static str,
    /// Its arguments.
    pub launch: fn(&Paths) -> Value,
    /// It serves on after its program ended: it is told to go.
    pub lingers: bool,
    /// The arguments of `attach`, for one that runs already.
    pub attach: fn() -> Value,
    /// As in "This debug gem has no hit counts".
    pub name: &'static str,
    /// What to do about it: "update it (gem \"debug\")".
    pub update: &'static str,
    /// Why a thread's stack may be unreadable.
    pub threads: &'static str,
    /// It asks Lenz to run the program in a terminal ([`Debugger::take_run`]).
    pub terminal: bool,
    /// The exceptions a stop passes by, by the last part of their names, for an adapter whose `text` at a stop is the
    /// exception's name and `description` its message; `None` for one whose `text` says it all.
    pub no_errors: Option<&'static [&'static str]>,
    /// A stop holds only its own thread, and the others run on (`allThreadsStopped: false`); Pause holds all of them, for
    /// which it takes a thread 0.
    pub one_thread: bool,
    /// The code in `exited` is the program's.
    pub exit_code: bool,
    /// A command of Lenz's own that puts the breakpoints in order after they changed, and before the program runs.
    pub settle: Option<&'static str>,
    pub exceptions: Option<Caught>,
    /// Whether a file is a library's, for an adapter that does not say so itself: such a frame is shown as one, and a stop on
    /// an exception shows the first other.
    pub library: Option<fn(&str) -> bool>,
    /// Its first `threads` after a stop may be those of the stop before: the second answer is right.
    pub old_threads: bool,
    /// What a failed evaluation says in place of the adapter's text, the second, when that holds the first.
    pub evaluates: Option<[&'static str; 2]>,
    /// The context of what the user evaluates.
    pub context: &'static str,
    /// Its `evaluateName` reads the value again.
    pub names: bool,
    /// How those lines of its own begin that tell the user nothing.
    pub quiet: &'static [&'static str],
    /// A value and its type as the program's language writes them, of a variable's name and the adapter's own; none for a
    /// variable that the compiler made. What is evaluated has no name.
    pub written: Option<Written>,
}

/// What an adapter asks Lenz to run in a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRequest {
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    /// The variables it sets, and those it takes away (`None`).
    pub env: Vec<(OsString, Option<OsString>)>,
}

/// Why Lenz gives up an adapter that opens a port to more than its own processes: whoever connects there can debug
/// anything of the user's.
pub const OPEN_PORT: &str = "Lenz cannot keep this version of debugpy closed to other programs, so it does not start it: install debugpy 1.8.23";

/// What an adapter that does not know Lenz's own command is short of.
const NO_SCRIPTS: &str = "This LLDB has no Python: a line may stop several times, and values stay in their raw form";

/// `text` without its colour codes.
fn plain(text: &str) -> String {
    let mut parts = text.split("\u{1b}[");
    let mut plain = parts.next().unwrap_or_default().to_owned();
    for part in parts { plain.push_str(part.split_once(|c: char| c.is_ascii_alphabetic()).map_or("", |(_, rest)| rest)) }
    plain
}

impl Debugger {
    /// A session about to start: its first request (`initialize`) is already in the outbox. `program` is laid over the
    /// arguments the adapter always gets.
    pub fn new(adapter: &'static Adapter, paths: &Paths, program: Value) -> Self {
        let mut launch = (adapter.launch)(paths);
        if let (Some(launch), Value::Object(program)) = (launch.as_object_mut(), program) { launch.extend(program) }
        let mut d = Self {
            adapter, begin: (adapter.begin, launch),
            seq: 0, outbox: Vec::new(), pending: HashMap::new(), status: Status::Starting, initialized: false,
            configured: false, generation: 0, breakpoints: BTreeMap::new(), exception_filters: Vec::new(), muted: false, pass: None,
            supported_filters: Vec::new(), unsettled: false, unscripted: false, catching: false, caught: Vec::new(), pausing: false, threads: Vec::new(), stop: None, waiting: Vec::new(), beside: false, held: false, stepping: None, frames: Vec::new(), total_frames: None,
            selected: 0, scopes: Vec::new(), nodes: HashMap::new(), expanded: HashSet::new(), opened: HashSet::new(),
            console: VecDeque::new(), watches: Vec::new(), exit_code: None, revision: 0, said: 0, attached: false, capabilities: Capabilities::default(), thread: None, unreadable: None,
            quiet: HashMap::new(), quiet_epoch: 0, inspected: HashMap::new(), inspect_seq: 0, inspect_latest: HashMap::new(), indexed: HashMap::new(),
            run: None, run_asked: None, failure: None,
            linked: (paths.real != paths.opened).then(|| (paths.real.clone(), paths.opened.clone())),
        };
        d.request("initialize", json!({
            "clientID": "lenz", "clientName": "Lenz", "adapterID": adapter.id, "pathFormat": "path",
            "linesStartAt1": true, "columnsStartAt1": true, "supportsVariableType": true,
            "supportsRunInTerminalRequest": adapter.terminal,
        }), Pending::Initialize);
        d
    }

    /// A session for a program already running under its debugger (Ruby's `rdbg --open`): it attaches, and the program
    /// goes on as soon as the configuration is done.
    pub fn attach(adapter: &'static Adapter, paths: &Paths) -> Self {
        Self { attached: true, begin: ("attach", (adapter.attach)()), ..Self::new(adapter, paths, Value::Null) }
    }

    /// Tells the adapter more of the program, learned since [`Self::new`] and before its first answer.
    pub fn set_launch(&mut self, more: Value) {
        if let (Some(launch), Value::Object(more)) = (self.begin.1.as_object_mut(), more) { launch.extend(more) }
    }

    /// What the adapter can do with breakpoints, once it answered `initialize`.
    pub fn capabilities(&self) -> Capabilities {
        self.capabilities
    }

    /// Whether this session attached to a running program (ending it detaches; the program goes on).
    pub fn attached(&self) -> bool {
        self.attached
    }

    fn request(&mut self, command: &str, arguments: Value, pending: Pending) {
        self.seq += 1;
        self.pending.insert(self.seq, pending);
        self.outbox.push(json!({"seq": self.seq, "type": "request", "command": command, "arguments": arguments}));
    }

    fn changed(&mut self) {
        self.revision += 1;
    }

    fn say(&mut self, kind: ConsoleKind, text: &str) {
        if self.console.len() >= CONSOLE_LIMIT { self.console.pop_front(); }
        self.console.push_back(ConsoleLine { kind, text: bounded(text) });
        self.said += 1;
        self.changed();
    }

    /// The requests to send now, in order.
    pub fn take_outbox(&mut self) -> Vec<Value> {
        self.settle();
        std::mem::take(&mut self.outbox)
    }

    /// What the adapter wants run in a terminal: given once, to be answered with [`Self::ran`].
    pub fn take_run(&mut self) -> Option<RunRequest> {
        self.run.take()
    }

    /// The program the adapter asked for runs, as this process when it is known, or why it does not.
    pub fn ran(&mut self, result: Result<Option<u32>, &str>) {
        self.run = None;
        if let Some(seq) = self.run_asked.take() { self.reply(seq, "runInTerminal", result.map(|process| process.map_or(json!({}), |id| json!({"processId": id})))) }
    }

    fn reply(&mut self, to: i64, command: &str, result: Result<Value, &str>) {
        self.seq += 1;
        let mut answer = json!({"seq": self.seq, "type": "response", "request_seq": to, "command": command, "success": result.is_ok(), "body": {}});
        match result { Ok(body) => answer["body"] = body, Err(why) => answer["message"] = json!(why) }
        self.outbox.push(answer);
    }

    /// Why Lenz gave the adapter up, when it did: the session is over.
    pub fn failure(&self) -> Option<&'static str> {
        self.failure
    }

    /// Whether the adapter has had a program that it was ready to run.
    pub fn begun(&self) -> bool {
        self.configured
    }

    /// Bumped whenever anything shown may have changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn stop(&self) -> Option<&Stop> {
        self.stop.as_ref()
    }

    /// The stops of other threads behind the one shown, the next of them first: also while a step runs.
    pub fn waiting(&self) -> &[Stop] {
        if self.status == Status::Running && !self.adapter.one_thread { return &[] }
        &self.waiting
    }

    /// Whether the program is stopped in `thread`: at the stop shown, or behind it.
    pub fn stopped_in(&self, thread: i64) -> bool {
        self.stop.iter().chain(&self.waiting).any(|s| s.thread == thread)
    }

    pub fn exit_code(&self) -> Option<i64> {
        self.exit_code
    }

    pub fn threads(&self) -> &[Thread] {
        &self.threads
    }

    pub fn frames(&self) -> &[Frame] {
        &self.frames
    }

    /// Frames the adapter has beyond those fetched.
    pub fn more_frames(&self) -> usize {
        self.total_frames.map_or(0, |t| t.saturating_sub(self.frames.len()))
    }

    pub fn selected_frame(&self) -> Option<&Frame> {
        self.frames.get(self.selected)
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    pub fn console(&self) -> impl ExactSizeIterator<Item = &ConsoleLine> + DoubleEndedIterator {
        self.console.iter()
    }

    /// How many console lines were ever added: the newest `n` of them are the last `n` of [`Self::console`].
    pub fn console_count(&self) -> u64 {
        self.said
    }

    pub fn watches(&self) -> &[Watch] {
        &self.watches
    }

    /// The exception filters the adapter offers: (id, label).
    pub fn exception_filters(&self) -> &[(String, String)] {
        &self.supported_filters
    }

    pub fn breakpoints(&self, path: &Path) -> &[Breakpoint] {
        self.breakpoints.get(path).map_or(&[], |b| &b.list)
    }

    /// A note from the owner (the program's start, a refusal), shown in the console.
    pub fn note(&mut self, text: &str) {
        self.say(ConsoleKind::Info, text);
    }

    /// Replace `path`'s breakpoints. Sent at once when the adapter is ready, else with the configuration.
    pub fn set_breakpoints(&mut self, path: &Path, specs: Vec<Spec>) {
        let entry = self.breakpoints.entry(path.to_path_buf()).or_insert(Breakpoints { list: Vec::new(), version: 0 });
        if entry.list.iter().map(|b| &b.spec).eq(specs.iter()) { return }
        // Keep what is known about breakpoints that stay, until the adapter answers.
        let old = std::mem::take(&mut entry.list);
        entry.list = specs.into_iter().map(|spec| {
            old.iter().find(|b| b.spec == spec).cloned().unwrap_or(Breakpoint { spec, id: None, verified: None, line: None, message: None })
        }).collect();
        entry.version += 1;
        if self.initialized && self.status != Status::Ended { self.send_breakpoints(path.to_path_buf()); }
        self.changed();
    }

    /// Why the adapter cannot do what `spec` asks (an older debug gem has no hit counts), if it cannot.
    fn unsupported(&self, spec: &Spec) -> Option<String> {
        let c = &self.capabilities;
        let (what, remove) = match () {
            _ if spec.hit_condition.is_some() && !c.hits => ("hit counts", "hit count"),
            _ if spec.condition.is_some() && !c.conditions => ("breakpoint conditions", "condition"),
            _ if spec.log_message.is_some() && !c.logs => ("logpoints", "message"),
            _ => return None,
        };
        Some(format!("This {} has no {what}: {} or remove the {remove}", self.adapter.name, self.adapter.update))
    }

    fn send_breakpoints(&mut self, path: PathBuf) {
        let Some(b) = self.breakpoints.get(&path) else { return };
        // A breakpoint the adapter cannot honour is not sent: it would stop where it should not.
        let refused: Vec<(usize, String)> = b.list.iter().enumerate().filter_map(|(i, b)| Some((i, self.unsupported(&b.spec)?))).collect();
        // Muted, only Run to Cursor's line is sent.
        let passes = |i: usize| !self.muted || self.pass.as_ref().is_some_and(|(p, l)| *p == path && b.list[i].spec.line == *l);
        let sent: Vec<usize> = (0..b.list.len()).filter(|i| !refused.iter().any(|(r, _)| r == i) && passes(*i)).collect();
        let list: Vec<Value> = sent.iter().map(|&i| {
            let b = &b.list[i];
            let mut v = json!({"line": b.spec.line});
            if let Some(c) = &b.spec.condition { v["condition"] = json!(c) }
            if let Some(c) = &b.spec.hit_condition { v["hitCondition"] = json!(c) }
            if let Some(m) = &b.spec.log_message { v["logMessage"] = json!(m) }
            v
        }).collect();
        let version = b.version;
        if let Some(entry) = self.breakpoints.get_mut(&path) {
            for (i, why) in &refused {
                let b = &mut entry.list[*i];
                b.verified = Some(false);
                b.message = Some((*why).to_owned());
                b.id = None;
            }
        }
        for (_, why) in &refused { self.say(ConsoleKind::Error, why) }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.request("setBreakpoints", json!({"source": {"path": path, "name": name}, "breakpoints": list}), Pending::Breakpoints { path, version, sent });
        self.unsettled = true;
    }

    /// Whether the breakpoints are muted.
    pub fn muted(&self) -> bool {
        self.muted
    }

    /// Mute (or unmute) every breakpoint and exception stop: the adapter is told at once, and the breakpoints are
    /// kept, to be sent again when unmuted.
    pub fn set_muted(&mut self, muted: bool) {
        if self.muted == muted { return }
        self.muted = muted;
        if self.initialized && self.status != Status::Ended {
            let paths: Vec<PathBuf> = self.breakpoints.keys().cloned().collect();
            for p in paths { self.send_breakpoints(p) }
            self.send_exceptions();
        }
        self.changed();
    }

    /// The line Run to Cursor runs to, sent even while muted (`None` once it is reached).
    pub fn set_pass(&mut self, pass: Option<(PathBuf, u32)>) {
        if self.pass == pass { return }
        let paths: Vec<PathBuf> = self.pass.iter().chain(pass.iter()).map(|(p, _)| p.clone()).collect();
        self.pass = pass;
        if self.muted && self.initialized && self.status != Status::Ended { for p in paths { self.send_breakpoints(p) } }
    }

    /// Stop on exceptions of these filter ids (Ruby's: `any`, `RuntimeError`).
    pub fn set_exception_filters(&mut self, filters: Vec<String>) {
        if self.exception_filters == filters { return }
        self.exception_filters = filters;
        if self.initialized && self.status != Status::Ended { self.send_exceptions(); }
        self.changed();
    }

    /// After the last of the breakpoints just sent: the adapter takes its requests in their order.
    fn settle(&mut self) {
        if !std::mem::take(&mut self.unsettled) || self.unscripted || self.status == Status::Ended { return }
        if let Some(command) = self.adapter.settle { self.request("evaluate", json!({"expression": command, "context": "repl"}), Pending::Settle) }
    }

    fn send_exceptions(&mut self) {
        if let Some(Caught { set, remove, .. }) = self.adapter.exceptions {
            let catch = !self.muted && !self.exception_filters.is_empty();
            if std::mem::replace(&mut self.catching, catch) != catch {
                self.request("evaluate", json!({"expression": if catch { set } else { remove }, "context": "repl"}), Pending::Command);
            }
            return;
        }
        let filters = if self.muted { Vec::new() } else { self.exception_filters.clone() };
        self.request("setExceptionBreakpoints", json!({"filters": filters}), Pending::Exceptions);
    }

    /// The thread whose frames are shown and that steps act on: the one that stopped, or the one chosen since.
    fn thread(&self) -> Option<i64> {
        self.thread.or_else(|| self.stop.as_ref().map(|s| s.thread))
    }

    /// The thread shown ([`Self::select_thread`]); `None` while running.
    pub fn selected_thread(&self) -> Option<i64> {
        self.stop.as_ref().and(self.thread())
    }

    /// Whether the chosen thread's stack could not be read (see [`Adapter::threads`]).
    pub fn thread_unreadable(&self) -> bool {
        self.unreadable.is_some() && self.unreadable == self.thread()
    }

    /// Show thread `id`'s frames, its top frame's variables and its watches; steps then act on it. Every thread is
    /// stopped with the one that stopped (`allThreadsStopped`, as the debug gem does), or only those that wait.
    pub fn select_thread(&mut self, id: i64) -> bool {
        if self.status != Status::Stopped || self.thread() == Some(id) || !self.threads.iter().any(|t| t.id == id) { return false }
        if self.adapter.one_thread && !self.held {
            let Some(at) = self.waiting.iter().position(|s| s.thread == id) else { self.cannot_read(id); return false };
            let chosen = self.waiting.remove(at);
            if let Some(shown) = self.stop.take() { self.waiting.insert(0, shown) }
            self.show(chosen);
            return true;
        }
        // Seen: it need not be shown again.
        self.waiting.retain(|s| s.thread != id);
        self.thread = Some(id);
        self.unreadable = None;
        self.frames.clear();
        self.total_frames = None;
        self.selected = 0;
        self.scopes.clear();
        self.nodes.clear();
        for w in &mut self.watches { w.value = None; w.reference = 0; }
        self.inspected.clear();
        self.forget_quiet();
        let generation = self.generation;
        self.request("stackTrace", json!({"threadId": id, "startFrame": 0, "levels": FRAME_PAGE}), Pending::StackTrace { generation, start: 0, thread: id });
        self.changed();
        true
    }

    fn cannot_read(&mut self, thread: i64) {
        let name = self.threads.iter().find(|t| t.id == thread).map_or_else(|| thread.to_string(), |t| t.name.clone());
        self.say(ConsoleKind::Info, &format!("The debugger cannot read thread {name}'s stack now: {}", self.adapter.threads));
    }

    /// Continue after a stop; the next one that waits is then shown.
    pub fn resume(&mut self) -> bool {
        let Some(thread) = self.thread().filter(|_| self.status == Status::Stopped) else { return false };
        if !self.adapter.one_thread && self.show_next() { return true }
        let thread = if std::mem::take(&mut self.held) { 0 } else { thread };
        self.request("continue", json!({"threadId": thread}), Pending::Control);
        if !self.show_next() { self.running() }
        true
    }

    /// Show the next stop that waits, if one does.
    fn show_next(&mut self) -> bool {
        if self.waiting.is_empty() { return false }
        let next = self.waiting.remove(0);
        self.show(next);
        true
    }

    /// The program stopped at `stop`: ask what is shown of it.
    fn show(&mut self, stop: Stop) {
        self.generation += 1;
        self.clear_stop();
        self.status = Status::Stopped;
        self.stepping = None;
        let (thread, generation) = (stop.thread, self.generation);
        let unsaid = stop.reason == "exception" && stop.description.is_none();
        self.stop = Some(stop);
        for _ in 0..if self.adapter.old_threads { 2 } else { 1 } { self.request("threads", json!({}), Pending::Threads) }
        // A pause of every thread names none: one is chosen once they are known.
        if thread != 0 || !self.held { self.request("stackTrace", json!({"threadId": thread, "startFrame": 0, "levels": FRAME_PAGE}), Pending::StackTrace { generation, start: 0, thread }) }
        if unsaid { self.request("exceptionInfo", json!({"threadId": thread}), Pending::ExceptionInfo { generation }) }
        self.changed();
    }

    pub fn step(&mut self, step: Step) -> bool {
        let Some(thread) = self.thread().filter(|_| self.status == Status::Stopped) else { return false };
        let command = match step { Step::Over => "next", Step::Into => "stepIn", Step::Out => "stepOut" };
        self.request(command, json!({"threadId": thread}), Pending::Control);
        // The adapter tells anew of those that still wait at the next stop: a step may let them go on.
        if !self.adapter.one_thread { self.waiting.clear() }
        self.running();
        self.stepping = self.adapter.one_thread.then_some(thread);
        true
    }

    /// Stop the running program wherever it is; threads that wait during a step are stopped already.
    pub fn pause(&mut self) -> bool {
        if self.status != Status::Running { return false }
        if self.adapter.one_thread && self.show_next() { return true }
        let thread = if self.adapter.one_thread { 0 } else { self.threads.first().map_or(1, |t| t.id) };
        self.request("pause", json!({"threadId": thread}), Pending::Control);
        self.pausing = true;
        true
    }

    /// End the session; `terminate` also ends the program.
    pub fn disconnect(&mut self, terminate: bool) {
        if self.status == Status::Ended { return }
        self.request("disconnect", json!({"terminateDebuggee": terminate, "restart": false}), Pending::Disconnect);
    }

    /// The connection closed: whatever was pending will not be answered.
    pub fn closed(&mut self) {
        self.pending.clear();
        if self.status != Status::Ended {
            self.ended();
        }
    }

    fn ended(&mut self) {
        self.status = Status::Ended;
        self.generation += 1;
        self.waiting.clear();
        self.clear_stop();
        self.changed();
    }

    fn running(&mut self) {
        self.status = Status::Running;
        self.generation += 1;
        self.clear_stop();
        self.changed();
    }

    fn clear_stop(&mut self) {
        self.stop = None;
        self.thread = None;
        self.unreadable = None;
        self.frames.clear();
        self.total_frames = None;
        self.selected = 0;
        self.scopes.clear();
        self.nodes.clear();
        for w in &mut self.watches { w.value = None; w.reference = 0; }
        self.inspected.clear();
        self.indexed.clear();
        self.forget_quiet();
    }

    fn forget_quiet(&mut self) {
        self.quiet.clear();
        self.quiet_epoch += 1;
    }

    /// Read `expression` in the selected frame without echo, for hover or inline values: its answer is then
    /// [`Self::peek`]. Asked once per stop and frame, at most [`QUIET_LIMIT`] expressions. Only for expressions
    /// without side effects: the owner decides which (a local, `@ivar`, `self`), not a method call.
    pub fn ask_quietly(&mut self, expression: &str) -> bool {
        if self.status != Status::Stopped || self.quiet.contains_key(expression) || self.quiet.len() >= QUIET_LIMIT { return false }
        let Some(frame) = self.selected_frame().map(|f| f.id) else { return false };
        self.quiet.insert(expression.to_owned(), None);
        let (generation, epoch) = (self.generation, self.quiet_epoch);
        // The gem's hover context reads a name without running code, but takes `@@x` for an instance variable.
        let context = if expression.starts_with("@@") { "watch" } else { "hover" };
        self.request("evaluate", json!({"expression": expression, "context": context, "frameId": frame}),
            Pending::Evaluate { generation, purpose: Purpose::Quiet { expression: expression.to_owned(), epoch } });
        true
    }

    /// What [`Self::ask_quietly`] read for `expression` at this stop and frame.
    pub fn peek(&self, expression: &str) -> Peek<'_> {
        match self.quiet.get(expression) {
            None => Peek::Unasked,
            Some(None) => Peek::Asking,
            Some(Some(Ok(v))) => Peek::Value(v),
            Some(Some(Err(e))) => Peek::Failed(e),
        }
    }

    /// The selected frame's local `name`: its value and type.
    pub fn local(&self, name: &str) -> Option<(&str, Option<&str>)> {
        self.own().find(|c| c.name == name).map(|c| (self.text(c), c.kind.as_deref()))
    }

    /// Evaluate `expression` in the selected frame (or globally while running), its result going to the console.
    /// Lines starting with `,` are the debug gem's own commands (`,info`).
    pub fn evaluate(&mut self, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() || self.status == Status::Ended { return }
        self.say(ConsoleKind::Input, expression);
        let mut args = json!({"expression": expression, "context": self.adapter.context});
        if let Some(f) = self.selected_frame() { args["frameId"] = json!(f.id) }
        let generation = self.generation;
        self.request("evaluate", args, Pending::Evaluate { generation, purpose: Purpose::Console });
    }

    /// Evaluate `expression` (one line or many: a method defined and called) in the selected frame, or globally while
    /// running, its answer going to `slot` as a tree to open ([`Self::inspect_rows`]), not to the console.
    pub fn inspect(&mut self, slot: Slot, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() || self.status == Status::Ended { return }
        self.inspect_seq += 1;
        let seq = self.inspect_seq;
        self.inspect_latest.insert(slot, seq);
        self.expanded.retain(|k| k.first().is_none_or(|r| r != slot.root()));
        self.inspected.insert(slot, Inspected { expression: expression.to_owned(), answer: Answer::Asking });
        let mut args = json!({"expression": expression, "context": self.adapter.context});
        if let Some(f) = self.selected_frame() { args["frameId"] = json!(f.id) }
        let generation = self.generation;
        self.request("evaluate", args, Pending::Evaluate { generation, purpose: Purpose::Inspect { slot, seq } });
        self.changed();
    }

    /// The latest evaluation into `slot` at this stop and frame.
    pub fn inspected(&self, slot: Slot) -> Option<&Inspected> {
        self.inspected.get(&slot)
    }

    /// The evaluation in `slot` as rows: its answer, then below it, when open, its children.
    pub fn inspect_rows(&self, slot: Slot) -> Vec<VariableRow> {
        let Some(i) = self.inspected.get(&slot) else { return Vec::new() };
        let mut path = vec![slot.root().to_owned()];
        let (value, kind, reference) = match &i.answer {
            Answer::Asking => ("…".to_owned(), None, 0),
            Answer::Value { value, kind, reference } => (value.clone(), kind.clone(), *reference),
            Answer::Failed(e) => (e.clone(), Some(FAILED.to_owned()), 0),
        };
        let mut rows = vec![VariableRow { depth: 0, name: i.expression.clone(), value, kind, fold: self.fold(reference, &path), key: path.clone(), expression: Some(i.expression.clone()) }];
        self.push_children(reference, &mut path, 1, &mut rows);
        rows
    }

    /// The watches as rows: each one's value, then below it, when open, its children.
    pub fn watch_rows(&self) -> Vec<VariableRow> {
        let mut rows = Vec::new();
        for w in &self.watches {
            let mut path = vec![WATCH_ROOT.to_owned(), w.expression.clone()];
            let (value, kind) = match &w.value {
                None => (if self.status == Status::Stopped { "…" } else { "" }.to_owned(), None),
                Some(Ok(v)) => (v.clone(), w.kind.clone()),
                Some(Err(e)) => (e.clone(), Some(FAILED.to_owned())),
            };
            rows.push(VariableRow { depth: 0, name: w.expression.clone(), value, kind, fold: self.fold(w.reference, &path), key: path.clone(), expression: Some(w.expression.clone()) });
            self.push_children(w.reference, &mut path, 1, &mut rows);
        }
        rows
    }

    pub fn add_watch(&mut self, expression: &str) {
        let expression = expression.trim();
        if expression.is_empty() || self.watches.iter().any(|w| w.expression == expression) { return }
        self.watches.push(Watch { expression: expression.to_owned(), value: None, kind: None, reference: 0 });
        let i = self.watches.len() - 1;
        self.evaluate_watch(i);
        self.changed();
    }

    pub fn remove_watch(&mut self, index: usize) {
        if index < self.watches.len() {
            self.watches.remove(index);
            // Answers in flight name watches by index: re-ask the rest.
            self.evaluate_watches();
            self.changed();
        }
    }

    fn evaluate_watch(&mut self, i: usize) {
        if self.status != Status::Stopped { return }
        let Some(frame) = self.selected_frame().map(|f| f.id) else { return };
        let expression = self.watches[i].expression.clone();
        let generation = self.generation;
        self.request("evaluate", json!({"expression": expression, "context": "watch", "frameId": frame}), Pending::Evaluate { generation, purpose: Purpose::Watch(i) });
    }

    fn evaluate_watches(&mut self) {
        // A new generation for watch answers is not needed: each answer names its index and this stop.
        for i in 0..self.watches.len() {
            self.watches[i].value = None;
            self.watches[i].reference = 0;
            self.evaluate_watch(i);
        }
    }

    /// Show the variables of frame `index` (and move the editor there: the owner reads [`Self::selected_frame`]).
    pub fn select_frame(&mut self, index: usize) -> bool {
        if self.status != Status::Stopped || index >= self.frames.len() || index == self.selected { return false }
        self.selected = index;
        // A frame's scopes and variables have their own references: start its tree afresh, same generation.
        self.scopes.clear();
        self.nodes.clear();
        self.inspected.clear();
        self.forget_quiet();
        let frame = self.frames[index].id;
        let generation = self.generation;
        self.request("scopes", json!({"frameId": frame}), Pending::Scopes { generation, frame });
        self.evaluate_watches();
        self.changed();
        true
    }

    /// Ask for the frames past those fetched.
    pub fn load_more_frames(&mut self) {
        let (Some(thread), true) = (self.thread(), self.more_frames() > 0) else { return };
        let start = self.frames.len();
        let generation = self.generation;
        self.request("stackTrace", json!({"threadId": thread, "startFrame": start, "levels": FRAME_PAGE}), Pending::StackTrace { generation, start, thread });
    }

    /// Open or close the node at `key` (from [`VariableRow::key`]); opening fetches its children once.
    pub fn toggle(&mut self, key: &[String]) {
        if !self.expanded.remove(key) {
            self.expanded.insert(key.to_vec());
            self.fetch_open();
        }
        self.changed();
    }

    /// Ask for the children of every open node whose children are not here yet.
    fn fetch_open(&mut self) {
        if self.status != Status::Stopped { return }
        let mut wanted = Vec::new();
        let mut path = Vec::new();
        for s in &self.scopes {
            path.clear();
            path.push(s.name.clone());
            self.collect_wanted(s.reference, &mut path, &mut wanted);
        }
        for (slot, i) in &self.inspected {
            if let Answer::Value { reference, .. } = i.answer {
                path.clear();
                path.push(slot.root().to_owned());
                self.collect_wanted(reference, &mut path, &mut wanted);
            }
        }
        for w in &self.watches {
            path.clear();
            path.extend([WATCH_ROOT.to_owned(), w.expression.clone()]);
            self.collect_wanted(w.reference, &mut path, &mut wanted);
        }
        wanted.sort_unstable();
        wanted.dedup();
        let generation = self.generation;
        for reference in wanted {
            self.nodes.insert(reference, Children::Loading);
            // An Array's elements come by index (DAP's indexedVariables), the first CHILD_LIMIT of them.
            let mut args = json!({"variablesReference": reference});
            if let Some(&n) = self.indexed.get(&reference) {
                args["filter"] = json!("indexed");
                args["start"] = json!(0);
                args["count"] = json!(n.min(CHILD_LIMIT as i64));
            }
            self.request("variables", args, Pending::Variables { generation, reference });
        }
    }

    fn collect_wanted(&self, reference: i64, path: &mut Vec<String>, wanted: &mut Vec<i64>) {
        if reference <= 0 || !self.expanded.contains(path.as_slice()) { return }
        match self.nodes.get(&reference) {
            None => wanted.push(reference),
            Some(Children::Loaded(children)) => {
                if let Some(target) = pointed_to(children) { return self.collect_wanted(target, path, wanted) }
                wanted.extend(children.iter().take(LAZY_LIMIT).filter(|c| c.lazy && !self.nodes.contains_key(&c.reference)).map(|c| c.reference));
                for c in children.iter().take(CHILD_LIMIT) {
                    path.push(c.name.clone());
                    self.collect_wanted(c.reference, path, wanted);
                    path.pop();
                }
            }
            Some(Children::Loading | Children::Failed(_)) => {}
        }
    }

    /// `c`'s value: a lazy one's own once it was read.
    fn text<'a>(&'a self, c: &'a Variable) -> &'a str {
        match self.nodes.get(&c.reference).filter(|_| c.lazy) {
            Some(Children::Loaded(own)) if let [only] = own.as_slice() && only.name.is_empty() => &only.value,
            _ => &c.value,
        }
    }

    /// The variables of the frame itself, as far as they arrived: the first scope's, and those of others that say so. GDB
    /// has the arguments and the rest apart, JavaScript each block.
    fn own(&self) -> impl Iterator<Item = &Variable> {
        self.scopes.iter().filter(|s| s.own).filter_map(|s| match self.nodes.get(&s.reference) { Some(Children::Loaded(children)) => Some(children), _ => None }).flatten()
    }

    /// A frame's locals as fetched: name and value. Empty until they arrive.
    pub fn locals(&self) -> Vec<(&str, &str)> {
        self.own().map(|c| (c.name.as_str(), self.text(c))).collect()
    }

    /// The variables tree as rows: each scope, and below each open node its children.
    pub fn variable_rows(&self) -> Vec<VariableRow> {
        let mut rows = Vec::new();
        let mut path = Vec::new();
        for s in &self.scopes {
            path.clear();
            path.push(s.name.clone());
            let fold = self.fold(s.reference, &path);
            rows.push(VariableRow { depth: 0, name: s.name.clone(), value: String::new(), kind: None, fold, key: path.clone(), expression: None });
            self.push_children(s.reference, &mut path, 1, &mut rows);
        }
        rows
    }

    fn fold(&self, reference: i64, path: &[String]) -> Fold {
        if reference <= 0 { return Fold::Leaf }
        if !self.expanded.contains(path) { return Fold::Closed }
        match self.nodes.get(&reference) {
            Some(Children::Loaded(_) | Children::Failed(_)) => Fold::Open,
            _ => Fold::Loading,
        }
    }

    fn push_children(&self, reference: i64, path: &mut Vec<String>, depth: u16, rows: &mut Vec<VariableRow>) {
        if reference <= 0 || !self.expanded.contains(path.as_slice()) { return }
        match self.nodes.get(&reference) {
            Some(Children::Loaded(children)) => {
                if let Some(target) = pointed_to(children) { return self.push_children(target, path, depth, rows) }
                for c in children.iter().take(CHILD_LIMIT) {
                    path.push(c.name.clone());
                    let fold = self.fold(c.reference, path);
                    rows.push(VariableRow { depth, name: c.name.clone(), value: self.text(c).to_owned(), kind: c.kind.clone(), fold, key: path.clone(), expression: c.expression.clone() });
                    self.push_children(c.reference, path, depth + 1, rows);
                    path.pop();
                }
                if children.len() > CHILD_LIMIT {
                    let mut key = path.clone();
                    key.push(String::new());
                    rows.push(VariableRow { depth, name: format!("… {} more", children.len() - CHILD_LIMIT), value: String::new(), kind: None, fold: Fold::Leaf, key, expression: None });
                }
            }
            Some(Children::Failed(e)) => {
                let mut key = path.clone();
                key.push(String::new());
                rows.push(VariableRow { depth, name: e.clone(), value: String::new(), kind: None, fold: Fold::Leaf, key, expression: None });
            }
            Some(Children::Loading) | None => {}
        }
    }

    /// Feed one message from the adapter.
    pub fn handle(&mut self, message: &Value) {
        match message.get("type").and_then(Value::as_str) {
            Some("response") => self.response(message),
            Some("event") => self.event(message),
            Some("request") => self.asked(message),
            _ => {}
        }
    }

    fn asked(&mut self, m: &Value) {
        let Some(seq) = m.get("seq").and_then(Value::as_i64) else { return };
        let command = string(m, "command").unwrap_or_default();
        let args = m.pointer("/arguments/args").and_then(Value::as_array).filter(|_| self.adapter.terminal && command == "runInTerminal" && self.run_asked.is_none());
        let Some(args) = args else { return self.reply(seq, &command, Err("not supported")) };
        let env = m.pointer("/arguments/env").and_then(Value::as_object).into_iter().flatten().filter_map(|(name, v)| match v {
            Value::String(v) => Some((name.into(), Some(v.into()))),
            Value::Null => Some((name.into(), None)),
            _ => None,
        }).collect();
        self.run = Some(RunRequest { args: args.iter().filter_map(Value::as_str).map(Into::into).collect(), cwd: m.pointer("/arguments/cwd").and_then(Value::as_str).map(PathBuf::from), env });
        self.run_asked = Some(seq);
    }

    /// The body of an answer to `pending`, its values and types in the words of the program's language.
    fn body(&self, m: &Value, pending: &Pending) -> Value {
        let mut body = m.get("body").cloned().unwrap_or(Value::Null);
        let Some(written) = self.adapter.written else { return body };
        let put = |v: &mut Value, key: &str| {
            let (Some(value), Some(kind)) = (string(v, key), string(v, "type")) else { return true };
            let Some((value, kind)) = written(&string(v, "name").unwrap_or_default(), &value, &kind) else { return false };
            (v[key], v["type"]) = (value.into(), kind.into());
            true
        };
        match pending {
            Pending::Evaluate { .. } => { put(&mut body, "result"); }
            Pending::Variables { .. } => if let Some(all) = body.get_mut("variables").and_then(Value::as_array_mut) { all.retain_mut(|v| put(v, "value")) },
            _ => {}
        }
        body
    }

    fn response(&mut self, m: &Value) {
        let Some(pending) = m.get("request_seq").and_then(Value::as_i64).and_then(|s| self.pending.remove(&s)) else { return };
        let ok = m.get("success").and_then(Value::as_bool).unwrap_or(false);
        let body = self.body(m, &pending);
        let mut message = if ok { String::new() } else { error_words(m) };
        if let (Pending::Evaluate { .. }, Some([text, own])) = (&pending, self.adapter.evaluates) && message.contains(text) { message = own.to_owned() }
        match pending {
            Pending::Initialize => {
                if !ok { return self.refused("initialize", &message) }
                let has = |key: &str| body.get(key).and_then(Value::as_bool).unwrap_or(false);
                self.capabilities = Capabilities { conditions: has("supportsConditionalBreakpoints"), hits: has("supportsHitConditionalBreakpoints"), logs: has("supportsLogPoints") };
                self.supported_filters = body.get("exceptionBreakpointFilters").and_then(Value::as_array).map(|a| a.iter().filter_map(|f| {
                    Some((string(f, "filter")?, string(f, "label").unwrap_or_default()))
                }).collect()).unwrap_or_default();
                let (command, arguments) = self.begin.clone();
                self.request(command, arguments, Pending::Launch);
            }
            Pending::Launch => if !ok {
                self.refused(self.begin.0, &message);
                // An adapter that starts the program itself has none now.
                if self.adapter.terminal { self.ended() }
            },
            Pending::Breakpoints { path, version, sent } => {
                let Some(entry) = self.breakpoints.get_mut(&path).filter(|e| e.version == version) else { return };
                if !ok {
                    for &i in &sent { if let Some(b) = entry.list.get_mut(i) { b.verified = Some(false); b.message = Some(message.clone()); } }
                } else if let Some(answers) = body.get("breakpoints").and_then(Value::as_array) {
                    for (&i, a) in sent.iter().zip(answers) {
                        let Some(b) = entry.list.get_mut(i) else { continue };
                        b.id = a.get("id").and_then(Value::as_i64);
                        b.verified = Some(a.get("verified").and_then(Value::as_bool).unwrap_or(false));
                        b.line = a.get("line").and_then(Value::as_u64).map(|l| l as u32).filter(|&l| l != b.spec.line);
                        b.message = string(a, "message");
                    }
                }
                self.changed();
            }
            Pending::Exceptions => {
                if !ok { return self.refused("setExceptionBreakpoints", &message) }
                // GDB stops at them as at any breakpoint.
                self.caught = body.get("breakpoints").and_then(Value::as_array).into_iter().flatten().filter_map(|b| b.get("id")?.as_i64()).collect();
            }
            Pending::Settle | Pending::Command => {
                // LLDB's console answers with its error's text.
                let said = body.get("result").and_then(Value::as_str).unwrap_or(&message);
                if matches!(pending, Pending::Settle) {
                    if !std::mem::replace(&mut self.unscripted, said.contains("is not a valid command")) && self.unscripted { self.say(ConsoleKind::Info, NO_SCRIPTS) }
                    return;
                }
                // LLDB's `Breakpoint 2: …`, GDB's `Breakpoint 2 at …` and `Breakpoint 2 (…) pending.`
                let numbers: Vec<i64> = said.lines().filter_map(|l| l.strip_prefix("Breakpoint ")?.split([':', ' ']).next()?.parse().ok()).collect();
                if !numbers.is_empty() {
                    self.caught = numbers;
                } else if said.trim_start().starts_with("error:") || !ok {
                    self.say(ConsoleKind::Error, said.trim());
                }
            }
            Pending::ConfigurationDone => {
                if !ok { return self.refused("configurationDone", &message) }
                if self.status == Status::Starting { self.status = Status::Running; self.changed(); }
            }
            Pending::Threads => {
                if !ok { return }
                self.threads = body.get("threads").and_then(Value::as_array).map(|a| a.iter().filter_map(|t| {
                    Some(Thread { id: t.get("id")?.as_i64()?, name: string(t, "name").unwrap_or_default() })
                }).collect()).unwrap_or_default();
                if self.held && self.thread() == Some(0) && let Some(id) = self.threads.iter().find(|t| t.name.contains("[main]")).or(self.threads.first()).map(|t| t.id) { self.select_thread(id); }
                self.changed();
            }
            Pending::ExceptionInfo { generation } => {
                // java-debug gives it as Java shows a string.
                let words = |text: Option<String>| text.map(|d| bounded(d.trim().trim_matches('"'))).filter(|d| !d.is_empty());
                let said = words(string(&body, "description")).or_else(|| words(string(&body, "exceptionId"))).or_else(|| words(body.get("details").and_then(|d| string(d, "message"))));
                if generation == self.generation && let (Some(stop), Some(said)) = (&mut self.stop, said) {
                    stop.description = Some(said);
                    self.changed();
                }
            }
            Pending::StackTrace { generation, start, thread } => {
                // Another stop, another thread chosen since, or a page already here.
                if generation != self.generation || self.frames.len() != start || self.thread() != Some(thread) { return }
                if !ok && self.stop.as_ref().is_some_and(|s| s.thread != thread) {
                    self.unreadable = Some(thread);
                    return self.cannot_read(thread);
                }
                if !ok { return self.refused("stackTrace", &message) }
                let frames = body.get("stackFrames").and_then(Value::as_array).cloned().unwrap_or_default();
                self.frames.extend(frames.iter().filter_map(|f| Some(Frame {
                    id: f.get("id")?.as_i64()?,
                    name: string(f, "name").unwrap_or_default(),
                    path: f.get("source").and_then(|s| s.get("path")).and_then(Value::as_str).filter(|p| !p.is_empty()).map(PathBuf::from),
                    line: f.get("line").and_then(Value::as_u64).unwrap_or(0) as u32,
                    subtle: f.get("presentationHint").and_then(Value::as_str) == Some("subtle"),
                })).map(|mut f| {
                    // GDB resolves links, whatever it is told.
                    if let (Some((real, opened)), Some(path)) = (&self.linked, &f.path) && let Ok(rel) = path.strip_prefix(real) { f.path = Some(opened.join(rel)) }
                    if let Some(library) = self.adapter.library {
                        // LLDB gives a function without source as a file of its assembly: `shop`main`.
                        if f.path.as_deref().and_then(Path::to_str).is_some_and(|p| p.contains('`')) { (f.path, f.line) = (None, 0) }
                        f.subtle |= f.path.as_deref().is_none_or(|p| library(&p.to_string_lossy()));
                    }
                    f
                }));
                self.total_frames = body.get("totalFrames").and_then(Value::as_u64).map(|n| n as usize).or(self.total_frames);
                // The whole stack, as RubyMine shows it, up to FRAME_LIMIT frames.
                let next = self.frames.len();
                if !frames.is_empty() && next < self.total_frames.unwrap_or(0).min(FRAME_LIMIT) {
                    self.request("stackTrace", json!({"threadId": thread, "startFrame": next, "levels": FRAME_PAGE}), Pending::StackTrace { generation, start: next, thread });
                }
                if start == 0 {
                    // A step or a breakpoint in a library shows the line it reached.
                    let own = self.stop.as_ref().is_some_and(|s| matches!(s.reason.as_str(), "exception" | "pause"));
                    self.selected = self.frames.iter().position(|f| !own || !f.subtle).unwrap_or(0);
                    if let Some(frame) = self.selected_frame().map(|f| f.id) {
                        self.request("scopes", json!({"frameId": frame}), Pending::Scopes { generation, frame });
                    }
                    self.evaluate_watches();
                }
                self.changed();
            }
            Pending::Scopes { generation, frame } => {
                if generation != self.generation || self.selected_frame().map(|f| f.id) != Some(frame) { return }
                if !ok { return self.refused("scopes", &message) }
                self.scopes.clear();
                for s in body.get("scopes").and_then(Value::as_array).into_iter().flatten() {
                    let (Some(mut name), Some(reference)) = (string(s, "name"), s.get("variablesReference").and_then(Value::as_i64)) else { continue };
                    // JavaScript's blocks within each other have one name.
                    let same = self.scopes.iter().filter(|s| s.name.strip_prefix(&*name).is_some_and(|n| n.is_empty() || n.strip_prefix(' ').is_some_and(|n| n.parse::<usize>().is_ok()))).count();
                    if same > 0 { name = format!("{name} {}", same + 1) }
                    let own = self.scopes.is_empty() || string(s, "presentationHint").as_deref() == Some("locals");
                    if own && self.opened.insert(name.clone()) { self.expanded.insert(vec![name.clone()]); }
                    self.scopes.push(Scope { name, reference, own });
                }
                self.fetch_open();
                self.changed();
            }
            Pending::Variables { generation, reference } => {
                if generation != self.generation { return }
                for v in body.get("variables").and_then(Value::as_array).into_iter().flatten() {
                    self.note_indexed(v);
                }
                let children = if ok {
                    Children::Loaded(body.get("variables").and_then(Value::as_array).map(|a| a.iter().filter_map(|v| Some(Variable {
                        name: string(v, "name")?,
                        value: bounded(v.get("value").and_then(Value::as_str).unwrap_or_default()),
                        kind: string(v, "type").filter(|t| !t.is_empty()),
                        reference: v.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
                        expression: string(v, "evaluateName").filter(|e| self.adapter.names && !e.is_empty()),
                        lazy: v.pointer("/presentationHint/lazy").and_then(Value::as_bool).unwrap_or(false),
                    })).collect()).unwrap_or_default())
                } else {
                    Children::Failed(message)
                };
                if let Children::Loaded(c) = &children && let (Some(own), Some(&n)) = (pointed_to(c), self.indexed.get(&reference)) { self.indexed.insert(own, n); }
                // Only a node still asked for (a frame change clears them).
                if let Some(slot) = self.nodes.get_mut(&reference) {
                    *slot = children;
                    self.fetch_open();
                    self.changed();
                }
            }
            Pending::Evaluate { generation, purpose } => {
                let result = body.get("result").and_then(Value::as_str).map(str::to_owned);
                match purpose {
                    Purpose::Console => {
                        match (ok, result) {
                            (true, Some(r)) => self.say(ConsoleKind::Result, &r),
                            (true, None) => {}
                            (false, _) => self.say(ConsoleKind::Error, &message),
                        }
                        // An evaluation can change variables (`x = 1`): fetch the open tree again.
                        if self.status == Status::Stopped && generation == self.generation {
                            self.nodes.clear();
                            self.fetch_open();
                            self.evaluate_watches();
                            self.forget_quiet();
                        }
                    }
                    Purpose::Inspect { slot, seq } => {
                        if generation != self.generation || self.inspect_latest.get(&slot) != Some(&seq) { return }
                        self.note_indexed(&body);
                        let answer = if ok {
                            Answer::Value {
                                value: bounded(&result.unwrap_or_default()),
                                kind: string(&body, "type").filter(|t| !t.is_empty()),
                                reference: body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0),
                            }
                        } else { Answer::Failed(message) };
                        if let Some(i) = self.inspected.get_mut(&slot) { i.answer = answer }
                        // An evaluation can change variables (`x = 1`): read the open tree and the watches again.
                        if self.status == Status::Stopped {
                            self.nodes.clear();
                            self.fetch_open();
                            self.evaluate_watches();
                            self.forget_quiet();
                        }
                        self.changed();
                    }
                    Purpose::Quiet { expression, epoch } => {
                        if generation != self.generation || epoch != self.quiet_epoch { return }
                        if let Some(slot) = self.quiet.get_mut(&expression) {
                            *slot = Some(if ok { Ok(bounded(&result.unwrap_or_default())) } else { Err(message) });
                            self.changed();
                        }
                    }
                    Purpose::Watch(i) => {
                        if generation != self.generation { return }
                        self.note_indexed(&body);
                        if let Some(w) = self.watches.get_mut(i) {
                            w.value = Some(if ok { Ok(bounded(&result.unwrap_or_default())) } else { Err(message) });
                            w.kind = string(&body, "type").filter(|t| !t.is_empty());
                            w.reference = body.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
                            self.fetch_open();
                            self.changed();
                        }
                    }
                }
            }
            Pending::Control => {
                if !ok { self.say(ConsoleKind::Error, &message) }
            }
            Pending::Disconnect => {}
        }
    }

    /// Remember a value's indexed children, to ask for them by index when it is opened.
    fn note_indexed(&mut self, v: &Value) {
        let reference = v.get("variablesReference").and_then(Value::as_i64).unwrap_or(0);
        let n = v.get("indexedVariables").and_then(Value::as_i64).unwrap_or(0);
        if reference > 0 && n > 0 { self.indexed.insert(reference, n); }
    }

    fn refused(&mut self, request: &str, message: &str) {
        self.say(ConsoleKind::Error, &format!("{request} failed ({}): {message}", self.adapter.name));
    }

    fn event(&mut self, m: &Value) {
        let body = m.get("body").cloned().unwrap_or(Value::Null);
        match m.get("event").and_then(Value::as_str).unwrap_or_default() {
            "initialized" => {
                self.initialized = true;
                let paths: Vec<PathBuf> = self.breakpoints.keys().cloned().collect();
                for p in paths { self.send_breakpoints(p) }
                self.send_exceptions();
                self.settle();
                self.request("configurationDone", json!({}), Pending::ConfigurationDone);
                self.configured = true;
            }
            "stopped" => {
                let thread = body.get("threadId").and_then(Value::as_i64).unwrap_or(1);
                let reason = string(&body, "reason").unwrap_or_default();
                let mut description = string(&body, "text").or_else(|| string(&body, "description"));
                if let (Some(no_errors), "exception") = (self.adapter.no_errors, reason.as_str()) {
                    // debugpy's `text` goes on with a note after the name.
                    let name = description.as_deref().and_then(|d| d.split_whitespace().next()).unwrap_or_default();
                    if name.rsplit('.').next().is_some_and(|n| no_errors.contains(&n)) {
                        return self.request("continue", json!({"threadId": thread}), Pending::Control);
                    }
                    // What debugpy says where there is no message.
                    let message = plain(&string(&body, "description").filter(|d| d != "exception: no description").unwrap_or_default());
                    description = Some(if message.trim().is_empty() { name.to_owned() } else { format!("{name}: {}", message.trim()) });
                }
                // LLDB pauses a program by a signal, and tells of that one as of any other.
                let paused = std::mem::take(&mut self.pausing) && description.as_deref() == Some("signal SIGSTOP");
                let hit = |number: i64| body.get("hitBreakpointIds").and_then(Value::as_array).is_some_and(|ids| ids.iter().any(|id| id.as_i64() == Some(number)));
                let (reason, description) = match &self.adapter.exceptions {
                    _ if paused => ("pause".to_owned(), None),
                    Some(caught) if self.caught.iter().any(|n| hit(*n)) => ("exception".to_owned(), Some(caught.name.to_owned())),
                    None if reason == "breakpoint" && self.caught.iter().any(|n| hit(*n)) => ("exception".to_owned(), None),
                    _ => (reason, description),
                };
                let stop = Stop { thread, reason, description: description.map(|d| bounded(d.trim())) };
                if self.adapter.one_thread && body.get("allThreadsStopped").and_then(Value::as_bool) == Some(true) {
                    self.held = true;
                    // Those that waited go on with the others.
                    self.waiting.clear();
                }
                let first = if self.status == Status::Stopped { self.stop.as_ref().map(|s| s.thread) } else { self.stepping };
                if self.adapter.one_thread && !self.held && first.is_some_and(|first| first != thread) {
                    self.waiting.retain(|s| s.thread != thread);
                    self.waiting.push(stop);
                    self.request("threads", json!({}), Pending::Threads);
                    return self.changed();
                }
                let beside = body.get("preserveFocusHint").and_then(Value::as_bool) == Some(true);
                self.waiting.retain(|s| s.thread != thread);
                // A step let this thread go on, off its breakpoint: LLDB has no better word for that. A trap of the program's own
                // comes as the thread to show.
                if beside && stop.description.as_deref() == Some("signal SIGTRAP") { return self.changed() }
                if !self.adapter.one_thread && self.status == Status::Stopped && self.stop.as_ref().is_some_and(|s| s.thread != thread) {
                    if beside {
                        self.waiting.push(stop);
                        return self.changed();
                    }
                    if self.beside && let Some(shown) = self.stop.take() { self.waiting.insert(0, shown) }
                }
                self.beside = beside;
                self.show(stop);
            }
            // One that ends has no stop to come: not to be waited for, nor shown.
            "thread" if self.adapter.one_thread && body.get("reason").and_then(Value::as_str) == Some("exited") => {
                let id = body.get("threadId").and_then(Value::as_i64);
                self.waiting.retain(|s| Some(s.thread) != id);
                let shown = self.status == Status::Stopped && !self.held && self.stop.as_ref().map(|s| s.thread) == id;
                if shown || (self.stepping.is_some() && self.stepping == id) {
                    self.stepping = None;
                    if !self.show_next() && shown { self.running() }
                }
                self.changed();
            }
            "continued" => {
                if self.status == Status::Stopped { self.running() }
            }
            "output" => {
                let category = string(&body, "category").unwrap_or_default();
                if category == "telemetry" { return }
                let text = string(&body, "output").unwrap_or_default();
                let text = text.strip_suffix('\n').unwrap_or(&text);
                let quiet = self.adapter.quiet;
                let news: Vec<&str> = if quiet.is_empty() { vec![text] } else { text.lines().filter(|l| !quiet.iter().any(|q| l.starts_with(q))).collect() };
                if news.iter().any(|l| !l.is_empty()) { self.say(ConsoleKind::Output, &news.join("\n")) }
            }
            // java-debug's, for a condition or a message that it cannot evaluate.
            "usernotification" => self.say(ConsoleKind::Error, &string(&body, "message").unwrap_or_default()),
            "breakpoint" => {
                let Some(b) = body.get("breakpoint") else { return };
                let Some(id) = b.get("id").and_then(Value::as_i64) else { return };
                for entry in self.breakpoints.values_mut() {
                    for bp in entry.list.iter_mut().filter(|bp| bp.id == Some(id)) {
                        if let Some(v) = b.get("verified").and_then(Value::as_bool) { bp.verified = Some(v) }
                        if let Some(l) = b.get("line").and_then(Value::as_u64) { bp.line = Some(l as u32).filter(|&l| l != bp.spec.line) }
                    }
                }
                self.changed();
            }
            "exited" => {
                self.exit_code = body.get("exitCode").and_then(Value::as_i64).filter(|_| self.adapter.exit_code);
                self.changed();
            }
            // debugpy's list of the ports it listens on: `internal` ones are for its own processes.
            "debugpySockets" => {
                let internal = |s: &Value| s.get("internal").and_then(Value::as_bool) == Some(true);
                if self.status == Status::Ended || body.get("sockets").and_then(Value::as_array).is_none_or(|s| s.iter().all(internal)) { return }
                self.failure = Some(OPEN_PORT);
                self.disconnect(true);
                self.ended();
            }
            "terminated" => {
                let told = self.pending.values().any(|p| matches!(p, Pending::Disconnect));
                if self.adapter.lingers && !told { self.disconnect(false) }
                self.ended();
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
