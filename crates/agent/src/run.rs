//! One question to an endpoint Agent, driven by Lenz: the tool loop (explore) or one or two structured answers
//! from a Context Pack (guided). Every turn counts against the Agent's per-question token limit; reaching it stops
//! the run and says so, keeping what was learned. Blocking: call it on background work.
use crate::endpoint::{Chat, Error, Failure, Message, Request, Stop, Turn, Usage, json_in, MAX_REPLY_TOKENS};
use crate::tools::{self, Cancel, Submitted, Toolbox};
use crate::trial::thousands;

/// Turns an explore run takes at most.
pub const MAX_TURNS: usize = 40;
/// Replies without a tool call before the run gives up.
const MAX_NUDGES: usize = 2;
/// Below this many tokens left, the run stops rather than start a turn it cannot finish.
const MIN_TURN_TOKENS: u64 = 2_000;

/// What a run reports while it works.
#[derive(Clone, Debug, PartialEq)]
pub enum Progress {
    /// Text the model wrote.
    Text(String),
    /// A tool call: its name and what it asked, in a few words.
    Tool { name: String, summary: String, is_error: bool },
    /// Tokens used so far.
    Usage(Usage),
    /// Another question is being asked in the same conversation; this one is next.
    Waiting,
}

impl Progress {
    /// A finished step in words: `Read cart.rb:1–30`, `Searched qty in src`. None for the model's own words and for
    /// what it used, which are no step.
    pub fn step(&self) -> Option<String> {
        let Progress::Tool { name, summary, is_error } = self else { return None };
        let did = match name.as_str() {
            "read" => "Read",
            "search" if summary.starts_with("files in ") => "Listed",
            "search" => "Searched",
            "symbols" => "Looked up",
            "definition" => "Found the definition,",
            "references" => "Found the uses,",
            "incoming_calls" | "call_sites" => "Found the callers,",
            "outgoing_calls" => "Found the calls,",
            "write_sites" => "Found the writes,",
            "supertypes" | "subtypes" => "Found the types,",
            "hover" => "Read the type,",
            "sources" => "Listed",
            "links" => "Followed",
            "diagnostics" => "Read the problems,",
            "tests" | "go_to_test" => "Found the tests,",
            "blame" | "log" => "Read the history,",
            "propose_change" => "Drafted a change,",
            "draw_canvas" => "Drew",
            "submit_answer" | "submit_lineage" | "submit_sketch" | "submit_recording" =>
                return Some(if *is_error { "Lenz sent the result back to be corrected" } else { "Lenz accepted the result" }.into()),
            other => other,
        };
        // A call Lenz could not read has its arguments as its summary.
        if *is_error && summary.starts_with('{') { return Some(format!("{} refused", did.trim_end_matches(','))); }
        Some(format!("{did} {summary}{}", if *is_error { " (refused)" } else { "" }).trim_end().to_owned())
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum Ending {
    /// Lenz accepted a submission.
    Submitted(Submitted),
    /// The question's token limit was reached.
    Limit,
    Cancelled,
    /// The model answered without submitting anything Lenz could accept.
    NoResult(String),
    Failed(Error),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub ending: Ending,
    pub usage: Usage,
    pub turns: usize,
    /// The last submission Lenz refused, as sent: the partial result when the run stopped early. None once Lenz
    /// accepted one.
    pub partial: Option<String>,
    /// How many of the chat's earlier turns did not fit and are not in the Agent's conversation either.
    pub unsent: usize,
}

impl Outcome {
    /// A question that ended before the Agent did anything.
    pub fn ended(ending: Ending) -> Outcome { Outcome { ending, usage: Usage::default(), turns: 0, partial: None, unsent: 0 } }

    /// A sentence for the run's status line: how it ended and what it used.
    pub fn report(&self, limit: u64) -> String {
        let Usage { input, cached, output, cost } = self.usage;
        // The total and the cost first: a narrow status line cuts the end.
        let cost = cost.map(|cost| format!(", {cost:.4} reported cost")).unwrap_or_default();
        let again = if cached == 0 { String::new() } else { format!(", {} re-read from cache", thousands(cached)) };
        let used = format!("{} tokens{cost} ({} in, {} out{again})", thousands(self.usage.total()), thousands(input), thousands(output));
        // A run that used nothing says only how it ended; a reason's own full stop does not meet the semicolon.
        let ended = |how: String| if self.usage.total() == 0 { how } else { format!("{}; {used}", how.trim_end_matches('.')) };
        match &self.ending {
            Ending::Submitted(_) => format!("Done in {} turn{}; {used}", self.turns, if self.turns == 1 { "" } else { "s" }),
            Ending::Limit => format!("Stopped at this Agent's limit of {} tokens per question; {used}. Raise the limit in AI Agents to go further", thousands(limit)),
            Ending::Cancelled => ended("Cancelled".into()),
            Ending::NoResult(why) => ended(format!("No result: {why}")),
            Ending::Failed(e) => ended(e.to_string()),
        }
    }
}

/// A question's limits.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The Agent's per-question limit of new tokens ([`Usage::total`]).
    pub tokens: u64,
    pub turns: usize,
}

impl Limits {
    pub fn new(tokens: u64) -> Limits { Limits { tokens, turns: MAX_TURNS } }
    /// The turns left after `turns` that used `tokens`: none once nine tenths of the tokens are gone.
    pub fn left(&self, turns: usize, tokens: u64) -> usize { if tokens >= self.tokens / 10 * 9 { 0 } else { self.turns.saturating_sub(turns) } }
}

/// The question a run answers: the instructions, the question itself and its limits.
#[derive(Clone, Copy, Debug)]
pub struct Ask<'a> {
    pub system: &'a str,
    pub question: &'a str,
    pub limits: Limits,
}

struct Run<'a> {
    chat: &'a dyn Chat,
    limits: Limits,
    cancel: &'a Cancel,
    progress: &'a mut dyn FnMut(Progress),
    usage: Usage,
    turns: usize,
    partial: Option<String>,
}

impl Run<'_> {
    fn outcome(self, ending: Ending) -> Outcome {
        let partial = if matches!(ending, Ending::Submitted(_)) { None } else { self.partial };
        Outcome { ending, usage: self.usage, turns: self.turns, partial, unsent: 0 }
    }

    /// Tokens a reply may use: what the question has left, at most [`MAX_REPLY_TOKENS`]. `None` once too few remain.
    fn budget(&self) -> Option<u64> {
        let left = self.limits.tokens.saturating_sub(self.usage.total());
        (left >= MIN_TURN_TOKENS).then(|| left.min(MAX_REPLY_TOKENS))
    }

    fn ask(&mut self, messages: &[Message], tools: &[tools::Definition], max_tokens: u64, structured: Option<(&str, &serde_json::Value)>) -> Result<Turn, Error> {
        let request = Request { messages, tools, max_tokens, structured };
        let progress = &mut *self.progress;
        let turn = self.chat.chat(&request, self.cancel, &mut |text| progress(Progress::Text(text.to_owned())))?;
        self.turns += 1;
        self.usage.add(turn.usage);
        (self.progress)(Progress::Usage(self.usage));
        Ok(turn)
    }

    fn failed(self, e: Error) -> Outcome {
        let ending = if e.failure == Failure::Cancelled { Ending::Cancelled } else { Ending::Failed(e) };
        self.outcome(ending)
    }
}

/// The tool loop: the model reads the project through `toolbox` until it submits a result Lenz accepts, reaches a
/// limit, or is cancelled. A malformed call is answered with what was wrong, so the model can correct it.
pub fn explore(chat: &dyn Chat, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let Ask { system, question, limits } = ask;
    let definitions = tools::definitions(&toolbox.task);
    let submit = toolbox.task.submit().name();
    let mut messages = vec![Message::System(system.to_owned()), Message::User(question.to_owned())];
    let mut run = Run { chat, limits, cancel, progress, usage: Usage::default(), turns: 0, partial: None };
    let mut nudges = 0;
    loop {
        if cancel.is_cancelled() { return run.outcome(Ending::Cancelled); }
        if run.turns >= limits.turns { return run.outcome(Ending::NoResult(format!("no result after {} turns", limits.turns))); }
        let Some(max_tokens) = run.budget() else { return run.outcome(Ending::Limit) };
        let turn = match run.ask(&messages, &definitions, max_tokens, None) {
            Ok(turn) => turn,
            Err(e) => return run.failed(e),
        };
        if let Stop::Refusal(why) = &turn.stop {
            return run.outcome(Ending::NoResult(if why.is_empty() { "the model declined to answer".into() } else { format!("the model declined: {why}") }));
        }
        messages.push(turn.message());
        toolbox.left = limits.left(run.turns, run.usage.total());
        if turn.calls.is_empty() {
            // A reply cut at its token limit is not a finished answer.
            if turn.stop != Stop::MaxTokens && let Some(result) = toolbox.prose(&turn.text, cancel) { return run.outcome(Ending::Submitted(result)); }
            nudges += 1;
            if nudges > MAX_NUDGES { return run.outcome(Ending::NoResult(format!("the model answered without calling {submit}"))); }
            messages.push(Message::User(format!("Lenz shows only what you submit. Call {submit} now with your result, or call a tool to read more.")));
            continue;
        }
        for call in &turn.calls {
            let reply = if cancel.is_cancelled() {
                tools::Reply { text: "Cancelled".into(), is_error: true, submitted: None }
            } else {
                toolbox.call(&call.name, &call.arguments, cancel)
            };
            let summary = toolbox.log().0.last().map(|e| e.summary.clone()).unwrap_or_default();
            (run.progress)(Progress::Tool { name: call.name.clone(), summary, is_error: reply.is_error });
            if call.name == submit && reply.submitted.is_none() { run.partial = Some(call.arguments.clone()); }
            if let Some(result) = reply.submitted { return run.outcome(Ending::Submitted(result)); }
            messages.push(Message::Tool { id: call.id.clone(), content: reply.text, is_error: reply.is_error });
        }
    }
}

/// Guided: `pack` (what Lenz gathered) and the question in one request asking for the submission as structured
/// JSON; Lenz checks it, and a refused one is sent back once with what to fix. An endpoint without structured
/// answers is asked for plain JSON instead.
pub fn guided(chat: &dyn Chat, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, pack: &str, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
    let Ask { system, question, limits } = ask;
    let submit = toolbox.task.submit();
    let schema = submit.schema();
    let mut messages = vec![
        Message::System(system.to_owned()),
        Message::User(format!("{pack}\n\n{question}\n\nAnswer with one JSON object matching this schema, and nothing else:\n{schema}")),
    ];
    let mut run = Run { chat, limits, cancel, progress, usage: Usage::default(), turns: 0, partial: None };
    let mut structured = true;
    for attempt in 0..2 {
        let Some(max_tokens) = run.budget() else { return run.outcome(Ending::Limit) };
        let turn = match run.ask(&messages, &[], max_tokens, structured.then_some((submit.name(), &schema))) {
            Ok(turn) => turn,
            Err(e) if e.failure == Failure::NoStructured && structured => {
                structured = false;
                let Some(max_tokens) = run.budget() else { return run.outcome(Ending::Limit) };
                match run.ask(&messages, &[], max_tokens, None) { Ok(turn) => turn, Err(e) => return run.failed(e) }
            }
            Err(e) => return run.failed(e),
        };
        if let Stop::Refusal(_) = turn.stop { return run.outcome(Ending::NoResult("the model declined to answer".into())); }
        messages.push(turn.message());
        let Some(value) = json_in(&turn.text) else {
            if turn.stop != Stop::MaxTokens && let Some(result) = toolbox.prose(&turn.text, cancel) { return run.outcome(Ending::Submitted(result)); }
            if attempt == 0 { messages.push(Message::User("That was not one JSON object. Send only the JSON object.".into())); continue; }
            return run.outcome(Ending::NoResult("the model did not answer with JSON".into()));
        };
        let arguments = value.to_string();
        let reply = toolbox.call(submit.name(), &arguments, cancel);
        let summary = toolbox.log().0.last().map(|e| e.summary.clone()).unwrap_or_default();
        (run.progress)(Progress::Tool { name: submit.name().into(), summary, is_error: reply.is_error });
        if let Some(result) = reply.submitted { return run.outcome(Ending::Submitted(result)); }
        run.partial = Some(arguments);
        messages.push(Message::User(format!("Lenz could not accept it:\n{}\nSend the corrected JSON object only.", reply.text)));
    }
    run.outcome(Ending::NoResult("Lenz could not accept the model's answer".into()))
}

#[cfg(test)]
pub(crate) mod tests;
