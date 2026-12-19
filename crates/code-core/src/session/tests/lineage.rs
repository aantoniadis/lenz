//! Lineage through the session with a scripted Agent: the full run, Cancel, dropped and refused results, Replay's
//! moves opening each step, what a new question resets, the first-send confirmation and the cache. Every test uses
//! temporary folders and an in-memory keyring.
use super::*;
use crate::agent::lineage::{LineageView, Status, Step, View};
use crate::session::{AgentsPaths, LineageCommand, ScriptedAgent, TestAgentsHost};
use lenz_agent::ask::Filter;
use lenz_agent::result::lineage::Direction;
use std::sync::atomic::Ordering;

use crate::session::lineage_demo::{answer, CART, LOCAL, ORDERS};
const REMOTE: &str = "default = \"router\"\n[agents.router]\nkind = \"openai-compatible\"\nbase_url = \"https://openrouter.ai/api/v1\"\nmodel = \"m\"\napi_key_env = \"OPENROUTER_API_KEY\"\n";

struct Fixture {
    s: Session,
    root: PathBuf,
    agent: Arc<ScriptedAgent>,
    paths: AgentsPaths,
}

/// A project with cart.rb open and the caret on `count` at line 4; `config` as `agents.toml`.
fn fixture(d: &Path, config: &str, agent: ScriptedAgent, cache: Option<PathBuf>) -> Fixture {
    let mut s = session(&d.join("session"));
    let paths = AgentsPaths { agents: d.join("config/lenz/agents.toml"), secrets: d.join("config/lenz/secrets.toml") };
    s.set_agents_env(paths.clone(), Arc::new(TestAgentsHost::default()));
    std::fs::create_dir_all(paths.agents.parent().unwrap()).unwrap();
    std::fs::write(&paths.agents, config).unwrap();
    let root = d.join("project");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("cart.rb"), CART).unwrap();
    std::fs::write(root.join("orders.rb"), ORDERS).unwrap();
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| s.state().project.is_some());
    let agent = Arc::new(agent);
    s.set_lineage_env(agent.clone(), cache);
    open(&mut s, Command::Open(root.join("cart.rb")), "cart.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    Fixture { s, root, agent, paths }
}

fn view(s: &Session) -> &LineageView { s.state().lineage().expect("a Lineage is open") }

fn ask(s: &mut Session) { s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None })); }

fn answered(agent: Vec<String>) -> ScriptedAgent { ScriptedAgent { answers: agent, ..Default::default() } }

/// The code shown above the steps: its file, and the step's lines without their indentation.
fn code(s: &Session) -> (String, Vec<(u32, String)>) {
    let code = view(s).code.clone().expect("the step's code");
    (code.file.clone(), code.rows(5).into_iter().filter(|r| r.2).map(|r| (r.0, r.1.trim().to_owned())).collect())
}


#[test]
fn a_question_runs_the_agent_in_its_own_tab_and_replay_steps_from_origin_to_target() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, answered(vec![answer()]), None);
    let s = &mut f.s;
    for id in [CommandId::LineageCameFrom, CommandId::LineageGoesTo, CommandId::LineageWhyNil, CommandId::LineageWritesBefore] {
        assert_eq!(s.disabled(id), None, "{id:?} is offered on a name");
        assert!(id.is_ai());
    }
    for id in [CommandId::CanvasFirst, CommandId::CanvasNext, CommandId::LineageReplay, CommandId::CloseLineage, CommandId::CancelLineage] {
        assert!(s.disabled(id).is_some(), "{id:?} waits for a Lineage");
    }
    assert_eq!(CommandId::LineageCameFrom.label(), "Where Did This Come From?");
    assert_eq!(s.action(CommandId::LineageCameFrom), crate::actions::CatalogAction::Command(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: None })));

    ask(s);
    assert_eq!(view(s).title(), "Where did count come from?");
    assert!(view(s).status.running());
    // It has a tab of its own from the start, with the asked line; nothing that needs a text works in it.
    assert_eq!((s.state().result_tab().map(Tab::title), s.state().result_pane(), s.state().result_active()), (Some("Trace back: count".into()), Some(0), true));
    assert_eq!(code(s), ("cart.rb".into(), vec![(4, "@total = count * 2".into())]));
    assert!(s.state().current().is_none() && s.state().loading().is_none() && !s.state().tab_dirty(s.state().result_tab().unwrap().id()));
    for id in [CommandId::Save, CommandId::FindInFile, CommandId::Reload, CommandId::Undo, CommandId::Copy, CommandId::SelectAll, CommandId::ToggleBookmark, CommandId::AnnotateBlame, CommandId::Definition] {
        assert!(s.disabled(id).is_some(), "{id:?} needs a text");
    }
    assert_eq!(s.disabled(CommandId::LineageCameFrom), Some(crate::session::LINEAGE_IN_RESULT));
    assert_eq!(s.disabled(CommandId::CancelLineage), None);
    settle(s, |s| view(s).status == Status::Done);
    let v = view(s);
    assert_eq!(v.steps(), 4);
    assert_eq!((v.step, v.selected), (3, Some(3)), "the asked value is selected");
    assert_eq!(v.breadcrumb().as_deref(), Some("came from: params[:qty] → qty → count → count"));
    assert!(v.report.as_deref().is_some_and(|r| r.starts_with("Done in 1 turn;")), "{:?}", v.report);
    let asked = f.agent.asked.lock().unwrap().clone();
    assert_eq!(asked.len(), 1);
    assert!(asked[0].starts_with("Where did the value of `count` at line 4 of cart.rb come from?"), "{}", asked[0]);
    let pack = s.lineage_packs_for_test().first().cloned().unwrap_or_default();
    assert!(pack.contains("line 4 of cart.rb") && !pack.contains("@total = count * 2"), "the Agent reads the asked code itself: {pack}");

    // Replay's moves stay in the tab and show each step's code; End then Up steps back once from the last.
    s.dispatch(Command::Lineage(LineageCommand::ToggleReplay));
    assert_eq!(view(s).view, View::Replay);
    assert_eq!(s.command_menu().iter().find(|a| a.id == CommandId::LineageReplay).and_then(|a| a.on), Some(true));
    assert_eq!(code(s), ("orders.rb".into(), vec![(3, "qty = params[:qty]".into())]));
    assert_eq!(s.disabled(CommandId::CanvasBack), Some("This is the first stop"));
    s.dispatch(Command::Lineage(LineageCommand::Step(Step::Next)));
    assert_eq!((view(s).step, code(s).0.as_str(), s.state().result_active()), (1, "cart.rb", true));
    s.dispatch(Command::Lineage(LineageCommand::Step(Step::Last)));
    assert_eq!(s.disabled(CommandId::CanvasNext), Some("This is the last stop"));
    assert_eq!(view(s).pointer(), Some(("cart.rb", 4)));
    s.dispatch(Command::Lineage(LineageCommand::Step(Step::Back)));
    assert_eq!((view(s).step, view(s).pointer()), (2, Some(("cart.rb", 3))));
    assert_eq!(view(s).ledger().iter().map(|e| (e.name.as_str(), e.value.as_str(), e.note.as_str())).collect::<Vec<_>>(),
        [("params[:qty]", "\"3\"", "source · request"), ("qty", "\"3\"", "passed from params[:qty]"), ("count", "3", "assigned from qty")]);
    // Enter opens the step's code at its line; the result stays in its tab.
    assert_eq!(s.action(CommandId::OpenResultCode), crate::actions::CatalogAction::Command(Command::OpenResultCode));
    open(s, Command::OpenResultCode, "cart.rb");
    assert_eq!((s.state().selection().map(|c| s.state().current().unwrap().line_of(c.head)), s.state().result_pane()), (Some(2), None));
    // The pointer and chips of the open tab: Replay's step line, and the steps so far at their lines.
    let tab = s.state().active().map(|t| t.id).expect("cart.rb");
    assert_eq!(s.state().lineage_pointer(tab), Some(2), "line 3, counted from 0");
    assert_eq!(s.state().lineage_chips(tab).iter().map(|c| (c.line, c.display())).collect::<Vec<_>>(),
        vec![(2, ("e.g. ", "qty = \"3\"".to_owned())), (3, ("e.g. ", "count = 3".to_owned()))]);
    s.dispatch(Command::Lineage(LineageCommand::ToggleReplay));
    assert_eq!(s.state().lineage_pointer(tab), Some(2), "the diagram's selected step keeps it");
    assert_eq!(s.state().lineage_chips(tab).len(), 3, "the tree's chips: every step of the file");
    s.dispatch(Command::Lineage(LineageCommand::ToggleReplay));
    s.dispatch(Command::ShowResult { next: false });
    assert!(s.state().result_active());
    s.dispatch(Command::Lineage(LineageCommand::Select(0)));
    open(s, Command::OpenResultCode, "orders.rb");
    assert_eq!(view(s).step, 0);
    let tab = s.state().active().map(|t| t.id).expect("orders.rb");
    assert_eq!(s.state().lineage_chips(tab).iter().map(|c| c.line).collect::<Vec<_>>(), vec![3], "Replay's origin only");
    assert_eq!(s.state().lineage_pointer(tab), Some(2));
    s.dispatch(Command::Lineage(LineageCommand::Select(99)));
    assert_eq!(view(s).step, 0, "a node the graph does not have changes nothing");

    s.dispatch(Command::Lineage(LineageCommand::Close));
    assert!(s.state().lineage().is_none() && s.state().result_tab().is_none(), "the tab goes with it");
    assert!(s.disabled(CommandId::LineageReplay).is_some());
    assert!(s.state().current_source().is_some_and(|d| d.source().ends_with("orders.rb")), "the file in front stays");
}

/// The tab closes, moves and splits as any other; closing it stops the work, and no session restores it.
#[test]
fn the_results_tab_closes_splits_and_is_never_restored() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, answered(vec![answer()]), None);
    let s = &mut f.s;
    f.agent.hold.store(true, Ordering::Relaxed);
    ask(s);
    settle(s, |s| matches!(view(s).status, Status::Asking { .. }));
    s.dispatch(Command::Close);
    assert!(s.state().lineage().is_none() && s.state().result_tab().is_none());
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source().ends_with("cart.rb")));
    f.agent.hold.store(false, Ordering::Relaxed);
    ask(s);
    settle(s, |s| view(s).status == Status::Done);
    // Split, the result goes to the new pane and its code stays; a step's code opens beside it.
    s.dispatch(Command::Split(Split::Columns));
    settle(s, |s| s.state().loading().is_none() && s.state().shown(0).is_some_and(|t| s.state().view(t.id()).is_some()));
    assert_eq!((s.state().result_pane(), s.state().focused_pane(), s.state().tabs.len()), (Some(1), 1, 2));
    s.dispatch(Command::Lineage(LineageCommand::Select(0)));
    open(s, Command::OpenResultCode, "orders.rb");
    assert_eq!((s.state().result_pane(), s.state().focused_pane()), (Some(1), 0));
    // A new question takes the same tab, where it is.
    back(s, "orders.rb");
    s.dispatch(Command::GoToLine(LineColumn { line: 3, column: Some(12) }));
    let before = s.state().result_tab().map(Tab::id);
    ask(s);
    assert_eq!((s.state().result_tab().map(Tab::id), s.state().result_active(), s.state().result_tab().map(Tab::title)), (before, true, Some("Trace back: params".into())));
    s.capture_workspace();
    let kept = s.state().places.workspace.clone().expect("a workspace");
    assert!(kept.tabs.iter().all(|t| !t.path.to_string_lossy().contains("lenz:")), "{kept:?}");
    s.dispatch(Command::OpenRoot(d.path().join("session")));
    settle(s, |s| s.state().project.as_ref().is_some_and(|p| p.root().ends_with("session")));
    assert!(s.state().lineage().is_none() && s.state().result_tab().is_none(), "another folder's result goes");
}

/// An Agent with Lenz's tools reads what it needs, so no code goes; a guided one answers from the pack alone.
#[test]
fn only_a_guided_agent_is_sent_the_code_the_instruction_files_and_the_map() {
    for (mode, whole) in [("explore", false), ("guided", true)] {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("project")).unwrap();
        std::fs::write(d.path().join("project/AGENTS.md"), "Prefer service objects.\n").unwrap();
        let config = LOCAL.replace("model = \"qwen\"\n", &format!("model = \"qwen\"\nmode = \"{mode}\"\n"));
        assert!(config.contains(mode), "{config}");
        let mut f = fixture(d.path(), &config, answered(vec![answer()]), None);
        settle(&mut f.s, |s| s.state().index_coverage().indexed == 2);
        ask(&mut f.s);
        settle(&mut f.s, |s| view(s).status == Status::Done);
        let pack = &f.s.lineage_packs_for_test()[0];
        assert!(pack.contains("Instructions for agents: AGENTS.md"), "{mode}: {pack}");
        assert_eq!((pack.contains("@total = count * 2"), pack.contains("Prefer service objects."), pack.contains("## Repository map")), (whole, whole, whole), "{mode}: {pack}");
    }
}

#[test]
fn an_open_lineage_follows_edits_of_the_code_it_goes_through() {
    use crate::agent::lineage::panel::Badge;
    let d = tempfile::tempdir().unwrap();
    let agent = answered(vec![answer()]);
    agent.hold.store(true, Ordering::Relaxed);
    let mut f = fixture(d.path(), LOCAL, agent, None);
    let cart = f.s.state().active().map(|t| t.id).unwrap();
    f.s.dispatch(Command::Pin(cart));
    let edit = |s: &mut Session, tab: TabId, from: &str, to: &str| {
        let source = s.state().source(tab).unwrap();
        let (text, expected) = (source.copy_range(0..source.len_bytes()).unwrap(), source.key());
        let at = text.find(from).unwrap();
        s.dispatch(Command::Edit { tab, expected, edits: vec![crate::text::TextEdit { range: at..at + from.len(), text: to.into() }], kind: crate::text::EditKind::Replace });
    };
    // Edited while the Agent worked, in a file it was not asked in: that step says so as soon as it shows.
    ask(&mut f.s);
    settle(&mut f.s, |s| matches!(view(s).status, Status::Asking { .. }));
    open(&mut f.s, Command::Open(f.root.join("orders.rb")), "orders.rb");
    let orders = f.s.state().active().map(|t| t.id).unwrap();
    edit(&mut f.s, orders, "params[:qty]", "params[:count]");
    f.agent.hold.store(false, Ordering::Relaxed);
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert_eq!([0, 1, 2, 3].map(|n| view(&f.s).stale(n)), [true, false, false, false]);
    f.s.dispatch(Command::Undo { tab: orders });
    assert!(!view(&f.s).stale(0), "undone: the step reads as it did");

    open(&mut f.s, Command::ActivateTab(cart), "cart.rb");

    // The asked line is lit with the pointer, and each line has its value.
    let shown = |s: &Session| { let m = s.state().agent_marks(cart); (m.step, m.chips.iter().map(|c| c.line).collect::<Vec<_>>()) };
    assert_eq!(shown(&f.s), (Some(3), vec![1, 2, 3]));
    let marks = f.s.state().agent_marks(cart);
    assert!(marks.lit(3) && !marks.lit(2) && marks.fades.is_empty() && marks.chip(0).is_none());
    assert_eq!(marks.chip(1).map(|c| (c.lead, c.text.as_str())), Some(("e.g. ", "qty = \"3\"")));

    // Typed above, the marks move with their lines; in a step's line, its chip goes and the step says so; undone, all
    // is back.
    edit(&mut f.s, cart, "class Cart", "# a cart\nclass Cart");
    assert_eq!(shown(&f.s), (Some(4), vec![2, 3, 4]));
    edit(&mut f.s, cart, "qty.to_i", "qty.to_f");
    assert_eq!((shown(&f.s), view(&f.s).badge(2)), ((Some(4), vec![2, 4]), Badge::Changed));
    f.s.dispatch(Command::Undo { tab: cart });
    f.s.dispatch(Command::Undo { tab: cart });
    assert_eq!(shown(&f.s), (Some(3), vec![1, 2, 3]));

    // Closed, nothing is left in the code.
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert!(f.s.state().agent_marks(cart).is_empty());
}

#[test]
fn cancel_stops_the_agent_and_its_late_result_is_dropped() {
    let d = tempfile::tempdir().unwrap();
    let agent = answered(vec![answer()]);
    agent.hold.store(true, Ordering::Relaxed);
    let mut f = fixture(d.path(), LOCAL, agent, None);
    ask(&mut f.s);
    settle(&mut f.s, |s| matches!(view(s).status, Status::Asking { .. }));
    f.s.dispatch(Command::Lineage(LineageCommand::Cancel));
    assert_eq!(view(&f.s).status, Status::Cancelled);
    assert!(f.s.disabled(CommandId::CancelLineage).is_some());
    f.agent.hold.store(false, Ordering::Relaxed);
    // The worker ends (cancelled); nothing it reports changes the view.
    let rx = f.s.completions();
    let until = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < until {
        if let Ok(c) = rx.recv_blocking_timeout() { f.s.dispatch(c); }
    }
    assert_eq!(view(&f.s).status, Status::Cancelled);
    assert!(view(&f.s).graph.is_none());
}

#[test]
fn turning_ai_features_off_stops_the_agent_closes_the_lineage_and_dismisses_a_confirmation() {
    let d = tempfile::tempdir().unwrap();
    let agent = answered(vec![answer()]);
    agent.hold.store(true, Ordering::Relaxed);
    let mut f = fixture(d.path(), LOCAL, agent, None);
    ask(&mut f.s);
    settle(&mut f.s, |s| matches!(view(s).status, Status::Asking { .. }));
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().lineage().is_none(), "the Lineage closes while the Agent works");
    assert_eq!(f.s.disabled(CommandId::LineageCameFrom), Some(crate::session::AI_OFF));
    f.agent.hold.store(false, Ordering::Relaxed);
    // The worker ends (cancelled); nothing it reports opens a view or names an Agent.
    let rx = f.s.completions();
    let until = std::time::Instant::now() + Duration::from_millis(500);
    while std::time::Instant::now() < until {
        if let Ok(c) = rx.recv_blocking_timeout() { f.s.dispatch(c); }
    }
    assert!(f.s.state().lineage().is_none() && f.s.agent_status().is_none());
    assert_eq!(f.agent.asked.lock().unwrap().len(), 1, "the one question asked before; none after");
    ask(&mut f.s);
    assert!(f.s.state().lineage().is_none(), "asking does nothing while AI Features are off");

    // A remote Agent's confirmation is dismissed with the Lineage, and nothing is sent.
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, answered(vec![answer()]), None);
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Confirming);
    f.s.dispatch(Command::SetAiFeatures(false));
    assert!(f.s.state().lineage().is_none() && f.s.consent_text().is_none());
    f.s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Send));
    assert!(f.agent.asked.lock().unwrap().is_empty(), "nothing was sent");
    assert!(!std::fs::read_to_string(&f.paths.agents).unwrap().contains("consent"), "and no consent was remembered");
}

#[test]
fn a_new_question_replaces_the_old_one_and_a_changed_line_refuses_the_result() {
    let d = tempfile::tempdir().unwrap();
    let agent = answered(vec![answer()]);
    agent.hold.store(true, Ordering::Relaxed);
    let mut f = fixture(d.path(), LOCAL, agent, None);
    ask(&mut f.s);
    settle(&mut f.s, |s| matches!(view(s).status, Status::Asking { .. }));
    let first = view(&f.s).request;
    back(&mut f.s, "cart.rb");
    // Asked again (narrowed): the first question's work stops and its result would be dropped.
    f.s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: Some(Filter::WhyNil) }));
    assert!(view(&f.s).request > first);
    back(&mut f.s, "cart.rb");
    assert_eq!(view(&f.s).title(), "Where did count come from? (why can this be nil?)");
    settle(&mut f.s, |s| matches!(view(s).status, Status::Asking { .. }));
    // The asked line is edited while the Agent works: its answer is about code that is no longer there.
    f.s.enable_text_input_for_test();
    f.s.dispatch(Command::InsertText { text: "_x".into(), kind: crate::text::EditKind::Typing });
    f.agent.hold.store(false, Ordering::Relaxed);
    settle(&mut f.s, |s| !view(s).status.running());
    assert_eq!(view(&f.s).status, Status::Failed("The asked line changed while the Agent worked: ask again".into()));
    assert!(view(&f.s).graph.is_none());
    assert_eq!(f.agent.asked.lock().unwrap().len(), 2, "both questions reached the Agent; only the second could answer");
}

#[test]
fn a_new_question_resets_replay_and_selection() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), LOCAL, answered(vec![answer()]), None);
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Done);
    f.s.dispatch(Command::Lineage(LineageCommand::ToggleReplay));
    f.s.dispatch(Command::Lineage(LineageCommand::Step(Step::Last)));
    assert_eq!(view(&f.s).step, 3);
    // From the last step's line, ask again.
    open(&mut f.s, Command::OpenResultCode, "cart.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    ask(&mut f.s);
    let v = view(&f.s);
    assert_eq!((v.step, v.selected, v.graph.is_none(), v.view), (0, None, true, View::Diagram));
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert_eq!((view(&f.s).step, view(&f.s).selected), (3, Some(3)));
}

/// A double-click leaves the caret after the name, as typing it does: the name is asked about all the same.
#[test]
fn a_name_is_asked_about_with_the_caret_right_after_it_too() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), "", answered(vec![]), None);
    let caret = |s: &Session| s.state().active().and_then(|t| s.state().view(t.id())).and_then(|v| v.tab().selection()).unwrap();
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    let at = caret(&f.s).head;
    f.s.dispatch(Command::ClickSelect { at, clicks: 2 });
    let word = caret(&f.s);
    assert!(word.head > at, "the caret is at the word's end");
    assert_eq!(f.s.disabled(CommandId::LineageCameFrom), None, "double-clicked");
    f.s.dispatch(Command::ClickSelect { at: word.head, clicks: 1 });
    assert_eq!(f.s.disabled(CommandId::LineageGoesTo), None, "a caret right after the name");
    let name = f.s.state().current().unwrap().copy_range(word.range());
    ask(&mut f.s);
    assert_eq!(Some(view(&f.s).label.clone()), name);
}

#[test]
fn questions_need_a_project_file_and_a_name_and_an_agent() {
    let d = tempfile::tempdir().unwrap();
    let mut s = session(&d.path().join("session"));
    assert_eq!(s.disabled(CommandId::LineageCameFrom), Some(crate::session::AI_OFF), "AI Features are off until turned on");
    s.dispatch(Command::SetAiFeatures(true));
    assert_eq!(s.disabled(CommandId::LineageCameFrom), Some(crate::session::LINEAGE_NO_PROJECT));
    let mut f = fixture(d.path(), "", answered(vec![]), None);
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(1) }));
    assert_eq!(f.s.disabled(CommandId::LineageGoesTo), Some(crate::session::LINEAGE_NO_NAME), "the caret is on spaces");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    // No Agent is set up: the panel says so, and nothing runs.
    ask(&mut f.s);
    assert_eq!(view(&f.s).status, Status::Failed(lenz_agent::policy::NO_AGENT.into()));
    assert!(f.agent.asked.lock().unwrap().is_empty());
    let _ = &mut s;
}

#[test]
fn a_remote_agent_waits_for_the_first_send_confirmation_and_cancel_sends_nothing() {
    let d = tempfile::tempdir().unwrap();
    let mut f = fixture(d.path(), REMOTE, answered(vec![answer()]), None);
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Confirming);
    let text = f.s.consent_text().expect("the confirmation names what is sent");
    assert!(text.starts_with("Lineage sends the question, with the project profile (the Agent reads the code it needs, from the whole project, ") && text.contains("openrouter.ai"), "{text}");
    f.s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Cancel));
    assert_eq!(view(&f.s).status, Status::Cancelled);
    assert!(f.agent.asked.lock().unwrap().is_empty(), "nothing was sent");
    assert!(f.s.lineage_packs_for_test().is_empty());

    // Asked again and sent: the answer is shown; Close while confirming would also have dismissed the dialog.
    back(&mut f.s, "cart.rb");
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Confirming);
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    assert_eq!(f.s.consent_text(), None, "closing the Lineage dismisses its confirmation");
    back(&mut f.s, "cart.rb");
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Confirming);
    f.s.dispatch(Command::ConsentChoice(crate::session::ConsentChoice::Send));
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert!(std::fs::read_to_string(&f.paths.agents).unwrap().contains("openrouter.ai"), "the answer is remembered for the project");
}

#[test]
fn an_answer_is_cached_and_a_second_question_reads_it_without_asking() {
    let d = tempfile::tempdir().unwrap();
    let cache = d.path().join("cache");
    let mut f = fixture(d.path(), LOCAL, answered(vec![answer()]), Some(cache.clone()));
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert!(view(&f.s).origin.as_ref().is_some_and(|o| !o.cached));
    f.s.dispatch(Command::Lineage(LineageCommand::Close));
    open(&mut f.s, Command::Open(f.root.join("cart.rb")), "cart.rb");
    f.s.dispatch(Command::GoToLine(LineColumn { line: 4, column: Some(14) }));
    ask(&mut f.s);
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert!(view(&f.s).origin.as_ref().is_some_and(|o| o.cached && !o.partial));
    assert_eq!(view(&f.s).report.as_deref(), Some("From the cache: local · qwen"));
    assert_eq!(f.agent.asked.lock().unwrap().len(), 1, "the Agent was asked once");
    // A narrowed question is not the cached one.
    back(&mut f.s, "cart.rb");
    f.s.dispatch(Command::Lineage(LineageCommand::Ask { direction: Direction::CameFrom, filter: Some(Filter::WritesBefore) }));
    settle(&mut f.s, |s| view(s).status == Status::Done);
    assert_eq!(f.agent.asked.lock().unwrap().len(), 2);
}
