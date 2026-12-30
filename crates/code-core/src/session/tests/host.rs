//! A host app's view of the session (Lenz SQL): hidden commands, its SQL context per file, its mark and its status
//! item. Lenz Code without a host keeps all of its own.
use super::*;
use crate::host::Host;
use crate::sql_dialect::Dialect;
use crate::sql_metadata::{Catalog, Column, Relation};
use crate::actions::CommandGroup;

fn orders() -> Arc<Catalog> {
    Arc::new(Catalog { relations: vec![Relation { name: "main.orders".into(), columns: vec![Column { name: "id".into(), data_type: "INTEGER".into() }], view: false }], functions: vec![], file: None })
}

fn sql_host() -> Host {
    Host { hidden_groups: vec![CommandGroup::Git, CommandGroup::Metadata, CommandGroup::Dialect, CommandGroup::Terminal], hidden: vec![CommandId::About], plain: true, panel: false, ..Default::default() }
}

/// A project with two SQL files, its first open.
fn consoles(d: &Path) -> (Session, PathBuf) {
    let root = d.join("consoles");
    tree(&root, &["a/console.sql", "b/console.sql"]);
    std::fs::write(root.join("a/console.sql"), "SELECT * FROM ").unwrap();
    std::fs::write(root.join("b/console.sql"), "SELECT 2").unwrap();
    // Text input on, as a host creates its session.
    let mut s = Session::with_text_input(config(d, Arc::new(std::time::Instant::now)), true);
    open_project(&mut s, &root, "a/console.sql");
    (s, root)
}

#[test]
fn hidden_commands_leave_both_menus_and_their_keys_while_lenz_code_keeps_all() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = consoles(d.path());
    let all = s.command_menu().len();
    // Every command but the AI ones, off until AI Features is on (the setting itself is absent in a build without AI),
    // those for Ruby or dbt alone, which this project has not, and the one that Debug offers.
    let ruby = [CommandId::AttachToDebugger, CommandId::ImportRunConfigurations, CommandId::InstallMissing];
    let every = CommandId::ALL.iter().filter(|id| !id.is_ai() && !id.is_dbt() && !ruby.contains(id) && (cfg!(all(feature = "ai", unix)) || **id != CommandId::AiFeatures)).count();
    assert_eq!(s.actions().len(), every, "Lenz Code lists every command");
    s.dispatch(Command::SetHost(Some(sql_host())));
    let host = sql_host();
    let listed: Vec<CommandId> = s.actions().iter().map(|a| a.id).collect();
    assert!(listed.iter().all(|&id| !host.hides(id)), "no hidden command in Find Action");
    assert!(s.command_menu().iter().all(|a| !host.hides(a.id)), "no hidden command in the command menu");
    assert!(s.command_menu().len() < all);
    assert!(listed.contains(&CommandId::Save) && listed.contains(&CommandId::Completion));
    let git = *CommandId::ALL.iter().find(|&&id| host.hides(id) && !s.keymap.chords(id).is_empty()).expect("a hidden command with a key");
    let chord = s.keymap.chords(git)[0].clone();
    let press = crate::keymap::KeyPress::new(&chord.key, chord.ctrl, chord.shift, chord.alt).unwrap();
    assert_eq!(s.key_command(&press), None, "a hidden command's key runs nothing");
    s.dispatch(Command::SetHost(None));
    assert_eq!(s.key_command(&press), Some(git));
    assert_eq!(s.actions().len(), every);
}

#[test]
fn a_host_files_sql_context_follows_its_path_and_code_settings_stay_untouched() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, root) = consoles(d.path());
    s.dispatch(Command::SetHost(Some(sql_host())));
    let a = root.join("a/console.sql");
    assert_eq!(s.disabled(CommandId::Completion), Some(HOST_NO_DIALECT), "a file without a connection has no SQL help");
    s.dispatch(Command::SetHostSql { path: a.clone(), dialect: Some(Dialect::Sqlite), catalog: Some(orders()) });
    assert_eq!(s.state().sql_dialect().and_then(|d| d.dialect), Some(Dialect::Sqlite));
    assert!(s.sql_catalog().is_some_and(|c| c.relations[0].name == "main.orders"));
    assert!(s.state().settings.sql_dialects.is_empty(), "the host's dialect is not a Lenz Code file setting");
    let query = "SELECT * FROM ".len();
    s.dispatch(Command::Select(Selection { anchor: query, head: query }));
    assert_eq!(s.disabled(CommandId::Completion), None);
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    let labels: Vec<_> = s.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "main.orders"), "{labels:?}");
    s.dispatch(Command::CloseCompletion);

    s.dispatch(Command::Open(root.join("b/console.sql")));
    settle(&mut s, |s| s.state().active().is_some_and(|t| t.source().ends_with("b/console.sql") && t.loaded));
    assert!(s.sql_catalog().is_none(), "the other file has no context of its own");
    s.dispatch(Command::SetHostSql { path: a.clone(), dialect: None, catalog: None });
    s.dispatch(Command::Open(a));
    settle(&mut s, |s| s.state().active().is_some_and(|t| t.source().ends_with("a/console.sql")));
    assert!(s.sql_catalog().is_none(), "both none forgets the file");
}

#[test]
fn no_page_under_a_host() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, _) = consoles(d.path());
    assert!(s.disabled(CommandId::LanguageTools).is_none() && !s.state().hidden(CommandId::LanguageTools));
    s.dispatch(Command::SetHost(Some(Host { hidden_groups: vec![], hidden: vec![], plain: true, panel: false, #[cfg(all(feature = "ai", unix))] agents: None })));
    for id in [CommandId::LanguageTools, CommandId::InstallMissing] {
        assert!(s.state().hidden(id) && s.disabled(id).is_some());
        assert!(matches!(s.action(id), crate::actions::CatalogAction::Disabled(_)));
    }
    s.dispatch(Command::Tools(ToolsCommand::Open(None)));
    assert!(s.state().tools().is_none());
}

#[test]
fn the_host_mark_and_status_show_while_code_status_items_hide() {
    let d = tempfile::tempdir().unwrap();
    let (mut s, root) = consoles(d.path());
    assert!(!s.language_server_control().label.is_empty());
    assert!(!s.welcome_tip().is_empty());
    s.dispatch(Command::SetHost(Some(sql_host())));
    assert_eq!(s.language_server_control().label, "", "no Lenz Code language server item");
    assert_eq!(s.sql_dialect_label(), None, "nothing while the host's status is empty");
    assert_eq!(s.welcome_tip(), "");
    assert!(s.dispatch(Command::SetHostStatus("local · connected".into())).repaint);
    assert_eq!(s.sql_dialect_label().as_deref(), Some("local · connected"));
    assert!(!s.state().host_warns_active());
    let active = s.state().active().unwrap().source().to_path_buf();
    assert!(s.dispatch(Command::SetHostWarn(vec![active.clone()])).repaint);
    assert!(s.state().host_warns_active(), "a Production connection's file");
    assert!(!s.dispatch(Command::SetHostWarn(vec![active])).repaint, "the same files change nothing");
    s.dispatch(Command::SetHostWarn(Vec::new()));
    assert!(!s.state().host_warns_active());

    let a = root.join("a/console.sql");
    let mark = |s: &Session| s.state().host_mark(s.state().active().unwrap());
    assert_eq!(mark(&s), None);
    assert!(s.dispatch(Command::SetHostMark { path: a.clone(), range: Some(0..8) }).repaint);
    assert_eq!(mark(&s), Some(0..8));
    s.dispatch(Command::SetHostMark { path: root.join("b/console.sql"), range: Some(0..1) });
    assert_eq!(mark(&s), None, "a mark belongs to its own file");
    s.dispatch(Command::SetHostMark { path: a, range: None });
    assert_eq!(mark(&s), None);
}

#[test]
fn a_hosts_run_controls_take_the_test_column_and_their_clicks_are_the_hosts() {
    use crate::host::HostRun;
    use crate::test_results::{Mark, Outcome};
    let d = tempfile::tempdir().unwrap();
    let (mut s, root) = consoles(d.path());
    let a = root.join("a/console.sql");
    let tab = s.state().active().unwrap().id();
    assert!(!s.state().has_test_controls(tab), "an SQL file has no test controls of its own");
    s.dispatch(Command::SetHost(Some(sql_host())));
    let runs = vec![HostRun { line: 0, mark: Mark::NotRun, tip: "Run statement".into() }, HostRun { line: 2, mark: Mark::Ended(Outcome::Passed), tip: "Done".into() }];
    assert!(s.dispatch(Command::SetHostRuns { path: a.clone(), runs: runs.clone() }).repaint);
    assert!(!s.dispatch(Command::SetHostRuns { path: a.clone(), runs }).repaint, "the same controls change nothing");
    assert!(s.state().has_test_controls(tab));
    let shown: Vec<_> = s.state().test_controls(tab, 0..10).iter().map(|c| (c.line, c.mark.glyph())).collect();
    assert_eq!(shown, [(0, '▶'), (2, '✓')]);
    assert_eq!(s.state().test_control_tooltip(tab, 2).as_deref(), Some("Done"));
    // Both adapters send a click as a run of that line: the host takes it, and no test run starts.
    s.dispatch(Command::RunTests(RunScope::Line(2)));
    assert_eq!(s.state().host_run_click(), Some((1, a.as_path(), 2)));
    assert!(!s.state().test_results().running());
    s.dispatch(Command::RunTests(RunScope::Line(1)));
    assert_eq!(s.state().host_run_click(), Some((1, a.as_path(), 2)), "a line without a control is no click");
    s.dispatch(Command::RunTests(RunScope::Line(0)));
    assert_eq!(s.state().host_run_click(), Some((2, a.as_path(), 0)));
    s.dispatch(Command::SetHostRuns { path: a, runs: Vec::new() });
    assert!(!s.state().has_test_controls(tab));
    // Lenz Code's own again: nothing the host supplied stays.
    s.dispatch(Command::SetHostRuns { path: root.join("a/console.sql"), runs: vec![HostRun { line: 0, mark: Mark::NotRun, tip: "Run statement".into() }] });
    s.dispatch(Command::SetHost(None));
    assert!(!s.state().has_test_controls(tab) && s.state().host_run_click().is_none());
}

#[test]
fn a_hosts_notes_are_found_by_line_and_leave_with_it() {
    use crate::host::HostNote;
    let d = tempfile::tempdir().unwrap();
    let (mut s, root) = consoles(d.path());
    let a = root.join("a/console.sql");
    s.dispatch(Command::SetHost(Some(sql_host())));
    let note = |line: usize, text: &str| HostNote { line, text: text.into(), loud: line == 0 };
    let notes = vec![note(7, "last"), note(0, "first"), note(3, "between")];
    assert!(s.dispatch(Command::SetHostNotes { path: a.clone(), notes: notes.clone() }).repaint);
    assert!(!s.dispatch(Command::SetHostNotes { path: a.clone(), notes }).repaint, "the same notes change nothing");
    let said = |s: &Session| (0..10).filter_map(|line| { let state = s.state(); Some((line, state.host_note(state.active()?, line)?.text.clone())) }).collect::<Vec<_>>();
    assert_eq!(said(&s), [(0, "first".to_owned()), (3, "between".into()), (7, "last".into())]);
    // They are of one file, and no edit of it.
    let tab = s.state().active().unwrap().id();
    assert!(!s.state().view(tab).unwrap().dirty());
    s.dispatch(Command::Open(root.join("b/console.sql")));
    settle(&mut s, |s| s.state().active().is_some_and(|t| t.source().ends_with("b/console.sql") && t.loaded()));
    assert_eq!(said(&s), []);
    s.dispatch(Command::SetHostNotes { path: root.join("b/console.sql"), notes: vec![note(1, "b")] });
    assert_eq!(said(&s), [(1, "b".to_owned())]);
    s.dispatch(Command::SetHostNotes { path: root.join("b/console.sql"), notes: Vec::new() });
    assert_eq!(said(&s), []);
    s.dispatch(Command::SetHostNotes { path: root.join("b/console.sql"), notes: vec![note(1, "b")] });
    s.dispatch(Command::SetHost(None));
    assert_eq!(said(&s), []);
}
