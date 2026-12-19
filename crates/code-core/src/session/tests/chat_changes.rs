//! The changes an Agent proposes in the chat, through the session with a scripted Agent: what each question changed is
//! shown with its answer, applied to drafts and undone one by one or all at once, found again after other edits, and
//! refused where the code reads differently. Every test uses temporary folders and an in-memory keyring.
use super::chat::{answer, ask, asked, chat, fixture, last, sent, view, Fixture};
use super::*;
use crate::agent::chat::changes::State::{self, Applied, Changed, Proposed, Undone};
use crate::agent::chat::Status;
use crate::session::lineage_demo::{CART, LOCAL, ORDERS};
use crate::session::{ChatCommand, ScriptedAgent};
use serde_json::json;

const INTEGER: (&str, &str, &str) = ("cart.rb", "qty.to_i", "Integer(qty)");

/// A project whose Agent makes these changes (file, old, new) before its answer.
fn proposing(d: &Path, changes: &[(&str, &str, &str)]) -> Fixture {
    let mut f = fixture(d, LOCAL, vec![]);
    f.s.enable_text_input_for_test();
    agent(&mut f, changes, vec![answer("Done.", &[])]);
    f
}

fn agent(f: &mut Fixture, changes: &[(&str, &str, &str)], answers: Vec<String>) {
    let changes = changes.iter().map(|(file, old, new)| json!({"file": file, "old": old, "new": new})).collect();
    f.agent = Arc::new(ScriptedAgent { answers, changes: std::sync::Mutex::new(changes), ..Default::default() });
    f.s.set_chat_env(f.agent.clone());
}

fn answered(s: &mut Session, question: &str) {
    ask(s, question);
    settle(s, |s| !last(s).status.running());
    assert_eq!(last(s).status, Status::Done, "{:?}", last(s).status_text());
}

fn states(s: &Session) -> Vec<State> { s.chat_changes_for_test().into_iter().map(|c| c.1).collect() }

fn run(s: &mut Session, change: Option<usize>, undo: bool) {
    let turn = view(s).turns.len() - 1;
    chat(s, ChatCommand::Change { turn, change, undo });
}

fn trust(s: &mut Session) {
    s.dispatch(Command::SetProjectToolsTrusted(true));
    settle(s, |s| s.folder_trust() == Some(crate::semantics::provider::Trust::Trusted));
}

fn at_once(s: &mut Session) {
    trust(s);
    chat(s, ChatCommand::AtOnce);
    assert!(s.state().chat_at_once() && s.state().setting(CommandId::ChatAtOnce) == Some(true));
}

/// The text of `file` as a tab has it.
fn draft(f: &Fixture, file: &str) -> String { f.s.agent_workspace().unwrap().text_of(file).unwrap().to_string() }

/// Takes what still comes in for `ms`: for what must not happen, which has no state to wait for.
fn drain(s: &mut Session, ms: u64) {
    let until = std::time::Instant::now() + Duration::from_millis(ms);
    while std::time::Instant::now() < until {
        while let Ok(c) = s.completions().try_recv() { s.dispatch(c); }
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn message(s: &Session) -> &str { s.state().messages.last().map_or("", |m| m) }

/// Types `text` at the start of line `line` of the file shown.
fn type_at(s: &mut Session, line: u32, text: &str) {
    s.dispatch(Command::GoToLine(LineColumn { line, column: None }));
    s.dispatch(Command::InsertText { text: text.into(), kind: crate::text::EditKind::Typing });
}

#[test]
fn the_agent_sees_the_unsaved_edits_of_a_file_behind_another_tab() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, vec![]);
    f.s.enable_text_input_for_test();
    type_at(&mut f.s, 1, "# only in the draft\n");
    open(&mut f.s, Command::OpenRetained(f.root.join("orders.rb")), "orders.rb");
    let text = f.s.agent_workspace().unwrap().text_of("cart.rb").unwrap();
    assert!(text.starts_with("# only in the draft\nclass Cart"), "{text}");
}

#[test]
fn changes_are_applied_to_drafts_and_undone_one_by_one_or_all_at_once() {
    let d = tempfile::tempdir().unwrap();
    let total = ORDERS.lines().find(|l| l.trim().len() > 8 && ORDERS.matches(l.trim()).count() == 1).unwrap().trim();
    let mut f = proposing(d.path(), &[INTEGER, ("orders.rb", total, "nil")]);
    let shown = f.s.state().active().unwrap().id;
    answered(&mut f.s, "Make qty strict");
    assert_eq!(states(&f.s), [Proposed, Proposed]);
    assert_eq!((draft(&f, "cart.rb"), f.s.state().tabs().len()), (CART.into(), 1), "nothing changes by itself");

    run(&mut f.s, Some(0), false);
    settle(&mut f.s, |s| states(s) == [Applied, Proposed]);
    assert_eq!(draft(&f, "cart.rb"), CART.replace("qty.to_i", "Integer(qty)"));
    assert_eq!(message(&f.s), "Applied 1 change to cart.rb. Save to write it");
    assert_eq!(std::fs::read_to_string(f.root.join("cart.rb")).unwrap(), CART, "only the draft");

    // The other one is in a file no tab has: it opens behind the shown one.
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| states(s) == [Applied, Applied]);
    assert_eq!(draft(&f, "orders.rb"), ORDERS.replace(total, "nil"));
    assert_eq!((f.s.state().tabs().len(), f.s.state().active().unwrap().id, message(&f.s)), (2, shown, "Applied 1 change to orders.rb. Save to write it"));

    run(&mut f.s, None, true);
    settle(&mut f.s, |s| states(s) == [Undone, Undone]);
    assert_eq!((draft(&f, "cart.rb"), draft(&f, "orders.rb"), message(&f.s)), (CART.into(), ORDERS.into(), "Undid 2 changes in 2 files"));
    // And again, through the menu; the editor's own Undo counts as well.
    assert_eq!((f.s.disabled(CommandId::ChatUndoChanges), f.s.disabled(CommandId::ChatApplyChanges)), (Some("None of the chat's last changes is applied"), None));
    let command = f.s.state().chat_command_of(CommandId::ChatApplyChanges).unwrap();
    chat(&mut f.s, command);
    settle(&mut f.s, |s| states(s) == [Applied, Applied]);
    assert_eq!(f.s.disabled(CommandId::ChatApplyChanges), Some("None of the chat's last changes can be applied"));
    f.s.dispatch(Command::Undo { tab: shown });
    settle(&mut f.s, |s| states(s) == [Undone, Applied]);
    assert_eq!(draft(&f, "cart.rb"), CART);
}

#[test]
fn a_change_is_found_after_other_edits_and_refused_where_the_code_is_another() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[INTEGER]);
    answered(&mut f.s, "Make qty strict");
    let place = |s: &Session| s.chat_changes_for_test()[0].0.clone();
    let line: u32 = place(&f.s).rsplit(':').next().unwrap().parse().unwrap();
    type_at(&mut f.s, 1, "# one\n# two\n");
    settle(&mut f.s, |s| place(s) == format!("cart.rb:{}", line + 2));
    chat(&mut f.s, ChatCommand::OpenChange { turn: 0, change: 0 });
    let tab = f.s.state().active().unwrap();
    assert_eq!(f.s.state().view(tab.id).unwrap().snapshot().line_of(tab.selection().unwrap().head), line as usize + 1);
    run(&mut f.s, Some(0), false);
    settle(&mut f.s, |s| states(s) == [Applied]);
    assert_eq!(draft(&f, "cart.rb"), format!("# one\n# two\n{}", CART.replace("qty.to_i", "Integer(qty)")));
    run(&mut f.s, Some(0), true);
    settle(&mut f.s, |s| states(s) == [Undone]);

    // Pressed before Lenz has looked at the edit on that line: it says so, and leaves the line alone.
    type_at(&mut f.s, line + 2, "mine ");
    let edited = draft(&f, "cart.rb");
    run(&mut f.s, Some(0), false);
    settle(&mut f.s, |s| states(s) == [Changed]);
    assert_eq!((draft(&f, "cart.rb"), message(&f.s)), (edited, "1 change was not applied: the code there changed since"));
    assert!(!chat(&mut f.s, ChatCommand::Change { turn: 0, change: Some(0), undo: false }).repaint, "nothing to press");

    // A file no tab has, changed on disk by something else.
    agent(&mut f, &[("lib/tax.rb", "RATE", "TAX_RATE")], vec![answer("Done.", &[])]);
    answered(&mut f.s, "Rename it");
    assert_eq!(states(&f.s), [Proposed]);
    let now = std::fs::read_to_string(f.root.join("lib/tax.rb")).unwrap().replace("RATE", "TAX_RATE");
    std::fs::write(f.root.join("lib/tax.rb"), now).unwrap();
    settle(&mut f.s, |s| states(s) == [Applied]);
}

#[test]
fn a_chat_applies_at_once_only_where_the_user_said_so_and_the_folder_is_trusted() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[INTEGER]);
    assert_eq!(f.s.disabled(CommandId::ChatAtOnce), Some("Trust this folder first: in Restricted mode you apply each change"));
    chat(&mut f.s, ChatCommand::AtOnce);
    assert!(!f.s.state().chat_at_once());
    at_once(&mut f.s);
    answered(&mut f.s, "Make qty strict");
    settle(&mut f.s, |s| states(s) == [Applied]);
    assert_eq!((draft(&f, "cart.rb"), std::fs::read_to_string(f.root.join("cart.rb")).unwrap()), (CART.replace("qty.to_i", "Integer(qty)"), CART.into()));
    run(&mut f.s, None, true);
    settle(&mut f.s, |s| states(s) == [Undone]);

    // It is this conversation's: another starts with the user applying.
    chat(&mut f.s, ChatCommand::New);
    assert!(!f.s.state().chat_at_once());
    // An answer behind the shown conversation applies its own changes there, and moves no tab.
    let first = f.s.state().chat_conversations().nth(1).unwrap().id;
    chat(&mut f.s, ChatCommand::Show(first));
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    ask(&mut f.s, "Once more");
    sent(&mut f, 2);
    chat(&mut f.s, ChatCommand::New);
    open(&mut f.s, Command::OpenRetained(f.root.join("orders.rb")), "orders.rb");
    f.agent.hold.store(false, std::sync::atomic::Ordering::Relaxed);
    settle(&mut f.s, |s| s.state().messages.iter().any(|m| m.starts_with("Applied 1 change to cart.rb")));
    assert!(f.s.state().active().unwrap().source().ends_with("orders.rb"));
    assert_eq!(draft(&f, "cart.rb"), CART.replace("qty.to_i", "Integer(qty)"));
}

#[test]
fn what_a_stopped_question_had_changed_is_shown_or_dropped_but_never_applied() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[INTEGER]);
    at_once(&mut f.s);
    // Its answer cites a line that is not there, until it has no tries left: the answer is kept without it.
    agent(&mut f, &[INTEGER], vec![answer("Done.", &[("cart.rb", 900, 901)])]);
    ask(&mut f.s, "Make qty strict");
    settle(&mut f.s, |s| !last(s).status.running());
    drain(&mut f.s, 300);
    assert_eq!((last(&f.s).answer.as_deref(), states(&f.s)), (Some("Done."), vec![Proposed]));
    assert_eq!(draft(&f, "cart.rb"), CART);

    agent(&mut f, &[INTEGER], vec![answer("Done.", &[])]);
    f.agent.hold.store(true, std::sync::atomic::Ordering::Relaxed);
    chat(&mut f.s, ChatCommand::Edit(lenz_content::field_edit::Command::SelectAll));
    ask(&mut f.s, "Again");
    sent(&mut f, 1);
    chat(&mut f.s, ChatCommand::Cancel);
    drain(&mut f.s, 300);
    assert!(last(&f.s).changes.is_empty());
    assert_eq!(draft(&f, "cart.rb"), CART);
}

#[test]
fn the_next_question_says_what_became_of_the_last_changes() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[INTEGER]);
    answered(&mut f.s, "Make qty strict");
    let place = f.s.chat_changes_for_test()[0].0.clone();
    answered(&mut f.s, "Why?");
    assert!(!asked(&f)[0].contains("What became of") && asked(&f)[1].contains(&format!("What became of the changes you proposed last. Not applied: {place}.")), "{}", asked(&f)[1]);
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| states(s) == [Applied]);
    answered(&mut f.s, "And now?");
    assert!(asked(&f)[2].contains(&format!("In the project now: {place}.")), "{}", asked(&f)[2]);
}

#[cfg(unix)]
#[test]
fn a_link_into_gits_own_files_is_never_changed() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[("settings", "a", "b")]);
    std::fs::create_dir_all(f.root.join(".git")).unwrap();
    std::fs::write(f.root.join(".git/config"), "a\n").unwrap();
    std::os::unix::fs::symlink(f.root.join(".git/config"), f.root.join("settings")).unwrap();
    answered(&mut f.s, "Change it");
    assert_eq!(states(&f.s), [Proposed]);
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| message(s).contains("belongs to Git"));
    assert_eq!((f.s.state().tabs().len(), std::fs::read_to_string(f.root.join(".git/config")).unwrap()), (1, "a\n".into()));
}

#[test]
fn after_a_restart_the_changes_are_there_and_stand_as_the_files_say() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[INTEGER]);
    answered(&mut f.s, "Make qty strict");
    run(&mut f.s, Some(0), false);
    settle(&mut f.s, |s| states(s) == [Applied]);
    drop(f);
    // The draft was never saved, so the file has the old line again.
    let mut f = proposing(d.path(), &[]);
    chat(&mut f.s, ChatCommand::List);
    settle(&mut f.s, |s| s.state().chats_read_for_test());
    let id = f.s.state.chat_list.as_ref().unwrap().past[0].id;
    chat(&mut f.s, ChatCommand::Show(id));
    settle(&mut f.s, |s| !s.state().chat_listed() && states(s) == [Undone]);
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| message(s).contains("A recovered draft of this file is undecided"));
    assert_eq!(states(&f.s), [Undone], "the draft kept from the earlier run comes first");
    f.s.dispatch(Command::ShowRecoveredDrafts);
    let ticket = f.s.recovery_prompt().unwrap().ticket;
    f.s.dispatch(Command::ChooseRecoveredDraft { ticket, choice: crate::recovery::Choice::Discard });
    settle(&mut f.s, |s| s.state().view(s.state().active().unwrap().id).unwrap().edit_disabled().is_none());
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| states(s) == [Applied]);
    assert_eq!(draft(&f, "cart.rb"), CART.replace("qty.to_i", "Integer(qty)"));
}

#[test]
fn a_file_with_windows_line_endings_keeps_them() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[("win.rb", "one\ntwo\n", "one\n2\nmore\n")]);
    std::fs::write(f.root.join("win.rb"), "one\r\ntwo\r\nthree\r\n").unwrap();
    answered(&mut f.s, "Change it");
    run(&mut f.s, None, false);
    settle(&mut f.s, |s| states(s) == [Applied]);
    open(&mut f.s, Command::OpenRetained(f.root.join("win.rb")), "win.rb");
    let tab = f.s.state().active().unwrap().id();
    f.s.dispatch(Command::Save { tab });
    settle(&mut f.s, |s| !s.state().tab_dirty(tab));
    assert_eq!(std::fs::read_to_string(f.root.join("win.rb")).unwrap(), "one\r\n2\r\nmore\r\nthree\r\n");
    run(&mut f.s, None, true);
    settle(&mut f.s, |s| states(s) == [Undone]);
}

/// What typing costs while a conversation with changes is shown, against the same conversation hidden: 40 changed files
/// (the most one answer has), 31 tabs. `cargo test --locked --release -p code-core chat_changes_release_probe -- --ignored --nocapture`
#[test]
#[ignore = "explicit release probe of typing beside shown changes"]
fn chat_changes_release_probe() {
    let d = tempfile::tempdir().unwrap();
    let mut f = proposing(d.path(), &[]);
    let names: Vec<String> = (0..40).map(|n| format!("lib/part_{n:02}.rb")).collect();
    for name in &names { std::fs::write(f.root.join(name), format!("# a line of the file\n{}", "total = total + 1\n".repeat(400))).unwrap(); }
    let changes: Vec<_> = names.iter().map(|name| (name.as_str(), "# a line of the file", "# another line")).collect();
    agent(&mut f, &changes, vec![answer("Done.", &[])]);
    answered(&mut f.s, "Change them all");
    assert_eq!(states(&f.s).len(), 40);
    for name in &names[..30] { open(&mut f.s, Command::OpenRetained(f.root.join(name)), name); }
    drain(&mut f.s, 500);
    let mut times = [Vec::new(), Vec::new()];
    for block in 0..40 {
        let shown = block % 2;
        f.s.state.chat.as_mut().unwrap().shown = shown == 1;
        for _ in 0..50 {
            let start = std::time::Instant::now();
            f.s.dispatch(Command::InsertText { text: "x".into(), kind: crate::text::EditKind::Typing });
            times[shown].push(start.elapsed().as_secs_f64() * 1e6);
        }
        drain(&mut f.s, 60);
    }
    assert!(draft(&f, &names[29]).contains(&"x".repeat(2000)), "every key was typed");
    let of = |times: &mut Vec<f64>| { times.sort_by(f64::total_cmp); json!({"p50_us": times[times.len() / 2], "p95_us": times[times.len() * 95 / 100], "max_us": times[times.len() - 1]}) };
    let [hidden, shown] = &mut times;
    eprintln!("CHAT_CHANGES_PROBE {}", json!({"workload_version": 1, "files": 40, "tabs": 31, "keys": 1000, "hidden": of(hidden), "shown": of(shown)}));
}
