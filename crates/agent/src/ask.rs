//! One question to the Agent the project's rules chose, whatever its kind: Claude Code in its running conversation
//! ([`crate::live`]), Codex headless with Lenz's tools ([`crate::cli`]), or an endpoint in Lenz's own loop, exploring with the tools or guided by the Context Pack
//! ([`crate::run`]). The Lineage and Sketch questions' instructions and text are here too, so both adapters ask alike.
//! Blocking: call it on background work.
use std::path::Path;

use crate::cli::{self, Cli};
use crate::config::{Agent, Mode};
use crate::endpoint::{Endpoint, Error, Failure};
use crate::live::{self, Conversations, Earlier, Given};
use crate::result::Anchor;
use crate::result::lineage::{Direction, Question};
use crate::result::sketch::Case;
use crate::run::{self, Ask, Ending, Limits, Outcome, Progress};
use crate::tools::{Cancel, Toolbox};

/// The most Context Pack a command-line agent is given: Codex's question goes on a command line.
pub const CLI_BUDGET: usize = 24_000;

/// What a Lineage question narrows to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Only the ways the value can be nil, null, None or undefined at the asked line.
    WhyNil,
    /// Only the writes that happen before the asked line.
    WritesBefore,
}

impl Filter {
    pub fn label(self) -> &'static str {
        match self {
            Filter::WhyNil => "why can this be nil?",
            Filter::WritesBefore => "only writes before here",
        }
    }
}

/// Where a run happens: the project folder (a command-line agent's working folder) and Lenz's own executable, which
/// a command-line agent starts to reach Lenz's tools.
#[derive(Clone, Copy, Debug)]
pub struct Place<'a> {
    pub root: &'a Path,
    pub relay: &'a Path,
}

/// Asks an Agent. [`Agents`] asks the real ones; tests give a script.
pub trait Runner: Send + Sync {
    /// Runs `ask` with `agent` (and its stored `key`, if any) through `toolbox`. `given` is what Lenz gathered: a
    /// guided run answers from it alone, the others start from it.
    #[allow(clippy::too_many_arguments, reason = "one run's parts, each needed by some kind of Agent")]
    fn run(&self, agent: &Agent, key: Option<String>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, given: &Given, place: Place<'_>,
        cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome;

    /// Ends the conversations the Agents hold, without waiting: the next question starts new ones.
    fn close(&self);

    /// Ends one of them ([`Given::conversation`]) the same way.
    fn end(&self, _conversation: u64) {}
}

/// The Agents in `agents.toml`, and the conversations with them. The features of one session share it.
#[derive(Default)]
pub struct Agents(Conversations);

impl Runner for Agents {
    fn close(&self) { self.0.close(); }

    fn end(&self, conversation: u64) { self.0.end(conversation); }

    fn run(&self, agent: &Agent, key: Option<String>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, given: &Given, place: Place<'_>,
        cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        let pack = crate::context::render(&given.pack);
        let question = given.replayed(ask.question);
        let with_pack = format!("{pack}\n\n{question}");
        let started = Ask { question: &with_pack, ..ask };
        let mut outcome = match Cli::of(agent.kind) {
            Some(cli) => {
                let launch = cli::Launch { cli, program: agent.program().unwrap_or_default(), relay: place.relay, root: place.root,
                    model: agent.model.as_deref(), key: key.as_deref(), timeout: cli::TIMEOUT };
                if cli.converses() { return self.0.ask(&agent.id, &launch, toolbox, ask, given, cancel, progress); }
                cli::ask(&launch, toolbox, started, cancel, progress)
            }
            None => {
                let Some(endpoint) = Endpoint::new(agent, key) else {
                    let e = Error { failure: Failure::Program, message: format!("{}: give the endpoint's base URL and model in AI Agents…", agent.id) };
                    return Outcome::ended(Ending::Failed(e));
                };
                if explores(agent) { run::explore(&endpoint, toolbox, started, cancel, progress) }
                else { run::guided(&endpoint, toolbox, Ask { question: &question, ..ask }, &pack, cancel, progress) }
            }
        };
        outcome.unsent = given.left_out.len();
        outcome
    }
}

/// How many tokens of Context Pack `agent` is given: half its context window and half its per-question limit, and
/// no more than a command line holds for a command-line agent.
pub fn budget(agent: &Agent) -> usize {
    let budget = crate::context::budget(agent.context, Some(agent.max_question_tokens));
    if agent.kind.is_cli() { budget.min(CLI_BUDGET) } else { budget }
}

/// Whether `agent` reads the project itself with Lenz's tools. A guided one has only the Context Pack, so it alone is
/// sent the instruction files and the repository map: for the others they are read again on every turn, unasked.
pub fn explores(agent: &Agent) -> bool { agent.kind.is_cli() || agent.mode.unwrap_or(Mode::Explore) == Mode::Explore }

/// The run's limits for `agent`.
pub fn limits(agent: &Agent) -> Limits { Limits::new(agent.max_question_tokens) }

/// What every Lineage question tells the Agent.
pub const LINEAGE_SYSTEM: &str = "\
You trace values through code for Lenz, a code editor. Lenz shows your answer as a graph the user steps through, \
each step anchored to the lines where it happens, so every anchor must name real lines of the project.

Read the code you need with Lenz's tools: they are read-only and see the project as the editor has it. Follow the \
value through assignments, calls (the argument passed and the parameter that receives it), returns, fields, \
collections and string-keyed links such as event names. Stop at where the value enters the program (a literal, a \
request parameter, the environment, configuration, a database, a file, the network, user input, the clock or \
randomness) or, for where a value goes, where it is stored, sent or shown.

Give each step an example value, as the language would print it, consistent from step to step: if a step computes \
`total = price * qty` from 12 and 3, its value is 36. These values illustrate; say nothing you have not read.

Keep it small: the steps that matter, one node per place the value changes or moves, at most 60. When a step \
repeats in a loop, give it once and say so. Then call submit_lineage once with the whole graph. If Lenz refuses \
it, fix what it lists and submit again.";

/// The question's text: what the user asked about and how to narrow it.
pub fn lineage_question(question: &Question, label: &str, filter: Option<Filter>) -> String {
    let at = &question.at;
    let lines = if at.start == at.end { format!("line {}", at.start) } else { format!("lines {}–{}", at.start, at.end) };
    let name = at.symbol.as_deref().unwrap_or(label);
    let mut text = match question.direction {
        Direction::CameFrom => format!("Where did the value of `{name}` at {lines} of {} come from? Trace it back to where it enters the program. \
            The focus node is `{name}` at {lines} of {}; every other step leads to it.", at.file, at.file),
        Direction::GoesTo => format!("Where does the value of `{name}` at {lines} of {} go? Trace it forward to where it ends up. \
            The focus node is `{name}` at {lines} of {}; every other step follows from it.", at.file, at.file),
    };
    match filter {
        Some(Filter::WhyNil) => text.push_str(" Keep only the paths along which it can be nil, null, None or undefined there, \
            and say in each step's explanation how it becomes or stays empty."),
        Some(Filter::WritesBefore) => text.push_str(" Keep only the writes that happen before that line runs; leave out reads and later writes."),
        None => {}
    }
    text
}

const CHAT_SYSTEM: &str = "\
You answer a developer's questions about their project in Lenz, a code editor, and propose changes to its code when \
they ask for one. You cannot run a command or reach the network, and you say so when asked to.

The question names the files, folders and lines the user attached, without their code unless it is shown above the \
question. Read what the answer depends on, there and elsewhere in the project, with Lenz's tools: they see \
the project as the editor has it, unsaved edits included. Lines the user attached are what the question is \
about, so read them first; a file open in the editor is only where the user is, and may not matter. Say only what you \
have read; when you do not know, say what you would read next.

Answer in Markdown: the answer first, in plain short sentences, then the reasoning that supports it. Name code by \
its path and line, like `src/cart.ts:12`.

Only when the user asks for a change, make it with propose_change: read the lines first, change no more than was asked, \
and leave the code working once every change is applied. Lenz shows the user each change, to apply or undo, so say in \
the answer what you changed and why without repeating the code, and do not say that it is saved, run or tested. What \
propose_change cannot do, such as a new file, goes in the answer: the code in a fenced block with the file's path above \
it. So does every change when you do not have that tool.

The conversation may hold a Lineage (the steps a value went through) or a Sketch (a method retold for one case) that \
Lenz showed the user. A question about a step, a line or a value there is about those. Their values illustrate unless \
they say recorded, and the code decides where it disagrees with them: read it before you rely on them.

Then call submit_answer once, with the answer and the lines it rests on as cites. The user sees only what you \
submit, so write nothing outside the call. If Lenz refuses it, fix what it lists and submit again.";

/// What an Agent with Lenz's tools is told besides.
const CHAT_DRAWS: &str = "When the user asks for a diagram or a canvas, or to see how code works, draw it with draw_canvas before you answer.";

/// What every chat question tells `agent`.
pub fn chat_system(agent: &Agent) -> String { if explores(agent) { format!("{CHAT_SYSTEM}\n\n{CHAT_DRAWS}") } else { CHAT_SYSTEM.into() } }

/// An earlier part of the conversation, as the next question replays it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said<'a> {
    /// A question and its number in the chat; without an answer when it failed or was cancelled. `drew`: a line for
    /// each canvas the Agent drew for it.
    Turn { number: u64, question: &'a str, answer: Option<&'a str>, drew: Vec<String> },
    /// A Lineage or a Sketch shown there, in words: a row saying which, then a row for each step or line.
    Shown(String),
}

/// The earlier turns that fit `budget` tokens (the newest kept, the oldest dropped), for the chat's turn `number`. A
/// Lineage or Sketch too long for what is left goes with its first rows.
pub fn chat_given(conversation: u64, number: u64, earlier: &[Said<'_>], budget: usize) -> Given {
    let mut kept: Vec<Earlier> = Vec::new();
    let mut used = 0;
    let shown = |text: &str| format!("Lenz showed the user a {text}");
    for said in earlier.iter().rev() {
        let (key, text) = match said {
            Said::Turn { number, question, answer, drew } => {
                let drew: String = drew.iter().map(|line| format!("\n{line}")).collect();
                (Some(live::turn_key(*number)), format!("User: {}\nYou: {}{drew}", question.trim(), answer.map_or("(no answer)", str::trim)))
            }
            // Told again once it says something else: another step selected, recorded values.
            Said::Shown(text) => match shortened(text, budget.saturating_sub(used + 2)) { Some(text) => (None, shown(&text)), None => break },
        };
        used += crate::context::tokens(&text) + 2;
        if used > budget { break; }
        kept.push(Earlier { key: key.unwrap_or_else(|| live::key(&text)), text });
    }
    kept.reverse();
    let left_out = earlier[..earlier.len() - kept.len()].iter().map(|said| match said {
        Said::Turn { number, .. } => live::turn_key(*number),
        Said::Shown(text) => live::key(&shown(text)),
    }).collect();
    Given { conversation, left_out, earlier: kept, turn: Some(number), pack: Vec::new() }
}

/// The chat question's text: what the user attached, and the message.
pub fn chat_question(attached: &[String], message: &str) -> String {
    let mut text = String::new();
    if !attached.is_empty() {
        text.push_str("The user attached:\n");
        for line in attached { text.push_str("- "); text.push_str(line); text.push('\n'); }
        text.push('\n');
    }
    text.push_str("The user asks:\n");
    text.push_str(message.trim());
    text
}

/// The first rows of `text` that fit `budget` tokens with what introduces them, saying so when some do not; None when
/// not even one step or line does.
fn shortened(text: &str, budget: usize) -> Option<String> {
    const LEAD: usize = 12;
    if crate::context::tokens(text) + LEAD <= budget { return Some(text.to_owned()); }
    let rows: Vec<&str> = text.lines().collect();
    let mut out = String::new();
    for (n, row) in rows.iter().enumerate() {
        let cut = format!("{out}{row}\n({} more rows did not fit)", rows.len() - n - 1);
        if crate::context::tokens(&cut) + LEAD > budget { return (n > 1).then(|| format!("{out}({} more rows did not fit)", rows.len() - n)); }
        out.push_str(row);
        out.push('\n');
    }
    Some(out)
}

/// What every Sketch question tells the Agent.
pub const SKETCH_SYSTEM: &str = "\
You retell code for Lenz, a code editor. Lenz shows your Sketch beside the original method (or class): a few plain \
lines that say what it does for one Case, a chosen value of one of its parameters or of the object's state. Each line \
names its origins, the lines it retells, so every origin must name real lines inside the method or class asked about.

Read the method, and what it calls when that matters for the Case, with Lenz's tools: they are read-only and see \
the project as the editor has it. Keep only what runs for the Case: drop branches that cannot be taken, inline small \
helpers, name values plainly. Write short lines of plain code or pseudo-code in the method's language, in order, at \
most 80. List in faded the method's lines that cannot run for the Case, and no line you retell.

Give each line the value it produces for one illustrative example of the Case, as the language would print it, \
consistent from line to line. These values illustrate; say nothing you have not read. Then call submit_sketch once \
with the whole Sketch. If Lenz refuses it, fix what it lists and submit again.";

/// The Sketch question's text: the method, its lines and the Case.
pub fn sketch_question(unit: &Anchor, label: &str, case: &Case) -> String {
    let name = unit.symbol.as_deref().unwrap_or(label);
    format!("Sketch `{name}`, lines {}–{} of {}, for the Case `{} = {}`: retell what it does when `{}` is `{}`. \
        Origins are line numbers of {} within lines {}–{}.",
        unit.start, unit.end, unit.file, case.subject, case.value, case.subject, case.value, unit.file, unit.start, unit.end)
}

/// The question for a Sketch of a whole class (a module, a Bash file) in one state: the class, its lines and the state.
pub fn class_sketch_question(unit: &Anchor, label: &str, case: &Case) -> String {
    let name = unit.symbol.as_deref().unwrap_or(label);
    format!("Sketch the class `{name}`, lines {}–{} of {}, for the state `{} = {}`: retell what each of its methods does \
        when the object's `{}` is `{}`. Group the lines by method, in the class's order: start each method with one line \
        naming it (its signature, shortened), whose origin is its first line, then its retold lines. Leave out the methods \
        that cannot run or change nothing in this state, and list their lines in faded. Origins are line numbers of {} \
        within lines {}–{}.",
        unit.start, unit.end, unit.file, case.subject, case.value, case.subject, case.value, unit.file, unit.start, unit.end)
}

/// What every Recording question tells the Agent.
pub const RECORDING_SYSTEM: &str = "\
You write a Recording driver for Lenz, a code editor. Lenz shows the steps of a value's Lineage with example values; \
a Recording replaces those examples with values observed in one real run. Your driver sets up one realistic example, \
calls the code so that the steps run, and observes each step's value where the recipe below says how.

Read the steps and the code around them with Lenz's tools: they are read-only. At each step, the driver (or the \
recipe's helper, when the recipe gives one) appends one line of JSON to the file named by the LENZ_PROBE_FILE environment variable: {\"anchor\": \"file:line\", \"name\": \
\"qty\", \"value\": <the value as the language would print it>, \"hit\": <1 for the first time the line runs, then 2, \
3, ...>}. Use the step's file and line as given. Do not print secrets, open network connections, write outside the \
probe file or change data; the user reads your summary and the plan before anything runs.

Follow the recipe: it says how the driver runs and how it observes values. Then call submit_recording once with the \
driver. If Lenz refuses it, fix what it lists and submit again. If the steps cannot run under the recipe's command at \
all (they need a browser, a device or a service only production has), call submit_recording with not_recordable \
saying why in one sentence, and no driver.";

/// One step a Recording should observe: where it is, its name and the example value the Lineage gave it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingStep {
    pub file: String,
    pub line: u32,
    pub name: String,
    pub example: Option<String>,
}

/// The Recording question's text: the recipe's language, command and instructions, and the steps to observe.
pub fn recording_question(language: &str, command: &str, instructions: &str, steps: &[RecordingStep]) -> String {
    let mut text = format!("Write a {language} Recording driver. Lenz runs it as `{command}`, from the project folder.\n\nRecipe:\n{instructions}\n\nSteps to observe:\n");
    for (i, step) in steps.iter().enumerate() {
        let example = step.example.as_deref().map(|e| format!(" (the Lineage's example: {e})")).unwrap_or_default();
        text.push_str(&format!("{}. {}:{} `{}`{example}\n", i + 1, step.file, step.line, step.name));
    }
    text
}

#[cfg(test)]
mod tests;
