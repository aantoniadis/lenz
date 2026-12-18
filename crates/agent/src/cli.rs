//! Command-line agents (Claude Code, Codex) answering one question headless, read-only, with Lenz's tools as their
//! only tools: the commands ticket 02 verified, the CLI's event stream read into the shared [`Progress`], usage
//! counted as it arrives, and cancellation that interrupts the agent's whole process group. Blocking: call it on
//! background work.
//!
//! The per-question token limit is enforced while Claude Code runs (it reports usage per message; a message's output
//! is complete only in the final total, so a run can pass the limit by what it wrote). Codex reports
//! usage only when its turn completes, so for Codex the limit cannot stop a run early: Lenz's wall-clock limit does,
//! and the usage is reported afterwards.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::config::Kind;
use crate::endpoint::{Error, Failure, Usage, anthropic_usage};
use crate::mcp::{self, Bridge, Inbound};
use crate::run::{Ask, Ending, Limits, Outcome, Progress};
use crate::tools::{Cancel, Toolbox};

/// The time one question may take, start to finish.
pub const TIMEOUT: Duration = Duration::from_secs(15 * 60);
/// The time `--version` may take.
const VERSION_WAIT: Duration = Duration::from_secs(10);
/// After Lenz accepts a result, the time the agent has to finish its turn before Lenz stops it.
const AFTER_SUBMIT: Duration = Duration::from_secs(30);
/// Between stopping steps: an interrupt, then a terminate, then a kill.
const STOP_GRACE: Duration = Duration::from_secs(3);
/// After the agent exits, the time its last output has to arrive.
const DRAIN: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(50);
/// How much of the agent's error output Lenz keeps, to explain a failure.
const STDERR_CHARS: usize = 2_000;
/// The longest error message an outcome quotes.
const ERROR_CHARS: usize = 300;
/// The longest question Lenz passes on a command line.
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
}

impl Cli {
    pub fn of(kind: Kind) -> Option<Cli> {
        match kind {
            Kind::ClaudeCode => Some(Cli::Claude),
            Kind::Codex => Some(Cli::Codex),
            Kind::OpenAiCompatible | Kind::Anthropic => None,
        }
    }

    pub fn name(self) -> &'static str { match self { Cli::Claude => "Claude Code", Cli::Codex => "Codex" } }

    /// The oldest version whose read-only, isolated headless command Lenz has verified.
    pub fn minimum(self) -> Version { match self { Cli::Claude => Version(2, 1, 350), Cli::Codex => Version(0, 178, 0) } }

    /// The environment variable a stored key goes in.
    fn key_variable(self) -> &'static str { match self { Cli::Claude => "ANTHROPIC_API_KEY", Cli::Codex => "CODEX_API_KEY" } }

    fn failed(self, message: String) -> Error { Error { failure: Failure::Program, message: format!("{}: {message}", self.name()) } }
}

/// Runs `program --version` and checks it is at least [`Cli::minimum`].
pub fn check_version(cli: Cli, program: &str) -> Result<Version, Error> {
    let mut child = Command::new(program).arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| cli.failed(format!("Lenz could not run {program} ({e}); install it or set its command in AI Agents")))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < VERSION_WAIT => thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(cli.failed(format!("{program} --version did not answer")));
            }
        }
    }
    let mut printed = String::new();
    if let Some(mut out) = child.stdout.take() { let _ = out.read_to_string(&mut printed); }
    let version = parse_version(&printed).ok_or_else(|| cli.failed(format!("{program} --version printed no version")))?;
    if version < cli.minimum() {
        return Err(cli.failed(format!("version {version} is older than {}, the oldest Lenz works with; update it", cli.minimum())));
    }
    Ok(version)
}

/// How one question runs.
pub struct Launch<'a> {
    pub cli: Cli,
    /// The CLI's program, a name on `PATH` or a path.
    pub program: &'a str,
    /// Lenz's own executable, which the CLI starts as `<relay> mcp <file>`.
    pub relay: &'a Path,
    /// The project: the agent's working folder.
    pub root: &'a Path,
    pub model: Option<&'a str>,
    /// A key stored for this Agent; without one the CLI uses its own login.
    pub key: Option<&'a str>,
    pub timeout: Duration,
}

impl Launch<'_> {
    /// The command for one question: read-only, isolated from the project's own settings, hooks and servers, with
    /// Lenz's MCP server (through `bridge`) as its only tools.
    pub fn command(&self, bridge: &Bridge, ask: Ask<'_>) -> Result<Command, Error> {
        let relay = self.relay.to_string_lossy().into_owned();
        let file = bridge.file().to_string_lossy().into_owned();
        let mut command = Command::new(self.program);
        command.current_dir(self.root);
        let prompt = match self.cli {
            Cli::Claude => prompt_argument(ask.question),
            Cli::Codex => prompt_argument(&format!("{}\n\n{}", ask.system, ask.question)),
        };
        if prompt.len() > MAX_PROMPT_BYTES { return Err(self.cli.failed("the question is too long to pass on a command line".into())); }
        match self.cli {
            Cli::Claude => {
                let servers = serde_json::json!({ "mcpServers": { "lenz": { "type": "stdio", "command": relay, "args": ["mcp", file] } } });
                command.args(["-p", &prompt, "--output-format", "stream-json", "--verbose", "--restricted", "--setting-sources", "user",
                    "--strict-mcp-config", "--mcp-config", &servers.to_string(), "--tools", "", "--allowedTools", "mcp__lenz__*",
                    "--permission-mode", "dontAsk", "--permission-prompts", "none", "--no-session-persistence"]);
                if let Some(model) = self.model { command.args(["--model", model]); }
                if !ask.system.is_empty() { command.args(["--append-system-prompt", ask.system]); }
            }
            Cli::Codex => {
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
        }
        if let Some(key) = self.key { command.env(self.cli.key_variable(), key); }
        Ok(command)
    }
}

/// A prompt that cannot be read as an option.
fn prompt_argument(text: &str) -> String {
    let text = text.trim();
    if text.starts_with('-') { format!("Question: {text}") } else { text.to_owned() }
}

/// One question to a command-line agent: checks its version, starts it with [`Launch::command`] and drives it to a
/// submitted result, a limit, cancellation or failure.
pub fn ask(launch: &Launch<'_>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let failed = |e: Error| Outcome { ending: Ending::Failed(e), usage: Usage::default(), turns: 0, partial: None };
    if let Err(e) = check_version(launch.cli, launch.program) { return failed(e); }
    let bridge = match Bridge::open() {
        Ok(bridge) => bridge,
        Err(e) => return failed(launch.cli.failed(format!("Lenz could not open its tools for the agent ({e})"))),
    };
    let command = match launch.command(&bridge, ask) {
        Ok(command) => command,
        Err(e) => return failed(e),
    };
    drive(Drive { cli: launch.cli, limits: ask.limits, timeout: launch.timeout }, command, &bridge, toolbox, cancel, progress)
}

/// A run's fixed settings.
#[derive(Clone, Copy, Debug)]
pub struct Drive {
    pub cli: Cli,
    pub limits: Limits,
    pub timeout: Duration,
}

enum Event {
    Out(String),
    /// stdout or stderr closed; the run ends after both, so the last stderr lines are kept for its error.
    OutEnd,
    Mcp(Inbound),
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

/// What the event stream said, as it arrives.
#[derive(Default)]
struct Seen {
    /// Claude Code: usage by message id; a message's usage repeats on each of its blocks.
    messages: HashMap<String, Usage>,
    /// The CLI's own total once it reports one, which replaces the sum of messages.
    total: Option<Usage>,
    /// Claude Code checked its tools and servers.
    ready: bool,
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

/// Drives a started-to-be `command` (built for `bridge`) until it ends, answering its MCP calls with `toolbox`.
pub fn drive(drive: Drive, mut command: Command, bridge: &Bridge, toolbox: &mut Toolbox<'_>, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let Drive { cli, limits, timeout } = drive;
    let submit = toolbox.task.submit().name();
    let mut outcome = Outcome { ending: Ending::Cancelled, usage: Usage::default(), turns: 0, partial: None };
    let (events, inbox) = mpsc::channel::<Event>();
    if let Err(e) = bridge.serve(events.clone(), Event::Mcp) {
        outcome.ending = Ending::Failed(cli.failed(format!("Lenz could not open its tools for the agent ({e})")));
        return outcome;
    }
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(e) => {
            outcome.ending = Ending::Failed(cli.failed(format!("Lenz could not start it ({e}); install it or set its command in AI Agents")));
            return outcome;
        }
    };
    let stderr = Arc::new(Mutex::new(String::new()));
    read_output(&mut child, events, stderr.clone());

    let mut seen = Seen { ready: cli == Cli::Codex, ..Seen::default() };
    // What the agent last said: a chat's answer when it finishes without submitting one.
    let mut said: Option<String> = None;
    let mut progress = |p: Progress| {
        if let Progress::Text(text) = &p { said = Some(text.clone()); }
        progress(p)
    };
    let mut reported = Usage::default();
    let mut writers: HashMap<u64, TcpStream> = HashMap::new();
    let mut submitted = None;
    let mut submitted_at: Option<Instant> = None;
    let mut stopped: Option<Stopped> = None;
    let mut stopping: Option<(Instant, u8)> = None;
    let mut exited: Option<(ExitStatus, Instant)> = None;
    // stdout's and stderr's ends still to come.
    let mut open_outputs = 2u8;
    let started = Instant::now();
    loop {
        if exited.is_none() {
            let reason = if cancel.is_cancelled() { Some(Stopped::Cancelled) }
                else if started.elapsed() > timeout { Some(Stopped::Timeout) }
                else if submitted_at.is_some_and(|at| at.elapsed() > AFTER_SUBMIT) { Some(Stopped::Submitted) }
                else { None };
            if let Some(reason) = reason && stopped.is_none() { stopped = Some(reason); }
            if stopped.is_some() { escalate(&mut child, &mut stopping); }
            if let Ok(Some(status)) = child.try_wait() { exited = Some((status, Instant::now())); }
        }
        if let Some((_, at)) = exited && (open_outputs == 0 || at.elapsed() > DRAIN) { break; }
        let event = match inbox.recv_timeout(POLL) {
            Ok(event) => event,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => { open_outputs = 0; continue; }
        };
        match event {
            Event::OutEnd => open_outputs = open_outputs.saturating_sub(1),
            Event::Out(line) => {
                let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
                let unsafe_run = match cli {
                    Cli::Claude => claude_event(&event, &mut seen, &mut progress),
                    Cli::Codex => codex_event(&event, &mut seen, &mut progress),
                };
                if seen.usage() != reported { reported = seen.usage(); progress(Progress::Usage(reported)); }
                if stopped.is_none() {
                    if let Some(why) = unsafe_run { stopped = Some(Stopped::Unsafe(why)); }
                    else if seen.usage().total() >= limits.tokens && submitted.is_none() { stopped = Some(Stopped::Limit); }
                    else if cli == Cli::Claude && seen.messages.len() > limits.turns && submitted.is_none() { stopped = Some(Stopped::Turns); }
                }
            }
            Event::Mcp(Inbound::Connected(id, writer)) => { writers.insert(id, writer); }
            Event::Mcp(Inbound::Gone(id)) => {
                if let Some(writer) = writers.remove(&id) { let _ = writer.shutdown(std::net::Shutdown::Both); }
            }
            Event::Mcp(Inbound::Line(id, line)) => {
                let handled = mcp::handle(&line, toolbox, seen.ready && stopped.is_none(), cancel);
                if let (Some(response), Some(writer)) = (handled.response, writers.get_mut(&id)) {
                    let _ = writer.write_all(response.as_bytes()).and_then(|()| writer.write_all(b"\n"));
                }
                if let Some(call) = handled.call {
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
    }
    for writer in writers.values() { let _ = writer.shutdown(std::net::Shutdown::Both); }

    outcome.usage = seen.usage();
    outcome.turns = seen.messages.len().max(usize::from(outcome.usage.total() > 0));
    let tail = || stderr.lock().map(|s| s.trim().to_owned()).unwrap_or_default();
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
            None => match (seen.error.take(), exited.map(|(status, _)| status)) {
                (Some(error), _) => Ending::Failed(cli.failed(error)),
                (None, Some(status)) if !status.success() => {
                    let tail = tail();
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

/// `90 seconds`, `1 minute`, `15 minutes`.
fn words(time: Duration) -> String {
    let (count, unit) = if time.as_secs() < 120 { (time.as_secs(), "second") } else { (time.as_secs().div_ceil(60), "minute") };
    if count == 1 { format!("1 {unit}") } else { format!("{count} {unit}s") }
}

/// Interrupts the agent's process group, then terminates it, then kills it, [`STOP_GRACE`] apart.
fn escalate(child: &mut Child, stopping: &mut Option<(Instant, u8)>) {
    let step = match stopping {
        None => 0,
        Some((at, step)) if at.elapsed() > STOP_GRACE && *step < 2 => *step + 1,
        Some(_) => return,
    };
    *stopping = Some((Instant::now(), step));
    #[cfg(unix)]
    if step < 2 {
        signal(child, if step == 0 { libc::SIGINT } else { libc::SIGTERM });
        return;
    }
    let _ = child.kill();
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
                seen.messages.insert(id.to_owned(), anthropic_usage(&message["usage"]));
            }
            for block in message["content"].as_array().into_iter().flatten() {
                if block["type"] == "text" && let Some(text) = block["text"].as_str() && !text.trim().is_empty() {
                    progress(Progress::Text(text.to_owned()));
                }
            }
        }
        "result" => {
            seen.subtype = event["subtype"].as_str().map(str::to_owned);
            if event["usage"].is_object() {
                let mut usage = anthropic_usage(&event["usage"]);
                usage.cost = event["total_cost_usd"].as_f64();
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
