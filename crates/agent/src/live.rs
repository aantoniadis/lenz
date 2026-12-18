//! The live conversations with command-line agents: one running process per conversation of the chat and Agent, asked
//! question after question, so what it has read stays in its context and a follow-up sends only what is new. Every
//! feature (Lineage, Sketch, Recording, chat) asks in the conversation it was started from; a second question there
//! waits for the first, and other conversations go on beside it. A process starts at its first question and ends with
//! [`Conversations::end`] or [`Conversations::close`], after [`IDLE`] without a question, once it holds
//! [`MAX_CONTEXT`] tokens, or when it rested longest and [`MOST`] others run: the next question then starts a new one,
//! with the earlier turns as text.
use std::collections::{BTreeMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use crate::cli::{Launch, Process, Resting};
use crate::context::{Part, PartKind};
use crate::endpoint::Failure;
use crate::result::Snapshot;
use crate::run::{Ask, Ending, Outcome, Progress};
use crate::tools::{Cancel, Toolbox};

/// An idle conversation ends after this long: the model's cache of it has expired by then, so continuing would cost
/// as much as starting over.
const IDLE: Duration = Duration::from_secs(60 * 60);
/// A conversation this long is not continued: every turn reads all of it again.
const MAX_CONTEXT: u64 = 100_000;
/// The processes that run at once, resting ones included: each takes 150 MB or more.
const MOST: usize = 4;
/// How often a waiting question looks whether it was cancelled.
const POLL: Duration = Duration::from_millis(50);

/// What a conversation tells the agent once, whatever is asked in it. Each question brings its own instructions, so
/// this and the tools never change and the model's cache of them keeps.
const SYSTEM: &str = "\
You work inside Lenz, a code editor, in one running conversation with a developer. Each message is one question: it \
says how to answer it, gives what Lenz gathered for it, and ends with what is asked. Lenz's tools are read-only and \
see the project as the editor has it. Use what you already read in this conversation instead of reading it again, \
unless Lenz says that the file changed. The submit tools belong to different kinds of question: finish each question \
with the one it names.";

/// What goes with a question. A conversation is sent only what it was not given before.
#[derive(Clone, Debug, Default)]
pub struct Given {
    /// Which of the chat's conversations the question belongs to.
    pub conversation: u64,
    /// The Context Pack.
    pub pack: Vec<Part>,
    /// What was said and shown before this question, oldest first.
    pub earlier: Vec<Earlier>,
    /// The keys of the older turns that did not fit.
    pub left_out: Vec<u64>,
    /// A chat question's own number, by which the next ones name it in `earlier`.
    pub turn: Option<u64>,
}

/// An earlier turn or result, as a new conversation is told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Earlier {
    /// Tells whether a conversation already holds it.
    pub key: u64,
    pub text: String,
}

impl Given {
    /// The earlier turns, introduced; empty without any.
    fn told<'a>(&self, earlier: impl Iterator<Item = &'a Earlier>) -> String {
        let told: Vec<&str> = earlier.map(|e| e.text.as_str()).collect();
        if told.is_empty() { return String::new(); }
        let head = if self.left_out.is_empty() { "The conversation so far, oldest first:" } else { "The latest turns of the conversation so far, oldest first:" };
        format!("{head}\n\n{}\n\n", told.join("\n\n"))
    }

    /// `question` with every earlier turn before it, for an Agent that keeps no conversation.
    pub fn replayed(&self, question: &str) -> String { format!("{}{question}", self.told(self.earlier.iter())) }
}

/// The key of a chat's turn `number`, in [`Earlier::key`].
pub(crate) fn turn_key(number: u64) -> u64 { key(&("turn", number)) }

pub(crate) fn key(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

/// Whose process it is: the conversation, the Agent and every setting it started with.
#[derive(Clone, PartialEq, Eq)]
struct Who {
    conversation: u64,
    agent: String,
    settings: (String, Option<String>, Option<String>, PathBuf, PathBuf),
}

impl Who {
    fn of(conversation: u64, agent: &str, launch: &Launch<'_>) -> Who {
        let owned = |text: Option<&str>| text.map(str::to_owned);
        Who { conversation, agent: agent.to_owned(), settings: (launch.program.to_owned(), owned(launch.model), owned(launch.key), launch.root.into(), launch.relay.into()) }
    }
}

/// What a conversation holds already.
#[derive(Default)]
struct Memory {
    /// What it was given, by key.
    given: HashSet<u64>,
    /// The key of each file it was given or read lines of, as that file was then; none once it left the project.
    files: BTreeMap<String, Option<u64>>,
}

impl Memory {
    /// The message that asks `ask`: what this conversation was not given yet, then the question.
    fn message(&mut self, ask: Ask<'_>, given: &Given, submit: &str, snapshot: &dyn Snapshot) -> String {
        let (mut parts, mut had) = (Vec::new(), Vec::new());
        parts.extend(self.changes(snapshot));
        let how = format!("how to answer with {submit}");
        let pack = given.pack.iter().filter(|p| p.kind != PartKind::Question && !p.text.is_empty()).map(|p| (p.label.as_str(), p.text.as_str()));
        for (label, text) in [(how.as_str(), ask.system)].into_iter().chain(pack) {
            if self.given.insert(key(&text)) { parts.push(text.to_owned()); } else { had.push(label); }
        }
        if !had.is_empty() { parts.push(format!("You were given these earlier in this conversation, and they have not changed: {}.", had.join(", "))); }
        let earlier: Vec<&Earlier> = given.earlier.iter().filter(|e| self.given.insert(e.key)).collect();
        if let Some(turn) = given.turn { self.given.insert(turn_key(turn)); }
        for file in given.pack.iter().filter_map(|p| p.file.as_ref()) { self.files.insert(file.clone(), snapshot.text(file).map(|text| key(&text))); }
        parts.push(format!("{}{}\n\nFinish with {submit}.", given.told(earlier.into_iter()), ask.question));
        parts.join("\n\n")
    }

    /// What happened since to the files it knows, said once.
    fn changes(&mut self, snapshot: &dyn Snapshot) -> Option<String> {
        let (mut changed, mut gone) = (Vec::new(), Vec::new());
        for (file, known) in &mut self.files {
            let now = snapshot.text(file).map(|text| key(&text));
            if now == *known { continue; }
            *known = now;
            if now.is_some() { changed.push(file.as_str()); } else { gone.push(file.as_str()); }
        }
        let mut said = Vec::new();
        if !changed.is_empty() { said.push(format!("Changed since you read them: {}. Code below is current; read anything else of them again before you rely on it.", changed.join(", "))); }
        if !gone.is_empty() { said.push(format!("No longer in the project: {}.", gone.join(", "))); }
        (!said.is_empty()).then(|| said.join("\n"))
    }
}

enum Slot {
    /// A question is being asked in it; `over`: its conversation ended meanwhile, and it ends with the question.
    Asking { over: bool },
    Resting { process: Resting, memory: Memory, since: SystemTime },
}

/// The running processes, at most one for each conversation and Agent.
pub struct Conversations {
    /// Those that rest are in the order they went to rest.
    slots: Mutex<Vec<(Who, Slot)>>,
    freed: Condvar,
    idle: Duration,
    context: u64,
    most: usize,
}

impl Default for Conversations {
    fn default() -> Self { Conversations { slots: Mutex::default(), freed: Condvar::new(), idle: IDLE, context: MAX_CONTEXT, most: MOST } }
}

impl Conversations {
    fn lock(&self) -> MutexGuard<'_, Vec<(Who, Slot)>> { self.slots.lock().unwrap_or_else(PoisonError::into_inner) }

    /// Ends every conversation without waiting for it; one with a question running ends after that question.
    pub fn close(&self) { self.finish(|_| true); }

    /// Ends one conversation the same way.
    pub fn end(&self, conversation: u64) { self.finish(|who| who.conversation == conversation); }

    fn finish(&self, which: impl Fn(&Who) -> bool) {
        self.lock().retain_mut(|(who, slot)| match slot {
            Slot::Asking { over } => { *over |= which(who); true }
            Slot::Resting { .. } => !which(who),
        });
        // A question may wait for room.
        self.freed.notify_all();
    }

    /// Asks `agent` in the conversation `given` names, starting a process when none runs for it.
    #[allow(clippy::too_many_arguments, reason = "one question's parts")]
    pub fn ask(&self, agent: &str, launch: &Launch<'_>, toolbox: &mut Toolbox<'_>, ask: Ask<'_>, given: &Given, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        let Some(mut turn) = self.turn(Who::of(given.conversation, agent, launch), cancel, progress) else { return Outcome::ended(Ending::Cancelled) };
        let submit = toolbox.task.submit().name();
        loop {
            let continued = turn.live.is_some();
            let (process, memory) = match &mut turn.live {
                Some(live) => live,
                none => match Process::start(launch, Ask { system: SYSTEM, ..ask }) {
                    Ok(process) => none.insert((process, Memory::default())),
                    Err(e) => return Outcome::ended(Ending::Failed(e)),
                },
            };
            let message = memory.message(ask, given, submit, toolbox.snapshot);
            let mut outcome = process.ask(&message, ask.limits, launch.timeout, toolbox, cancel, progress);
            memory.files.extend(toolbox.read().iter().map(|(file, text)| (file.clone(), text.as_ref().map(key))));
            // The process went away between questions, or lost Lenz's tools: ask in a new one.
            let lost = matches!(&outcome.ending, Ending::Failed(e) if e.failure == Failure::Program) && outcome.usage.total() == 0 && !process.reusable();
            if continued && lost { turn.live = None; continue; }
            outcome.unsent = given.left_out.iter().filter(|key| !memory.given.contains(key)).count();
            return outcome;
        }
    }

    /// This question's turn in `who`'s conversation, once the question before it is done and there is room for its
    /// process. None when cancelled first.
    fn turn(&self, who: Who, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Option<Turn<'_>> {
        let mut told = false;
        let mut slots = self.lock();
        let found = loop {
            if cancel.is_cancelled() { return None; }
            // Its Agent's settings changed: the processes that started with the old ones are over, whatever conversation
            // they are in.
            slots.retain(|(other, slot)| matches!(slot, Slot::Asking { .. }) || other.agent != who.agent || other.settings == who.settings);
            match slots.iter_mut().find(|(other, _)| *other == who) {
                Some((_, slot @ Slot::Resting { .. })) => break Some(std::mem::replace(slot, Slot::Asking { over: false })),
                Some((_, Slot::Asking { .. })) => {}
                None => {
                    if slots.len() >= self.most && let Some(longest) = slots.iter().position(|(_, slot)| matches!(slot, Slot::Resting { .. })) { slots.remove(longest); }
                    if slots.len() < self.most { slots.push((who.clone(), Slot::Asking { over: false })); break None; }
                }
            }
            if told { slots = self.freed.wait_timeout(slots, POLL).unwrap_or_else(PoisonError::into_inner).0; continue; }
            // Not under the lock: the receiver may be closing the conversations.
            drop(slots);
            progress(Progress::Waiting);
            told = true;
            slots = self.lock();
        };
        drop(slots);
        let mut turn = Turn { of: self, who, live: None };
        if let Some(Slot::Resting { process, memory, since }) = found {
            // The clock that ends an idle process stops while the computer sleeps; this one does not.
            let expired = since.elapsed().is_ok_and(|idle| idle > self.idle);
            turn.live = (!expired).then(|| process.wake()).flatten().filter(|p| p.context() < self.context).map(|p| (p, memory));
        }
        Some(turn)
    }
}

/// A question's hold on its conversation; dropped, the conversation rests for the next question, or ends.
struct Turn<'a> {
    of: &'a Conversations,
    who: Who,
    live: Option<(Process, Memory)>,
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let resting = self.live.take().and_then(|(mut process, memory)| {
            if !process.reusable() { return None; }
            Some(Slot::Resting { process: process.rest(self.of.idle)?, memory, since: SystemTime::now() })
        });
        let mut slots = self.of.lock();
        let over = slots.iter().position(|(who, _)| *who == self.who).is_none_or(|at| matches!(slots.remove(at).1, Slot::Asking { over: true }));
        if let Some(resting) = resting && !over { slots.push((self.who.clone(), resting)); }
        drop(slots);
        self.of.freed.notify_all();
    }
}

#[cfg(test)]
mod tests;
