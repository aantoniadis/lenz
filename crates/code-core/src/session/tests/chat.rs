//! The chat through the session with a scripted Agent: what a question attaches and sends, the checked answer and
//! its citations, earlier turns replayed within the Agent's budget, references added, removed and reset, the
//! first-send confirmation beside a Lineage's, Cancel, failures, and what turning AI Features off or opening another
//! folder does. Every test uses temporary folders and an in-memory keyring.
use super::*;
use crate::agent::chat::{Attached, Card, CardKind, ChatView, Cite, Reference, Status, Turn, MAX_MESSAGE_BYTES, MAX_REFERENCES};
use crate::session::lineage_demo::{CART, LOCAL, ORDERS};
use crate::session::{AgentsPaths, ChatAct, ChatChip, ChatCommand, ChatHit, ChatKey, ChipKind, ConsentChoice, ScriptedAgent, TestAgentsHost};
use crate::workspace::Explorer;
use lenz_content::field_edit;

pub(super) const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"m\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";
/// Only this file says it, so a pack or a question that holds it sent the file's text.
const TAX: &str = "module Tax\n  RATE = 0.24 # only-in-tax\nend\n";

pub(super) struct Fixture {
    pub s: Session,
    pub root: PathBuf,
    pub agent: Arc<ScriptedAgent>,
    pub paths: AgentsPaths,
}

/// A project with cart.rb open and the caret on line 4; `config` as `agents.toml` and an Agent that answers `answers`.
pub(super) fn fixture(d: &Path, config: &str, answers: Vec<String>) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, config).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    std::fs::write(root.join("lib/tax.rb"), TAX).unwrap();
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, scanned);
    let agent = Arc::new(ScriptedAgent { answers, ..Default::default() });
    s.set_chat_env(agent.clone());
    open(&mut s, Command::Open(root.join("cart.rb")), "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(5) }));
    Fixture { s, root, agent, paths }
}

pub(super) fn answer(text: &str, cites: &[(&str, u32, u32)]) -> String {
    let cites: Vec<_> = cites.iter().map(|(file, start, end)| serde_json::json!({"file": file, "start": start, "end": end})).collect();
    serde_json::json!({"answer": text, "cites": cites}).to_string()
}

pub(super) fn chat(s: &mut Session, command: ChatCommand) -> Effect { s.dispatch(Command::Chat(command)) }

pub(super) fn view(s: &Session) -> &ChatView { s.state().chat().expect("the chat was opened") }

/// The newest question: a card after it is no turn of the conversation.
pub(super) fn last(s: &Session) -> &Turn { view(s).turns.iter().rev().find(|t| t.card.is_none()).expect("a question was asked") }

fn attached(s: &Session) -> Vec<Attached> { s.state().chat_attached() }

fn follows(reference: Reference) -> Attached { Attached { reference, follows: true } }

fn pinned(reference: Reference) -> Attached { Attached { reference, follows: false } }

fn lines(file: &str, start: u32, end: u32) -> Reference { Reference::Lines { file: file.into(), start, end } }

/// Types `text` in the composer as its keys would, then presses Enter.
pub(super) fn ask(s: &mut Session, text: &str) {
    chat(s, ChatCommand::Open);
    let typed = s.chat_key(&field_edit::Key { name: "x", text: Some(text), ..Default::default() }).expect("the composer takes text");
    s.dispatch(typed);
    assert_eq!(view(s).draft, text);
    let enter = s.chat_key(&field_edit::Key { name: "enter", ..Default::default() }).expect("Enter sends");
    assert_eq!(enter, Command::Chat(ChatCommand::Send));
    s.dispatch(enter);
}

pub(super) fn asked(f: &Fixture) -> Vec<String> { f.agent.asked.lock().unwrap().clone() }

/// Waits until the Agent was asked `count` questions: a run's thread starts after its turn says Asking.
pub(super) fn sent(f: &mut Fixture, count: usize) {
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while f.agent.asked.lock().unwrap().len() < count {
        assert!(std::time::Instant::now() < until, "timed out");
        wait_quiet(&mut f.s);
    }
}

fn highlight(s: &mut Session, path: Option<&str>) {
    s.dispatch(Command::SetExplorer(Explorer { visible: true, selected: path.map(str::to_owned), top: None }));
}

/// Dispatches whatever workers report for half a second, so late results get their chance to arrive.
fn wait_quiet(s: &mut Session) {
    let rx = s.completions();
    let until = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < until {
        if let Ok(c) = rx.recv_blocking_timeout() { s.dispatch(c); }
    }
}

#[test]
fn a_question_goes_with_the_editors_file_and_the_answer_shows_its_checked_citations() {
    let d = tempfile::tempdir().unwrap();
    let said = "`qty` is cast with `to_i` in cart.rb:3.";
    let mut f = fixture(d.path(), LOCAL, vec![answer(said, &[("cart.rb", 3, 3)])]);
    assert!(f.s.state().chat().is_none() && attached(&f.s).is_empty(), "nothing about the chat exists until it is opened");
    assert_eq!(f.s.chat_key(&field_edit::Key { name: "enter", ..Default::default() }), None, "a closed chat takes no keys");
    for id in [CommandId::AiChat, CommandId::ChatAddSelection, CommandId::ChatAddExplorerEntry, CommandId::ChatNew, CommandId::CancelChat] { assert!(id.is_ai(), "{id:?}"); }
    assert_eq!(f.s.action(CommandId::AiChat), crate::actions::CatalogAction::Interface(crate::actions::InterfaceAction::AiChat));

    chat(&mut f.s, ChatCommand::Open);
    assert!(view(&f.s).shown && view(&f.s).turns.is_empty());
    assert_eq!(attached(&f.s), [follows(Reference::File("cart.rb".into()))], "the chat follows the active editor");
    ask(&mut f.s, "Why to_i?");
    assert_eq!((last(&f.s).question.as_str(), view(&f.s).draft.as_str()), ("Why to_i?", ""), "the composer empties as the question goes");
    settle(&mut f.s, |s| last(s).status == Status::Done);

    let turn = last(&f.s);
    assert_eq!(turn.answer.as_deref(), Some(said));
    assert_eq!(turn.cites, [Cite { file: "cart.rb".into(), start: 3, end: 3 }]);
    assert_eq!(turn.references, [Reference::File("cart.rb".into())]);
    assert_eq!(turn.agent.as_deref(), Some("local · qwen"));
    assert!(turn.report.is_some() && turn.status_text() == turn.report.clone().unwrap(), "{:?}", turn.report);
    // The Agent reads the code itself: the question says where, and no code goes with it.
    assert_eq!(asked(&f), ["The user attached:\n- cart.rb, open in the editor with the caret on line 4\n\nThe user asks:\nWhy to_i?"]);
    let (pack, question) = &f.s.chat_sent_for_test()[0];
    assert!(pack.starts_with("Why to_i?") && pack.contains("## Project") && !pack.contains("qty.to_i") && !pack.contains("cart.rb lines"), "{pack}");
    assert_eq!(*question, asked(&f)[0]);

    // The citation opens its line; the next question replays the turn before it.
    open(&mut f.s, Command::Open(f.root.join("orders.rb")), "orders.rb");
    chat(&mut f.s, ChatCommand::OpenCite { turn: 0, cite: 0 });
    settle(&mut f.s, |s| s.state().loading().is_none() && s.state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    assert_eq!(attached(&f.s), [follows(Reference::File("cart.rb".into()))]);
    ask(&mut f.s, "Who calls add?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(asked(&f)[1], format!("The conversation so far, oldest first:\n\nUser: Why to_i?\nYou: {said}\n\nThe user attached:\n- cart.rb, open in the editor with the caret on line 3\n\nThe user asks:\nWho calls add?"));
    assert_eq!(view(&f.s).turns.len(), 2);

    // Hidden, the conversation is kept; shown again, it is there.
    assert!(chat(&mut f.s, ChatCommand::Close).repaint && !view(&f.s).shown);
    assert_eq!(f.s.chat_key(&field_edit::Key { name: "enter", ..Default::default() }), None);
    chat(&mut f.s, ChatCommand::Open);
    assert!(view(&f.s).shown && view(&f.s).turns.len() == 2);
}

#[test]
fn references_follow_the_selection_and_are_added_removed_and_started_over() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is a rate.", &[])]);
    let s = &mut f.s;
    assert_eq!(s.disabled(CommandId::ChatNew), Some("The chat has no conversation yet"));
    assert_eq!(s.disabled(CommandId::CancelChat), Some("No chat answer is running"));
    assert_eq!(s.disabled(CommandId::ChatAddSelection), None);
    chat(s, ChatCommand::Open);

    // Lines 2 and 3 selected to the start of line 4: line 4 is not held.
    let line_start = |n: usize| CART.lines().take(n - 1).map(|l| l.len() + 1).sum::<usize>();
    s.dispatch(Command::Select(Selection { anchor: line_start(2) + 2, head: line_start(4) }));
    assert_eq!(attached(s), [follows(lines("cart.rb", 2, 3))]);
    // Attached, the selection stays when the caret moves on, and the editor is followed beside it.
    chat(s, ChatCommand::AddSelection);
    assert_eq!(attached(s), [pinned(lines("cart.rb", 2, 3))], "the same lines are not attached twice");
    s.dispatch(Command::GoToLine(LineColumn { line: 5, column: None }));
    assert_eq!(attached(s), [follows(Reference::File("cart.rb".into())), pinned(lines("cart.rb", 2, 3))]);

    // The explorer's file, a folder and the project folder itself.
    assert_eq!(s.disabled(CommandId::ChatAddExplorerEntry), None);
    for (path, reference) in [(Some("orders.rb"), Reference::File("orders.rb".into())), (Some("lib"), Reference::Folder("lib".into())), (None, Reference::Folder(String::new()))] {
        highlight(s, path);
        let crate::actions::CatalogAction::Command(add) = s.action(CommandId::ChatAddExplorerEntry) else { panic!("Add to Chat is offered") };
        s.dispatch(add);
        assert_eq!(attached(s).last(), Some(&pinned(reference)));
    }
    assert_eq!(attached(s).len(), 5);
    highlight(s, Some("lib"));
    chat(s, ChatCommand::AddExplorerEntry);
    assert_eq!(attached(s).len(), 5);
    assert_eq!(s.state().messages.last().map(String::as_str), Some("the folder lib/ is already attached to the chat"));
    highlight(s, Some("gone.rb"));
    assert_eq!(s.disabled(CommandId::ChatAddExplorerEntry), Some("Highlight a file or folder in the explorer"));
    chat(s, ChatCommand::AddExplorerEntry);
    assert_eq!(attached(s).len(), 5);

    // Removing: the project folder, then the editor's file, which stops following until the chat starts over.
    chat(s, ChatCommand::Remove(4));
    chat(s, ChatCommand::Remove(0));
    assert_eq!(attached(s), [pinned(lines("cart.rb", 2, 3)), pinned(Reference::File("orders.rb".into())), pinned(Reference::Folder("lib".into()))]);
    assert!(!view(s).follow);
    assert!(!chat(s, ChatCommand::Remove(9)).repaint, "no such reference");

    // Each is named, and none sends its text.
    ask(s, "What is RATE?");
    settle(s, |s| last(s).status == Status::Done);
    let (pack, question) = s.chat_sent_for_test()[0].clone();
    assert_eq!(question, "The user attached:\n- lines 2–3 of cart.rb\n- orders.rb\n- the folder lib/ (1 file)\n\nThe user asks:\nWhat is RATE?");
    assert!(!pack.contains("(attached)") && !pack.contains("qty") && !pack.contains("only-in-tax"), "{pack}");
    assert_eq!(last(s).references.len(), 3);

    // New Chat: no turns, nothing attached, the editor followed again; what is typed stays.
    chat(s, ChatCommand::Edit(field_edit::Command::Insert("next".into())));
    assert_eq!(s.disabled(CommandId::ChatNew), None);
    chat(s, ChatCommand::New);
    assert!(view(s).turns.is_empty() && view(s).follow && view(s).draft == "next");
    assert_eq!(attached(s), [follows(Reference::File("cart.rb".into()))]);

    // No more than the limit are held.
    let spans: Vec<(usize, usize)> = (1..=6).flat_map(|first| (first..=6).map(move |last| (first, last))).take(MAX_REFERENCES + 1).collect();
    for (first, last) in spans {
        s.dispatch(Command::Select(Selection { anchor: line_start(first), head: line_start(last) + 1 }));
        chat(s, ChatCommand::AddSelection);
    }
    assert_eq!(view(s).pinned.len(), MAX_REFERENCES);
    assert_eq!(s.state().messages.last().map(String::as_str), Some("The chat holds 12 references: remove one first"));
}

#[test]
fn the_context_menus_offer_the_agents_only_while_ai_features_are_on() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    let editor = [CommandId::ChatAddSelection, CommandId::AskClaudeAboutThis].map(MenuEntry::Command);
    let explorer = [CommandId::ChatAddExplorerEntry, CommandId::AskClaudeAboutEntry].map(MenuEntry::Command);
    assert!(editor.iter().all(|e| f.s.context_menu().contains(e)) && explorer.iter().all(|e| f.s.tree_menu().contains(e)));
    let (with_chat, tree_with_chat) = (f.s.context_menu(), f.s.tree_menu());
    f.s.dispatch(Command::SetAiFeatures(false));
    let without = |menu: Vec<MenuEntry>, agents: &[MenuEntry]| menu.into_iter().filter(|e| !agents.contains(e)).collect::<Vec<_>>();
    assert_eq!(f.s.context_menu(), without(with_chat, &editor), "only the Agents' entries go, and no separator is left over");
    assert_eq!(f.s.tree_menu(), without(tree_with_chat, &explorer));

    // With code selected their entries lead the menu, once; with AI Features off nothing of them is left.
    let off = f.s.context_menu();
    f.s.dispatch(Command::Select(Selection { anchor: 0, head: 20 }));
    assert_eq!(f.s.context_menu(), off, "no entry and no separator of its own while AI is off");
    f.s.dispatch(Command::SetAiFeatures(true));
    let menu = f.s.context_menu();
    assert_eq!(menu[..3], [&editor[..], &[MenuEntry::Separator]].concat());
    assert_eq!(menu.iter().filter(|e| editor.contains(e)).count(), 2);
}

#[test]
fn an_answer_citing_lines_that_do_not_exist_is_refused_and_the_last_attempt_kept_without_them() {
    let d = tempfile::tempdir().unwrap();
    let wrong = answer("See the cast.", &[("cart.rb", 3, 3), ("cart.rb", 40, 41), ("nowhere.rb", 1, 1)]);
    let mut f = fixture(d.path(), LOCAL, vec![wrong.clone(), answer("See the cast in cart.rb:3.", &[("cart.rb", 3, 3)])]);
    ask(&mut f.s, "Where is it cast?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(last(&f.s).answer.as_deref(), Some("See the cast in cart.rb:3."), "the Agent fixed what Lenz listed");
    assert!(last(&f.s).log.iter().any(|l| l == "Lenz sent the result back to be corrected"), "{:?}", last(&f.s).log);

    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![wrong]);
    ask(&mut f.s, "Where is it cast?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let turn = last(&f.s);
    assert_eq!((turn.answer.as_deref(), turn.cites.as_slice()), (Some("See the cast."), [Cite { file: "cart.rb".into(), start: 3, end: 3 }].as_slice()));
    assert!(turn.report.as_deref().is_some_and(|r| r.ends_with("Kept the last attempt without the lines Lenz could not find")), "{:?}", turn.report);

    // An answer Lenz cannot read at all is a failure, and the question returns to the composer.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec!["{\"answer\": \"  \"}".into()]);
    ask(&mut f.s, "Where is it cast?");
    settle(&mut f.s, |s| !last(s).status.running());
    assert!(matches!(&last(&f.s).status, Status::Failed(why) if why.starts_with("No result")), "{:?}", last(&f.s).status);
    assert_eq!((last(&f.s).answer.as_deref(), view(&f.s).draft.as_str()), (None, "Where is it cast?"));
}

#[test]
fn cancel_returns_the_question_and_a_late_answer_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Late.", &[])]);
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| matches!(last(s).status, Status::Asking { .. }));
    assert_eq!(last(&f.s).status_text(), "Asking local…");
    assert_eq!(f.s.disabled(CommandId::CancelChat), None);
    // What it does now is one row that the panes light, with the clock of its own question.
    let live: Vec<_> = f.s.state().chat_rows(40).into_iter().filter(|r| r.marks.iter().any(|(_, m)| *m == crate::agent::chat::rows::Mark::Live)).collect();
    assert!(live.len() == 1 && live[0].text == "Asking local…" && live[0].marks[0].0 == (0..live[0].text.len()), "{live:?}");
    assert!(f.s.state().agent_works(true) && f.s.state().chat_wait(live[0].turn).is_some());

    // One answer at a time: a second question waits in the composer.
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("And then?".into())));
    chat(&mut f.s, ChatCommand::Send);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("Wait for the answer, or cancel it"));
    assert_eq!((view(&f.s).turns.len(), view(&f.s).draft.as_str()), (1, "And then?"));

    let crate::actions::CatalogAction::Command(cancel) = f.s.action(CommandId::CancelChat) else { panic!("Cancel Chat Answer is offered") };
    f.s.dispatch(cancel);
    assert_eq!(last(&f.s).status, Status::Cancelled);
    assert_eq!(view(&f.s).draft, "And then?", "what was typed since is not replaced");
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(&mut f.s);
    assert_eq!((last(&f.s).status.clone(), last(&f.s).answer.clone()), (Status::Cancelled, None), "the stopped run's answer is not shown");
    assert_eq!(f.s.disabled(CommandId::CancelChat), Some("No chat answer is running"));

    // With an empty composer the cancelled question comes back, and the next answer replays it as unanswered.
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Clear));
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("Again?".into())));
    chat(&mut f.s, ChatCommand::Send);
    sent(&mut f, 2);
    chat(&mut f.s, ChatCommand::Cancel);
    assert_eq!(view(&f.s).draft, "Again?");
    assert!(asked(&f)[1].starts_with("The conversation so far, oldest first:\n\nUser: Why to_i?\nYou: (no answer)\n\n"), "{}", asked(&f)[1]);
}

#[test]
fn a_remote_agent_waits_for_the_confirmation_which_names_what_goes() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec![answer("It is cast.", &[])]);
    chat(&mut f.s, ChatCommand::Open);
    highlight(&mut f.s, Some("lib"));
    chat(&mut f.s, ChatCommand::AddExplorerEntry);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    let text = f.s.consent_text().expect("the confirmation names what is sent");
    assert!(text.starts_with("Chat sends your message (it names cart.rb, the folder lib/), with the project profile"), "{text}");
    assert!(text.contains("(the Agent reads the code it needs, from the whole project, with Lenz's read-only tools) to router") && text.contains("openrouter.ai"), "{text}");
    assert_eq!(last(&f.s).status_text(), "Waiting for your answer before anything is sent");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Cancel));
    assert_eq!(last(&f.s).status, Status::Cancelled);
    assert!(last(&f.s).log.iter().any(|l| l == "Nothing was sent") && view(&f.s).draft == "Why to_i?");
    assert!(asked(&f).is_empty() && f.s.chat_sent_for_test().is_empty(), "nothing was sent");

    // Cancel Chat Answer while it waits dismisses the confirmation too; New Chat leaves it to be answered.
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    chat(&mut f.s, ChatCommand::Cancel);
    assert_eq!((f.s.consent_text(), last(&f.s).status.clone()), (None, Status::Cancelled));
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    chat(&mut f.s, ChatCommand::New);
    assert!(f.s.consent_text().is_some() && view(&f.s).turns.is_empty());
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Cancel));
    assert!(f.s.consent_text().is_none() && f.s.chat_sent_for_test().is_empty());

    // Sent: the answer is shown, the destination is remembered and the second turn is named in no confirmation.
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Clear));
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert!(std::fs::read_to_string(&f.paths.agents).unwrap().contains("openrouter.ai"), "the answer is remembered for the project");
    assert_eq!(asked(&f).len(), 1);
}

#[test]
fn a_question_that_was_never_sent_is_not_replayed_with_the_next() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec![answer("It is cast.", &[])]);
    ask(&mut f.s, "Is the secret plan safe?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Cancel));
    assert!(!last(&f.s).sent && asked(&f).is_empty());
    // The declined question stays in the transcript and goes nowhere: not in the next confirmation, pack or question.
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Clear));
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    let text = f.s.consent_text().expect("the confirmation names what is sent");
    assert!(text.starts_with("Chat sends your message (it names cart.rb), with "), "{text}");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(view(&f.s).turns.iter().map(|t| t.sent).collect::<Vec<_>>(), [false, true]);
    assert_eq!(asked(&f), ["The user attached:\n- cart.rb, open in the editor with the caret on line 4\n\nThe user asks:\nWhy to_i?"]);
    assert!(f.s.chat_sent_for_test().iter().all(|(pack, question)| !pack.contains("secret plan") && !question.contains("secret plan")));
    // The answered one is replayed; the declined one still is not.
    ask(&mut f.s, "And then?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert!(asked(&f)[1].starts_with("The conversation so far, oldest first:\n\nUser: Why to_i?\nYou: It is cast.\n\n") && !asked(&f)[1].contains("secret plan"), "{}", asked(&f)[1]);
}

#[test]
fn an_agent_without_tools_is_sent_the_code_what_the_user_added_before_the_editors_long_file() {
    let d = tempfile::tempdir().unwrap();
    let small = format!("{LOCAL}mode = \"guided\"\nmax_question_tokens = 1024\n");
    let mut f = fixture(d.path(), &small, vec![answer("0.24.", &[])]);
    let big: String = (1..=400).map(|n| format!("  total += item_{n:03}.price.to_i\n")).collect();
    std::fs::write(f.root.join("big.rb"), big).unwrap();
    chat(&mut f.s, ChatCommand::Open);
    highlight(&mut f.s, Some("lib/tax.rb"));
    chat(&mut f.s, ChatCommand::AddExplorerEntry);
    open(&mut f.s, Command::Open(f.root.join("big.rb")), "big.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 200, column: Some(1) }));
    assert_eq!(attached(&f.s), [follows(Reference::File("big.rb".into())), pinned(Reference::File("lib/tax.rb".into()))]);
    ask(&mut f.s, "What rate?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    // The file the user chose went whole; the editor's file, which does not fit, kept the lines around the caret.
    let (pack, question) = &f.s.chat_sent_for_test()[0];
    assert!(pack.contains("only-in-tax") && pack.contains("item_200") && !pack.contains("item_001") && !pack.contains("item_400"), "{pack}");
    assert_eq!(question, "The user attached:\n- lib/tax.rb\n- big.rb, open in the editor with the caret on line 200\n\nThe user asks:\nWhat rate?");
    let turn = last(&f.s);
    assert_eq!(turn.references, [Reference::File("big.rb".into()), Reference::File("lib/tax.rb".into())], "the turn lists them as the pane showed them");
    assert!(matches!(turn.trimmed.as_slice(), [one] if one.starts_with("big.rb lines ") && one.ends_with(" (shortened)")), "{:?}", turn.trimmed);
    assert!(turn.sent_in_part().is_some_and(|line| line.starts_with("Sent in part: big.rb lines ")));
}

#[test]
fn the_confirmation_names_the_code_and_the_file_names_an_agent_without_tools_is_sent() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), &format!("{REMOTE}mode = \"guided\"\n"), vec![answer("It is cast.", &[])]);
    chat(&mut f.s, ChatCommand::Open);
    highlight(&mut f.s, Some("lib"));
    chat(&mut f.s, ChatCommand::AddExplorerEntry);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    let text = f.s.consent_text().expect("the confirmation names what is sent");
    assert!(text.starts_with("Chat sends your message, the file names in the folder lib/, with cart.rb lines 1–6") && !text.contains("read-only tools"), "{text}");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let (pack, question) = &f.s.chat_sent_for_test()[0];
    assert!(pack.contains("count = qty.to_i") && !pack.contains("only-in-tax") && question.contains("- the folder lib/ (1 file): lib/tax.rb\n"), "{pack}\n{question}");
}

#[test]
fn one_confirmation_waits_at_a_time_beside_a_lineage() {
    use crate::session::LineageCommand;
    use lenz_agent::result::lineage::Direction;
    let lineage = |s: &mut Session| s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    let lineage_status = |s: &Session| s.state().lineage().map(|v| v.status.clone());

    // The chat's confirmation waits; a Lineage question's takes its place, and the chat question sends nothing.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec![answer("It is cast.", &[])]);
    f.s.set_lineage_env(Arc::new(ScriptedAgent::default()), None);
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    lineage(&mut f.s);
    settle(&mut f.s, |s| lineage_status(s) == Some(Status::Confirming));
    assert_eq!(last(&f.s).status, Status::Cancelled);
    assert!(f.s.consent_text().is_some_and(|t| t.starts_with("Lineage sends")), "{:?}", f.s.consent_text());
    assert!(asked(&f).is_empty());

    // A Lineage's confirmation waits; the chat question does not replace it.
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| !last(s).status.running());
    assert_eq!(last(&f.s).status, Status::Failed("Another question waits for your answer: answer it, then ask again".into()));
    assert_eq!(lineage_status(&f.s), Some(Status::Confirming));
    assert!(f.s.consent_text().is_some_and(|t| t.starts_with("Lineage sends")));
    assert!(asked(&f).is_empty());
}

#[test]
fn a_question_that_cannot_go_says_why_and_returns_to_the_composer() {
    // No Agent is set up.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), "", vec![answer("Never.", &[])]);
    ask(&mut f.s, "Why to_i?");
    assert_eq!(last(&f.s).status, Status::Failed(lenz_agent::policy::NO_AGENT.into()));
    assert_eq!(view(&f.s).draft, "Why to_i?");

    // Local Agents Only with only a remote Agent.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec![answer("Never.", &[])]);
    let root = std::fs::canonicalize(&f.root).unwrap();
    std::fs::write(&f.paths.agents, format!("{REMOTE}\n[projects.\"{}\"]\nlocal_only = true\n", root.display())).unwrap();
    ask(&mut f.s, "Why to_i?");
    assert!(matches!(&last(&f.s).status, Status::Failed(why) if why.starts_with("router: ")), "{:?}", last(&f.s).status);
    assert!(asked(&f).is_empty() && f.s.consent_text().is_none());

    // An attached file that is gone: the question does not go without it.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Never.", &[])]);
    chat(&mut f.s, ChatCommand::Open);
    highlight(&mut f.s, Some("orders.rb"));
    chat(&mut f.s, ChatCommand::AddExplorerEntry);
    std::fs::remove_file(f.root.join("orders.rb")).unwrap();
    ask(&mut f.s, "Who calls add?");
    settle(&mut f.s, |s| !last(s).status.running());
    assert_eq!(last(&f.s).status, Status::Failed("orders.rb does not exist".into()));
    assert!(asked(&f).is_empty() && view(&f.s).draft == "Who calls add?");

    // Nothing typed, and no project folder.
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Clear));
    chat(&mut f.s, ChatCommand::Send);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("Type a question first"));
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d.path().join("session"));
    s.set_agents_env(AgentsPaths { agents: d.path().join("agents.toml"), secrets: d.path().join("secrets.toml") }, Arc::new(TestAgentsHost::default()));
    chat(&mut s, ChatCommand::Open);
    assert!(attached(&s).is_empty());
    assert_eq!(s.disabled(CommandId::ChatAddSelection), Some(crate::session::LINEAGE_NO_PROJECT_FILE));
    chat(&mut s, ChatCommand::Edit(field_edit::Command::Insert("Hello?".into())));
    chat(&mut s, ChatCommand::Send);
    assert_eq!(s.state().messages.last().map(String::as_str), Some(crate::session::LINEAGE_NO_PROJECT));
    assert!(view(&s).turns.is_empty() && view(&s).draft == "Hello?");
}

#[test]
fn the_oldest_turns_are_left_out_when_they_do_not_fit_and_the_answer_says_so() {
    let d = tempfile::tempdir().unwrap();
    // The smallest budget: 512 tokens, a quarter of it for earlier turns.
    let small = format!("{LOCAL}max_question_tokens = 1024\n");
    let long = format!("It is cast. {}", "The cast keeps the count whole. ".repeat(20));
    let mut f = fixture(d.path(), &small, vec![answer(&long, &[])]);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    ask(&mut f.s, "And then?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(last(&f.s).left_out, 1);
    assert!(asked(&f)[1].starts_with("The user attached:"), "the long first turn did not fit: {}", asked(&f)[1]);
    assert!(last(&f.s).report.as_deref().is_some_and(|r| r.ends_with("The 1 oldest turn did not fit and went unsent")), "{:?}", last(&f.s).report);
    // A cancelled turn is short: it fits, and the long ones before it still do not.
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    ask(&mut f.s, "Really?");
    sent(&mut f, 3);
    chat(&mut f.s, ChatCommand::Cancel);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Clear));
    ask(&mut f.s, "Well?");
    sent(&mut f, 4);
    assert_eq!(last(&f.s).left_out, 2);
    assert!(asked(&f)[3].starts_with("The latest turns of the conversation so far, oldest first:\n\nUser: Really?\nYou: (no answer)\n\n"), "{}", asked(&f)[3]);
}

#[test]
fn a_conversation_that_goes_on_still_holds_the_turns_that_did_not_fit() {
    let d = tempfile::tempdir().unwrap();
    let long = format!("It is cast. {}", "The cast keeps the count whole. ".repeat(20));
    let mut f = fixture(d.path(), &format!("{LOCAL}max_question_tokens = 1024\n"), Vec::new());
    f.s.set_chat_env(Arc::new(ScriptedAgent { answers: vec![answer(&long, &[])], continues: true, ..Default::default() }));
    for question in ["Why to_i?", "And then?"] {
        ask(&mut f.s, question);
        settle(&mut f.s, |s| last(s).status == Status::Done);
    }
    assert_eq!(last(&f.s).left_out, 1);
    assert!(last(&f.s).report.as_deref().is_some_and(|r| !r.contains("did not fit")), "{:?}", last(&f.s).report);
}

#[test]
fn the_agents_conversations_end_with_another_folder_ai_off_and_the_session() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    let closed = |agent: &Arc<ScriptedAgent>| agent.closed.load(std::sync::atomic::Ordering::Relaxed);
    chat(&mut f.s, ChatCommand::Open);
    chat(&mut f.s, ChatCommand::Close);
    assert_eq!(closed(&f.agent), 0, "hiding the pane keeps the conversation");
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    f.s.dispatch(Command::OpenRoot(other.clone()));
    assert_eq!(closed(&f.agent), 1);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!(closed(&f.agent), 2);
    // A Lineage asks in a conversation though nobody opened the chat.
    f.s.dispatch(Command::SetAiFeatures(true));
    assert!(f.s.state().chat().is_none());
    f.s.dispatch(Command::OpenRoot(f.root.clone()));
    assert_eq!(closed(&f.agent), 3);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert_eq!(closed(&f.agent), 4);
    let agent = f.agent.clone();
    drop(f);
    assert_eq!(closed(&agent), 5);
}

#[test]
fn closing_the_session_stops_its_running_question() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    ask(&mut f.s, "Why to_i?");
    sent(&mut f, 1);
    let agent = f.agent.clone();
    drop(f);
    // The run holds the Agent until it ends; without Cancel it would wait for ever.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while Arc::strong_count(&agent) > 1 { assert!(std::time::Instant::now() < until, "still running"); std::thread::sleep(Duration::from_millis(5)); }
}

#[test]
fn the_composer_is_one_line_within_its_limit() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    let s = &mut f.s;
    assert!(!chat(s, ChatCommand::Edit(field_edit::Command::Insert("x".into()))).repaint, "no chat, no composer");
    chat(s, ChatCommand::Open);
    chat(s, ChatCommand::Edit(field_edit::Command::Insert("Why\r\ndoes it\ncast?\n".into())));
    assert_eq!(view(s).draft, "Why does it cast?", "a paste keeps its line breaks as spaces");
    chat(s, ChatCommand::Edit(field_edit::Command::SelectAll));
    assert_eq!(chat(s, ChatCommand::Edit(field_edit::Command::Cut)).copy.as_deref(), Some("Why does it cast?"));
    assert_eq!(view(s).draft, "");
    chat(s, ChatCommand::Edit(field_edit::Command::Insert("é".repeat(MAX_MESSAGE_BYTES))));
    assert_eq!(view(s).draft.len(), MAX_MESSAGE_BYTES);
    // Up and Down are the adapter's (they scroll the conversation), Escape too.
    for name in ["up", "down", "escape", "tab"] { assert_eq!(s.chat_key(&field_edit::Key { name, ..Default::default() }), None, "{name}"); }
}

#[test]
fn turning_ai_features_off_stops_the_answer_and_forgets_the_chat() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Late.", &[])]);
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| matches!(last(s).status, Status::Asking { .. }));
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().chat().is_none() && attached(&f.s).is_empty());
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(&mut f.s);
    assert!(f.s.state().chat().is_none(), "the stopped run's answer opens nothing");
    for id in [CommandId::AiChat, CommandId::ChatAddSelection, CommandId::ChatAddExplorerEntry, CommandId::ChatNew, CommandId::CancelChat] {
        assert!(f.s.state().hidden(id), "{id:?}");
        assert_eq!(f.s.disabled(id), Some(crate::session::AI_OFF), "{id:?}");
    }
    chat(&mut f.s, ChatCommand::Open);
    chat(&mut f.s, ChatCommand::AddSelection);
    assert!(f.s.state().chat().is_none(), "a chat command does nothing while AI Features are off");

    // Off while the first-send confirmation waits: it is dismissed and nothing goes.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, vec![answer("Never.", &[])]);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Confirming);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().chat().is_none() && f.s.consent_text().is_none());
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    wait_quiet(&mut f.s);
    assert!(asked(&f).is_empty());
}

#[test]
fn another_project_folder_starts_the_chat_over_and_keeps_what_is_typed() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[("cart.rb", 3, 3)])]);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    chat(&mut f.s, ChatCommand::AddSelection);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("next".into())));
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("cart.rb"), "# another cart\n").unwrap();
    f.s.dispatch(Command::OpenRoot(other.clone()));
    settle(&mut f.s, |s| s.state().project.as_ref().is_some_and(|p| p.root() == other));
    let view = view(&f.s);
    assert!(view.turns.is_empty() && view.pinned.is_empty() && view.follow && view.shown, "the turns and references were about the other folder");
    assert_eq!(view.draft, "next");
}

#[test]
fn an_answer_is_copied_a_reference_taken_off_is_offered_and_backspace_takes_the_last_one_off() {
    let d = tempfile::tempdir().unwrap();
    let said = "It is **cast** in `cart.rb`.";
    let mut f = fixture(d.path(), LOCAL, vec![answer(said, &[])]);
    for id in [CommandId::ChatCopyAnswer, CommandId::ChatCopySelection, CommandId::WidenChat, CommandId::NarrowChat] { assert!(id.is_ai(), "{id:?}"); }
    assert_eq!(f.s.disabled(CommandId::ChatCopyAnswer), Some("The chat has no answer yet"));
    assert_eq!(f.s.disabled(CommandId::WidenChat), Some("The chat is not shown"));
    assert!(chat(&mut f.s, ChatCommand::Copy(None)).copy.is_none(), "no chat, nothing to copy");
    chat(&mut f.s, ChatCommand::Open);
    assert_eq!((f.s.disabled(CommandId::WidenChat), f.s.disabled(CommandId::NarrowChat)), (None, None));
    assert!(chat(&mut f.s, ChatCommand::Copy(None)).copy.is_none() && f.s.state().chat_offered().is_none());
    assert!(view(&f.s).turns.is_empty(), "a conversation without turns lays out as its note alone");

    // The followed file taken off is offered, attached again by Add Selection, and Backspace takes it off.
    let backspace = field_edit::Key { name: "backspace", ..Default::default() };
    assert_eq!(f.s.chat_key(&backspace), Some(Command::Chat(ChatCommand::Remove(0))), "an empty composer gives Backspace to the references");
    chat(&mut f.s, ChatCommand::Remove(0));
    assert_eq!((attached(&f.s), f.s.state().chat_offered()), (vec![], Some(Reference::File("cart.rb".into()))));
    assert_eq!(f.s.chat_key(&backspace), None, "nothing is attached and nothing is typed");
    chat(&mut f.s, ChatCommand::AddSelection);
    assert_eq!((attached(&f.s), f.s.state().chat_offered()), (vec![pinned(Reference::File("cart.rb".into()))], None), "attached, it is not offered");
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("a".into())));
    let edit = f.s.chat_key(&backspace).expect("Backspace with text");
    assert!(matches!(edit, Command::Chat(ChatCommand::Edit(_))), "with text, Backspace edits the text: {edit:?}");
    f.s.dispatch(edit);
    assert_eq!((view(&f.s).draft.as_str(), attached(&f.s).len()), ("", 1));
    let remove = f.s.chat_key(&backspace).expect("the last reference");
    f.s.dispatch(remove);
    assert!(attached(&f.s).is_empty());

    // The answer is copied as the Agent wrote it, by its turn or as the newest; its Markdown is laid out once.
    ask(&mut f.s, "Why?");
    sent(&mut f, 1);
    wait_quiet(&mut f.s);
    assert_eq!(last(&f.s).answer.as_deref(), Some(said));
    assert!(!last(&f.s).blocks.is_empty(), "the rows have the answer's blocks ready");
    assert_eq!(f.s.disabled(CommandId::ChatCopyAnswer), None);
    for turn in [None, Some(0)] {
        let effect = chat(&mut f.s, ChatCommand::Copy(turn));
        assert_eq!((effect.copy.as_deref(), f.s.state().messages.last().map(String::as_str)), (Some(said), Some("Copied the answer")));
    }
    assert!(chat(&mut f.s, ChatCommand::Copy(Some(7))).copy.is_none(), "no such turn");
    // Hidden, the pane's width commands say why they cannot run.
    chat(&mut f.s, ChatCommand::Close);
    assert_eq!(f.s.disabled(CommandId::NarrowChat), Some("The chat is not shown"));
}

#[test]
fn a_tab_without_text_is_not_followed_and_one_with_text_is_answered_before_it_has_a_caret() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is text.", &[])]);
    let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89];
    std::fs::write(f.root.join("logo.png"), png).unwrap();
    std::fs::write(f.root.join("data.bin"), [0u8, 159, 146, 150, 0, 1, 2, 255, 254, 0]).unwrap();
    std::fs::write(f.root.join("table.csv"), "a,b\n1,2\n").unwrap();
    std::fs::write(f.root.join("notes.md"), "# Notes\n\ntext\n").unwrap();
    std::fs::write(f.root.join("latin.txt"), b"caf\xe9 au lait\n").unwrap();
    std::fs::write(f.root.join("pic.svg"), "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\"/>\n").unwrap();
    chat(&mut f.s, ChatCommand::Open);
    // An image and a binary file: the reading tools could not read them, so nothing is attached or offered.
    for name in ["logo.png", "data.bin"] {
        f.s.dispatch(Command::Open(f.root.join(name)));
        wait_quiet(&mut f.s);
        assert!(attached(&f.s).is_empty() && f.s.state().chat_offered().is_none(), "{name}: {:?}", attached(&f.s));
        assert_eq!(f.s.disabled(CommandId::ChatAddSelection), Some("Open a file of the project"), "{name}");
    }
    // Text in any presentation, with no caret placed yet: followed, and a question about it is answered.
    for name in ["table.csv", "notes.md", "latin.txt", "pic.svg", "orders.rb"] {
        f.s.dispatch(Command::Open(f.root.join(name)));
        wait_quiet(&mut f.s);
        assert_eq!(attached(&f.s), [follows(Reference::File(name.into()))], "{name}");
        let turns = view(&f.s).turns.len();
        ask(&mut f.s, "What is this?");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while view(&f.s).running().is_some() && std::time::Instant::now() < until { wait_quiet(&mut f.s); }
        let turn = &view(&f.s).turns[turns];
        assert_eq!((&turn.status, turn.answer.as_deref()), (&Status::Done, Some("It is text.")), "{name}");
    }
}

#[test]
fn the_panes_keys_chips_and_controls_mean_the_same_to_both_adapters() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("ok", &[("orders.rb", 3, 4)])]);
    let named = |name: &'static str| field_edit::Key { name, ..Default::default() };
    // AI Chat shows the pane, which takes the keys, and from the pane hides it.
    assert_eq!((f.s.chat_toggle(false), f.s.chat_toggle(true)), (ChatCommand::Open, ChatCommand::Open), "a hidden pane has no keys to give back");
    chat(&mut f.s, ChatCommand::Open);
    assert_eq!((f.s.chat_toggle(false), f.s.chat_toggle(true)), (ChatCommand::Open, ChatCommand::Close));

    // The pane's keys: menus pass on, its own commands run, the rest edits, scrolls, leaves or does nothing.
    assert_eq!(f.s.chat_pane_key(&named("p"), Some(CommandId::FindAction)), ChatKey::Menu);
    assert_eq!(f.s.chat_pane_key(&named("f10"), None), ChatKey::Menu);
    for id in [CommandId::AiChat, CommandId::ChatNew, CommandId::CancelChat, CommandId::ChatCopyAnswer, CommandId::ChatCopySelection, CommandId::WidenChat, CommandId::NarrowChat] {
        assert_eq!(f.s.chat_pane_key(&named("x"), Some(id)), ChatKey::Run(id));
        assert!(ChatKey::own(id), "{id:?} chosen from a menu the composer opened leaves the keys there");
    }
    for id in [CommandId::ChatAddSelection, CommandId::FindAction, CommandId::Save, CommandId::FocusTerminal] { assert!(!ChatKey::own(id), "{id:?} takes the keys with it"); }
    assert_eq!(f.s.chat_pane_key(&named("escape"), None), ChatKey::Leave);
    assert_eq!(f.s.chat_pane_key(&named("tab"), None), ChatKey::Ignored);
    for (name, older, page) in [("up", true, false), ("down", false, false), ("pageup", true, true), ("pagedown", false, true)] {
        assert_eq!(f.s.chat_pane_key(&named(name), None), ChatKey::Scroll { older, page }, "{name}");
    }
    assert_eq!(f.s.chat_pane_key(&named("enter"), None), ChatKey::Do(Command::Chat(ChatCommand::Send)));
    assert_eq!(f.s.chat_pane_key(&named("backspace"), None), ChatKey::Do(Command::Chat(ChatCommand::Remove(0))));
    let typed = field_edit::Key { name: "a", text: Some("a"), ..Default::default() };
    assert_eq!(f.s.chat_pane_key(&typed, None), ChatKey::Do(Command::Chat(ChatCommand::Edit(field_edit::Command::Insert("a".into())))));
    // A key bound to another command does not run it from the composer, and an unknown key does nothing.
    assert_eq!(f.s.chat_pane_key(&named("f3"), Some(CommandId::NextMatch)), ChatKey::Ignored);
    assert_eq!(f.s.chat_pane_key(&typed, Some(CommandId::Save)), ChatKey::Do(Command::Chat(ChatCommand::Edit(field_edit::Command::Insert("a".into())))));

    // The chips: what follows the editor, what was added, what is offered, each with what its parts do.
    let chip = |name: &str, kind, index| ChatChip { name: name.into(), kind, index };
    assert_eq!(f.s.state().chat_chips(), [chip("cart.rb", ChipKind::Follows, Some(0))]);
    highlight(&mut f.s, Some("lib"));
    chat(&mut f.s, ChatCommand::AddExplorerEntry);
    let chips = f.s.state().chat_chips();
    assert_eq!(chips, [chip("cart.rb", ChipKind::Follows, Some(0)), chip("lib/", ChipKind::Pinned, Some(1))]);
    assert_eq!((chips[0].remove(), chips[0].press()), (Some(ChatHit::Remove(0)), Some(ChatHit::Pin)), "the followed file is taken off by its ×, kept by a press");
    assert_eq!((chips[1].remove(), chips[1].press()), (Some(ChatHit::Remove(1)), None), "an added one stays until its ×");
    chat(&mut f.s, ChatCommand::Remove(0));
    let chips = f.s.state().chat_chips();
    assert_eq!(chips, [chip("lib/", ChipKind::Pinned, Some(0)), chip("cart.rb", ChipKind::Offered, None)]);
    assert_eq!((chips[1].remove(), chips[1].press()), (None, Some(ChatHit::Pin)), "the offered file is attached by a press");
    // A chip's width holds its name, its mark and a column either side; a cut name keeps the mark.
    assert_eq!((chips[0].width(), chips[0].label(8), chips[1].label(13)), (8, "lib/ ×".to_owned(), "+ cart.rb".to_owned()));
    let long = chip("a_long_name.rb", ChipKind::Pinned, Some(0));
    assert_eq!((long.width(), long.label(10), chip("a_long_name.rb", ChipKind::Offered, None).label(10)), (18, "a_lon… ×".to_owned(), "+ a_lon…".to_owned()));

    // Each control runs one command; closing the pane and opening cited lines give the keys back to the text.
    let hits = [
        (ChatHit::New, ChatCommand::New, "New", false), (ChatHit::Chats, ChatCommand::List, "Chats", false), (ChatHit::Close, ChatCommand::Close, "×", true), (ChatHit::Cancel, ChatCommand::Cancel, "Cancel", false),
        (ChatHit::Copy(2), ChatCommand::Copy(Some(2)), "Copy", false), (ChatHit::Cite { turn: 1, cite: 0 }, ChatCommand::OpenCite { turn: 1, cite: 0 }, "", true),
        (ChatHit::Canvas { turn: 1, drawn: 0 }, ChatCommand::OpenCanvas { turn: 1, drawn: 0 }, "", true), (ChatHit::Remove(3), ChatCommand::Remove(3), "", false), (ChatHit::Pin, ChatCommand::AddSelection, "", false),
    ];
    for (hit, command, label, leaves) in hits { assert_eq!((hit.act(), hit.label(), hit.leaves()), (ChatAct::Do(command), label, leaves), "{hit:?}"); }
    // The asks run the menu's commands, which take the keys only when their view opens; a card's control goes to its view.
    let asks = [(CommandId::LineageCameFrom, "← Trace back"), (CommandId::LineageGoesTo, "Trace forward →"), (CommandId::SketchCase, "Sketch")];
    assert_eq!(ChatHit::ASKS.map(|hit| (hit.act(), hit.label(), hit.leaves())).to_vec(), asks.map(|(id, label)| (ChatAct::Run(id), label, false)).to_vec());
    // Each says what it finds, short enough for the terminal pane's default width.
    assert_eq!(ChatHit::ASKS.map(ChatHit::tip), [Some("Finds where this value came from"), Some("Finds where this value ends up"), Some("Shows what this method does in a case")]);
    assert!(ChatHit::ASKS.iter().all(|hit| lenz_content::wrap::width(hit.tip().unwrap()) <= 37) && ChatHit::New.tip().is_none());
    for (kind, label) in [(CardKind::Lineage, "Open Lineage"), (CardKind::Sketch, "Open Sketch")] {
        let open = ChatHit::Open { kind, view: 7 };
        assert_eq!((open.act(), open.label(), open.leaves()), (ChatAct::Go { kind, view: 7 }, label, false));
    }
    // The hint shows only while the pane has the keys and no answer runs.
    assert_eq!((view(&f.s).hint(true), view(&f.s).hint(false)), (crate::agent::chat::rows::HINT, ""));
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    chat(&mut f.s, ChatCommand::Edit(field_edit::Command::Insert("Why?".into())));
    chat(&mut f.s, ChatCommand::Send);
    assert!(view(&f.s).running().is_some() && view(&f.s).hint(true).is_empty(), "Cancel shows in its place");
    chat(&mut f.s, ChatCommand::Cancel);
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    wait_quiet(&mut f.s);
}

/// The line over the pane's asks follows the caret, in the width it is given, and says what to do when they have nothing
/// to ask about.
#[test]
fn the_line_over_the_asks_names_the_value_at_the_caret() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    std::fs::write(f.root.join("long.rb"), "a_name_longer_than_the_pane = 1\n").unwrap();
    std::fs::write(d.path().join("outside.rb"), "count = 1\n").unwrap();
    let mut at = |line, column| { f.s.dispatch(Command::GoToLine(LineColumn { line, column: Some(column) })); f.s.chat_target(40) };
    assert_eq!(at(4, 14), "count, line 4");
    assert_eq!(at(4, 12), crate::agent::chat::rows::NO_TARGET);
    open(&mut f.s, Command::Open(d.path().join("outside.rb")), "outside.rb");
    assert_eq!(f.s.chat_target(40), super::lineage_work::NO_PROJECT_FILE);
    open(&mut f.s, Command::Open(f.root.join("long.rb")), "long.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 1, column: Some(1) }));
    // The name is cut, never its line.
    assert_eq!(f.s.chat_target(20), "a_name_long…, line 1");
}

#[test]
fn a_file_named_to_mislead_shows_marks_in_its_chip() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    let name = "a\u{202e}br\u{7}.rb";
    std::fs::write(f.root.join(name), "x = 1\n").unwrap();
    open(&mut f.s, Command::Open(f.root.join(name)), name);
    chat(&mut f.s, ChatCommand::Open);
    let chips = f.s.state().chat_chips();
    assert_eq!(chips.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a\u{fffd}br\u{fffd}.rb"]);
    assert!(!chips[0].label(40).chars().any(lenz_content::display::hides_text));
}

#[test]
fn a_lineage_or_sketch_asked_beside_a_chat_keeps_a_card_that_reads_its_view_until_the_view_goes() {
    use crate::agent::chat::rows::{Mark, RowKind};
    use crate::session::sketch_demo::{express, SHIPPING};
    use crate::session::{lineage_demo, LineageCommand, SketchCommand};
    use lenz_agent::result::lineage::Direction;
    use lenz_agent::result::sketch::Case;
    use std::sync::atomic::Ordering::Relaxed;
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is cast.", &[]), answer("Then it is doubled.", &[])]);
    let tracer = Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer(), lineage_demo::answer()], ..Default::default() });
    f.s.set_lineage_env(tracer.clone(), None);
    let sketcher = Arc::new(ScriptedAgent { answers: vec![express()], ..Default::default() });
    f.s.set_sketch_env(sketcher.clone(), None);
    let came_from = |s: &mut Session| s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    let traced = |s: &Session| s.state().lineage().map(|v| v.status.clone());
    let cards = |s: &Session| view(s).turns.iter().filter_map(|t| t.card.clone()).collect::<Vec<_>>();
    let rows = |s: &Session| s.state().chat_rows(60).into_iter().map(|r| (r.kind, r.text)).collect::<Vec<_>>();
    let row = |kind: RowKind, text: &str| (kind, text.to_owned());
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));

    // A session with no chat keeps no card, and a chat opened later shows none for what was asked before it.
    came_from(&mut f.s);
    settle(&mut f.s, |s| traced(s) == Some(Status::Done));
    assert!(f.s.state().chat().is_none() && f.s.state().chat_rows(60).is_empty() && f.s.state().chat_stamp() == 0);
    chat(&mut f.s, ChatCommand::Open);
    back(&mut f.s, "cart.rb");
    assert!(cards(&f.s).is_empty());
    assert_eq!(f.s.state().chat_stamp(), view(&f.s).stamp(), "a chat with no card reads no view");

    // A Lineage asked while a question runs: its card comes after the question, which is still the one Cancel
    // stops and the one its answer goes to.
    f.agent.hold.store(true, Relaxed);
    tracer.hold.store(true, Relaxed);
    ask(&mut f.s, "Why to_i?");
    settle(&mut f.s, |s| matches!(last(s).status, Status::Asking { .. }));
    came_from(&mut f.s);
    settle(&mut f.s, |s| matches!(traced(s), Some(Status::Asking { .. })));
    let request = f.s.state().lineage().unwrap().request;
    assert_eq!(cards(&f.s), [Card { kind: CardKind::Lineage, view: request, title: "Where did count come from?".into(), notes: vec![("Gathering the code…".into(), false)], live: vec![0], reopens: false }]);
    assert!(view(&f.s).turns[1].card.is_some() && view(&f.s).running().is_some_and(|t| t.question == "Why to_i?"));
    assert_eq!((f.s.disabled(CommandId::CancelChat), view(&f.s).hint(true)), (None, ""));
    let laid = f.s.state().chat_rows(60);
    let title = laid.iter().position(|r| r.text == "Lineage  Where did count come from?").expect("the card's title row");
    assert_eq!(rows(&f.s)[title - 1..], [row(RowKind::Blank, ""), row(RowKind::Question, "Lineage  Where did count come from?"), row(RowKind::Sent, "Asking local…"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]);
    assert_eq!(laid[title].marks, [(0..7, Mark::Strong)]);
    assert_eq!((laid[title + 3].marks.clone(), laid[title + 3].turn), (vec![(0..12, Mark::Open { kind: CardKind::Lineage, view: request })], 1));
    let asking = f.s.state().chat_stamp();
    f.agent.hold.store(false, Relaxed);
    settle(&mut f.s, |s| view(s).turns[0].answer.is_some());
    assert_eq!((view(&f.s).turns[0].status.clone(), view(&f.s).turns[1].answer.clone()), (Status::Done, None));

    // The card says what its view says, with no command telling the chat: the stamp moves when the view does.
    tracer.hold.store(false, Relaxed);
    settle(&mut f.s, |s| traced(s) == Some(Status::Done));
    assert_ne!(f.s.state().chat_stamp(), asking);
    assert!(rows(&f.s).ends_with(&[row(RowKind::Sent, "4 steps"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]), "{:?}", rows(&f.s));
    assert_eq!(cards(&f.s)[0].notes, [("Gathering the code…".to_owned(), false)], "the kept card is read only once its view goes");

    // A card is no question of its own, but the next one knows what the view shows, at its place in the conversation.
    ask(&mut f.s, "And then?");
    settle(&mut f.s, |s| last(s).answer.is_some());
    let sent = asked(&f).pop().unwrap();
    let at = |text: &str| sent.find(text).unwrap_or_else(|| panic!("{text} in {sent}"));
    assert!(at("You: It is cast.") < at("Lenz showed the user a Lineage: Where did count come from?\n1. orders.rb:3 `params[:qty]` = \"3\" (source · request, ") && at("It is open, with step 4 selected.") < at("The user asks:\nAnd then?"), "{sent}");
    assert!(sent.contains("\n3. cart.rb:3 `count` = 3 (transform, assigned from step 2, "), "{sent}");
    assert_eq!(last(&f.s).replayed, (1, 1));
    assert_eq!(view(&f.s).turns.iter().map(|t| t.card.is_some()).collect::<Vec<_>>(), [false, true, false]);

    // A Sketch beside the Lineage: each card reads its own view.
    std::fs::write(f.root.join("shipping.rb"), SHIPPING).unwrap();
    open(&mut f.s, Command::Open(f.root.join("shipping.rb")), "shipping.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut f.s, |s| s.disabled(CommandId::SketchCase).is_none());
    sketcher.hold.store(true, Relaxed);
    f.s.dispatch(Command::Sketch(SketchCommand::Ask { case: Case { subject: "speed".into(), value: ":express".into() }, compare: false }));
    settle(&mut f.s, |s| s.state().sketch().is_some_and(|v| matches!(v.runs[0].status, Status::Asking { .. })));
    assert!(f.s.state().lineage().is_some());
    let kept = cards(&f.s);
    assert_eq!((kept.len(), kept[1].kind, kept[1].title.as_str()), (2, CardKind::Sketch, "cost for speed = :express"));
    let shown = rows(&f.s);
    assert!(shown.contains(&row(RowKind::Sent, "4 steps")) && shown.contains(&row(RowKind::Cites, "Open Lineage")), "{shown:?}");
    assert_eq!((kept[0].reopens, kept[1].reopens, f.s.state().chat_closed()), (false, false, None));
    // Closed, the Lineage's card keeps what it showed and the way to it, which takes nothing from the Sketch at work.
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert_eq!((rows(&f.s), f.s.state().chat_closed()), (shown.clone(), Some((CardKind::Lineage, request))));
    assert_eq!((cards(&f.s)[0].notes.clone(), cards(&f.s)[0].reopens), (vec![("4 steps".to_owned(), false)], true));
    chat(&mut f.s, ChatCommand::Reopen { kind: CardKind::Lineage, view: request });
    assert!(f.s.state().lineage().is_some() && f.s.state().sketch().is_some_and(|v| v.runs[0].status.running()));
    assert!(shown.ends_with(&[row(RowKind::Question, "Sketch  cost for speed = :express"), row(RowKind::Sent, "Asking local…"), row(RowKind::Blank, ""), row(RowKind::Cites, "Open Sketch")]), "{shown:?}");

    // Closed while its Agent works, the card says so and has nothing to open.
    f.s.dispatch(Command::Sketch(SketchCommand::Close));
    assert_eq!(cards(&f.s)[1].notes, [("Closed before it answered".to_owned(), false)]);
    assert!(!rows(&f.s).contains(&row(RowKind::Cites, "Open Sketch")), "{:?}", rows(&f.s));

    // A Lineage that cannot start still shows why in its card; a new chat forgets the cards.
    std::fs::write(&f.paths.agents, "").unwrap();
    f.s.dispatch(Command::ReloadAgents);
    open(&mut f.s, Command::Open(f.root.join("cart.rb")), "cart.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    came_from(&mut f.s);
    let failed = rows(&f.s);
    assert!(matches!(traced(&f.s), Some(Status::Failed(_))) && failed[failed.len() - 3].0 == RowKind::Failed && failed.ends_with(&[row(RowKind::Blank, ""), row(RowKind::Cites, "Open Lineage")]), "{failed:?}");
    chat(&mut f.s, ChatCommand::New);
    assert!(view(&f.s).turns.is_empty() && f.s.state().lineage().is_some() && f.s.state().chat_closed().is_none());
    assert!(rows(&f.s).iter().all(|(kind, _)| *kind == RowKind::Note || *kind == RowKind::Blank));
}

#[test]
fn a_card_opens_its_closed_view_again_without_the_agent_and_checked_against_the_code_now() {
    use crate::agent::lineage::panel::Badge;
    use crate::session::sketch_demo::{express, SHIPPING};
    use crate::session::{lineage_demo, CanvasCommand, LineageCommand, SketchCommand};
    use lenz_agent::result::lineage::Direction;
    use lenz_agent::result::sketch::Case;
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    let tracer = Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer()], ..Default::default() });
    f.s.set_lineage_env(tracer.clone(), None);
    let sketcher = Arc::new(ScriptedAgent { answers: vec![express()], ..Default::default() });
    f.s.set_sketch_env(sketcher.clone(), None);
    std::fs::write(f.root.join("shipping.rb"), SHIPPING).unwrap();
    chat(&mut f.s, ChatCommand::Open);
    let cards = |s: &Session| view(s).turns.iter().filter_map(|t| t.card.as_ref()).map(|c| (c.kind, c.reopens)).collect::<Vec<_>>();
    let go = |s: &mut Session, kind: CardKind| {
        let crate::session::ChatAct::Go { kind, view } = s.state().card_control_for_test(kind).act() else { panic!("a card's control") };
        chat(s, ChatCommand::Reopen { kind, view });
        assert!(s.state().chat_card_open(kind, view), "{kind:?} is open");
    };
    assert_eq!(f.s.disabled(CommandId::FocusAgentPanel), Some("No canvas or Sketch is open"));

    // Asked, stepped and closed: the card has the way back, and so has Go to Canvas or Sketch.
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    f.s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    settle(&mut f.s, |s| s.state().lineage().is_some_and(|v| v.graph.is_some()));
    f.s.dispatch(Command::Canvas(CanvasCommand::Select(2)));
    settle(&mut f.s, |s| s.state().loading().is_none());
    let request = f.s.state().lineage().unwrap().request;
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    let closed = f.s.state().chat_stamp();
    assert_eq!((cards(&f.s), f.s.state().chat_closed(), f.s.disabled(CommandId::FocusAgentPanel)), (vec![(CardKind::Lineage, true)], Some((CardKind::Lineage, request)), None));

    // A Sketch, whose card is the second; then back to the Lineage, at the step it was on, its steps checked against
    // a line typed above them.
    open(&mut f.s, Command::Open(f.root.join("shipping.rb")), "shipping.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut f.s, |s| s.disabled(CommandId::SketchCase).is_none());
    f.s.dispatch(Command::Sketch(SketchCommand::Ask { case: Case { subject: "speed".into(), value: ":express".into() }, compare: false }));
    settle(&mut f.s, |s| s.state().sketch().is_some_and(|v| v.runs[0].sketch.is_some()));
    std::fs::write(f.root.join("orders.rb"), format!("# later\n{}", lineage_demo::ORDERS.replace("params[:qty]", "params[:count]"))).unwrap();
    go(&mut f.s, CardKind::Lineage);
    assert!(f.s.state().sketch().is_some() && f.s.state().chat_closed().is_none(), "the Sketch stays open");
    let v = f.s.state().lineage().unwrap();
    assert_eq!((v.request, v.status.clone(), v.selected(), v.badge(0)), (request, Status::Done, Some(2), Badge::Changed), "the first step's line reads differently now");
    assert!(v.badge(2) != Badge::Changed);
    assert_eq!(cards(&f.s).len(), 2, "no card is added");
    assert_ne!(f.s.state().chat_stamp(), closed);

    // And the Sketch, closed and opened again, the keys on the chip of its Case.
    f.s.dispatch(Command::Sketch(SketchCommand::Close));
    go(&mut f.s, CardKind::Sketch);
    let v = f.s.state().sketch().unwrap();
    assert_eq!((f.s.state().lineage().is_some(), v.title(), v.chip.is_some(), v.selected, v.runs[0].stale_lines()), (true, "cost for speed = :express".into(), true, None, 0));
    assert_eq!((tracer.asked.lock().unwrap().len(), sketcher.asked.lock().unwrap().len()), (1, 1), "no Agent ran again");
    // A Compare closed before its second Case answered opens with the first.
    sketcher.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    f.s.dispatch(Command::Sketch(SketchCommand::Ask { case: Case { subject: "speed".into(), value: ":standard".into() }, compare: true }));
    f.s.dispatch(Command::Sketch(SketchCommand::Close));
    let last = view(&f.s).turns[1].card.clone().unwrap();
    assert_eq!((last.title.as_str(), last.notes.last()), ("cost for speed = :express", Some(&("Closed before it answered".to_owned(), false))));
    go(&mut f.s, CardKind::Sketch);
    assert!(f.s.state().sketch().is_some_and(|v| v.runs.len() == 1 && !v.comparing && v.comparison.is_none()));

    // New Chat forgets the closed views with their cards; so does another folder.
    chat(&mut f.s, ChatCommand::New);
    assert!(f.s.state().chat_closed().is_none());
    f.s.dispatch(Command::Sketch(SketchCommand::Close));
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert_eq!((f.s.state().chat_closed(), f.s.disabled(CommandId::FocusAgentPanel)), (None, Some("No canvas or Sketch is open")), "a view without a card is gone");
}

#[test]
fn a_question_knows_closed_results_as_the_code_is_now_and_says_so_before_the_first_send() {
    use crate::session::sketch_demo::{express, SHIPPING};
    use crate::session::{lineage_demo, LineageCommand, SketchCommand};
    use lenz_agent::result::lineage::Direction;
    use lenz_agent::result::sketch::Case;
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Yes.", &[])]);
    f.s.set_lineage_env(Arc::new(ScriptedAgent { answers: vec![lineage_demo::answer()], ..Default::default() }), None);
    f.s.set_sketch_env(Arc::new(ScriptedAgent { answers: vec![express()], ..Default::default() }), None);
    std::fs::write(f.root.join("shipping.rb"), SHIPPING).unwrap();
    chat(&mut f.s, ChatCommand::Open);
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    f.s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    settle(&mut f.s, |s| s.state().lineage().is_some_and(|v| v.graph.is_some()));
    // One value is from a Recording: a run on this machine.
    let traced = f.s.state.traces.last_mut().unwrap();
    let probe = crate::agent::recording::Probe { file: "cart.rb".into(), line: 3, name: "count".into(), value: "7001".into(), hit: 1 };
    traced.record(crate::agent::recording::observe(traced.graph.as_ref().unwrap(), &[probe], &traced.examples()));
    open(&mut f.s, Command::Open(f.root.join("shipping.rb")), "shipping.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(5) }));
    settle(&mut f.s, |s| s.disabled(CommandId::SketchCase).is_none());
    f.s.dispatch(Command::Sketch(SketchCommand::Ask { case: Case { subject: "speed".into(), value: ":express".into() }, compare: false }));
    settle(&mut f.s, |s| s.state().sketch().is_some_and(|v| v.runs[0].sketch.is_some()));
    f.s.dispatch(Command::Sketch(SketchCommand::Close));
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    back(&mut f.s, "shipping.rb");
    // Both are closed, and a step's line changed since. A remote Agent is asked first, so what goes is said first.
    std::fs::write(f.root.join("orders.rb"), format!("# later\n{}", lineage_demo::ORDERS.replace("params[:qty]", "params[:count]"))).unwrap();
    std::fs::write(&f.paths.agents, REMOTE).unwrap();
    f.s.dispatch(Command::ReloadAgents);
    ask(&mut f.s, "Why 21?");
    settle(&mut f.s, |s| s.consent_text().is_some());
    let text = f.s.consent_text().unwrap();
    assert!(text.contains("Chat sends your message (it names shipping.rb), 2 Lineage or Sketch results it shows, with "), "{text}");
    f.s.dispatch(Command::ConsentChoice(ConsentChoice::Send));
    settle(&mut f.s, |s| last(s).answer.is_some());
    let sent = asked(&f).pop().unwrap();
    let at = |text: &str| sent.find(text).unwrap_or_else(|| panic!("{text} in {sent}"));
    assert!(at("a Lineage: Where did count come from?") < at("a Sketch: cost for speed = :express (lines 2–"), "{sent}");
    assert!(sent.contains("`params[:qty]` = \"3\" (an example; the user also has a recording of a real run, which you are not given) (source · request, changed since)") && !sent.contains("It is open"), "{sent}");
    assert!(sent.contains("\nFor speed = :express, where lines ") && sent.contains("\n2. base = base * 2 + 5  = 21  ← L7–8"), "{sent}");
    assert!(f.s.chat_sent_for_test().iter().all(|(pack, question)| !pack.contains("7001") && !question.contains("7001")), "a recorded value stays on this machine");
    // An Agent on this machine is given it.
    std::fs::write(&f.paths.agents, LOCAL).unwrap();
    f.s.dispatch(Command::ReloadAgents);
    ask(&mut f.s, "And 7001?");
    settle(&mut f.s, |s| last(s).answer.is_some());
    assert!(f.s.chat_sent_for_test().last().unwrap().1.contains("`count` = 7001 (the Agent said 3) (recorded in a real run) (transform, "), "{:?}", f.s.chat_sent_for_test().last());
}

#[test]
fn a_card_without_a_result_adds_nothing_to_a_question() {
    use crate::session::LineageCommand;
    use lenz_agent::result::lineage::Direction;
    use std::sync::atomic::{AtomicBool, Ordering};
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Yes.", &[])]);
    let agent = Arc::new(ScriptedAgent { hold: AtomicBool::new(true), ..Default::default() });
    f.s.set_lineage_env(agent.clone(), None);
    chat(&mut f.s, ChatCommand::Open);
    let trace = |s: &mut Session| {
        back(s, "cart.rb");
        s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
        s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None }));
    };
    let nothing = |f: &mut Fixture, question: &str| {
        ask(&mut f.s, question);
        settle(&mut f.s, |s| last(s).question == question && last(s).answer.is_some());
        let (sent, replayed) = (asked(f).pop().unwrap(), last(&f.s).replayed.1);
        assert!(sent.ends_with(question) && !sent.contains("Lenz showed") && replayed == 0, "{sent}");
    };
    let status = |s: &Session| s.state().lineage().map(|v| v.status.clone());
    trace(&mut f.s);
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Asking { .. })));
    nothing(&mut f, "While it runs?");
    f.s.dispatch(Command::Lineage(LineageCommand::Cancel));
    settle(&mut f.s, |s| status(s) == Some(Status::Cancelled));
    nothing(&mut f, "Once cancelled?");
    // The Agent gives no result.
    agent.hold.store(false, Ordering::Relaxed);
    trace(&mut f.s);
    settle(&mut f.s, |s| matches!(status(s), Some(Status::Failed(_))));
    nothing(&mut f, "Once failed?");
}

#[test]
fn a_view_is_kept_no_longer_than_its_card() {
    use crate::agent::lineage::LineageView;
    use lenz_agent::result::lineage::{Direction, Question};
    use lenz_agent::result::Anchor;
    let mut chat = ChatView::new();
    let question = Question { direction: Direction::CameFrom, at: Anchor { file: "cart.rb".into(), start: 4, end: 4, symbol: None } };
    for request in [1, 2] {
        let v = LineageView::new(request, question.clone(), "count".into(), None);
        assert!(crate::agent::chat::Kept::lineage(&v).is_none(), "nothing to open before an answer");
        chat.push(Turn::card(Card::lineage(&v)));
        chat.keep(Card { reopens: true, ..Card::lineage(&v) }, Some(crate::agent::chat::Kept::Lineage(Box::new(v))));
    }
    for n in 0..59 { chat.push(Turn::new(n, "q".into(), Vec::new())); }
    assert_eq!(chat.kept.iter().map(|k| k.key()).collect::<Vec<_>>(), [(CardKind::Lineage, 2)], "the sixty-first turn drops the first card and its view");
    // A view whose card went while it was open is not kept.
    chat.push(Turn::new(60, "q".into(), Vec::new()));
    let v = LineageView::new(2, question, "count".into(), None);
    chat.keep(Card::lineage(&v), Some(crate::agent::chat::Kept::Lineage(Box::new(v))));
    assert!(chat.kept.is_empty());
}

/// Types `text` in the composer, then waits for what its `@word` offers.
fn mention(s: &mut Session, text: &str) -> Vec<String> {
    chat(s, ChatCommand::Edit(field_edit::Command::Insert(text.into())));
    offered(s)
}

fn offered(s: &mut Session) -> Vec<String> {
    settle(s, |s| view(s).mention().is_none_or(|m| m.ready));
    view(s).mention().map(|m| m.hits.iter().map(Reference::full).collect()).unwrap_or_default()
}

#[test]
fn an_at_sign_offers_the_projects_files_and_folders_and_picking_one_attaches_it_and_names_it_in_the_question() {
    let d = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(d.path().join("project/lib/cart")).unwrap();
    std::fs::write(d.path().join("project/lib/cart/cart.rb"), "one\ntwo\n").unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    chat(&mut f.s, ChatCommand::Open);
    let s = &mut f.s;
    let key = |s: &Session, name: &'static str| s.chat_pane_key(&field_edit::Key { name, ..Default::default() }, None);
    let run = |s: &mut Session, name: &'static str| match key(s, name) { ChatKey::Do(command) => { s.dispatch(command); } other => panic!("{name}: {other:?}") };

    // A bare @ offers the open files; letters rank files and folders as Go to File does.
    assert_eq!(mention(s, "compare @"), ["cart.rb"]);
    assert_eq!(mention(s, "lib"), ["lib/", "lib/cart/", "lib/tax.rb", "lib/cart/cart.rb"]);
    assert_eq!(view(s).hint(true), crate::agent::chat::mention::HINT);
    let rows = view(s).mention_rows(true, 8, 2);
    assert_eq!(rows.iter().map(|r| (r.text.as_str(), r.selected, r.hit)).collect::<Vec<_>>(), [("lib/", true, Some(0)), ("…b/cart/", false, Some(1))], "cut at the start, which tells files of one name apart");
    assert!(view(s).mention_rows(false, 8, 2).is_empty(), "hidden while another panel has the keys");

    // Up and Down choose, in a circle, and a short list follows; Enter attaches the folder in place of the word.
    run(s, "down");
    run(s, "up");
    run(s, "up");
    assert_eq!(view(s).mention_rows(true, 40, 2).iter().map(|r| (r.text.clone(), r.selected)).collect::<Vec<_>>(), [("lib/tax.rb".to_owned(), false), ("lib/cart/cart.rb".into(), true)]);
    run(s, "down");
    run(s, "enter");
    assert_eq!((view(s).draft.as_str(), view(s).pinned.as_slice()), ("compare lib/ ", &[Reference::Folder("lib".into())][..]));
    assert!(view(s).mention().is_none() && view(s).turns.is_empty(), "nothing was sent");

    // A second file of one name is told apart by its path, Tab picks too, and a click picks the row it is on.
    assert_eq!(mention(s, "with @cart")[..2], ["cart.rb", "lib/cart/"]);
    run(s, "tab");
    let at = mention(s, "and @cart.rb").iter().position(|h| h == "lib/cart/cart.rb").unwrap();
    assert_eq!(ChatHit::Mention(at).act(), ChatAct::Do(ChatCommand::PickMention(Some(at))));
    chat(s, ChatCommand::PickMention(Some(99)));
    assert_eq!(view(s).draft, "compare lib/ with cart.rb and @cart.rb", "a row that is gone picks nothing");
    chat(s, ChatCommand::PickMention(Some(at)));
    assert_eq!(view(s).draft, "compare lib/ with cart.rb and lib/cart/cart.rb ");
    assert_eq!(view(s).pinned.len(), 3);

    // Lines: in order, within the file, and only files that have them.
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    let cart_lines = CART.lines().count();
    assert_eq!(mention(s, "@cart.rb:9999-2"), [format!("cart.rb:2–{cart_lines}"), "lib/cart/cart.rb:2".into()]);
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert_eq!(mention(s, "@cart.rb:3-4"), ["cart.rb:3–4"]);
    run(s, "enter");
    assert_eq!((view(s).draft.as_str(), view(s).pinned.last()), ("cart.rb:3–4 ", Some(&lines("cart.rb", 3, 4))));

    // A word in the middle keeps the space after it; an address or a selection is no name.
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    mention(s, "see @tax now");
    chat(s, ChatCommand::Edit(field_edit::Command::Select { anchor: 6, caret: 6 }));
    assert_eq!(offered(s), ["lib/tax.rb"]);
    run(s, "enter");
    assert_eq!(view(s).draft, "see tax.rb now");
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert!(mention(s, "me@cart").is_empty() && view(s).mention().is_none());
}

#[test]
fn enter_waits_for_the_names_ranking_escape_closes_the_list_and_a_late_ranking_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("ok", &[])]);
    chat(&mut f.s, ChatCommand::Open);
    let s = &mut f.s;
    let key = |s: &Session, name: &'static str| s.chat_pane_key(&field_edit::Key { name, ..Default::default() }, None);

    // Typed faster than it is ranked: Enter neither sends `@orders` nor attaches what `@` offered.
    mention(s, "@");
    chat(s, ChatCommand::Edit(field_edit::Command::Insert("orders".into())));
    assert!(view(s).mention().is_some_and(|m| !m.ready && !m.hits.is_empty()), "the old rows stay until the new ones come");
    assert_eq!((key(s, "enter"), key(s, "tab")), (ChatKey::Ignored, ChatKey::Ignored));
    let late = Completion::ChatMention { generation: s.state().project().unwrap().generation(), seq: 1, hits: vec![Reference::File("late.rb".into())] };
    s.dispatch(late);
    assert!(view(s).mention().is_some_and(|m| !m.ready), "an older ranking is not this name's");
    assert_eq!(offered(s), ["orders.rb"]);

    // Escape closes the list and keeps the keys and the text; the word then sends as it is.
    assert_eq!(key(s, "escape"), ChatKey::Do(Command::Chat(ChatCommand::CloseMention)));
    chat(s, ChatCommand::CloseMention);
    chat(s, ChatCommand::Edit(field_edit::Command::Insert(".rb".into())));
    assert!(view(s).mention().is_none(), "closed until the word is gone");
    assert_eq!((key(s, "escape"), key(s, "enter")), (ChatKey::Leave, ChatKey::Do(Command::Chat(ChatCommand::Send))));
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert_eq!(mention(s, "@tax"), ["lib/tax.rb"]);

    // Nothing matches: the list says so, and Enter sends.
    assert!(mention(s, "zzz").is_empty());
    assert_eq!(view(s).mention_rows(true, 40, 8).iter().map(|r| (r.text.as_str(), r.hit)).collect::<Vec<_>>(), [("No file or folder matches", None)]);
    assert_eq!(key(s, "enter"), ChatKey::Do(Command::Chat(ChatCommand::Send)));

    // A full chat attaches nothing more and leaves the word.
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    for n in 1..=MAX_REFERENCES as u32 { s.state.chat.as_mut().unwrap().pinned.push(lines("cart.rb", n, n)); }
    mention(s, "@tax");
    chat(s, ChatCommand::PickMention(None));
    assert_eq!((view(s).draft.as_str(), view(s).pinned.len()), ("@tax", MAX_REFERENCES));

    // Scattered letters are no match; the starts of a path's words are.
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert!(mention(s, "@ordb").is_empty());
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert_eq!(mention(s, "@lt"), ["lib/tax.rb"]);

    // Another folder: its own files, and until they are known nothing of the ones listed before.
    chat(s, ChatCommand::Edit(field_edit::Command::Clear));
    assert_eq!(mention(s, "@tax"), ["lib/tax.rb"]);
    let other = d.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("taxes.py"), "x = 1\n").unwrap();
    s.dispatch(Command::OpenRoot(other));
    assert!(view(s).mention().is_some_and(|m| !m.ready && m.hits.is_empty()));
    assert_eq!(key(s, "enter"), ChatKey::Ignored);
    settle(s, scanned);
    assert_eq!(offered(s), ["taxes.py"]);
}

#[test]
fn dragged_paths_are_attached_when_they_are_the_projects() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, Vec::new());
    let outside = d.path().join("outside.rb");
    std::fs::write(&outside, "x = 1\n").unwrap();
    chat(&mut f.s, ChatCommand::AddPaths(vec![f.root.join("orders.rb"), f.root.join("lib"), f.root.clone(), outside.clone()]));
    assert!(view(&f.s).shown);
    assert_eq!(view(&f.s).pinned, [Reference::File("orders.rb".into()), Reference::Folder("lib".into()), Reference::Folder(String::new())]);
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("outside.rb was not attached: the chat attaches files and folders of the open project"));
    chat(&mut f.s, ChatCommand::AddPaths(vec![outside, f.root.join("gone.rb")]));
    assert_eq!(f.s.state().messages.last().map(String::as_str), Some("2 files were not attached: the chat attaches files and folders of the open project"));
}

/// `draw_canvas`'s arguments: a stop in cart.rb and `notes` after it, each with a way to the next.
pub(super) fn drawing(id: &str, title: &str, notes: usize) -> serde_json::Value {
    let mut nodes = vec![serde_json::json!({"id": "s0", "title": "Cart#add", "at": {"file": "cart.rb", "name": "Cart.add", "lines": [2, 5]}})];
    nodes.extend((1..=notes).map(|n| serde_json::json!({"id": format!("s{n}"), "kind": "step", "title": format!("Step {n}")})));
    let edges: Vec<_> = (1..=notes).map(|n| serde_json::json!({"from": format!("s{}", n - 1), "to": format!("s{n}")})).collect();
    serde_json::json!({"id": id, "canvas": {"shape": "steps", "title": title, "nodes": nodes, "edges": edges}})
}

/// The canvases of the shown chat: their names, titles and how many stops they have.
fn canvases(s: &Session) -> Vec<(String, String, usize)> { view(s).canvases.iter().map(|c| (c.name.clone(), c.view.canvas().title.clone(), c.view.rows())).collect() }

fn canvas(name: &str, title: &str, stops: usize) -> (String, String, usize) { (name.into(), title.into(), stops) }

/// What its Agent draws from now on, and what Lenz answered it.
pub(super) fn draws(f: &Fixture, all: Vec<serde_json::Value>) { *f.agent.draws.lock().unwrap() = all; }

pub(super) fn replies(f: &Fixture) -> Vec<String> { std::mem::take(&mut *f.agent.replies.lock().unwrap()) }

#[test]
fn a_drawing_shows_before_the_answer_and_stays_after_cancel() {
    use crate::agent::chat::rows::{Mark, RowKind};
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    draws(&f, vec![drawing("how-add", "How an item is added", 2)]);
    ask(&mut f.s, "Draw how add works");
    let before = f.s.state().chat_stamp();
    settle(&mut f.s, |s| !view(s).canvases.is_empty());
    assert_eq!((canvases(&f.s), last(&f.s).drawn.clone()), (vec![canvas("how-add", "How an item is added", 3)], vec!["how-add".to_owned()]));
    assert!(view(&f.s).running().is_some() && last(&f.s).answer.is_none(), "it shows while the Agent still works");
    assert_ne!(f.s.state().chat_stamp(), before);
    assert_eq!(replies(&f), ["Shown to the user as \"How an item is added\": 3 stops. Lenz confirms 0 of 2 ways; the others are drawn hollow. Only 1 of 3 stops say where their code is: give the others `at`, so that the user can go there. Draw again under the same id to change it."]);
    let laid = f.s.state().chat_rows(60);
    let at = laid.iter().position(|r| r.kind == RowKind::Change).expect("the canvas's row");
    let row = &laid[at];
    assert!(row.text.starts_with("Canvas  How an item is added · 3 stops  ") && row.text.ends_with("  Open") && row.text.chars().count() == 60, "{:?}", row.text);
    let open = row.marks.iter().find(|(_, mark)| *mark == Mark::Canvas(0)).expect("its control");
    assert_eq!((&row.text[open.0.clone()], ChatHit::of(open.1, 0)), ("Open", Some(ChatHit::Canvas { turn: 0, drawn: 0 })));
    assert_eq!((laid[0].kind, laid[at - 1].kind, laid[at + 1].kind), (RowKind::Question, RowKind::Blank, RowKind::Blank), "under the question, before what the Agent does: {laid:?}");
    // In a narrow pane the title gives way and the control stays.
    let narrow = f.s.state().chat_rows(24);
    assert!(narrow.iter().any(|r| r.kind == RowKind::Change && r.text.ends_with("…  Open") && r.text.chars().count() <= 24), "{narrow:?}");

    chat(&mut f.s, ChatCommand::Cancel);
    wait_quiet(&mut f.s);
    assert_eq!((last(&f.s).status.clone(), canvases(&f.s).len()), (Status::Cancelled, 1));
    assert!(f.s.state().chat_rows(60).iter().any(|r| r.kind == RowKind::Change), "its card stays too");

    // The next question tells an Agent that keeps no conversation what it drew.
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    draws(&f, vec![]);
    chat(&mut f.s, ChatCommand::Send);
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let sent = asked(&f).pop().unwrap();
    assert!(sent.contains("You: (no answer)\n[You drew the canvas \"how-add\": How an item is added, 3 stops.]\n"), "{sent}");
}

#[test]
fn a_second_drawing_takes_the_first_ones_place() {
    use crate::agent::chat::rows::RowKind;
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    draws(&f, vec![drawing("how-add", "First", 2), drawing("how-sum", "The sum", 1), drawing("how-add", "Second", 4)]);
    ask(&mut f.s, "Draw how add works");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(canvases(&f.s), [canvas("how-add", "Second", 5), canvas("how-sum", "The sum", 2)]);
    assert_eq!(last(&f.s).drawn, ["how-add", "how-sum"], "its card is there once");
    assert_eq!(f.s.state().chat_rows(60).iter().filter(|r| r.kind == RowKind::Change).count(), 2);
    // A later question changes it too: both its turns show what it is now.
    draws(&f, vec![drawing("how-add", "Third", 1)]);
    ask(&mut f.s, "Shorter, please");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!((canvases(&f.s).len(), canvases(&f.s)[0].clone()), (2, canvas("how-add", "Third", 2)));
    assert_eq!(f.s.state().chat_rows(60).iter().filter(|r| r.text.starts_with("Canvas  Third · 2 stops")).count(), 2);
}

#[test]
fn two_chats_may_use_the_same_id() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvas.", &[])]);
    draws(&f, vec![drawing("how-add", "Here", 2)]);
    ask(&mut f.s, "Draw how add works");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let first = view(&f.s).id;
    chat(&mut f.s, ChatCommand::New);
    assert!(view(&f.s).canvases.is_empty());
    draws(&f, vec![drawing("how-add", "There", 3)]);
    ask(&mut f.s, "Draw how add works");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(canvases(&f.s), [canvas("how-add", "There", 4)]);
    chat(&mut f.s, ChatCommand::Show(first));
    assert_eq!(canvases(&f.s), [canvas("how-add", "Here", 3)]);
}

#[test]
fn a_seventeenth_canvas_is_refused_with_the_ids() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("Look at the canvases.", &[])]);
    draws(&f, (1..=15).map(|n| drawing(&format!("c{n}"), "One", 1)).collect());
    ask(&mut f.s, "Draw everything");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    replies(&f);
    // Those of earlier questions count; one drawn again does not.
    draws(&f, vec![drawing("c16", "One", 1), drawing("c17", "One", 1), drawing("c3", "Again", 1)]);
    ask(&mut f.s, "And more");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    let said = replies(&f);
    assert!(said[0].starts_with("Shown to the user") && said[2].starts_with("Shown to the user as \"Again\""), "{said:?}");
    assert_eq!(said[1], "Lenz did not accept this canvas. Fix these and draw it again:\n- this chat has 16 canvases; draw again under one of their ids: c1, c2, c3, c4, c5, c6, c7, c8, c9, c10, c11, c12, c13, c14, c15, c16\n");
    assert_eq!((view(&f.s).canvases.len(), last(&f.s).drawn.clone()), (16, vec!["c16".to_owned(), "c3".to_owned()]));
}

#[test]
fn a_canvas_too_wide_to_follow_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![answer("It is too much.", &[])]);
    let mut wide = drawing("wide", "Everything", 18);
    let canvas = &mut wide["canvas"];
    canvas["edges"] = (1..=17).flat_map(|n| [serde_json::json!({"from": "s0", "to": format!("s{n}")}), serde_json::json!({"from": format!("s{n}"), "to": "s18"})]).collect();
    draws(&f, vec![wide]);
    ask(&mut f.s, "Draw everything");
    settle(&mut f.s, |s| last(s).status == Status::Done);
    assert_eq!(replies(&f), ["Lenz did not accept this canvas. Fix these and draw it again:\n- it needs 17 lines side by side, and a reader can follow 12; leave out side ways or draw two canvases\n"]);
    assert!(view(&f.s).canvases.is_empty() && last(&f.s).drawn.is_empty());
}

#[test]
fn a_guided_agent_is_not_told_of_drawing() {
    let d = tempfile::tempdir().unwrap();
    for (mode, told) in [("guided", false), ("explore", true)] {
        let mut f = fixture(&d.path().join(mode), &format!("{LOCAL}mode = \"{mode}\"\n"), vec![answer("Here.", &[])]);
        ask(&mut f.s, "Draw how add works");
        settle(&mut f.s, |s| last(s).status == Status::Done);
        let system = f.agent.told.lock().unwrap().pop().unwrap();
        assert_eq!(system.contains("draw it with draw_canvas"), told, "{mode}: {system}");
    }
}
