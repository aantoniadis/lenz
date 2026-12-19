//! The tools agents call, none of which writes a file (a chat's `propose_change` only records a change for Lenz to
//! show, and its `draw_canvas` shows a drawing), the same for the built-in endpoint loop (in process) and for command-line
//! agents (over `lenz mcp`). This module owns everything about a call that must not differ between them:
//! - The tool list, with schemas generated from the argument types.
//! - Argument checks, including paths scoped to the project.
//! - Cancellation and compact, bounded output.
//! - The per-run log and the submit tools, which hand results to [`crate::result`].
//!
//! Answers come from a [`Backend`] that code-core implements over its language servers, symbol index, search,
//! tests and git.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use schemars::JsonSchema;
use serde::Deserialize;

use crate::change::{ChangeArgs, Changes, WithChanges};
use crate::result::{self, Lines, Snapshot, answer, canvas, lineage, outside, recording, sketch};

/// The most characters one tool answer carries; longer answers are cut with a note to narrow the request.
pub const MAX_ANSWER_CHARS: usize = 12_000;
/// The most items (locations, matches, commits) one answer lists.
pub const MAX_ITEMS: usize = 50;
/// The most lines one `read` returns.
pub const MAX_READ_LINES: usize = 200;
/// The longest line an answer quotes.
const MAX_LINE_CHARS: usize = 200;
/// The run log keeps this many calls.
const MAX_LOG: usize = 500;
/// The turns a run has left when Lenz begins to say so with each lookup, and those that take only the result: enough to
/// correct one that Lenz refuses.
const FEW_TURNS: usize = 10;
const LAST_TURNS: usize = 4;

/// A tool an agent can call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Symbols,
    Definition,
    References,
    IncomingCalls,
    OutgoingCalls,
    Supertypes,
    Subtypes,
    Hover,
    CallSites,
    WriteSites,
    Sources,
    Links,
    Diagnostics,
    Read,
    Search,
    Tests,
    GoToTest,
    Blame,
    Log,
    ProposeChange,
    DrawCanvas,
    SubmitLineage,
    SubmitSketch,
    SubmitRecording,
    SubmitAnswer,
}

impl Tool {
    /// Every reading tool; a run adds the one submit tool its task takes ([`Task::submit`]).
    pub const READING: [Tool; 19] = [Tool::Symbols, Tool::Definition, Tool::References, Tool::IncomingCalls, Tool::OutgoingCalls, Tool::Supertypes,
        Tool::Subtypes, Tool::Hover, Tool::CallSites, Tool::WriteSites, Tool::Sources, Tool::Links, Tool::Diagnostics, Tool::Read, Tool::Search, Tool::Tests, Tool::GoToTest, Tool::Blame, Tool::Log];
    /// What a chat question can do besides looking things up and answering.
    const CHAT: [Tool; 2] = [Tool::ProposeChange, Tool::DrawCanvas];
    /// Every submit tool: a question takes its task's ([`Task::submit`]).
    pub const SUBMIT: [Tool; 4] = [Tool::SubmitLineage, Tool::SubmitSketch, Tool::SubmitRecording, Tool::SubmitAnswer];

    pub fn name(self) -> &'static str {
        match self {
            Tool::Symbols => "symbols",
            Tool::Definition => "definition",
            Tool::References => "references",
            Tool::IncomingCalls => "incoming_calls",
            Tool::OutgoingCalls => "outgoing_calls",
            Tool::Supertypes => "supertypes",
            Tool::Subtypes => "subtypes",
            Tool::Hover => "hover",
            Tool::CallSites => "call_sites",
            Tool::WriteSites => "write_sites",
            Tool::Sources => "sources",
            Tool::Links => "links",
            Tool::Diagnostics => "diagnostics",
            Tool::Read => "read",
            Tool::Search => "search",
            Tool::Tests => "tests",
            Tool::GoToTest => "go_to_test",
            Tool::Blame => "blame",
            Tool::Log => "log",
            Tool::ProposeChange => "propose_change",
            Tool::DrawCanvas => "draw_canvas",
            Tool::SubmitLineage => "submit_lineage",
            Tool::SubmitSketch => "submit_sketch",
            Tool::SubmitRecording => "submit_recording",
            Tool::SubmitAnswer => "submit_answer",
        }
    }

    pub fn from_name(name: &str) -> Option<Tool> {
        Tool::READING.into_iter().chain(Tool::CHAT).chain(Tool::SUBMIT).find(|t| t.name() == name)
    }

    /// What the agent reads to choose it.
    pub fn description(self) -> &'static str {
        match self {
            Tool::Symbols => "Find declarations (classes, functions, methods, fields) in the project by name.",
            Tool::Definition => "Go to the definition of the symbol written on a line.",
            Tool::References => "List the places that use the symbol written on a line, marking writes when known.",
            Tool::IncomingCalls => "List the functions that call the function written on a line, with each call's line.",
            Tool::OutgoingCalls => "List the functions that the function written on a line calls.",
            Tool::Supertypes => "List the classes and interfaces the type written on a line extends or implements.",
            Tool::Subtypes => "List the classes that extend or implement the type written on a line.",
            Tool::Hover => "Show the type and documentation of the symbol written on a line.",
            Tool::CallSites => "For the function or method written on a line, list its calls with the argument each parameter receives \
                (defaults included), and which values each parameter receives, counted.",
            Tool::WriteSites => "For the variable or field written on a line, list the places that assign, update or declare it, and how \
                many places only read it.",
            Tool::Sources => "List the lines in a file or folder where values enter the program: request parameters, environment \
                variables, configuration, database queries, files, user input, network responses, the clock, randomness and named \
                constants, matched by Lenz's rules per language and framework. Give name to keep only lines that mention it. Matches \
                are hints from the text, not proof.",
            Tool::Links => "Find code linked by a literal string key: events emitted and handled, injection names, message topics, \
                callbacks and routes named by a string. Give the key, or the file and line of an emitter or receiver. Matches are \
                by name only, so check each before relying on it.",
            Tool::Diagnostics => "List the errors and warnings Lenz knows for a file.",
            Tool::Read => "Read lines of a project file, numbered, at most 200 at a time.",
            Tool::Search => "Search the project's files for text (or a regular expression), with each match's line. With an empty text, list what a \
                folder holds: its files, and its folders with how many files each has.",
            Tool::Tests => "List the tests declared in a file.",
            Tool::GoToTest => "Find the test files for a source file, or the source files for a test file.",
            Tool::Blame => "Show who last changed each line of a range, when, and in which commit.",
            Tool::Log => "List the commits that changed a range of lines, newest first.",
            Tool::ProposeChange => "Propose a change to a project file, when the user asked for one: exact text of the file, and the text to put in \
                its place. Several calls may change the same file, each as the one before left it. Lenz shows the user each change, to \
                apply or undo; the call itself writes nothing.",
            Tool::DrawCanvas => "\
Draw a canvas: a diagram of code the user reads beside your answer. Use it when they ask for a diagram, a canvas or how something works, or when a picture says more than words; never write Mermaid or a file instead. Lenz lays it out, so give the meaning only, no positions or colours. `canvas` has the shape `steps`: the stops as they happen. Read the code first and link only lines you have read.
- nodes: 6 to 18 stops, at most 25. `title`: the name or short expression in the code. `text`: one or two plain sentences. `kind`: code, data, step, or note for an outcome without code.
- `at`: the file, `name` (the function or type the lines define or lie in), and `lines` [first, last]: the 1 to 9 lines that matter.
- `code` {language, text} instead of `at` for code that is not written yet.
- `value`: one example as the language prints it (12, \"paid\"), not a description; `before` and `after` where a value changes.
- edges: `from`, `to`, and a short `label` where the way has a condition (yes, query too long). `at`: the line that leads on to the next stop, such as the call, the branch or the assignment. Lenz draws a way solid when it finds the next stop called there, else hollow. `kind` (passed, returned, assigned, renamed, merged) where a value is handed on.
- A check that can end the path early has an edge to its outcome, a note without `at`.
- `lines` only when more than one thing travels, the main one first; then every edge names its `line`.
- `asked`: the id of the stop the question is about, if there is one.
Draw again under the same `id` to change it. The canvas holds the explanation: keep your answer to two or three sentences that say what to look at.",
            Tool::SubmitLineage => "Submit the finished Lineage. Lenz checks every anchor and answers with what to fix, if anything.",
            Tool::SubmitSketch => "Submit the finished Sketch. Lenz checks every origin and answers with what to fix, if anything.",
            Tool::SubmitRecording => "Submit the Recording's driver. Lenz checks it against the recipe and answers with what to fix, if \
                anything; the user then confirms the plan before anything runs.",
            Tool::SubmitAnswer => "Submit your answer to the user, with the lines it cites. Lenz checks every citation and answers with \
                what to fix, if anything. The user sees only what you submit.",
        }
    }

    /// The JSON schema of its arguments.
    pub fn schema(self) -> serde_json::Value {
        match self {
            Tool::Symbols => result::schema_of::<SymbolsArgs>(),
            Tool::Definition | Tool::References | Tool::IncomingCalls | Tool::OutgoingCalls | Tool::Supertypes | Tool::Subtypes | Tool::Hover
            | Tool::CallSites | Tool::WriteSites =>
                result::schema_of::<Place>(),
            Tool::Sources => result::schema_of::<SourcesArgs>(),
            Tool::Links => result::schema_of::<LinksArgs>(),
            Tool::Diagnostics | Tool::Tests | Tool::GoToTest => result::schema_of::<FileArgs>(),
            Tool::Read | Tool::Blame | Tool::Log => result::schema_of::<RangeArgs>(),
            Tool::Search => result::schema_of::<SearchArgs>(),
            Tool::ProposeChange => result::schema_of::<ChangeArgs>(),
            Tool::DrawCanvas => result::schema_of::<canvas::Drawing>(),
            Tool::SubmitLineage => lineage::schema(),
            Tool::SubmitSketch => sketch::schema(),
            Tool::SubmitRecording => recording::schema(),
            Tool::SubmitAnswer => answer::schema(),
        }
    }
}

/// A tool as a connector offers it.
#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: serde_json::Value,
}

/// The tools a run offers: every reading tool, a chat question's two more, and its task's submit tool.
pub fn definitions(task: &Task) -> Vec<Definition> {
    let more: &[Tool] = if task.is_chat() { &Tool::CHAT } else { &[] };
    define(&[more, &[task.submit()]].concat())
}

/// The tools a conversation offers, whose questions have different tasks: the list stays the same, so the model's cache
/// of it keeps, and [`Toolbox::call`] refuses another task's tools.
pub fn every_definition() -> Vec<Definition> { define(&[&Tool::CHAT[..], &Tool::SUBMIT].concat()) }

fn define(more: &[Tool]) -> Vec<Definition> {
    Tool::READING.iter().chain(more).map(|t| Definition { name: t.name(), description: t.description(), input_schema: t.schema() }).collect()
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct SymbolsArgs {
    /// The name, or the start of it: `Cart`, `shipping_cost`.
    pub query: String,
}

/// A symbol written on a line.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, JsonSchema)]
pub struct Place {
    /// The file, relative to the project folder, with / separators.
    pub file: String,
    /// The line, counted from 1.
    pub line: u32,
    /// The symbol as written on that line: `qty`, `add`, `Cart`.
    pub symbol: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct FileArgs {
    /// The file, relative to the project folder, with / separators.
    pub file: String,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct RangeArgs {
    /// The file, relative to the project folder, with / separators.
    pub file: String,
    /// The first line, counted from 1.
    pub start: u32,
    /// The last line, inclusive.
    pub end: u32,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct SearchArgs {
    /// The text to find, matched as written unless `regex` is true. Empty, to list what `folder` holds.
    pub text: String,
    /// Treat `text` as a regular expression.
    #[serde(default)]
    pub regex: bool,
    /// Only this file, or the files under this folder, relative to the project folder.
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct SourcesArgs {
    /// A file or folder, relative to the project folder; the whole project when left out.
    #[serde(default)]
    pub path: Option<String>,
    /// Only lines that mention this name: `qty`, `region`.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct LinksArgs {
    /// The key as written in the code: `order.paid`, `fastShipping`.
    #[serde(default)]
    pub key: Option<String>,
    /// Instead of a key: the file of a line that emits or receives one, relative to the project folder.
    #[serde(default)]
    pub file: Option<String>,
    /// With file: the line, counted from 1.
    #[serde(default)]
    pub line: Option<u32>,
}

/// A call's checked arguments, for the [`Backend`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Symbols { query: String },
    Definition(Place),
    References(Place),
    Calls { place: Place, incoming: bool },
    Types { place: Place, supertypes: bool },
    Hover(Place),
    /// The calls of the function at a place, with their arguments.
    CallSites(Place),
    /// The writes of the variable or field at a place.
    WriteSites(Place),
    /// Where values enter, under `path` (the project when `None`), on lines mentioning `name` when given.
    Sources { path: Option<String>, name: Option<String> },
    /// The ends of a string-keyed link: the key's, or those of the keys on a line.
    Links(LinkKey),
    Diagnostics { file: String },
    Read { file: String, lines: Lines },
    Search { text: String, regex: bool, folder: Option<String> },
    Tests { file: String },
    GoToTest { file: String },
    Blame { file: String, lines: Lines },
    Log { file: String, lines: Lines },
}

/// What a `links` call asks about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkKey {
    Key(String),
    Line { file: String, line: u32 },
}

/// The places linked by one literal key under one rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub key: String,
    /// What the key names: `event`.
    pub kind: String,
    /// Why the ends are linked: `same event name`.
    pub evidence: String,
    pub emits: Vec<Location>,
    pub receives: Vec<Location>,
    /// Lines that use the key without saying which end they are.
    pub mentions: Vec<Location>,
}

/// How much of the project a scan read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scanned {
    pub files: usize,
    /// Files it did not read: too large, unreadable or past its limit.
    pub skipped: usize,
    /// Why the user's rules were not used, when they were not.
    pub warning: Option<String>,
}

/// A place in the project an answer points at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    pub file: String,
    pub line: u32,
    /// The line's text, which the answer quotes trimmed and shortened.
    pub text: String,
    /// What is there, when known: a symbol's kind (`method`), `write` or `read` for a reference, a caller's name.
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub line: u32,
    /// `error`, `warning`, `info` or `hint`.
    pub severity: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlameLine {
    pub line: u32,
    pub commit: String,
    pub author: String,
    /// `2026-12-16`.
    pub date: String,
    pub summary: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub commit: String,
    pub author: String,
    pub date: String,
    pub summary: String,
}

/// One call of a function and what its parameters receive there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallSite {
    /// The call's line; its text is the call.
    pub location: Location,
    pub passed: Vec<Passed>,
}

/// What one parameter receives at one call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passed {
    /// The parameter's name, or `#2` (Bash: `$2`) for an argument no known parameter takes.
    pub parameter: String,
    pub text: String,
    /// Not passed: the parameter's default value.
    pub default: bool,
}

/// What a [`Backend`] answers; this module renders it compactly and within limits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Locations(Vec<Location>),
    /// Lines `start..` of `file`.
    Text { file: String, start: u32, lines: Vec<String> },
    Hover(String),
    Diagnostics(Vec<Diagnostic>),
    Blame(Vec<BlameLine>),
    Log(Vec<Commit>),
    /// Files, relative to the project folder.
    Files(Vec<String>),
    /// A function's calls.
    CallSites {
        /// Its parameters as declared (`express = false`), when Lenz found the declaration.
        parameters: Option<Vec<String>>,
        calls: Vec<CallSite>,
        /// References that are not calls: the function passed as a value, or a call Lenz cannot read.
        other: usize,
        /// References in files Lenz did not read: a language it does not read, or past its limits.
        unread: usize,
    },
    /// A variable's or field's writes, each with a note saying how it writes.
    Writes { writes: Vec<Location>, reads: usize, unread: usize },
    /// Where values enter; each location's note says what enters and by which rule.
    Sources { found: Vec<Location>, scanned: Scanned },
    Links { links: Vec<Link>, scanned: Scanned },
}

/// Whether a run has been cancelled; shared with the backend, which checks it between steps of long work.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn cancel(&self) { self.0.store(true, Ordering::Relaxed); }
    pub fn is_cancelled(&self) -> bool { self.0.load(Ordering::Relaxed) }
}

/// Answers checked requests from the project. Paths are project-relative and already checked to stay inside it;
/// resolve them with [`project_path`], which also refuses links leading out. Work stops promptly once `cancel`
/// is set, starting nothing new; an error is a sentence the agent can act on.
pub trait Backend {
    fn answer(&self, request: &Request, cancel: &Cancel) -> Result<Answer, String>;
}

/// `file` under `root`, refused when it is not inside the project once links are resolved. A missing file is
/// resolved through its nearest existing folder.
pub fn project_path(root: &Path, file: &str) -> Result<PathBuf, String> {
    if !result::project_relative(file) { return Err(outside(file)); }
    let root = std::fs::canonicalize(root).map_err(|e| format!("The project folder cannot be read: {e}"))?;
    let path = root.join(file);
    let mut existing = path.as_path();
    while !existing.exists() { existing = existing.parent().ok_or_else(|| outside(file))?; }
    let real = std::fs::canonicalize(existing).map_err(|_| outside(file))?;
    if real.starts_with(&root) { Ok(path) } else { Err(outside(file)) }
}

/// What the run is for, which decides its submit tool and how a submission is checked.
#[derive(Clone, Debug)]
pub enum Task {
    Lineage(lineage::Question),
    /// A Sketch of `unit` for `case` (any Case when none); `last_attempt` keeps lines whose origins fail instead of
    /// refusing them.
    Sketch { unit: result::Anchor, case: Option<sketch::Case>, last_attempt: bool },
    /// A Recording's driver, within what its recipe allows.
    Recording(recording::Rules),
    /// A chat answer; `last_attempt` keeps an answer whose citations fail, without them.
    Chat { last_attempt: bool },
}

impl Task {
    /// Whether its Agent may propose changes to the code and draw: only the chat is asked for them.
    pub fn is_chat(&self) -> bool { matches!(self, Task::Chat { .. }) }

    pub fn submit(&self) -> Tool {
        match self {
            Task::Lineage(_) => Tool::SubmitLineage,
            Task::Sketch { .. } => Tool::SubmitSketch,
            Task::Recording(_) => Tool::SubmitRecording,
            Task::Chat { .. } => Tool::SubmitAnswer,
        }
    }
}

/// An accepted submission: the run's result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submitted {
    Lineage(lineage::Lineage),
    Sketch(sketch::Sketch),
    Recording(recording::Recording),
    Answer(answer::Answer),
}

/// A call's reply, sent back to the agent as the tool result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    /// The call failed: bad arguments, a refusal, a backend error or cancellation.
    pub is_error: bool,
    pub submitted: Option<Submitted>,
}

/// One call in the run log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The tool's name as the agent called it, known or not.
    pub tool: String,
    /// The arguments, shortened: `src/cart.ts:4 qty`.
    pub summary: String,
    pub outcome: Outcome,
    pub elapsed: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Answered { chars: usize },
    Refused(String),
    Failed(String),
    Cancelled,
    Submitted,
}

/// Shows a checked drawing and says what the agent is told of it, or why it cannot be shown.
type Draw<'a> = Box<dyn FnMut(canvas::Drawing) -> Result<String, String> + 'a>;

/// A run's tools: one task, one backend, the project's text and Lenz's evidence. The log is bounded.
pub struct Toolbox<'a> {
    pub task: Task,
    pub backend: &'a dyn Backend,
    pub snapshot: &'a dyn Snapshot,
    pub evidence: &'a dyn lineage::Evidence,
    log: Vec<Entry>,
    /// Calls the log no longer holds.
    dropped: usize,
    /// The files whose lines it read to the agent, with their whole text then.
    read: BTreeMap<String, Option<Arc<str>>>,
    changes: Changes,
    draw: Option<Draw<'a>>,
    /// The turns the run has left, as its driver counts them.
    pub left: usize,
}

impl<'a> Toolbox<'a> {
    pub fn new(task: Task, backend: &'a dyn Backend, snapshot: &'a dyn Snapshot, evidence: &'a dyn lineage::Evidence) -> Toolbox<'a> {
        Toolbox { task, backend, snapshot, evidence, log: vec![], dropped: 0, read: BTreeMap::new(), changes: Changes::default(), draw: None, left: usize::MAX }
    }

    /// What `draw_canvas` does with a drawing that Lenz accepts; without it the tool is refused.
    pub fn draw_with(&mut self, draw: impl FnMut(canvas::Drawing) -> Result<String, String> + 'a) { self.draw = Some(Box::new(draw)); }

    /// The calls so far, oldest first, and how many older ones were dropped.
    pub fn log(&self) -> (&[Entry], usize) { (&self.log, self.dropped) }

    /// The changes the agent proposed.
    pub fn changes(&self) -> &Changes { &self.changes }

    /// The files the agent read, as it saw them last: with its own changes.
    pub fn read(&self) -> &BTreeMap<String, Option<Arc<str>>> { &self.read }

    /// A chat answer the model gave as prose instead of calling `submit_answer`: taken as the answer, citing nothing,
    /// so a model that does not call tools still answers. None for another task (its result needs its structure), and
    /// when Lenz refuses the text (empty, or too long).
    pub fn prose(&mut self, text: &str, cancel: &Cancel) -> Option<Submitted> {
        if !matches!(self.task, Task::Chat { .. }) || text.trim().is_empty() { return None; }
        self.call(Tool::SubmitAnswer.name(), &serde_json::json!({ "answer": text }).to_string(), cancel).submitted
    }

    /// Runs tool `name` with `arguments` (the JSON the agent sent) and logs it.
    pub fn call(&mut self, name: &str, arguments: &str, cancel: &Cancel) -> Reply {
        let started = Instant::now();
        let (reply, summary, outcome) = self.run(name, arguments, cancel);
        if self.log.len() == MAX_LOG { self.log.remove(0); self.dropped += 1; }
        self.log.push(Entry { tool: name.to_owned(), summary, outcome, elapsed: started.elapsed() });
        reply
    }

    fn run(&mut self, name: &str, arguments: &str, cancel: &Cancel) -> (Reply, String, Outcome) {
        let error = |text: String, summary: String| {
            let outcome = Outcome::Refused(text.clone());
            (Reply { text, is_error: true, submitted: None }, summary, outcome)
        };
        if cancel.is_cancelled() { return (Reply { text: CANCELLED.into(), is_error: true, submitted: None }, String::new(), Outcome::Cancelled); }
        let tool = Tool::from_name(name);
        if tool.is_some_and(|t| Tool::SUBMIT.contains(&t) && t != self.task.submit()) {
            return error(format!("{name} is for another kind of question; finish this one with {}.", self.task.submit().name()), String::new());
        }
        let Some(tool) = tool else {
            let offered: Vec<&str> = Tool::READING.iter().map(|t| t.name()).chain([self.task.submit().name()]).collect();
            return error(format!("Lenz has no tool named {name} in this run; the tools are {}.", offered.join(", ")), String::new());
        };
        if tool == self.task.submit() { return self.submit(arguments); }
        if tool == Tool::ProposeChange {
            if !self.task.is_chat() { return error("propose_change is for a chat question that asks for a change; this one changes nothing.".into(), String::new()); }
            let args: ChangeArgs = match read_args(arguments) { Ok(args) => args, Err(why) => return error(why, shorten(arguments, 80)) };
            let lines = match self.changes.propose(&args, self.snapshot) { Ok(lines) => lines, Err(why) => return error(why, shorten(&args.file, 80)) };
            let at = if lines.end > lines.start { format!("{}:{}–{}", args.file, lines.start, lines.end) } else { format!("{}:{}", args.file, lines.start) };
            // What the next question is told when the user leaves the change out.
            self.read.insert(args.file.clone(), self.changes.text(&args.file).map(Arc::from));
            let text = format!("Noted at {at}. read shows {} with your changes; the other tools see the project without them.", args.file);
            let outcome = Outcome::Answered { chars: text.chars().count() };
            return (Reply { text, is_error: false, submitted: None }, shorten(&at, 80), outcome);
        }
        if tool == Tool::DrawCanvas {
            let Some(draw) = self.draw.as_mut().filter(|_| self.task.is_chat()) else { return error("draw_canvas is for a question in the chat".into(), String::new()) };
            let drawing = match canvas::check(arguments, self.snapshot, self.evidence) { Ok(drawing) => drawing, Err(refusal) => return error(refusal.to_string(), "a canvas".into()) };
            let title = shorten(&drawing.canvas.title, 80);
            return match draw(drawing) {
                Ok(text) => {
                    let outcome = Outcome::Answered { chars: text.chars().count() };
                    (Reply { text, is_error: false, submitted: None }, title, outcome)
                }
                Err(why) => error(canvas::refused(why).to_string(), title),
            };
        }
        let submit = self.task.submit().name();
        if self.left <= LAST_TURNS {
            return error(format!("Lenz takes no more lookups for this question. Call {submit} now with what you found, and say what you could not confirm."), shorten(arguments, 80));
        }
        let request = match parse(tool, arguments) {
            Ok(request) => request,
            Err(why) => return error(why, shorten(arguments, 80)),
        };
        let summary = summarize(&request);
        let answered = match &request {
            Request::Read { file, lines } if let Some(text) = self.changes.text(file) => read_lines(file, text, *lines),
            _ => self.backend.answer(&request, cancel),
        };
        match answered {
            _ if cancel.is_cancelled() => (Reply { text: CANCELLED.into(), is_error: true, submitted: None }, summary, Outcome::Cancelled),
            Ok(answer) => {
                if let Answer::Text { file, .. } = &answer { self.read.insert(file.clone(), self.with_changes().text(file)); }
                let mut text = render(&answer);
                let outcome = Outcome::Answered { chars: text.chars().count() };
                if let (Request::Read { lines, .. }, Answer::Text { lines: shown, .. }) = (&request, &answer)
                    && shown.len() == MAX_READ_LINES && read_args::<RangeArgs>(arguments).is_ok_and(|asked| asked.end > lines.end)
                {
                    text.push_str(&format!("\n[Lenz: one read shows at most {MAX_READ_LINES} lines. Read on from line {} if you need more.]", lines.end + 1));
                }
                if self.left <= FEW_TURNS { text.push_str(&format!("\n\n[Lenz: {} more turns for this question. Call {submit} as soon as you can answer.]", self.left)); }
                (Reply { text, is_error: false, submitted: None }, summary, outcome)
            }
            Err(why) => {
                let outcome = Outcome::Failed(why.clone());
                (Reply { text: why, is_error: true, submitted: None }, summary, outcome)
            }
        }
    }

    /// The project with the agent's changes, as its answer describes it.
    pub fn with_changes(&self) -> WithChanges<'_> { WithChanges { changes: &self.changes, snapshot: self.snapshot } }

    fn submit(&self, arguments: &str) -> (Reply, String, Outcome) {
        let checked = match &self.task {
            Task::Lineage(question) => lineage::submit(arguments, question, self.snapshot, self.evidence).map(Submitted::Lineage),
            Task::Sketch { unit, case, last_attempt } => sketch::submit(arguments, unit, case.as_ref(), self.snapshot, *last_attempt).map(Submitted::Sketch),
            Task::Recording(rules) => recording::submit(arguments, rules, self.snapshot).map(Submitted::Recording),
            Task::Chat { last_attempt } => answer::submit(arguments, &self.with_changes(), *last_attempt).map(Submitted::Answer),
        };
        match checked {
            Ok(submitted) => (Reply { text: "Accepted. Lenz shows it to the user; the run is complete.".into(), is_error: false, submitted: Some(submitted) },
                String::new(), Outcome::Submitted),
            Err(refusal) => {
                let text = refusal.to_string();
                let outcome = Outcome::Refused(format!("{} problem(s)", refusal.problems.len()));
                (Reply { text, is_error: true, submitted: None }, String::new(), outcome)
            }
        }
    }
}

const CANCELLED: &str = "The user cancelled this run.";

fn read_args<T: serde::de::DeserializeOwned>(arguments: &str) -> Result<T, String> {
    let arguments = if arguments.trim().is_empty() { "{}" } else { arguments };
    serde_json::from_str(arguments).map_err(|e| format!("The arguments do not match the tool's schema: {e}"))
}

/// Lines of a file's `text`, as `read` answers them.
pub fn read_lines(file: &str, text: &str, lines: Lines) -> Result<Answer, String> {
    let total = text.lines().count().max(1) as u32;
    if lines.start > total { return Err(format!("{file} has {total} lines; line {} is past its end", lines.start)); }
    let shown = text.lines().skip(lines.start.saturating_sub(1) as usize).take((lines.end.min(total) + 1).saturating_sub(lines.start) as usize).map(str::to_owned).collect();
    Ok(Answer::Text { file: file.to_owned(), start: lines.start.max(1), lines: shown })
}

/// Checks `arguments` for `tool`: JSON of its schema, project paths and sensible lines.
fn parse(tool: Tool, arguments: &str) -> Result<Request, String> {
    use read_args as args;
    let file = |file: &str| if result::project_relative(file) { Ok(file.to_owned()) } else { Err(outside(file)) };
    let place = |arguments: &str| -> Result<Place, String> {
        let place: Place = args(arguments)?;
        file(&place.file)?;
        if place.line == 0 { return Err("line counts from 1".into()); }
        if place.symbol.trim().is_empty() { return Err("symbol: give the name as written on that line".into()); }
        Ok(place)
    };
    let range = |arguments: &str, cap: Option<usize>| -> Result<(String, Lines), String> {
        let a: RangeArgs = args(arguments)?;
        let file = file(&a.file)?;
        if a.start == 0 || a.end < a.start { return Err("lines count from 1, and end is at least start".into()); }
        // What fits of a range that is too wide: refused, a small model asks again and again for a little less.
        let end = cap.map_or(a.end, |cap| a.end.min(a.start.saturating_add(cap as u32 - 1)));
        Ok((file, Lines { start: a.start, end }))
    };
    Ok(match tool {
        Tool::Symbols => {
            let a: SymbolsArgs = args(arguments)?;
            if a.query.trim().is_empty() { return Err("query: give a name or the start of one".into()); }
            Request::Symbols { query: a.query.trim().to_owned() }
        }
        Tool::Definition => Request::Definition(place(arguments)?),
        Tool::References => Request::References(place(arguments)?),
        Tool::IncomingCalls | Tool::OutgoingCalls => Request::Calls { place: place(arguments)?, incoming: tool == Tool::IncomingCalls },
        Tool::Supertypes | Tool::Subtypes => Request::Types { place: place(arguments)?, supertypes: tool == Tool::Supertypes },
        Tool::Hover => Request::Hover(place(arguments)?),
        Tool::CallSites => Request::CallSites(place(arguments)?),
        Tool::WriteSites => Request::WriteSites(place(arguments)?),
        Tool::Sources => {
            let a: SourcesArgs = args(arguments)?;
            let path = a.path.map(|p| p.trim_end_matches('/').to_owned()).filter(|p| !p.is_empty() && p != ".");
            if let Some(path) = &path { file(path)?; }
            Request::Sources { path, name: a.name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) }
        }
        Tool::Links => {
            let a: LinksArgs = args(arguments)?;
            match (a.key.map(|k| k.trim().to_owned()).filter(|k| !k.is_empty()), a.file, a.line) {
                (Some(key), None, None) => Request::Links(LinkKey::Key(key)),
                (None, Some(f), Some(line)) if line > 0 => Request::Links(LinkKey::Line { file: file(&f)?, line }),
                _ => return Err("give either key, or file and line (counted from 1)".into()),
            }
        }
        Tool::Diagnostics | Tool::Tests | Tool::GoToTest => {
            let a: FileArgs = args(arguments)?;
            let file = file(&a.file)?;
            match tool { Tool::Diagnostics => Request::Diagnostics { file }, Tool::Tests => Request::Tests { file }, _ => Request::GoToTest { file } }
        }
        Tool::Read => { let (file, lines) = range(arguments, Some(MAX_READ_LINES))?; Request::Read { file, lines } }
        Tool::Blame => { let (file, lines) = range(arguments, Some(MAX_READ_LINES))?; Request::Blame { file, lines } }
        Tool::Log => { let (file, lines) = range(arguments, None)?; Request::Log { file, lines } }
        Tool::Search => {
            let a: SearchArgs = args(arguments)?;
            // Empty lists the folder.
            let text = if a.text.trim().is_empty() { String::new() } else { a.text };
            if let Some(folder) = &a.folder { file(folder.trim_end_matches('/'))?; }
            Request::Search { text, regex: a.regex, folder: a.folder.map(|f| f.trim_end_matches('/').to_owned()) }
        }
        Tool::ProposeChange | Tool::DrawCanvas | Tool::SubmitLineage | Tool::SubmitSketch | Tool::SubmitRecording | Tool::SubmitAnswer => return Err("not a reading tool".into()),
    })
}

/// A request in a few words, for the progress view.
fn summarize(request: &Request) -> String {
    let place = |p: &Place| format!("{}:{} {}", p.file, p.line, p.symbol);
    let range = |f: &str, l: &Lines| format!("{f}:{}–{}", l.start, l.end);
    shorten(&match request {
        Request::Symbols { query } => query.clone(),
        Request::Definition(p) | Request::References(p) | Request::Hover(p) | Request::Calls { place: p, .. } | Request::Types { place: p, .. }
        | Request::CallSites(p) | Request::WriteSites(p) => place(p),
        Request::Sources { path, name } => match (path, name) {
            (Some(p), Some(n)) => format!("{n} in {p}"),
            (Some(p), None) => p.clone(),
            (None, Some(n)) => n.clone(),
            (None, None) => "the project".into(),
        },
        Request::Links(LinkKey::Key(key)) => key.clone(),
        Request::Links(LinkKey::Line { file, line }) => format!("{file}:{line}"),
        Request::Diagnostics { file } | Request::Tests { file } | Request::GoToTest { file } => file.clone(),
        Request::Read { file, lines } | Request::Blame { file, lines } | Request::Log { file, lines } => range(file, lines),
        Request::Search { text, folder, .. } if text.is_empty() => format!("files in {}", folder.as_deref().unwrap_or("the project")),
        Request::Search { text, folder, .. } => folder.as_ref().map_or_else(|| text.clone(), |f| format!("{text} in {f}")),
    }, 80)
}

/// `text` cut to `max` characters, with an ellipsis when cut.
fn shorten(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max { return text.to_owned(); }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

/// An answer as compact text: one item per line, at most [`MAX_ITEMS`] items and [`MAX_ANSWER_CHARS`] characters,
/// saying what was left out and how to narrow the request.
pub fn render(answer: &Answer) -> String {
    let (lines, total, what): (Vec<String>, usize, &str) = match answer {
        Answer::Locations(found) => (found.iter().map(|l| {
            let note = l.note.as_ref().map(|n| format!("  [{n}]")).unwrap_or_default();
            format!("{}:{}  {}{note}", l.file, l.line, shorten(&l.text, MAX_LINE_CHARS))
        }).collect(), found.len(), "places"),
        Answer::Text { file, start, lines } => {
            let numbered = lines.iter().zip(*start..).map(|(l, n)| format!("{n:>5}  {}", shorten_keep(l, MAX_LINE_CHARS))).collect::<Vec<_>>();
            let header = format!("{file}:{}–{}", start, start + u32::try_from(lines.len()).unwrap_or(u32::MAX).saturating_sub(1));
            return fit(std::iter::once(header).chain(numbered).collect(), usize::MAX, "lines");
        }
        Answer::Hover(text) => return fit(text.lines().map(str::to_owned).collect(), usize::MAX, "lines"),
        Answer::Diagnostics(found) => (found.iter().map(|d| format!("line {}  {}: {}", d.line, d.severity, shorten(&d.message, MAX_LINE_CHARS))).collect(), found.len(), "diagnostics"),
        Answer::Blame(found) => (found.iter().map(|b| format!("{:>5}  {} {} {}  {}", b.line, short_commit(&b.commit), b.date, b.author, shorten(&b.summary, 80))).collect(), found.len(), "lines"),
        Answer::Log(found) => (found.iter().map(|c| format!("{} {} {}  {}", short_commit(&c.commit), c.date, c.author, shorten(&c.summary, 120))).collect(), found.len(), "commits"),
        Answer::Files(found) => (found.clone(), found.len(), "files"),
        Answer::CallSites { parameters, calls, other, unread } => return render_calls(parameters.as_deref(), calls, *other, *unread),
        Answer::Writes { writes, reads, unread } => {
            let mut lines: Vec<String> = writes.iter().take(MAX_ITEMS).map(|l| {
                let note = l.note.as_ref().map(|n| format!("  [{n}]")).unwrap_or_default();
                format!("{}:{}  {}{note}", l.file, l.line, shorten(&l.text, MAX_LINE_CHARS))
            }).collect();
            if writes.is_empty() { lines.push("No writes found.".into()); }
            lines.extend(tally(*reads, "place only reads it", "places only read it"));
            lines.extend(tally(*unread, "reference is in a file Lenz does not read", "references are in files Lenz does not read"));
            return fit(lines, usize::MAX, "lines");
        }
        Answer::Sources { found, scanned } => {
            let mut lines: Vec<String> = found.iter().take(MAX_ITEMS).map(located).collect();
            if found.is_empty() { lines.push("No lines match Lenz's source rules.".into()); }
            if found.len() > MAX_ITEMS { lines.push(format!("…and {} more; give a smaller path or a name.", found.len() - MAX_ITEMS)); }
            lines.push("Matched on the text by Lenz's rules: where values may enter, to check by reading.".into());
            lines.extend(scan_notes(scanned));
            return fit(lines, usize::MAX, "lines");
        }
        Answer::Links { links, scanned } => {
            let mut lines = vec![];
            for link in links {
                lines.push(format!("{:?} ({}; {})", link.key, link.kind, link.evidence));
                for (what, places) in [("emitted", &link.emits), ("received", &link.receives), ("named", &link.mentions)] {
                    lines.extend(places.iter().take(MAX_ITEMS).map(|l| format!("  {what} at {}", located(l))));
                    if places.len() > MAX_ITEMS { lines.push(format!("  …and {} more {what}", places.len() - MAX_ITEMS)); }
                }
            }
            if links.is_empty() { lines.push("No emitters or receivers of that key match Lenz's link rules.".into()); }
            else { lines.push("Linked by the same literal key only: a Claimed link, not one a language server confirms.".into()); }
            lines.extend(scan_notes(scanned));
            return fit(lines, usize::MAX, "lines");
        }
    };
    if total == 0 { return format!("No {what} found."); }
    fit(lines.into_iter().take(MAX_ITEMS).collect(), total, what)
}

fn tally(count: usize, one: &str, many: &str) -> Option<String> {
    match count { 0 => None, 1 => Some(format!("1 {one}.")), n => Some(format!("{n} {many}.")) }
}

/// Values each parameter receives listed at most this many per parameter.
const MAX_VALUES: usize = 8;

/// The parameters, what each receives across the calls (most common first), then each call.
/// `file:line  text  [note]`.
fn located(l: &Location) -> String {
    let note = l.note.as_ref().map(|n| format!("  [{n}]")).unwrap_or_default();
    format!("{}:{}  {}{note}", l.file, l.line, shorten(&l.text, MAX_LINE_CHARS))
}

fn scan_notes(scanned: &Scanned) -> Vec<String> {
    let mut lines = vec![format!("Read {} file(s) in the languages the rules cover.", scanned.files)];
    lines.extend(tally(scanned.skipped, "file was not read (too large, unreadable or past the limit)", "files were not read (too large, unreadable or past the limit)"));
    lines.extend(scanned.warning.clone());
    lines
}

fn render_calls(parameters: Option<&[String]>, calls: &[CallSite], other: usize, unread: usize) -> String {
    let mut lines = Vec::new();
    match parameters {
        Some(parameters) => lines.push(format!("Parameters: ({})", parameters.join(", "))),
        None => lines.push("Parameters: unknown (Lenz did not find the declaration); arguments are numbered.".into()),
    }
    if calls.is_empty() {
        lines.push("No calls found.".into());
    } else {
        // Per parameter, in order of first appearance: each value and how many calls pass it.
        let mut order: Vec<&str> = Vec::new();
        let mut counts: std::collections::HashMap<&str, Vec<(String, usize)>> = std::collections::HashMap::new();
        for passed in calls.iter().flat_map(|c| &c.passed) {
            if !order.contains(&passed.parameter.as_str()) { order.push(&passed.parameter); }
            let value = if passed.default { format!("{} (default)", passed.text) } else { passed.text.clone() };
            let values = counts.entry(&passed.parameter).or_default();
            match values.iter_mut().find(|(v, _)| *v == value) {
                Some((_, n)) => *n += 1,
                None => values.push((value, 1)),
            }
        }
        lines.push(format!("Values across {} call(s):", calls.len()));
        for parameter in order {
            let mut values = counts.remove(parameter).unwrap_or_default();
            values.sort_by_key(|v| std::cmp::Reverse(v.1));
            let more = values.len().saturating_sub(MAX_VALUES);
            let shown: Vec<String> = values.into_iter().take(MAX_VALUES).map(|(v, n)| format!("{} ×{n}", shorten(&v, 60))).collect();
            let more = if more > 0 { format!(", … {more} more") } else { String::new() };
            lines.push(format!("  {parameter}: {}{more}", shown.join(", ")));
        }
        lines.push("Calls:".into());
        for call in calls.iter().take(MAX_ITEMS) {
            let l = &call.location;
            let passed: Vec<String> = call.passed.iter().filter(|p| !p.default).map(|p| format!("{} = {}", p.parameter, shorten(&p.text, 40))).collect();
            lines.push(format!("{}:{}  {}  → {}", l.file, l.line, shorten(&l.text, 120), if passed.is_empty() { "no arguments".into() } else { passed.join(", ") }));
        }
        if calls.len() > MAX_ITEMS { lines.push(format!("… {} more calls not shown.", calls.len() - MAX_ITEMS)); }
    }
    lines.extend(tally(other, "other reference is not a call Lenz can read (passed as a value, or a call without arguments)",
        "other references are not calls Lenz can read (passed as values, or calls without arguments)"));
    lines.extend(tally(unread, "reference is in a file Lenz does not read", "references are in files Lenz does not read"));
    fit(lines, usize::MAX, "lines")
}

/// `lines` joined within the character budget; `total` is how many items there were before any cut.
fn fit(lines: Vec<String>, total: usize, what: &str) -> String {
    let mut out = String::new();
    let mut shown = 0;
    for line in &lines {
        if out.chars().count() + line.chars().count() + 1 > MAX_ANSWER_CHARS { break; }
        out.push_str(line);
        out.push('\n');
        shown += 1;
    }
    let total = if total == usize::MAX { lines.len() } else { total };
    if shown < total { out.push_str(&format!("… {} more {what} not shown: narrow the request.\n", total - shown)); }
    out
}

/// A code line shortened but keeping its indentation, which matters when reading code.
fn shorten_keep(line: &str, max: usize) -> String {
    if line.chars().count() <= max { return line.trim_end().to_owned(); }
    let cut: String = line.chars().take(max.saturating_sub(1)).collect();
    format!("{cut}…")
}

fn short_commit(commit: &str) -> &str { commit.get(..10).unwrap_or(commit) }

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::result::tests::{Files, at};

    /// A backend that records what it was asked and answers from a script.
    struct Script { asked: RefCell<Vec<Request>>, answer: Answer }

    impl Backend for Script {
        fn answer(&self, request: &Request, cancel: &Cancel) -> Result<Answer, String> {
            self.asked.borrow_mut().push(request.clone());
            if let Request::Search { text, .. } = request && text == "cancel me" { cancel.cancel(); }
            if let Request::Hover(p) = request && p.symbol == "broken" { return Err("No language server answers for Ruby here: trust the project to start one.".into()); }
            Ok(self.answer.clone())
        }
    }

    fn script(answer: Answer) -> Script { Script { asked: RefCell::new(vec![]), answer } }

    fn sketch_task() -> Task { Task::Sketch { unit: at("shop/shipping.py", 1, 3, Some("cost")), case: None, last_attempt: false } }

    fn files() -> Files { Files::new(&[("shop/shipping.py", "def cost(speed):\n    if speed == 'pickup':\n        return 0\n")]) }

    #[test]
    fn each_reading_tool_checks_its_arguments_into_a_request() {
        let backend = script(Answer::Files(vec![]));
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        let cancel = Cancel::default();
        let place = r#"{"file": "src/a.rb", "line": 3, "symbol": "qty"}"#;
        for (name, args) in [("symbols", r#"{"query": " Cart "}"#), ("definition", place), ("references", place), ("incoming_calls", place),
            ("outgoing_calls", place), ("supertypes", place), ("subtypes", place), ("hover", place), ("call_sites", place), ("write_sites", place),
            ("sources", r#"{"path": "app/", "name": " qty "}"#), ("sources", "{}"), ("links", r#"{"key": "order.paid"}"#), ("links", r#"{"file": "app/a.rb", "line": 4}"#),
            ("diagnostics", r#"{"file": "src/a.rb"}"#),
            ("read", r#"{"file": "src/a.rb", "start": 1, "end": 200}"#), ("search", r#"{"text": "qty", "folder": "src/"}"#), ("search", r#"{"text": " ", "folder": "src/"}"#),
            ("tests", r#"{"file": "src/a.rb"}"#), ("go_to_test", r#"{"file": "src/a.rb"}"#), ("blame", r#"{"file": "src/a.rb", "start": 2, "end": 4}"#),
            ("log", r#"{"file": "src/a.rb", "start": 2, "end": 900}"#)] {
            let reply = tools.call(name, args, &cancel);
            assert!(!reply.is_error, "{name}: {}", reply.text);
        }
        let p = Place { file: "src/a.rb".into(), line: 3, symbol: "qty".into() };
        let lines = |start, end| Lines { start, end };
        assert_eq!(*backend.asked.borrow(), [
            Request::Symbols { query: "Cart".into() }, Request::Definition(p.clone()), Request::References(p.clone()),
            Request::Calls { place: p.clone(), incoming: true }, Request::Calls { place: p.clone(), incoming: false },
            Request::Types { place: p.clone(), supertypes: true }, Request::Types { place: p.clone(), supertypes: false }, Request::Hover(p.clone()),
            Request::CallSites(p.clone()), Request::WriteSites(p),
            Request::Sources { path: Some("app".into()), name: Some("qty".into()) }, Request::Sources { path: None, name: None },
            Request::Links(LinkKey::Key("order.paid".into())), Request::Links(LinkKey::Line { file: "app/a.rb".into(), line: 4 }),
            Request::Diagnostics { file: "src/a.rb".into() }, Request::Read { file: "src/a.rb".into(), lines: lines(1, 200) },
            Request::Search { text: "qty".into(), regex: false, folder: Some("src".into()) }, Request::Search { text: String::new(), regex: false, folder: Some("src".into()) }, Request::Tests { file: "src/a.rb".into() },
            Request::GoToTest { file: "src/a.rb".into() }, Request::Blame { file: "src/a.rb".into(), lines: lines(2, 4) },
            Request::Log { file: "src/a.rb".into(), lines: lines(2, 900) },
        ]);
        let names: Vec<&str> = tools.log().0.iter().map(|e| e.tool.as_str()).collect();
        assert_eq!(names.len(), 22);
        assert!(tools.log().0.iter().any(|e| e.summary == "files in src"));
        for bad in [r#"{"key": "a", "file": "x.rb", "line": 1}"#, r#"{"file": "x.rb"}"#, r#"{"file": "x.rb", "line": 0}"#, "{}"] {
            assert_eq!(tools.call("links", bad, &cancel).text, "give either key, or file and line (counted from 1)", "{bad}");
        }
        assert!(tools.call("sources", r#"{"path": "../etc"}"#, &cancel).is_error);
        assert_eq!(tools.log().0[1].summary, "src/a.rb:3 qty");
    }

    #[test]
    fn sources_and_links_render_as_hints_with_how_much_was_read() {
        let at = |file: &str, line: u32, text: &str, note: Option<&str>| Location { file: file.into(), line, text: text.into(), note: note.map(Into::into) };
        let scanned = Scanned { files: 12, skipped: 1, warning: Some("markers.toml is not used until it is fixed: …".into()) };
        let sources = render(&Answer::Sources { found: vec![at("app/c.rb", 5, "    qty = params[:qty].to_i", Some("request: a request parameter (Rails)"))], scanned: scanned.clone() });
        assert_eq!(sources, "app/c.rb:5  qty = params[:qty].to_i  [request: a request parameter (Rails)]\n\
            Matched on the text by Lenz's rules: where values may enter, to check by reading.\n\
            Read 12 file(s) in the languages the rules cover.\n\
            1 file was not read (too large, unreadable or past the limit).\n\
            markers.toml is not used until it is fixed: …\n");
        let link = Link { key: "order.paid".into(), kind: "event".into(), evidence: "same event name".into(),
            emits: vec![at("src/checkout.ts", 9, "bus.emit('order.paid', order)", None)], receives: vec![at("src/ship.ts", 2, "bus.on('order.paid', ship)", None)], mentions: vec![] };
        let links = render(&Answer::Links { links: vec![link], scanned: Scanned { files: 3, ..Scanned::default() } });
        assert_eq!(links, "\"order.paid\" (event; same event name)\n  emitted at src/checkout.ts:9  bus.emit('order.paid', order)\n\
            \x20 received at src/ship.ts:2  bus.on('order.paid', ship)\n\
            Linked by the same literal key only: a Claimed link, not one a language server confirms.\nRead 3 file(s) in the languages the rules cover.\n");
        assert!(render(&Answer::Links { links: vec![], scanned: Scanned::default() }).starts_with("No emitters or receivers"));
    }

    #[test]
    fn call_sites_show_what_each_parameter_receives_counted_then_each_call() {
        let site = |line: u32, text: &str, passed: &[(&str, &str, bool)]| CallSite {
            location: Location { file: "app/cart.rb".into(), line, text: text.into(), note: None },
            passed: passed.iter().map(|(p, t, d)| Passed { parameter: (*p).into(), text: (*t).into(), default: *d }).collect(),
        };
        let answer = Answer::CallSites {
            parameters: Some(vec!["speed".into(), "express: false".into()]),
            calls: vec![
                site(3, "cost(:fast, express: true)", &[("speed", ":fast", false), ("express", "true", false)]),
                site(7, "cost(:fast)", &[("speed", ":fast", false), ("express", "false", true)]),
                site(9, "cost(:pickup)", &[("speed", ":pickup", false), ("express", "false", true)]),
            ],
            other: 1,
            unread: 2,
        };
        assert_eq!(render(&answer), "Parameters: (speed, express: false)\nValues across 3 call(s):\n  speed: :fast ×2, :pickup ×1\n  \
            express: false (default) ×2, true ×1\nCalls:\napp/cart.rb:3  cost(:fast, express: true)  → speed = :fast, express = true\n\
            app/cart.rb:7  cost(:fast)  → speed = :fast\napp/cart.rb:9  cost(:pickup)  → speed = :pickup\n\
            1 other reference is not a call Lenz can read (passed as a value, or a call without arguments).\n\
            2 references are in files Lenz does not read.\n");
        let none = render(&Answer::CallSites { parameters: None, calls: vec![], other: 0, unread: 0 });
        assert_eq!(none, "Parameters: unknown (Lenz did not find the declaration); arguments are numbered.\nNo calls found.\n");
        let writes = render(&Answer::Writes {
            writes: vec![Location { file: "a.py".into(), line: 4, text: "total += 1".into(), note: Some("updates (+=)".into()) }], reads: 3, unread: 0,
        });
        assert_eq!(writes, "a.py:4  total += 1  [updates (+=)]\n3 places only read it.\n");
    }

    #[test]
    fn out_of_project_paths_bad_arguments_and_unknown_tools_are_refused_before_the_backend() {
        let backend = script(Answer::Files(vec![]));
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        let cancel = Cancel::default();
        let refused = |tools: &mut Toolbox<'_>, name: &str, args: &str| { let r = tools.call(name, args, &cancel); assert!(r.is_error, "{name} {args}"); r.text };
        assert!(refused(&mut tools, "read", r#"{"file": "../secrets.txt", "start": 1, "end": 2}"#).contains("is not a path inside the project"));
        assert!(refused(&mut tools, "read", r#"{"file": "/etc/passwd", "start": 1, "end": 2}"#).contains("is not a path inside the project"));
        assert!(refused(&mut tools, "search", r#"{"text": "x", "folder": "../.."}"#).contains("is not a path inside the project"));
        assert!(refused(&mut tools, "definition", r#"{"file": "a.rb", "line": 0, "symbol": "x"}"#).contains("line counts from 1"));
        assert!(refused(&mut tools, "definition", r#"{"file": "a.rb"}"#).starts_with("The arguments do not match the tool's schema: missing field `line`"));
        assert!(refused(&mut tools, "symbols", "").contains("missing field `query`"));
        assert!(refused(&mut tools, "run_shell", "{}").starts_with("Lenz has no tool named run_shell in this run; the tools are symbols, definition"));
        assert!(refused(&mut tools, "submit_lineage", "{}") == "submit_lineage is for another kind of question; finish this one with submit_sketch.", "a Sketch run takes only submit_sketch");
        assert!(backend.asked.borrow().is_empty(), "nothing reached the backend");
        assert!(tools.log().0.iter().all(|e| matches!(e.outcome, Outcome::Refused(_))));
    }

    /// Refusing one made a local model spend half its turns on asking for 310 lines, then 211, then 201.
    #[test]
    fn a_read_that_is_too_wide_gives_what_fits_and_says_where_to_read_on() {
        struct Long;
        impl Backend for Long {
            fn answer(&self, request: &Request, _: &Cancel) -> Result<Answer, String> {
                let Request::Read { file, lines } = request else { return Err("only read".into()) };
                read_lines(file, &"x\n".repeat(500), *lines)
            }
        }
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &Long, &files, &lineage::NoEvidence);
        let mut read = |start: u32, end: u32| {
            let reply = tools.call("read", &format!(r#"{{"file": "a.rb", "start": {start}, "end": {end}}}"#), &Cancel::default());
            assert!(!reply.is_error, "{}", reply.text);
            reply.text
        };
        let text = read(250, 560);
        assert!(text.starts_with("a.rb:250–449\n") && text.ends_with("[Lenz: one read shows at most 200 lines. Read on from line 450 if you need more.]"), "{text}");
        assert!(read(250, 450).contains("from line 450"));
        for (start, end) in [(250, 449), (301, 500), (400, 900)] { assert!(!read(start, end).contains("Read on"), "{start}–{end}: nothing was left out"); }
    }

    #[test]
    fn project_path_refuses_links_that_leave_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("proj");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "x").unwrap();
        assert_eq!(project_path(&root, "src/new.rs").unwrap(), std::fs::canonicalize(&root).unwrap().join("src/new.rs"));
        assert!(project_path(&root, "../secret.txt").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path(), root.join("out")).unwrap();
            assert!(project_path(&root, "out/secret.txt").unwrap_err().contains("not a path inside the project"));
            std::os::unix::fs::symlink(root.join("src"), root.join("inside")).unwrap();
            assert!(project_path(&root, "inside/new.rs").is_ok());
        }
    }

    #[test]
    fn answers_are_compact_and_bounded() {
        let many: Vec<Location> = (1..=120).map(|i| Location { file: "src/a.ts".into(), line: i, text: format!("  call(qty)  // {i}"), note: (i == 1).then(|| "write".into()) }).collect();
        let text = render(&Answer::Locations(many));
        assert!(text.starts_with("src/a.ts:1  call(qty)  // 1  [write]\nsrc/a.ts:2  call(qty)  // 2\n"), "{text}");
        assert!(text.ends_with("… 70 more places not shown: narrow the request.\n"), "{text}");
        assert_eq!(text.lines().count(), MAX_ITEMS + 1);
        let long = Answer::Text { file: "a.rs".into(), start: 10, lines: (0..200).map(|_| "x".repeat(400)).collect() };
        let text = render(&long);
        assert!(text.chars().count() <= MAX_ANSWER_CHARS + 60, "{}", text.chars().count());
        assert!(text.starts_with("a.rs:10–209\n   10  xxx") && text.contains("more lines not shown"));
        assert_eq!(render(&Answer::Text { file: "a.rs".into(), start: 3, lines: vec!["    let x = 1;".into()] }), "a.rs:3–3\n    3      let x = 1;\n", "indentation is kept");
        assert_eq!(render(&Answer::Diagnostics(vec![])), "No diagnostics found.\n".trim_end());
        let blame = render(&Answer::Blame(vec![BlameLine { line: 4, commit: "49b41436084afc996e8".into(), author: "Ada".into(), date: "2026-12-16".into(), summary: "Cap quantities".into() }]));
        assert_eq!(blame, "    4  49b4143608 2026-12-16 Ada  Cap quantities\n");
        assert_eq!(render(&Answer::Files(vec!["test/cart_test.rb".into()])), "test/cart_test.rb\n");
    }

    #[test]
    fn cancellation_stops_a_call_and_backend_errors_reach_the_agent() {
        let backend = script(Answer::Files(vec!["x".into()]));
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        let cancel = Cancel::default();
        let reply = tools.call("search", r#"{"text": "cancel me"}"#, &cancel);
        assert_eq!((reply.text.as_str(), reply.is_error), (CANCELLED, true), "cancelled mid-call: the answer is dropped");
        assert_eq!(tools.log().0[0].outcome, Outcome::Cancelled);
        let reply = tools.call("symbols", r#"{"query": "x"}"#, &cancel);
        assert!(reply.is_error && backend.asked.borrow().len() == 1, "nothing new starts once cancelled");
        let fresh = Cancel::default();
        let reply = tools.call("hover", r#"{"file": "a.rb", "line": 1, "symbol": "broken"}"#, &fresh);
        assert!(reply.is_error && reply.text.starts_with("No language server answers for Ruby here"));
        assert!(matches!(tools.log().0[2].outcome, Outcome::Failed(_)));
    }

    #[test]
    fn a_submission_is_checked_and_an_accepted_one_ends_the_run() {
        let backend = script(Answer::Files(vec![]));
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        let cancel = Cancel::default();
        let bad = tools.call("submit_sketch", r#"{"case": {"subject": "speed", "value": "'pickup'"}, "lines": [{"text": "return 0", "origins": [{"start": 9, "end": 9}]}]}"#, &cancel);
        assert!(bad.is_error && bad.text.contains("lines[0].origins[0]: lines 9–9 are outside the unit") && bad.submitted.is_none(), "{}", bad.text);
        let good = tools.call("submit_sketch", r#"{"case": {"subject": "speed", "value": "'pickup'"}, "lines": [{"text": "return 0", "origins": [{"start": 3, "end": 3}]}]}"#, &cancel);
        assert!(!good.is_error && matches!(good.submitted, Some(Submitted::Sketch(_))));
        assert_eq!(tools.log().0.iter().map(|e| e.outcome.clone()).collect::<Vec<_>>(), [Outcome::Refused("1 problem(s)".into()), Outcome::Submitted]);
    }

    #[test]
    fn a_run_offers_every_reading_tool_and_its_own_submit_tool_with_flat_schemas() {
        let defs = definitions(&sketch_task());
        assert_eq!(defs.len(), 20);
        assert_eq!(defs.last().map(|d| d.name), Some("submit_sketch"));
        for d in &defs {
            assert_eq!(d.input_schema["type"], "object", "{}", d.name);
            assert!(!d.input_schema.to_string().contains("$ref"), "{}", d.name);
            assert!(Tool::from_name(d.name).is_some() && !d.description.is_empty());
        }
        let lineage_task = Task::Lineage(lineage::Question { direction: lineage::Direction::CameFrom, at: at("a.rb", 1, 1, None) });
        assert_eq!(definitions(&lineage_task).last().map(|d| d.name), Some("submit_lineage"));
    }

    #[test]
    fn only_a_chat_question_proposes_changes_and_read_shows_the_file_with_them() {
        let files = files();
        let backend = script(Answer::Text { file: "shop/shipping.py".into(), start: 1, lines: vec!["as it is".into()] });
        let cancel = Cancel::default();
        let change = r#"{"file": "shop/shipping.py", "old": "return 0", "new": "return 1\n    return 2"}"#;
        let mut sketch = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        assert!(sketch.call("propose_change", change, &cancel).is_error && sketch.changes().files().next().is_none());
        assert!(definitions(&sketch_task()).iter().all(|d| d.name != "propose_change") && every_definition().iter().any(|d| d.name == "propose_change"));

        let mut tools = Toolbox::new(Task::Chat { last_attempt: false }, &backend, &files, &lineage::NoEvidence);
        assert!(definitions(&tools.task).iter().any(|d| d.name == "propose_change"));
        let read = r#"{"file": "shop/shipping.py", "start": 3, "end": 9}"#;
        assert!(tools.call("read", read, &cancel).text.contains("as it is"));
        let reply = tools.call("propose_change", change, &cancel);
        assert!(!reply.is_error && reply.submitted.is_none() && reply.text.starts_with("Noted at shop/shipping.py:3–4."), "{}", reply.text);
        assert_eq!(tools.call("read", read, &cancel).text, "shop/shipping.py:3–4\n    3          return 1\n    4      return 2\n");
        assert_eq!(backend.asked.borrow().len(), 1, "Lenz answers from the changed text itself");
        assert_eq!(tools.read()["shop/shipping.py"].as_deref(), tools.changes().text("shop/shipping.py"), "what the agent knows of the file is with its change");
        let refused = tools.call("propose_change", change, &cancel);
        assert!(refused.is_error && refused.text.contains("is not in shop/shipping.py"), "{}", refused.text);
        assert_eq!(tools.log().0.iter().map(|e| e.summary.as_str()).collect::<Vec<_>>(), ["shop/shipping.py:3–9", "shop/shipping.py:3–4", "shop/shipping.py:3–9", "shop/shipping.py"]);
        // The answer cites the code as it describes it.
        let cite = r#"{"answer": "Both.", "cites": [{"file": "shop/shipping.py", "start": 4, "end": 4}]}"#;
        assert!(tools.call("submit_answer", cite, &cancel).submitted.is_some());
    }

    #[test]
    fn a_canvas_is_drawn_through_the_toolbox_and_again_under_its_id() {
        use crate::run::tests::DRAWING;
        let (backend, files, cancel, drawn) = (script(Answer::Files(vec![])), files(), Cancel::default(), RefCell::new(vec![]));
        let mut tools = Toolbox::new(Task::Chat { last_attempt: false }, &backend, &files, &lineage::NoEvidence);
        tools.draw_with(|d| {
            drawn.borrow_mut().push((d.id, d.canvas.title));
            if drawn.borrow().len() < 3 { Ok("Shown to the user.".into()) } else { Err("this chat has 16 canvases".into()) }
        });
        let reply = tools.call("draw_canvas", DRAWING, &cancel);
        assert_eq!((reply.text.as_str(), reply.is_error, reply.submitted.is_none()), ("Shown to the user.", false, true), "the run goes on");
        let bad = tools.call("draw_canvas", &DRAWING.replace("\"to\": \"free\"", "\"to\": \"gone\""), &cancel);
        assert_eq!((bad.text.as_str(), bad.is_error), ("Lenz did not accept this canvas. Fix these and draw it again:\n- edges[0].to: gone is not a node's id\n", true));
        assert!(!tools.call("draw_canvas", &DRAWING.replace("How cost runs", "How cost is worked out"), &cancel).is_error);
        let full = tools.call("draw_canvas", DRAWING, &cancel);
        assert_eq!((full.text.as_str(), full.is_error), ("Lenz did not accept this canvas. Fix these and draw it again:\n- this chat has 16 canvases\n", true));
        let log: Vec<_> = tools.log().0.iter().map(|e| (e.summary.clone(), matches!(e.outcome, Outcome::Answered { .. }))).collect();
        assert_eq!(log, [("How cost runs".into(), true), ("a canvas".into(), false), ("How cost is worked out".into(), true), ("How cost runs".into(), false)]);
        assert!(tools.call("submit_answer", r#"{"answer": "Look at the canvas."}"#, &cancel).submitted.is_some());
        drop(tools);
        assert_eq!(drawn.into_inner(), ["How cost runs", "How cost is worked out", "How cost runs"].map(|title| ("how-cost".to_owned(), title.to_owned())), "a refused document is not drawn");
    }

    #[test]
    fn drawing_is_for_a_chat_question() {
        use crate::run::tests::DRAWING;
        let (backend, files, cancel) = (script(Answer::Files(vec![])), files(), Cancel::default());
        let chat = Task::Chat { last_attempt: false };
        let trace = Task::Lineage(lineage::Question { direction: lineage::Direction::CameFrom, at: at("a.rb", 1, 1, None) });
        for (task, sink) in [(trace, true), (sketch_task(), true), (chat.clone(), false)] {
            let mut tools = Toolbox::new(task, &backend, &files, &lineage::NoEvidence);
            if sink { tools.draw_with(|_| panic!("nothing to draw on")); }
            let reply = tools.call("draw_canvas", DRAWING, &cancel);
            assert_eq!((reply.text.as_str(), reply.is_error), ("draw_canvas is for a question in the chat", true));
        }
        assert!(definitions(&sketch_task()).iter().all(|d| d.name != "draw_canvas"));
        assert!([definitions(&chat), every_definition()].iter().all(|all| all.iter().filter(|d| d.name == "draw_canvas").count() == 1));
    }

    #[test]
    fn it_draws_in_the_last_turns_too() {
        let (backend, files, cancel) = (script(Answer::Files(vec![])), files(), Cancel::default());
        let mut tools = Toolbox::new(Task::Chat { last_attempt: false }, &backend, &files, &lineage::NoEvidence);
        tools.draw_with(|_| Ok("Shown to the user.".into()));
        tools.left = 1;
        assert!(tools.call("symbols", r#"{"query": "x"}"#, &cancel).is_error);
        assert!(!tools.call("draw_canvas", crate::run::tests::DRAWING, &cancel).is_error);
    }

    #[test]
    fn the_tools_text_stays_small() {
        let schema = Tool::DrawCanvas.schema().to_string();
        let bytes = Tool::DrawCanvas.description().len() + schema.len();
        assert!(bytes <= 6_000, "{bytes} bytes are sent with every question: {schema}");
        for hidden in ["\"map\"", "\"group\"", "\"states\"", "\"hash\"", "\"symbol\"", "\"recorded\"", "$ref"] { assert!(!schema.contains(hidden), "{hidden} in {schema}"); }
    }

    #[test]
    fn the_log_is_bounded() {
        let backend = script(Answer::Files(vec![]));
        let files = files();
        let mut tools = Toolbox::new(sketch_task(), &backend, &files, &lineage::NoEvidence);
        let cancel = Cancel::default();
        for _ in 0..MAX_LOG + 7 { tools.call("symbols", r#"{"query": "x"}"#, &cancel); }
        assert_eq!((tools.log().0.len(), tools.log().1), (MAX_LOG, 7));
    }
}
