//! One question to the Agent the project's rules chose, whatever its kind: a command-line agent headless with Lenz's
//! tools ([`crate::cli`]), or an endpoint in Lenz's own loop, exploring with the tools or guided by the Context Pack
//! ([`crate::run`]). The Lineage and Sketch questions' instructions and text are here too, so both adapters ask alike.
//! Blocking: call it on background work.
use std::path::Path;

use crate::cli::{self, Cli};
use crate::config::{Agent, Mode};
use crate::endpoint::{Endpoint, Error, Failure, Usage};
use crate::result::Anchor;
use crate::result::lineage::{Direction, Question};
use crate::result::sketch::Case;
use crate::run::{self, Ask, Ending, Limits, Outcome, Progress};
use crate::tools::{Cancel, Toolbox};

/// The most Context Pack a command-line agent is given: its question goes on a command line.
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
    /// Runs `ask` with `agent` (and its stored `key`, if any) through `toolbox`. `pack` is the Context Pack Lenz
    /// gathered: a guided run answers from it alone, the others start from it.
    #[allow(clippy::too_many_arguments, reason = "one run's parts, each needed by some kind of Agent")]
    fn run(&self, agent: &Agent, key: Option<String>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, pack: &str, place: Place<'_>,
        cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome;
}

/// The Agents in `agents.toml`.
pub struct Agents;

impl Runner for Agents {
    fn run(&self, agent: &Agent, key: Option<String>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, pack: &str, place: Place<'_>,
        cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        let with_pack = format!("{pack}\n\n{}", ask.question);
        let started = Ask { question: &with_pack, ..ask };
        match Cli::of(agent.kind) {
            Some(cli) => {
                let launch = cli::Launch { cli, program: agent.program().unwrap_or_default(), relay: place.relay, root: place.root,
                    model: agent.model.as_deref(), key: key.as_deref(), timeout: cli::TIMEOUT };
                cli::ask(&launch, toolbox, started, cancel, progress)
            }
            None => {
                let Some(endpoint) = Endpoint::new(agent, key) else {
                    let e = Error { failure: Failure::Program, message: format!("{}: give the endpoint's base URL and model in AI Agents…", agent.id) };
                    return Outcome { ending: Ending::Failed(e), usage: Usage::default(), turns: 0, partial: None };
                };
                match agent.mode.unwrap_or(Mode::Explore) {
                    Mode::Explore => run::explore(&endpoint, toolbox, started, cancel, progress),
                    Mode::Guided => run::guided(&endpoint, toolbox, ask, pack, cancel, progress),
                }
            }
        }
    }
}

/// How many tokens of Context Pack `agent` is given: half its context window and half its per-question limit, and
/// no more than a command line holds for a command-line agent.
pub fn budget(agent: &Agent) -> usize {
    let budget = crate::context::budget(agent.context, Some(agent.max_question_tokens));
    if agent.kind.is_cli() { budget.min(CLI_BUDGET) } else { budget }
}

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

/// What every Sketch question tells the Agent.
pub const SKETCH_SYSTEM: &str = "\
You retell code for Lenz, a code editor. Lenz shows your Sketch beside the original method: a few plain lines that \
say what the method does for one Case, a chosen value of one of its parameters or of the object's state. Each line \
names its origins, the method's lines it retells, so every origin must name real lines inside the method.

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

#[cfg(test)]
mod tests;
