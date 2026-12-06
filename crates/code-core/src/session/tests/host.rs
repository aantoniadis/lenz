//! Host-owned buffers through the Session command seam: another app's pathless buffers (Lenz SQL's notebook cells)
//! with a language, an SQL dialect and a supplied catalog, kept out of Lenz Code's recovery and workspace.
use super::*;
use crate::sql_dialect::Dialect;
use crate::sql_metadata::{Catalog, Column, Relation};

/// A host's session: text input on, as a host creates it, and no folder open.
fn host_session(dir: &Path) -> Session { Session::with_text_input(config(dir, Arc::new(std::time::Instant::now)), true) }

fn new_cell(s: &mut Session, name: &str, language: Option<Language>, text: &str) -> TabId {
    s.dispatch(Command::NewHostBuffer { name: name.into(), language, text: text.into() });
    s.state().active().unwrap().id()
}

fn cell_text(s: &Session, tab: TabId) -> String { source_text(s.state().view(tab).unwrap().snapshot()) }

fn replace_all(s: &mut Session, tab: TabId, text: &str) {
    let snapshot = s.state().view(tab).unwrap().snapshot().clone();
    s.dispatch(Command::Edit { tab, expected: snapshot.key(), edits: vec![crate::text::TextEdit { range: 0..snapshot.len_bytes(), text: text.into() }], kind: crate::text::EditKind::Replace });
}

fn orders() -> Arc<Catalog> {
    Arc::new(Catalog { relations: vec![Relation { name: "public.orders".into(), columns: vec![Column { name: "id".into(), data_type: "integer".into() }] }], functions: vec![], file: None })
}

#[test]
fn host_sql_buffers_complete_from_their_catalog_and_undo_alone() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let query = "SELECT * FROM ";
    let cells: Vec<TabId> = (1..=3).map(|n| {
        let tab = new_cell(&mut s, &format!("Cell {n}"), Some(Language::Sql), query);
        s.dispatch(Command::SetHostSql { tab, dialect: Some(Dialect::PostgreSql), catalog: Some(orders()) });
        tab
    }).collect();
    for &tab in &cells {
        assert_eq!(cell_text(&s, tab), query, "the given text is the buffer's baseline");
        assert!(!s.state().tab_dirty(tab), "the given text is not an edit");
    }
    assert_eq!(s.state().active().unwrap().title(), "Cell 3");
    assert!(s.sql_dialect_label().is_some_and(|l| l.starts_with("SQL: PostgreSQL")), "{:?}", s.sql_dialect_label());
    assert_eq!(s.disabled(CommandId::Undo), Some("Nothing to undo"));

    s.dispatch(Command::ShowHostBuffer(cells[0]));
    s.dispatch(Command::Select(Selection { anchor: query.len(), head: query.len() }));
    assert_eq!(s.disabled(CommandId::Completion), None);
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    let labels: Vec<_> = s.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "public.orders"), "{labels:?}");

    s.dispatch(Command::CloseCompletion);
    replace_all(&mut s, cells[0], "SELECT 1");
    s.dispatch(Command::ShowHostBuffer(cells[1]));
    replace_all(&mut s, cells[1], "SELECT 2");
    s.dispatch(Command::Undo { tab: cells[1] });
    assert_eq!(cell_text(&s, cells[1]), query);
    assert_eq!(cell_text(&s, cells[0]), "SELECT 1", "Undo in one cell leaves the others");
    assert_eq!(cell_text(&s, cells[2]), query);
    s.dispatch(Command::ShowHostBuffer(cells[0]));
    s.dispatch(Command::Undo { tab: cells[0] });
    assert_eq!(cell_text(&s, cells[0]), query, "each cell keeps its own history across switches");
}

#[test]
fn a_replaced_catalog_or_dialect_takes_effect_and_a_file_dialect_is_untouched() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let tab = new_cell(&mut s, "Cell 1", Some(Language::Sql), "SELECT * FROM ");
    assert_eq!(s.disabled(CommandId::Completion), Some(HOST_NO_DIALECT), "Code's SQL Dialect menu does not apply to host buffers");
    s.dispatch(Command::SetHostSql { tab, dialect: Some(Dialect::PostgreSql), catalog: None });
    assert!(s.sql_catalog().is_none());
    s.dispatch(Command::SetHostSql { tab, dialect: Some(Dialect::PostgreSql), catalog: Some(orders()) });
    assert!(s.sql_catalog().is_some_and(|c| c.relations[0].name == "public.orders"));
    assert!(s.state().settings.sql_dialects.is_empty(), "a host buffer's dialect is not a file setting");
    s.dispatch(Command::SetHostSql { tab, dialect: None, catalog: None });
    assert!(s.sql_catalog().is_none());
    assert!(s.sql_dialect_label().is_some_and(|l| l.starts_with("SQL: not set")), "{:?}", s.sql_dialect_label());
    let other = new_cell(&mut s, "Cell 2", Some(Language::Sql), "SELECT 2");
    s.dispatch(Command::SetHostSql { tab, dialect: Some(Dialect::PostgreSql), catalog: Some(orders()) });
    assert!(s.sql_catalog().is_none(), "the active cell has no catalog of its own");
    s.dispatch(Command::ShowHostBuffer(tab));
    assert!(s.sql_catalog().is_some(), "a catalog set while the cell was in the background applies once it is shown");
    assert_ne!(s.state().active().unwrap().id(), other);
}

#[test]
fn switching_host_buffers_records_no_history_and_keeps_messages() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let first = new_cell(&mut s, "Cell 1", Some(Language::Sql), "SELECT 1");
    let second = new_cell(&mut s, "Notes", Some(Language::Markdown), "# Notes\n");
    assert_eq!(s.state().current_source().unwrap().language(), Some(Language::Markdown));
    assert!(!s.state().can_back(), "creating a host buffer is no history visit");
    s.dispatch(Command::Notice("Running statement 1 of 2".into()));
    s.dispatch(Command::ShowHostBuffer(first));
    assert_eq!(s.state().active().unwrap().id(), first);
    assert!(!s.state().can_back(), "a host switch is no history visit");
    assert!(s.state().notices().iter().any(|n| n == "Running statement 1 of 2"), "{:?}", s.state().notices());
    s.dispatch(Command::ShowHostBuffer(second));
    assert_eq!(s.state().active().unwrap().id(), second);

    s.dispatch(Command::NewDocument);
    let ordinary = s.state().active().unwrap().id();
    s.dispatch(Command::ShowHostBuffer(first));
    s.dispatch(Command::ShowHostBuffer(ordinary));
    assert_eq!(s.state().active().unwrap().id(), first, "only host buffers switch quietly");
}

#[test]
fn host_buffers_are_never_offered_for_recovery_or_kept_in_the_workspace() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("project");
    tree(&root, &["a.txt"]);
    std::fs::write(root.join("a.txt"), "a\n").unwrap();
    {
        let mut s = session(d.path());
        open_project(&mut s, &root, "a.txt");
        s.dispatch(Command::Pin(s.state.active.unwrap()));
        s.dispatch(Command::NewDocument);
        let ordinary = s.state().active().unwrap().id();
        replace_all(&mut s, ordinary, "ordinary draft\n");
        let cell = new_cell(&mut s, "Cell 1", Some(Language::Sql), "SELECT 1");
        replace_all(&mut s, cell, "SELECT 2");
        assert!(s.state().tab_dirty(cell));
        s.dispatch(Command::SaveWorkspace);
        s.flush_recovery_for_test();
        let kept = s.state.places.workspace.as_ref().unwrap();
        assert_eq!(kept.tabs.iter().map(|t| t.path.clone()).collect::<Vec<_>>(), [root.join("a.txt")]);
    }
    let mut s = session(d.path());
    let titles: Vec<_> = s.recovered_drafts().iter().map(|o| o.record().title().to_owned()).collect();
    assert_eq!(titles, ["Untitled-1"], "only Lenz Code's own New File draft is offered");
    s.dispatch(Command::OpenRoot(root.clone()));
    settle(&mut s, |s| scanned(s) && s.state.shown(0).is_some_and(|t| t.loaded));
    assert!(s.state.tabs.iter().all(|t| t.title() != "Cell 1"));
}

#[test]
fn a_host_discards_its_dirty_buffer_without_a_prompt_while_code_drafts_still_prompt() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let kept = new_cell(&mut s, "Cell 1", Some(Language::Sql), "SELECT 1");
    let cell = new_cell(&mut s, "Cell 2", Some(Language::Sql), "SELECT 2");
    replace_all(&mut s, cell, "SELECT 22");
    s.dispatch(Command::Notice("Cell deleted".into()));
    s.dispatch(Command::DiscardHostBuffer(cell));
    assert!(s.close_prompt().is_none(), "no save prompt for a host buffer");
    assert!(s.state().tabs().iter().all(|t| t.id() != cell));
    assert_eq!(s.state().active().unwrap().id(), kept);
    assert!(s.state().notices().iter().any(|n| n == "Cell deleted"), "{:?}", s.state().notices());

    s.dispatch(Command::NewDocument);
    let ordinary = s.state().active().unwrap().id();
    replace_all(&mut s, ordinary, "draft");
    s.dispatch(Command::DiscardHostBuffer(ordinary));
    assert!(s.state().tabs().iter().any(|t| t.id() == ordinary), "only host buffers are discarded");
    s.dispatch(Command::CloseTab(ordinary));
    assert!(s.close_prompt().is_some(), "Lenz Code's own draft still asks");
}

#[test]
fn closing_or_saving_a_host_buffer_through_code_commands_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let cell = new_cell(&mut s, "Cell 1", Some(Language::Sql), "SELECT 1");
    replace_all(&mut s, cell, "SELECT 2");
    for command in [Command::CloseTab(cell), Command::Close, Command::Save { tab: cell }] {
        s.dispatch(command);
        assert!(s.close_prompt().is_none());
        assert!(s.state().tabs().iter().any(|t| t.id() == cell));
    }
    assert!(s.state().notices().iter().any(|n| n == HOST_OWNED), "{:?}", s.state().notices());
    assert_eq!(cell_text(&s, cell), "SELECT 2");
}

#[test]
fn hosted_keys_reach_editing_commands_only() {
    use crate::keymap::KeyPress;
    let d = tempfile::tempdir().unwrap();
    let s = host_session(d.path());
    let press = |key: &str, ctrl: bool, shift: bool| KeyPress::new(key, ctrl, shift, false).unwrap();
    assert_eq!(s.host_key_command(&press("/", true, false)), Some(CommandId::ToggleComment));
    assert_eq!(s.key_command(&press("p", true, false)), Some(CommandId::FindFile));
    assert_eq!(s.host_key_command(&press("p", true, false)), None, "Find File would open a file tab in the host's session");
    for id in [CommandId::NewDocument, CommandId::FindFile, CommandId::OpenFolder, CommandId::Close, CommandId::Save, CommandId::SqlDialect, CommandId::GoToLine] {
        assert!(!id.hosted(), "{id:?}");
    }
    for id in [CommandId::Undo, CommandId::Redo, CommandId::Cut, CommandId::Copy, CommandId::Paste, CommandId::SelectAll, CommandId::Completion] {
        assert!(id.hosted(), "{id:?}");
    }
}

#[test]
fn a_sqlite_host_cell_completes_from_its_catalog_and_an_unset_host_cell_gives_the_hosts_reason() {
    let d = tempfile::tempdir().unwrap();
    let mut s = host_session(d.path());
    let query = "SELECT * FROM ";
    let tab = new_cell(&mut s, "Cell 1", Some(Language::Sql), query);
    assert_eq!(s.disabled(CommandId::Completion), Some(HOST_NO_DIALECT));
    let catalog = Arc::new(Catalog { relations: vec![Relation { name: "main.orders".into(), columns: vec![Column { name: "id".into(), data_type: "INTEGER".into() }] }], functions: vec![], file: None });
    s.dispatch(Command::SetHostSql { tab, dialect: Some(Dialect::Sqlite), catalog: Some(catalog) });
    assert!(s.sql_dialect_label().is_some_and(|l| l.starts_with("SQL: SQLite")), "{:?}", s.sql_dialect_label());
    s.dispatch(Command::Select(Selection { anchor: query.len(), head: query.len() }));
    assert_eq!(s.disabled(CommandId::Completion), None);
    s.dispatch(Command::Complete);
    settle(&mut s, |s| s.state().completion().is_some());
    let labels: Vec<_> = s.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "main.orders"), "{labels:?}");
}
