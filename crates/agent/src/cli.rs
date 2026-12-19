//! Command-line agents (Claude Code, Codex, Pi) answering headless, read-only, with Lenz's tools as the model's only
//! tools: the commands Lenz verified, the CLI's event stream read into the shared [`Progress`], usage counted as it
//! arrives, and cancellation. A [`Process`] of Claude Code or Pi takes question after question on its input, keeping
//! what it read, and rests between them ([`Process::rest`]); Codex takes one, on its command line. Blocking: call it on
//! background work.
//!
//! The per-question token limit is enforced while Claude Code and Pi run (they report usage per message; Claude Code's
//! is complete only in the final total, so a run can pass the limit by what it wrote). Codex reports
//! usage only when its turn completes, so for Codex the limit cannot stop a run early: Lenz's wall-clock limit does,
//! and the usage is reported afterwards.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::Kind;
use crate::endpoint::{Error, Failure, Usage, anthropic_usage};
use crate::mcp::{self, Bridge, Inbound};
use crate::run::{Ask, Ending, Limits, Outcome, Progress};
use crate::tools::{Cancel, Toolbox};

pub(crate) mod pi;

/// The time one question may take, start to finish.
pub const TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// The time `--version` and Pi's `--list-models` may take.
const PRINT_WAIT: Duration = Duration::from_secs(10);
/// After Lenz accepts a result, the time the agent has to finish its turn before Lenz stops it.
const AFTER_SUBMIT: Duration = Duration::from_secs(30);
/// Between stopping signals: an interrupt, then a terminate, then a kill; also the time the last of the CLI's own
/// interrupts has to be answered.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// How often Lenz sends the CLI's own interrupt before the signals, and the time between.
const INTERRUPTS: u8 = 4;
const INTERRUPT_AGAIN: Duration = Duration::from_millis(500);
/// After the agent exits, the time its last output has to arrive.
const DRAIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// How much of the agent's error output Lenz keeps, to explain a failure.
const STDERR_CHARS: usize = 2_000;
/// The longest error message an outcome quotes.
const ERROR_CHARS: usize = 300;
/// The longest question Lenz passes on a command line (Codex).
const MAX_PROMPT_BYTES: usize = 100_000;

/// A program's version, as `--version` prints it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32, pub u32);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}.{}.{}", self.0, self.1, self.2) }
}

/// The first `major.minor.patch` in `text`.
pub fn parse_version(text: &str) -> Option<Version> {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.')).find_map(|word| {
        let mut parts = word.split('.').filter(|p| !p.is_empty());
        let version = Version(parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        Some(version)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
    Pi,
}

impl Cli {
    pub fn of(kind: Kind) -> Option<Cli> {
        match kind {
            Kind::ClaudeCode => Some(Cli::Claude),
            Kind::Codex => Some(Cli::Codex),
            Kind::Pi => Some(Cli::Pi),
            Kind::OpenAiCompatible | Kind::Anthropic => None,
        }
    }

    pub fn name(self) -> &'static str { match self { Cli::Claude => "Claude Code", Cli::Codex => "Codex", Cli::Pi => "Pi" } }

    /// Whether one process takes question after question on its input, keeping what it read.
    pub fn converses(self) -> bool { self != Cli::Codex }

    /// The oldest version whose read-only, isolated headless command Lenz has verified.
    pub fn minimum(self) -> Version { match self { Cli::Claude => Version(2, 1, 350), Cli::Codex => Version(0, 178, 0), Cli::Pi => Version(1, 10, 0) } }

    /// The environment variable a stored key goes in; Pi keeps its providers' keys itself.
    fn key_variable(self) -> Option<&'static str> { match self { Cli::Claude => Some("ANTHROPIC_API_KEY"), Cli::Codex => Some("CODEX_API_KEY"), Cli::Pi => None } }

    fn failed(self, message: String) -> Error { Error { failure: Failure::Program, message: format!("{}: {message}", self.name()) } }
}

/// What `program` prints for `args`, which only make it print something and end.
pub(crate) fn printed(cli: Cli, program: &str, args: &[&str]) -> Result<String, Error> {
    let mut child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| cli.failed(format!("Lenz could not run {program} ({e}); install it or set its command in AI Agents")))?;
    // Read while it runs: a long list fills the pipe.
    let (send, read) = mpsc::channel();
    let mut out = child.stdout.take();
    thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(out) = &mut out { let _ = out.read_to_end(&mut text); }
        let _ = send.send(String::from_utf8_lossy(&text).into_owned());
    });
    let text = read.recv_timeout(PRINT_WAIT);
    if text.is_err() { let _ = child.kill(); }
    let _ = child.wait();
    text.map_err(|_| cli.failed(format!("{program} {} did not answer", args.join(" "))))
}

/// Runs `program --version` and checks it is at least [`Cli::minimum`].
pub fn check_version(cli: Cli, program: &str) -> Result<Version, Error> {
    let printed = printed(cli, program, &["--version"])?;
    let version = parse_version(&printed).ok_or_else(|| cli.failed(format!("{program} --version printed no version")))?;
    if version < cli.minimum() {
        return Err(cli.failed(format!("version {version} is older than {}, the oldest Lenz works with; update it", cli.minimum())));
    }
    Ok(version)
}

/// How an agent starts and how long a question may take.
pub struct Launch<'a> {
    pub cli: Cli,
    /// The CLI's program, a name on `PATH` or a path.
    pub program: &'a str,
    /// Lenz's own executable, which the CLI starts as `<relay> mcp <file>`.
    pub relay: &'a Path,
    /// The project: the agent's working folder, except Pi's.
    pub root: &'a Path,
    pub model: Option<&'a str>,
    /// A key stored for this Agent; without one the CLI uses its own login.
    pub key: Option<&'a str>,
    pub timeout: Duration,
}

impl Launch<'_> {
    /// The command: read-only, isolated from the project's own settings, hooks and servers, with Lenz's MCP server
    /// (through `bridge`) as its only tools. Claude Code and Pi read their questions from their input; Codex has `ask`
    /// on the command line.
    pub fn command(&self, bridge: &Bridge, ask: Ask<'_>) -> Result<Command, Error> {
        let relay = self.relay.to_string_lossy().into_owned();
        let file = bridge.file().to_string_lossy().into_owned();
        let mut command = Command::new(self.program);
        command.current_dir(self.root);
        match self.cli {
            Cli::Claude => {
                let servers = serde_json::json!({ "mcpServers": { "lenz": { "type": "stdio", "command": relay, "args": ["mcp", file] } } });
                command.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--restricted", "--setting-sources", "user",
                    "--strict-mcp-config", "--mcp-config", &servers.to_string(), "--tools", "", "--allowedTools", "mcp__lenz__*",
                    "--permission-mode", "dontAsk", "--permission-prompts", "none", "--no-session-persistence"]);
                if let Some(model) = self.model { command.args(["--model", model]); }
                if !ask.system.is_empty() { command.args(["--append-system-prompt", ask.system]); }
            }
            Cli::Codex => {
                let prompt = prompt_argument(&format!("{}\n\n{}", ask.system, ask.question));
                if prompt.len() > MAX_PROMPT_BYTES { return Err(self.cli.failed("the question is too long to pass on a command line".into())); }
                let quoted = |text: &str| toml::Value::String(text.to_owned()).to_string();
                command.args(["exec", "--json", "--ephemeral", "--ignore-user-config", "--ignore-rules", "--sandbox", "read-only", "--skip-git-repo-check"]);
                for setting in [
                    format!("mcp_servers.lenz.command={}", quoted(&relay)),
                    format!("mcp_servers.lenz.args=[{}, {}]", quoted("mcp"), quoted(&file)),
                    "mcp_servers.lenz.required=true".to_owned(),
                    "mcp_servers.lenz.default_tools_approval_mode=\"approve\"".to_owned(),
                    "web_search=\"disabled\"".to_owned(),
                ] {
                    command.arg("-c").arg(setting);
                }
                command.args(["--disable", "shell_tool"]);
                if let Some(model) = self.model { command.args(["-m", model]); }
                command.arg(prompt);
            }
            Cli::Pi => {
                let Some(model) = self.model else { return Err(self.cli.failed("choose its model in AI Agents; its own default may run anywhere".into())) };
                let extension = bridge.file().with_file_name("lenz.mjs");
                std::fs::write(&extension, pi::EXTENSION).map_err(|e| no_tools(self.cli, e))?;
                // The user's extensions load, and may read or run what the folder pi starts in sets up: not the project.
                if let Some(folder) = extension.parent() { command.current_dir(folder); }
                command.args(pi::ARGS).arg("--extension").arg(extension).args(["--model", model]);
                if !ask.system.is_empty() { command.args(["--system-prompt", ask.system]); }
            }
        }
        if let (Some(key), Some(variable)) = (self.key, self.cli.key_variable()) { command.env(variable, key); }
        Ok(command)
    }
}

/// A prompt that cannot be read as an option.
fn prompt_argument(text: &str) -> String {
    let text = text.trim();
    if text.starts_with('-') { format!("Question: {text}") } else { text.to_owned() }
}

/// One question to a command-line agent: starts it, asks, and ends it.
pub fn ask(launch: &Launch<'_>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
    match Process::start(launch, ask) {
        Ok(mut process) => process.ask(ask.question, ask.limits, launch.timeout, toolbox, cancel, progress),
        Err(e) => Outcome::ended(Ending::Failed(e)),
    }
}

enum Event {
    Out(String),
    /// stdout or stderr closed; the run ends after both, so the last stderr lines are kept for its error.
    OutEnd,
    Mcp(Inbound),
    /// Another question wants the resting process.
    Wake,
    /// Nobody wants the resting process any more.
    Close,
}

/// Why Lenz stopped the agent.
#[derive(Clone, Debug, PartialEq)]
enum Stopped {
    Cancelled,
    Limit,
    Turns,
    Timeout,
    /// Lenz accepted a result and the agent did not finish in time.
    Submitted,
    /// The agent is not running as Lenz asked: a tool or server other than Lenz's.
    Unsafe(String),
}

/// What the event stream said about a question, as it arrives.
#[derive(Default)]
struct Seen {
    /// Claude Code and Pi: usage by message; Claude Code repeats a message's usage on each of its blocks.
    messages: HashMap<String, Usage>,
    /// The CLI's own total once it reports one, which replaces the sum of messages.
    total: Option<Usage>,
    /// Its tools were checked to be Lenz's only.
    ready: bool,
    /// The question is over.
    done: bool,
    /// Pi summarized the conversation: what it was given is no longer there word for word.
    forgot: bool,
    /// What the questions before this one cost: the CLI reports the whole process's cost.
    cost_before: f64,
    /// The tokens the last message read and wrote: the conversation's length.
    context: u64,
    /// The run's own error message, from a failed result or an error event.
    error: Option<String>,
    /// Claude Code's result subtype.
    subtype: Option<String>,
    /// API retries the CLI reported.
    retries: usize,
}

impl Seen {
    fn usage(&self) -> Usage {
        self.total.unwrap_or_else(|| self.messages.values().fold(Usage::default(), |mut sum, u| { sum.add(*u); sum }))
    }
}

/// A running agent process: Claude Code or Pi, asked question after question, or Codex, which ends with its one question.
/// Dropped, it is told to end and waited for: drop it on background work.
pub struct Process {
    cli: Cli,
    /// The model setting it started with, which Pi must be running.
    model: Option<String>,
    child: Child,
    /// Lines for its input, written on a thread so that a full pipe holds up nothing; Codex has none.
    input: Option<mpsc::Sender<String>>,
    bridge: Bridge,
    events: mpsc::Sender<Event>,
    inbox: mpsc::Receiver<Event>,
    writers: HashMap<u64, TcpStream>,
    stderr: Arc<Mutex<String>>,
    /// stdout's and stderr's ends still to come.
    open_outputs: u8,
    exited: Option<(ExitStatus, Instant)>,
    /// When Lenz last told it to stop, and how often: the first [`INTERRUPTS`] are the CLI's own interrupt, which a
    /// conversation survives.
    stopping: Option<(Instant, u8)>,
    /// Its tools are Lenz's and nothing else, so its calls are answered.
    ready: bool,
    questions: u64,
    cost: f64,
    context: u64,
}

impl Process {
    /// Checks the agent's version and starts it. `ask` gives its instructions, and Codex its question.
    pub fn start(launch: &Launch<'_>, ask: Ask<'_>) -> Result<Process, Error> {
        check_version(launch.cli, launch.program)?;
        let bridge = Bridge::open().map_err(|e| no_tools(launch.cli, e))?;
        let command = launch.command(&bridge, ask)?;
        let mut process = Process::spawn(launch.cli, command, bridge)?;
        process.model = launch.model.map(str::to_owned);
        Ok(process)
    }

    /// Starts `command`, built for `bridge`.
    fn spawn(cli: Cli, mut command: Command, bridge: Bridge) -> Result<Process, Error> {
        let (events, inbox) = mpsc::channel::<Event>();
        bridge.serve(events.clone(), Event::Mcp).map_err(|e| no_tools(cli, e))?;
        command.stdin(if cli.converses() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child = command.spawn()
            .map_err(|e| cli.failed(format!("Lenz could not start it ({e}); install it or set its command in AI Agents")))?;
        let stderr = Arc::new(Mutex::new(String::new()));
        let input = child.stdin.take().map(write_input);
        read_output(&mut child, events.clone(), stderr.clone());
        Ok(Process { cli, model: None, child, input, bridge, events, inbox, writers: HashMap::new(), stderr, open_outputs: 2, exited: None, stopping: None,
            ready: cli == Cli::Codex, questions: 0, cost: 0.0, context: 0 })
    }

    /// Whether it can take another question: it ended the last one itself and still runs.
    pub fn reusable(&mut self) -> bool {
        self.cli.converses() && self.exited.is_none() && self.stopping.is_none_or(|(_, step)| step < INTERRUPTS) && matches!(self.child.try_wait(), Ok(None))
    }

    /// The tokens its conversation holds.
    pub fn context(&self) -> u64 { self.context }

    /// Asks `question` (Codex already has it) and answers the agent's calls with `toolbox` until it submits a result,
    /// reaches a limit, fails or is cancelled. Cancelling or a limit stops the question, not the conversation.
    pub fn ask(&mut self, question: &str, limits: Limits, timeout: Duration, toolbox: &mut Toolbox<'_>, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        let cli = self.cli;
        let submit = toolbox.task.submit().name();
        let mut outcome = Outcome::ended(Ending::Cancelled);
        self.questions += 1;
        self.stopping = None;
        let question = match cli {
            Cli::Pi => serde_json::json!({ "type": "prompt", "message": pi::message(question) }),
            Cli::Claude | Cli::Codex => serde_json::json!({ "type": "user", "message": { "role": "user", "content": question } }),
        };
        // Pi may run any provider's model: it is asked once Lenz knows that it runs the chosen one.
        let mut held = (cli == Cli::Pi && !self.ready).then_some(&question);
        if held.is_none() { self.say(&question); }

        let mut seen = Seen { ready: self.ready, cost_before: self.cost, ..Seen::default() };
        // What the agent last said: a chat's answer when it finishes without submitting one.
        let mut said: Option<String> = None;
        let mut progress = |p: Progress| {
            if let Progress::Text(text) = &p { said = Some(text.clone()); }
            progress(p)
        };
        let mut reported = Usage::default();
        let mut submitted = None;
        let mut submitted_at: Option<Instant> = None;
        let mut stopped: Option<Stopped> = None;
        let started = Instant::now();
        while !seen.done {
            if self.exited.is_none() {
                let reason = if cancel.is_cancelled() { Some(Stopped::Cancelled) }
                    else if started.elapsed() > timeout { Some(Stopped::Timeout) }
                    else if submitted_at.is_some_and(|at| at.elapsed() > AFTER_SUBMIT) { Some(Stopped::Submitted) }
                    else { None };
                if let Some(reason) = reason && stopped.is_none() { stopped = Some(reason); }
                if let Some(why) = &stopped { self.stop(held.is_none() && !matches!(why, Stopped::Unsafe(_))); }
                if let Ok(Some(status)) = self.child.try_wait() { self.exited = Some((status, Instant::now())); }
            }
            if let Some((_, at)) = self.exited && (self.open_outputs == 0 || at.elapsed() > DRAIN) { break; }
            let Ok(event) = self.inbox.recv_timeout(POLL) else { continue };
            match event {
                Event::Wake | Event::Close => {}
                Event::OutEnd => self.open_outputs = self.open_outputs.saturating_sub(1),
                Event::Out(line) => {
                    let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
                    let unsafe_run = match cli {
                        Cli::Claude => claude_event(&event, &mut seen, &mut progress),
                        Cli::Codex => codex_event(&event, &mut seen, &mut progress),
                        Cli::Pi => pi::event(&event, self.model.as_deref().unwrap_or_default(), &mut seen, &mut progress),
                    };
                    if cli == Cli::Pi && let Some(reply) = pi::dismissed(&event) { self.say(&reply); }
                    if seen.ready && !self.ready { self.ready = true; self.bridge.shut(); }
                    if self.ready && stopped.is_none() && let Some(question) = held.take() { self.say(question); }
                    if seen.usage() != reported { reported = seen.usage(); progress(Progress::Usage(reported)); }
                    if stopped.is_none() {
                        if let Some(why) = unsafe_run { stopped = Some(Stopped::Unsafe(why)); }
                        else if seen.usage().total() >= limits.tokens && submitted.is_none() { stopped = Some(Stopped::Limit); }
                        else if cli.converses() && seen.messages.len() > limits.turns && submitted.is_none() { stopped = Some(Stopped::Turns); }
                    }
                }
                Event::Mcp(inbound) => {
                    toolbox.left = limits.left(if cli.converses() { seen.messages.len() } else { 0 }, seen.usage().total());
                    let run = (self.ready && stopped.is_none()).then_some((&mut *toolbox, cancel));
                    let Some(call) = self.answer(inbound, run) else { continue };
                    let summary = toolbox.log().0.last().map(|e| e.summary.clone()).unwrap_or_default();
                    progress(Progress::Tool { name: call.name.clone(), summary, is_error: call.reply.is_error });
                    if let Some(result) = call.reply.submitted {
                        submitted = Some(result);
                        submitted_at.get_or_insert_with(Instant::now);
                    } else if call.name == submit && call.reply.is_error && !cancel.is_cancelled() {
                        outcome.partial = Some(call.arguments);
                    }
                }
            }
        }

        outcome.usage = seen.usage();
        self.cost += outcome.usage.cost.unwrap_or_default();
        if seen.forgot { self.context = u64::MAX; } else if seen.context > 0 { self.context = seen.context; }
        outcome.turns = seen.messages.len().max(usize::from(outcome.usage.total() > 0));
        outcome.ending = if let Some(result) = submitted { outcome.partial = None; Ending::Submitted(result) } else {
            match stopped {
                Some(Stopped::Cancelled) => Ending::Cancelled,
                Some(Stopped::Limit) => Ending::Limit,
                Some(Stopped::Turns) => Ending::NoResult(format!("no result after {} turns", limits.turns)),
                Some(Stopped::Timeout) => {
                    let retrying = if seen.retries > 0 { "; it was still retrying the model's API" } else { "" };
                    Ending::Failed(Error { failure: Failure::Timeout, message: format!("{} did not finish within {}{retrying}", cli.name(), words(timeout)) })
                }
                Some(Stopped::Unsafe(why)) => Ending::Failed(cli.failed(why)),
                Some(Stopped::Submitted) => Ending::NoResult("the agent did not finish".into()),
                None if seen.subtype.as_deref() == Some("error_max_turns") => Ending::NoResult("the agent reached its turn limit".into()),
                None => match (seen.error.take(), self.exited.map(|(status, _)| status)) {
                    (Some(error), _) => Ending::Failed(cli.failed(error)),
                    (None, Some(status)) if !status.success() || cli.converses() && !seen.done => {
                        let tail = self.stderr.lock().map(|s| s.trim().to_owned()).unwrap_or_default();
                        Ending::Failed(cli.failed(if tail.is_empty() { format!("it stopped ({status})") } else { format!("it stopped ({status}): {tail}") }))
                    }
                    _ => match said.and_then(|text| toolbox.prose(&text, cancel)) {
                        Some(result) => Ending::Submitted(result),
                        None => Ending::NoResult(format!("the agent finished without calling {submit}")),
                    },
                },
            }
        };
        outcome
    }

    /// Keeps it on a thread until [`Resting::wake`], answering what its MCP client asks between questions. It ends
    /// once `idle` passes, and when the [`Resting`] is dropped.
    pub fn rest(self, idle: Duration) -> Option<Resting> {
        let wake = self.events.clone();
        let thread = thread::Builder::new().name("lenz-agent-rest".into()).spawn(move || self.attend(idle)).ok()?;
        Some(Resting { wake, thread: Some(thread) })
    }

    fn attend(mut self, idle: Duration) -> Option<Process> {
        let until = Instant::now() + idle;
        while self.open_outputs > 0 {
            match self.inbox.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Event::Wake) => return Some(self),
                Ok(Event::Close) | Err(_) => return None,
                Ok(Event::OutEnd) => self.open_outputs -= 1,
                Ok(Event::Out(_)) => {}
                Ok(Event::Mcp(inbound)) => { self.answer(inbound, None); }
            }
        }
        None
    }

    /// Handles what came from its MCP client; `run` answers its tool calls, refused without one.
    fn answer(&mut self, inbound: Inbound, run: Option<(&mut Toolbox<'_>, &Cancel)>) -> Option<mcp::Call> {
        match inbound {
            Inbound::Connected(id, writer) => { self.writers.insert(id, writer); None }
            Inbound::Gone(id) => {
                if let Some(writer) = self.writers.remove(&id) { let _ = writer.shutdown(std::net::Shutdown::Both); }
                None
            }
            Inbound::Line(id, line) => {
                let handled = mcp::handle(&line, run, self.cli == Cli::Codex);
                if let (Some(response), Some(writer)) = (handled.response, self.writers.get_mut(&id)) {
                    let _ = writer.write_all(response.as_bytes()).and_then(|()| writer.write_all(b"\n"));
                }
                handled.call
            }
        }
    }

    /// Sends it a line of `stream-json` input.
    fn say(&self, message: &Value) {
        if let Some(input) = &self.input { let _ = input.send(format!("{message}\n")); }
    }

    /// Stops the running question, or the process when that is not answered: the CLI's own interrupt (skipped unless
    /// `gently`), repeated because Claude Code accepts and ignores one that overtakes its question; then an interrupt
    /// signal to its process group, then a terminate, then a kill.
    fn stop(&mut self, gently: bool) {
        let step = match self.stopping {
            None => if gently && self.input.is_some() { 0 } else { INTERRUPTS },
            Some((at, step)) if step < INTERRUPTS + 2 && at.elapsed() > if step + 1 < INTERRUPTS { INTERRUPT_AGAIN } else { STOP_GRACE } => step + 1,
            Some(_) => return,
        };
        self.stopping = Some((Instant::now(), step));
        if step < INTERRUPTS {
            let id = format!("stop-{}-{step}", self.questions);
            self.say(&if self.cli == Cli::Pi { serde_json::json!({ "type": "abort", "id": id }) }
                else { serde_json::json!({ "type": "control_request", "request_id": id, "request": { "subtype": "interrupt" } }) });
            return;
        }
        #[cfg(unix)]
        if step < INTERRUPTS + 2 {
            signal(&self.child, if step == INTERRUPTS { libc::SIGINT } else { libc::SIGTERM });
            return;
        }
        let _ = self.child.kill();
    }
}

impl Drop for Process {
    /// Closing its input ends Claude Code and Pi by themselves; signals end one that stays.
    fn drop(&mut self) {
        self.input = None;
        for writer in self.writers.values() { let _ = writer.shutdown(std::net::Shutdown::Both); }
        let asked = Instant::now();
        while self.exited.is_none() && matches!(self.child.try_wait(), Ok(None)) {
            if self.stopping.is_some_and(|(_, step)| step >= INTERRUPTS) || asked.elapsed() > STOP_GRACE { self.stop(false); }
            let _ = self.inbox.recv_timeout(POLL);
        }
    }
}

/// A process between questions, kept by a thread of its own; dropped, the process ends without being waited for.
pub struct Resting {
    wake: mpsc::Sender<Event>,
    thread: Option<JoinHandle<Option<Process>>>,
}

impl Resting {
    /// The process for another question; none when it ended meanwhile.
    pub fn wake(mut self) -> Option<Process> {
        let _ = self.wake.send(Event::Wake);
        self.thread.take()?.join().ok().flatten()
    }
}

impl Drop for Resting {
    fn drop(&mut self) { if self.thread.is_some() { let _ = self.wake.send(Event::Close); } }
}

fn no_tools(cli: Cli, e: std::io::Error) -> Error { cli.failed(format!("Lenz could not open its tools for the agent ({e})")) }

/// Writes lines to the agent's input until the sender is dropped, which closes it.
fn write_input(mut stdin: std::process::ChildStdin) -> mpsc::Sender<String> {
    let (lines, queued) = mpsc::channel::<String>();
    let _ = thread::Builder::new().name("lenz-cli-in".into()).spawn(move || {
        for line in queued { if stdin.write_all(line.as_bytes()).and_then(|()| stdin.flush()).is_err() { return; } }
    });
    lines
}

/// `90 seconds`, `1 minute`, `15 minutes`.
fn words(time: Duration) -> String {
    let (count, unit) = if time.as_secs() < 120 { (time.as_secs(), "second") } else { (time.as_secs().div_ceil(60), "minute") };
    if count == 1 { format!("1 {unit}") } else { format!("{count} {unit}s") }
}

#[cfg(unix)]
fn signal(child: &Child, signal: libc::c_int) {
    let Ok(group) = libc::pid_t::try_from(child.id()) else { return };
    // SAFETY: kill(2) only sends a signal. The group is the child's own (process_group(0) made the child its
    // leader) and the child has not been reaped yet (the caller stops escalating once try_wait reports an exit), so
    // the id cannot name another process group.
    unsafe { libc::kill(-group, signal); }
}

/// Reads the agent's stdout lines into `events` and keeps the end of its stderr in `stderr`, on threads that end
/// when the agent closes them.
fn read_output(child: &mut Child, events: mpsc::Sender<Event>, stderr: Arc<Mutex<String>>) {
    let errors = events.clone();
    if let Some(out) = child.stdout.take() {
        let _ = thread::Builder::new().name("lenz-cli-out".into()).spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if events.send(Event::Out(line)).is_err() { return; }
            }
            let _ = events.send(Event::OutEnd);
        });
    }
    if let Some(err) = child.stderr.take() {
        let _ = thread::Builder::new().name("lenz-cli-err".into()).spawn(move || {
            for line in BufReader::new(err).lines() {
                let Ok(line) = line else { break };
                let Ok(mut kept) = stderr.lock() else { return };
                kept.push_str(&line);
                kept.push('\n');
                let extra = kept.chars().count().saturating_sub(STDERR_CHARS);
                if extra > 0 { *kept = kept.chars().skip(extra).collect(); }
            }
            let _ = errors.send(Event::OutEnd);
        });
    }
}

/// An agent's error message, shortened for the status line.
fn said(message: &str) -> String {
    let message = message.trim();
    if message.chars().count() <= ERROR_CHARS { return message.to_owned(); }
    format!("{}…", message.chars().take(ERROR_CHARS - 1).collect::<String>())
}

fn number(value: &Value) -> u64 { value.as_u64().unwrap_or(0) }

/// One `stream-json` event from Claude Code. Returns why the run is unsafe, when its `system/init` shows a tool or
/// server other than Lenz's.
fn claude_event(event: &Value, seen: &mut Seen, progress: &mut dyn FnMut(Progress)) -> Option<String> {
    match event["type"].as_str()? {
        "system" => match event["subtype"].as_str()? {
            "init" => {
                if let Some(why) = claude_init_problem(event) { return Some(why); }
                seen.ready = true;
            }
            "api_retry" => seen.retries += 1,
            _ => {}
        },
        "assistant" => {
            let message = &event["message"];
            if let Some(id) = message["id"].as_str() && message["usage"].is_object() {
                let usage = anthropic_usage(&message["usage"]);
                seen.context = usage.total() + usage.cached;
                seen.messages.insert(id.to_owned(), usage);
            }
            for block in message["content"].as_array().into_iter().flatten() {
                if block["type"] == "text" && let Some(text) = block["text"].as_str() && !text.trim().is_empty() {
                    progress(Progress::Text(text.to_owned()));
                }
            }
        }
        "result" => {
            seen.done = true;
            seen.subtype = event["subtype"].as_str().map(str::to_owned);
            if event["usage"].is_object() {
                let mut usage = anthropic_usage(&event["usage"]);
                usage.cost = event["total_cost_usd"].as_f64().map(|total| (total - seen.cost_before).max(0.0));
                // An interrupted question's result counts no tokens, only the cost: its messages did.
                if usage.total() + usage.cached == 0 { usage = Usage { cost: usage.cost, ..seen.usage() }; }
                seen.total = Some(usage);
            }
            if event["is_error"] == true && seen.subtype.as_deref() != Some("error_max_turns") {
                seen.error = Some(said(event["result"].as_str().or(event["subtype"].as_str()).unwrap_or("the run failed")));
            }
        }
        _ => {}
    }
    None
}

/// Why Claude Code's `system/init` is not the run Lenz asked for: any tool but Lenz's, any other server, or Lenz's
/// server not connected.
fn claude_init_problem(init: &Value) -> Option<String> {
    let foreign: Vec<&str> = init["tools"].as_array().into_iter().flatten().filter_map(Value::as_str)
        .filter(|tool| !tool.starts_with("mcp__lenz__")).collect();
    if !foreign.is_empty() { return Some(format!("it offered tools other than Lenz's ({}), so Lenz stopped it", foreign.join(", "))); }
    let servers = init["mcp_servers"].as_array().map(Vec::as_slice).unwrap_or_default();
    if let Some(other) = servers.iter().find(|s| s["name"] != "lenz") {
        return Some(format!("it started another tool server ({}), so Lenz stopped it", other["name"].as_str().unwrap_or("unnamed")));
    }
    match servers.iter().find(|s| s["name"] == "lenz") {
        Some(lenz) if lenz["status"] == "connected" => None,
        Some(lenz) => Some(format!("it could not start Lenz's tools ({})", lenz["status"].as_str().unwrap_or("unknown status"))),
        None => Some("it did not start Lenz's tools".into()),
    }
}

/// One `--json` event from Codex.
fn codex_event(event: &Value, seen: &mut Seen, progress: &mut dyn FnMut(Progress)) -> Option<String> {
    match event["type"].as_str()? {
        "item.started" | "item.completed" => {
            let item = &event["item"];
            let completed = event["type"] == "item.completed";
            match item["type"].as_str()? {
                "agent_message" if completed => {
                    if let Some(text) = item["text"].as_str() && !text.trim().is_empty() { progress(Progress::Text(text.to_owned())); }
                }
                "command_execution" if !completed => {
                    let command = item["command"].as_str().unwrap_or_default();
                    progress(Progress::Tool { name: "shell".into(), summary: command.chars().take(80).collect(), is_error: false });
                }
                "web_search" if !completed => {
                    progress(Progress::Tool { name: "web_search".into(), summary: item["query"].as_str().unwrap_or_default().into(), is_error: false });
                }
                // An error item is a warning Codex recovers from ("Falling back from WebSockets…"); turn.failed decides.
                _ => {}
            }
        }
        "turn.completed" => {
            let usage = &event["usage"];
            // Codex counts the tokens read from the cache as input too.
            let cached = number(&usage["cached_input_tokens"]);
            let turn = Usage { input: number(&usage["input_tokens"]).saturating_sub(cached), cached, output: number(&usage["output_tokens"]), cost: None };
            let mut total = seen.total.unwrap_or_default();
            total.add(turn);
            seen.total = Some(total);
            seen.messages.insert(format!("turn {}", seen.messages.len()), turn);
        }
        "turn.failed" => seen.error = Some(said(event["error"]["message"].as_str().unwrap_or("the turn failed"))),
        "error" => {
            if let Some(message) = event["message"].as_str() {
                if message.starts_with("Reconnecting") { seen.retries += 1; } else { seen.error = Some(said(message)); }
            }
        }
        _ => {}
    }
    None
}

#[cfg(test)]
mod tests;
