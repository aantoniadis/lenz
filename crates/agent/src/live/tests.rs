#![cfg(unix)]
use std::path::Path;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use serde_json::Value;

use super::*;
use crate::cli::Cli;
use crate::context::Fit;
use crate::result::lineage::NoEvidence;
use crate::result::tests::Files;
use crate::run::Limits;
use crate::run::tests::{Reader, files};
use crate::tools::Task;

/// A `claude` that is this test binary playing a conversation (`cli::tests::converse`), and the log it keeps.
struct Fake {
    folder: tempfile::TempDir,
    program: String,
}

impl Fake {
    fn new() -> Fake {
        let folder = tempfile::tempdir().unwrap();
        let (text, program) = (folder.path().join("text"), folder.path().join("claude"));
        std::fs::write(&text, format!("#!/bin/sh\nif [ \"$1\" = --version ]; then echo '2.1.351 (Claude Code)'; exit; fi\n\
            LENZ_FAKE_ARGS=\"$*\" LENZ_FAKE_CLI=conversation LENZ_FAKE_LOG='{}' exec '{}' --exact cli::tests::fake_cli --nocapture --test-threads=1 --quiet\n",
            folder.path().join("log").display(), std::env::current_exe().unwrap().display())).unwrap();
        // Another program writes it: a test forking meanwhile would hold our own file open, and it could not start.
        assert!(Command::new("install").args(["-m", "755"]).args([&text, &program]).status().unwrap().success());
        Fake { program: program.to_string_lossy().into_owned(), folder }
    }

    fn ask(&self, conversations: &Conversations, question: &str, given: &Given, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        self.ask_as(None, &files(), conversations, question, given, cancel, progress)
    }

    #[allow(clippy::too_many_arguments, reason = "a test's question, all of it")]
    fn ask_as(&self, model: Option<&str>, files: &Files, conversations: &Conversations, question: &str, given: &Given, cancel: &Cancel, progress: &mut dyn FnMut(Progress)) -> Outcome {
        let mut toolbox = Toolbox::new(Task::Chat { last_attempt: false }, &Reader, files, &NoEvidence);
        let launch = Launch { cli: Cli::Claude, program: &self.program, relay: Path::new("/nowhere/lenz-code"), root: self.folder.path(), model, key: None,
            timeout: Duration::from_secs(20) };
        let ask = Ask { system: "RULES", question, limits: Limits::new(1_000_000) };
        conversations.ask("claude", &launch, &mut toolbox, ask, given, cancel, progress)
    }

    fn plain(&self, conversations: &Conversations, question: &str) -> Outcome {
        self.ask(conversations, question, &Given::default(), &Cancel::default(), &mut |_| {})
    }

    fn log(&self) -> Vec<Value> {
        std::fs::read_to_string(self.folder.path().join("log")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    fn asked(&self) -> Vec<String> { self.log().iter().filter_map(|l| l["asked"].as_str().map(str::to_owned)).collect() }

    fn count(&self, what: &str) -> usize { self.log().iter().filter(|l| !l[what].is_null()).count() }

    /// Waits for `count` processes to have ended because their input closed.
    fn ended(&self, count: usize) {
        let started = Instant::now();
        while self.count("end") < count { assert!(started.elapsed() < Duration::from_secs(10), "{:?}", self.log()); thread::sleep(Duration::from_millis(10)); }
    }
}

fn part(label: &str, text: &str) -> Part { Part { kind: PartKind::Target, label: label.into(), text: text.into(), fit: Fit::Whole, file: label.split(' ').next().map(str::to_owned) } }

fn answered(outcome: &Outcome) -> bool { matches!(outcome.ending, Ending::Submitted(_)) }

#[test]
fn a_follow_up_goes_to_the_same_process_with_only_what_it_was_not_given() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let turn = |number: u64, text: &str| Earlier { key: turn_key(number), text: text.into() };
    let first = Given { pack: vec![part("cart.rb lines 1–9", "def add")], earlier: vec![turn(1, "User: hello")], turn: Some(2), left_out: vec![], ..Given::default() };
    let outcome = fake.ask(&conversations, "What is a cart?", &first, &Cancel::default(), &mut |_| {});
    assert!(answered(&outcome), "{outcome:?}");
    let second = Given { pack: vec![part("cart.rb lines 1–9", "def add"), part("order.rb lines 2–3", "def total")], turn: Some(4), left_out: vec![], conversation: 0,
        earlier: vec![turn(1, "User: hello"), turn(2, "User: What is a cart?"), Earlier { key: key(&"a Lineage"), text: "a Lineage".into() }] };
    let again = fake.ask(&conversations, "And an order?", &second, &Cancel::default(), &mut |_| {});
    assert!(answered(&again) && fake.count("start") == 1, "{again:?}");
    // The process reports its whole cost and each question's own tokens.
    for outcome in [&outcome, &again] {
        assert_eq!((outcome.usage.total(), outcome.turns), (1050, 1));
        assert!((outcome.usage.cost.unwrap() - 0.01).abs() < 1e-9, "{:?}", outcome.usage);
    }
    assert_eq!(fake.log()[0]["start"], 25, "it lists every submit tool");
    assert_eq!((fake.count("start"), fake.count("end")), (1, 0));
    assert!(fake.log().iter().filter_map(|l| l["wrong"].as_str()).all(|w| w.contains("finish this one with submit_answer")));
    assert_eq!(fake.asked(), ["RULES\n\ndef add\n\nThe conversation so far, oldest first:\n\nUser: hello\n\nWhat is a cart?\n\nFinish with submit_answer.",
        "def total\n\nYou were given these earlier in this conversation, and they have not changed: how to answer with submit_answer, cart.rb lines 1–9.\n\n\
The conversation so far, oldest first:\n\na Lineage\n\nAnd an order?\n\nFinish with submit_answer."]);
}

#[test]
fn the_turns_that_did_not_fit_count_as_unsent_until_the_conversation_holds_them() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let ask = |given: Given| fake.ask(&conversations, "And?", &given, &Cancel::default(), &mut |_| {}).unsent;
    assert_eq!(ask(Given { turn: Some(1), ..Given::default() }), 0);
    // The conversation heard turn 1 itself; it never got turn 7, asked of another Agent.
    assert_eq!(ask(Given { left_out: vec![turn_key(1)], turn: Some(2), ..Given::default() }), 0);
    assert_eq!(ask(Given { left_out: vec![turn_key(1), turn_key(7)], turn: Some(8), ..Given::default() }), 1);
    conversations.close();
    let after = || Given { left_out: vec![turn_key(1), turn_key(2)], turn: Some(9), ..Given::default() };
    assert_eq!(ask(after()), 2, "a new conversation got neither");
    assert_eq!(ask(Given { turn: Some(10), ..after() }), 2, "nor does it have them at its second question");
}

#[test]
fn a_file_that_changed_since_it_was_read_is_named_with_the_next_question() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let ask = |files: &[(&str, &str)], question: &str, given: &Given| {
        assert!(answered(&fake.ask_as(None, &Files::new(files), &conversations, question, given, &Cancel::default(), &mut |_| {})));
        let asked = fake.asked().pop().unwrap();
        asked.lines().find(|l| l.contains("shipping.py") || l.contains("cart.rb")).unwrap_or_default().to_owned()
    };
    let (shipping, cart) = (("shop/shipping.py", "def cost(speed):\n    return 0\n"), ("cart.rb", "class Cart\nend\n"));
    // One file goes with the question, the agent reads the other.
    ask(&[shipping, cart], "READ", &Given { pack: vec![part("cart.rb lines 1–1", "class Cart")], ..Given::default() });
    assert_eq!(ask(&[shipping, cart], "Nothing changed?", &Given::default()), "");
    let edited = ("shop/shipping.py", "def cost(speed):\n    return 1\n");
    assert_eq!(ask(&[edited, cart], "And now?", &Given::default()), "Changed since you read them: shop/shipping.py. Code below is current; read anything else of them again before you rely on it.");
    assert_eq!(ask(&[edited, cart], "And now?", &Given::default()), "", "it was told once");
    assert_eq!(ask(&[edited], "And now?", &Given::default()), "No longer in the project: cart.rb.");
    assert_eq!(ask(&[shipping, cart], "And now?", &Given::default()), "Changed since you read them: cart.rb, shop/shipping.py. Code below is current; read anything else of them again before you rely on it.");
}

#[test]
fn cancelling_stops_the_question_and_keeps_the_conversation() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let cancel = Cancel::default();
    let started = Instant::now();
    let outcome = fake.ask(&conversations, "WAIT", &Given::default(), &cancel, &mut |p| if matches!(p, Progress::Text(_)) { cancel.cancel() });
    assert_eq!(outcome.ending, Ending::Cancelled);
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    assert_eq!(outcome.usage.total(), 1010, "its messages are counted though its result counts none");
    let next = fake.plain(&conversations, "And now?");
    assert!(answered(&next), "{next:?}");
    assert_eq!(fake.count("start"), 1);
}

#[test]
fn a_process_that_ignores_the_interrupts_is_ended_and_the_next_question_starts_over() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let cancel = Cancel::default();
    let given = Given { pack: vec![part("cart.rb lines 1–9", "def add")], ..Given::default() };
    let outcome = fake.ask(&conversations, "DEAF", &given, &cancel, &mut |p| if matches!(p, Progress::Text(_)) { cancel.cancel() });
    assert_eq!(outcome.ending, Ending::Cancelled);
    let next = fake.ask(&conversations, "And now?", &given, &Cancel::default(), &mut |_| {});
    assert!(answered(&next), "{next:?}");
    assert_eq!(fake.count("start"), 2);
    assert!(fake.asked()[1].starts_with("RULES\n\ndef add\n\nAnd now?"), "{:?}", fake.asked());
}

#[test]
fn a_conversation_that_died_or_lost_lenz_tools_starts_over() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let outcome = fake.plain(&conversations, "DIE");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message.contains("it stopped (exit status: 9)")), "{outcome:?}");
    assert!(answered(&fake.plain(&conversations, "One")));
    assert_eq!(fake.count("start"), 2);
    // Its tools are gone when the next question starts: asked once more in a new one, which says why it fails too.
    let outcome = fake.plain(&conversations, "LOST");
    assert!(matches!(&outcome.ending, Ending::Failed(e) if e.message.contains("could not start Lenz's tools (failed)")), "{outcome:?}");
    assert_eq!(fake.count("start"), 3);
}

#[test]
fn a_long_or_an_idle_conversation_is_not_continued() {
    let fake = Fake::new();
    let conversations = Conversations { idle: Duration::from_millis(300), ..Conversations::default() };
    assert!(answered(&fake.plain(&conversations, "LONG")));
    assert!(answered(&fake.plain(&conversations, "One")));
    assert_eq!(fake.count("start"), 2, "it held 150,000 tokens");
    assert!(answered(&fake.plain(&conversations, "Two")));
    assert_eq!(fake.count("start"), 2);
    fake.ended(2);
    assert!(answered(&fake.plain(&conversations, "Three")));
    assert_eq!(fake.count("start"), 3);
}

#[test]
fn closing_ends_an_idle_conversation_at_once_and_a_busy_one_after_its_question() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    assert!(answered(&fake.plain(&conversations, "One")));
    let started = Instant::now();
    conversations.close();
    assert!(started.elapsed() < Duration::from_millis(100), "closing does not wait: {:?}", started.elapsed());
    fake.ended(1);
    let outcome = fake.ask(&conversations, "Two", &Given::default(), &Cancel::default(), &mut |p| if matches!(p, Progress::Text(_)) { conversations.close() });
    assert!(answered(&outcome), "{outcome:?}");
    fake.ended(2);
    assert!(answered(&fake.plain(&conversations, "Three")));
    assert_eq!(fake.count("start"), 3);
}

#[test]
fn a_second_question_waits_for_the_first_and_can_be_cancelled_while_it_waits() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let first = Cancel::default();
    let (asking, started) = mpsc::channel();
    thread::scope(|scope| {
        let running = scope.spawn(|| fake.ask(&conversations, "WAIT", &Given::default(), &first, &mut |p| if matches!(p, Progress::Text(_)) { asking.send(()).unwrap() }));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let cancel = Cancel::default();
        let outcome = fake.ask(&conversations, "Never asked", &Given::default(), &cancel, &mut |p| if p == Progress::Waiting { cancel.cancel() });
        assert_eq!(outcome.ending, Ending::Cancelled);
        let outcome = fake.ask(&conversations, "Asked", &Given::default(), &Cancel::default(), &mut |p| if p == Progress::Waiting { first.cancel() });
        assert!(answered(&outcome), "{outcome:?}");
        assert_eq!(running.join().unwrap().ending, Ending::Cancelled);
    });
    assert_eq!(fake.asked().len(), 2);
    assert_eq!(fake.count("start"), 1);
}

#[test]
fn another_model_starts_another_conversation_and_ends_the_one_before() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    assert!(answered(&fake.plain(&conversations, "One")));
    let other = fake.ask_as(Some("opus"), &files(), &conversations, "Two", &Given::default(), &Cancel::default(), &mut |_| {});
    assert!(answered(&other), "{other:?}");
    fake.ended(1);
    assert_eq!(fake.count("start"), 2);
}

/// What goes with a question of the chat's conversation `n`.
fn of(n: u64) -> Given { Given { conversation: n, ..Given::default() } }

#[test]
fn each_conversation_has_its_own_process_and_rests_beside_the_others() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let ask = |n: u64, question: &str| assert!(answered(&fake.ask(&conversations, question, &of(n), &Cancel::default(), &mut |_| {})));
    for (n, question) in [(1, "One"), (2, "Two"), (1, "One more"), (2, "Two more")] { ask(n, question); }
    assert_eq!((fake.count("start"), fake.count("end")), (2, 0), "both go on, whichever was asked last");
    assert!(fake.asked()[2].starts_with("You were given these earlier"), "{:?}", fake.asked());
    // One ends alone, at once while it rests and after its question while it is asked.
    conversations.end(1);
    fake.ended(1);
    ask(2, "Still there?");
    assert_eq!(fake.count("start"), 2);
    let outcome = fake.ask(&conversations, "Last", &of(2), &Cancel::default(), &mut |p| if matches!(p, Progress::Text(_)) { conversations.end(2) });
    assert!(answered(&outcome), "{outcome:?}");
    fake.ended(2);
    // Another model is another process for every conversation with that Agent.
    ask(3, "Three");
    assert!(answered(&fake.ask_as(Some("opus"), &files(), &conversations, "Four", &of(4), &Cancel::default(), &mut |_| {})));
    fake.ended(3);
}

#[test]
fn two_conversations_are_asked_at_the_same_time() {
    let (fake, conversations) = (Fake::new(), Conversations::default());
    let first = Cancel::default();
    let (asking, started) = mpsc::channel();
    thread::scope(|scope| {
        let running = scope.spawn(|| fake.ask(&conversations, "WAIT", &of(1), &first, &mut |p| if matches!(p, Progress::Text(_)) { asking.send(()).unwrap() }));
        started.recv_timeout(Duration::from_secs(10)).unwrap();
        let outcome = fake.ask(&conversations, "Meanwhile", &of(2), &Cancel::default(), &mut |p| assert_ne!(p, Progress::Waiting));
        assert!(answered(&outcome), "{outcome:?}");
        first.cancel();
        assert_eq!(running.join().unwrap().ending, Ending::Cancelled);
    });
}

#[test]
fn a_process_too_many_ends_the_one_that_rested_longest_or_waits_for_one_to_rest() {
    let fake = Fake::new();
    let conversations = Conversations { most: 2, ..Conversations::default() };
    let ask = |n: u64| assert!(answered(&fake.ask(&conversations, "And?", &of(n), &Cancel::default(), &mut |_| {})));
    for n in [1, 2, 1, 3] { ask(n); }
    fake.ended(1);
    ask(1);
    assert_eq!(fake.count("start"), 3, "the second, which rested longer than the first, made room for the third");
    // Both are asked: a third waits for one of them.
    let (first, second) = (Cancel::default(), Cancel::default());
    let (asking, started) = mpsc::channel();
    thread::scope(|scope| {
        let (conversations, fake, asking) = (&conversations, &fake, &asking);
        for (n, cancel) in [(1, &first), (3, &second)] {
            let asking = asking.clone();
            scope.spawn(move || fake.ask(conversations, "WAIT", &of(n), cancel, &mut |p| if matches!(p, Progress::Text(_)) { asking.send(()).unwrap() }));
        }
        for _ in 0..2 { started.recv_timeout(Duration::from_secs(10)).unwrap(); }
        let outcome = fake.ask(conversations, "Room?", &of(4), &Cancel::default(), &mut |p| if p == Progress::Waiting { first.cancel() });
        assert!(answered(&outcome), "{outcome:?}");
        second.cancel();
    });
}
