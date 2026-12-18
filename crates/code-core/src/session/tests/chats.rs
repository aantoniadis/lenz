//! Several conversations of the chat through the session: New Chat leaves the one before it working, each has its own
//! question, references and Agent process, and an answer goes to the conversation that asked.
use super::chat::{answer, ask, asked, chat, fixture, last, sent, view, Fixture, REMOTE};
use super::*;
use crate::agent::chat::{CardKind, Status};
use crate::session::lineage_demo::{self, LOCAL};
use crate::session::{ChatCommand, ConsentChoice, LineageCommand, ScriptedAgent};
use lenz_agent::result::lineage::Direction;
use lenz_content::field_edit;
use std::sync::atomic::Ordering::Relaxed;

/// The conversations the Agent was asked in, in order.
fn of(agent: &ScriptedAgent) -> Vec<u64> { agent.conversations.lock().unwrap().clone() }

fn hold(f: &Fixture, on: bool) { f.agent.hold.store(on, Relaxed); }

/// Every conversation's title and whether its question runs, the shown one first.
fn all(s: &Session) -> Vec<(String, bool)> { s.state().chat_conversations().map(|v| (v.title(), v.running().is_some())).collect() }

#[test]
fn new_chat_leaves_the_conversation_before_it_working_and_its_answer_goes_there() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[("cart.rb", 3, 3)])]);
    hold(&f, true);
    ask(&mut f.s, "Why to_i?");
    sent(&mut f, 1);
    let first = view(&f.s).id;
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("What is RATE?".into())));
    chat(&mut f.s, ChatCommand::New);
    assert!(view(&f.s).turns.is_empty() && view(&f.s).shown && view(&f.s).draft == "What is RATE?", "what is typed goes along");
    assert_eq!(f.agent.closed.load(Relaxed), 0);
    // Asked beside it, in a process of its own, though the first still runs.
    chat(&mut f.s, ChatCommand::Send);
    sent(&mut f, 2);
    let second = view(&f.s).id;
    assert_eq!((of(&f.agent), all(&f.s)), (vec![first, second], vec![("What is RATE?".into(), true), ("Why to_i?".into(), true)]));
    assert!(!asked(&f)[1].contains("Why to_i?"), "a conversation knows nothing of another: {}", asked(&f)[1]);

    // Cancel stops the shown one's question only.
    chat(&mut f.s, ChatCommand::Cancel);
    assert_eq!((last(&f.s).status.clone(), view(&f.s).draft.as_str()), (Status::Cancelled, "What is RATE?"));
    assert_eq!(all(&f.s)[1], ("Why to_i?".into(), true));
    hold(&f, false);
    settle(&mut f.s, |s| s.state().chat_conversations().all(|v| v.running().is_none()));
    assert!(last(&f.s).answer.is_none() && f.s.state().messages.last().is_some_and(|m| m.starts_with("“Why to_i?” is answered: ")), "{:?}", f.s.state().messages.last());
    assert_eq!(f.s.state().chats_news(), 1, "nobody has seen that answer");

    // Back to it: its answer, and a follow-up in the same process; what is typed in the other stays there.
    chat(&mut f.s, ChatCommand::Show(first));
    assert_eq!((last(&f.s).answer.as_deref(), view(&f.s).draft.as_str(), view(&f.s).shown, f.s.state().chats_news()), (Some("It is cast."), "", true, 0));
    ask(&mut f.s, "And then?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(of(&f.agent).last(), Some(&first));
    assert!(asked(&f)[2].contains("User: Why to_i?\nYou: It is cast.") && !asked(&f)[2].contains("RATE"), "{}", asked(&f)[2]);
    chat(&mut f.s, ChatCommand::Show(second));
    assert_eq!(view(&f.s).draft, "What is RATE?");
    assert!(!chat(&mut f.s, ChatCommand::Show(9_999)).repaint, "no such conversation");
}

#[test]
fn a_failure_and_a_confirmation_belong_to_the_conversation_that_asked() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec!["{}".into()]);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    let first = view(&f.s).id;
    chat(&mut f.s, ChatCommand::New);
    assert!(f.s.consent_text().is_some(), "the question still waits");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Cancel));
    assert!(view(&f.s).draft.is_empty() && view(&f.s).turns.is_empty());
    chat(&mut f.s, ChatCommand::Show(first));
    assert_eq!((last(&f.s).status.clone(), view(&f.s).draft.as_str()), (Status::Cancelled, "Why to_i?"), "its question returned to its own composer");
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    hold(&f, true);
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    chat(&mut f.s, ChatCommand::New);
    hold(&f, false);
    settle(&mut f.s, |s| s.state().chats_news() == 1);
    assert!(f.s.state().messages.last().is_some_and(|m| m.starts_with("“Why to_i?” has no answer: ")), "{:?}", f.s.state().messages.last());
}

#[test]
fn a_view_keeps_the_conversation_it_was_asked_in() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[])]);
    let tracer = Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer()], ..Default::default() });
    f.s.set_lineage_env(tracer.clone(), None);
    let trace = |s: &mut Session| { s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) })); s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None })); };
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let first = view(&f.s).id;
    // Asked in the first conversation, answered and closed while another is shown: the card there keeps it.
    tracer.hold.store(true, Relaxed);
    trace(&mut f.s);
    chat(&mut f.s, ChatCommand::New);
    tracer.hold.store(false, Relaxed);
    settle(&mut f.s, |s| s.state().lineage().is_some_and(|v| v.graph.is_some()));
    assert_eq!((of(&tracer), f.s.state().lineage().unwrap().conversation), (vec![first], first));
    assert!(view(&f.s).turns.is_empty(), "no card for it here");
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert_eq!(f.s.state().chat_closed(), None);
    chat(&mut f.s, ChatCommand::Show(first));
    assert!(matches!(f.s.state().chat_closed(), Some((CardKind::Lineage, _))));
    let card = view(&f.s).turns.last().unwrap().card.clone().unwrap();
    assert_eq!((card.reopens, card.notes), (true, vec![("4 steps".into(), false)]));
    // Opened again from its card it still belongs there.
    chat(&mut f.s, ChatCommand::Reopen { kind: card.kind, view: card.view });
    assert_eq!(f.s.state().lineage().unwrap().conversation, first);
}

#[test]
fn another_folder_ai_off_and_the_end_stop_every_conversation() {
    for end in ["folder", "off", "drop"] {
        let d = tempfile::tempdir().unwrap();
        let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[])]);
        hold(&f, true);
        ask(&mut f.s, "Why to_i?");
        sent(&mut f, 1);
        chat(&mut f.s, ChatCommand::New);
        ask(&mut f.s, "What is RATE?");
        sent(&mut f, 2);
        let agent = f.agent.clone();
        let other = d.path().join("other");
        std::fs::create_dir_all(&other).unwrap();
        match end {
            "folder" => {
                f.s.dispatch(Command::OpenRoot(other));
                assert!(all(&f.s).len() == 1 && view(&f.s).turns.is_empty() && view(&f.s).shown);
            }
            "off" => { f.s.dispatch(Command::SetAiFeatures(false)); assert_eq!(all(&f.s).len(), 0); }
            _ => drop(f),
        }
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while agent.cancelled.load(Relaxed) < 2 { assert!(std::time::Instant::now() < until, "{end}: both stop"); std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(agent.closed.load(Relaxed), 1, "{end}");
    }
}

#[test]
fn an_empty_conversation_is_not_kept_beside_the_others() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[])]);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let first = view(&f.s).id;
    chat(&mut f.s, ChatCommand::New);
    let empty = view(&f.s).id;
    assert_eq!(f.s.disabled(CommandId::ChatNew), Some("The chat has no conversation yet"));
    chat(&mut f.s, ChatCommand::Show(first));
    assert_eq!((all(&f.s).len(), f.agent.ended.lock().unwrap().clone()), (1, vec![empty]));
    // One with a question typed is.
    chat(&mut f.s, ChatCommand::New);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("What is RATE?".into())));
    chat(&mut f.s, ChatCommand::Show(first));
    assert_eq!(all(&f.s), [("Why to_i?".into(), false), ("What is RATE?".into(), false)]);
}
