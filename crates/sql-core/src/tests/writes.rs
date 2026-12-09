//! Write mode and the Production tag through the command seam, on real SQLite files: a second, independent
//! connection reads what other programs see.
use super::*;

/// What another program reads in `db`: row 1's label.
fn label(db: &Path) -> String {
    rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
        .query_row("select label from t where x = 1", [], |r| r.get(0)).unwrap()
}

impl Fixture {
    fn status(&self) -> String { self.sql.status(&self.editor) }

    /// Allows writes on the active file's connection and waits until it is open for them.
    fn allow_writes(&mut self) {
        self.sql.run(Command::AllowWrites, &mut self.editor).unwrap();
        self.settle(|s, e| s.status(e).ends_with("writes allowed"));
    }

    /// Ends the transaction and waits for the reply.
    fn end(&mut self, command: Command) {
        self.sql.run(command, &mut self.editor).unwrap();
        self.settle(|s, _| s.links.iter().all(|l| l.ending.is_none()));
    }

    /// Tags the list's connections Production and reads the list again.
    fn tag_production(&mut self) {
        let list = std::fs::read_to_string(self.list()).unwrap().replace(".db\"\n", ".db\"\nproduction = true\n");
        std::fs::write(self.list(), list).unwrap();
        self.sql.run(Command::Reload, &mut self.editor).unwrap();
        self.sql.sync(&mut self.editor);
    }
}

#[test]
fn allowed_writes_change_rows_only_in_the_transaction_until_commit_and_rollback_restores_them() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let db = f.dir.path().join("a.db");
    let console = f.console("a");
    f.open(&console, "update t set label = 'changed' where x = 1;");
    assert_eq!(f.status(), "a · SQLite · read-only");
    assert_eq!(f.sql.ready(&Command::Commit, &f.editor), Err("No transaction is open"));
    assert_eq!(f.sql.ready(&Command::ReadOnly, &f.editor), Err("The connection is read-only already"));
    f.allow_writes();
    assert_eq!(f.sql.notice(), Some("Connected to a: writes allowed, in a transaction until Commit or Rollback"));
    assert_eq!(f.sql.ready(&Command::AllowWrites, &f.editor), Err("Writes are allowed already"));

    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done]);
    assert_eq!(f.status(), "a · SQLite · transaction open: Commit or Rollback");
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Open)));
    assert_eq!(label(&db), "one", "another connection does not see it before Commit");
    assert_eq!(f.sql.ready(&Command::ReadOnly, &f.editor), Err(IN_TRANSACTION));
    assert_eq!(f.sql.ready(&Command::EditConnection, &f.editor), Err(IN_TRANSACTION));
    assert_eq!(f.sql.ready(&Command::DeleteConnection, &f.editor), Err(IN_TRANSACTION));
    f.end(Command::Rollback);
    assert_eq!(f.sql.notice(), Some("Rolled back a"));
    assert_eq!(f.sql.transaction(&f.editor), None);
    assert_eq!(f.status(), "a · SQLite · writes allowed");
    assert_eq!(label(&db), "one");

    f.run(Command::Run);
    f.end(Command::Commit);
    assert_eq!(f.sql.notice(), Some("Committed a"));
    assert_eq!(label(&db), "changed", "committed: other programs see it");

    // A statement that would end Lenz SQL's transaction, or attach another database, is not sent.
    for (sql, why) in [("commit", TX_CONTROL), ("  -- first\nBEGIN IMMEDIATE", TX_CONTROL), ("rollback transaction", TX_CONTROL), ("end", TX_CONTROL),
        ("attach 'other.db' as o", ATTACH)] {
        let text = format!("{sql};\nselect 1;");
        f.editor.dispatch(Code::SelectAll);
        f.editor.dispatch(Code::InsertText { text: text.clone(), kind: code_core::text::EditKind::Paste });
        f.run(Command::RunFile);
        assert_eq!(f.states(), [State::Failed(why.into()), State::Skipped], "{sql}");
    }
    assert!(!f.dir.path().join("other.db").exists());
    assert_eq!(f.sql.transaction(&f.editor), None, "nothing was sent");
    f.editor.dispatch(Code::SelectAll);
    f.editor.dispatch(Code::InsertText { text: "savepoint s; rollback to s; select x, label from t order by x;".into(), kind: code_core::text::EditKind::Paste });
    f.run(Command::RunFile);
    assert_eq!(f.states(), [State::Done, State::Done, State::Done], "savepoints stay inside it");

    // The whole result runs again only on a read-only connection.
    f.sql.run(Command::ShowResult(2), &mut f.editor).unwrap();
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    assert_eq!(f.sql.choices(&f.editor).unwrap().1[2].1, Err(WRITABLE_EXPORT));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    f.end(Command::Rollback);

    // Read-only again: the database refuses writes, and a new start is read-only too.
    f.sql.run(Command::ReadOnly, &mut f.editor).unwrap();
    f.settle(|s, e| s.status(e).ends_with("read-only"));
    let before = std::fs::read(&db).unwrap();
    f.editor.dispatch(Code::SelectAll);
    f.editor.dispatch(Code::InsertText { text: "delete from t;".into(), kind: code_core::text::EditKind::Paste });
    f.run(Command::RunFile);
    assert!(matches!(&f.states()[..], [State::Failed(e)] if e.contains("readonly")), "{:?}", f.states());
    let (again, _) = Sql::new(config(f.dir.path()));
    assert!(again.links.iter().all(|l| !l.writes), "writes are off after a restart");
    drop((again, f.sql));
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn a_production_connection_asks_for_its_name_and_a_wrong_or_dismissed_answer_stays_read_only() {
    let mut f = fixture(&[("a", NUMBERS)]);
    f.tag_production();
    let db = f.dir.path().join("a.db");
    let before = std::fs::read(&db).unwrap();
    let console = f.console("a");
    f.open(&console, "update t set label = 'changed' where x = 1;");
    assert_eq!(f.status(), "a · SQLite · Production · read-only");
    assert!(f.sql.production("a"));
    assert!(f.editor.state().host_warns_active(), "its console's tab and the status item are coloured");

    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::AllowWrites { id: "a".into(), name: "a".into(), typed: String::new() }));
    // The question holds the commands: nothing runs underneath.
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err("Close the dialog first"));
    assert_eq!(f.sql.run(Command::SwitchArea, &mut f.editor), Err("Close the dialog first"));
    f.sql.run(Command::WritesText("A".into()), &mut f.editor).unwrap();
    f.sql.run(Command::ConfirmWrites, &mut f.editor).unwrap();
    assert_eq!((f.sql.dialog(), f.sql.notice()), (None, Some("The name does not match: a stays read-only")));
    assert_eq!(f.status(), "a · SQLite · Production · read-only");
    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    assert_eq!(f.sql.notice(), Some("a stays read-only"));
    assert_eq!(f.sql.run(Command::ConfirmWrites, &mut f.editor), Err("Allow Writes is not asking for a name"));
    f.caret(0);
    f.run(Command::Run);
    assert!(matches!(&f.states()[..], [State::Failed(e)] if e.contains("readonly")), "{:?}", f.states());
    assert_eq!(std::fs::read(&db).unwrap(), before);

    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.sql.run(Command::WritesText("a".into()), &mut f.editor).unwrap();
    f.sql.run(Command::ConfirmWrites, &mut f.editor).unwrap();
    f.settle(|s, e| s.status(e).ends_with("writes allowed"));
    assert_eq!(f.status(), "a · SQLite · Production · writes allowed");
    // A statement that may write asks first: dismissed, nothing runs.
    f.run(Command::Run);
    assert!(matches!(f.sql.dialog(), Some(Dialog::Prompt(Prompt { kind: PromptKind::ConfirmRun(_), .. }))), "{:?}", f.sql.dialog());
    f.run(Command::Dismiss);
    assert_eq!(label(&db), "one");
    f.run(Command::Run);
    f.run(Command::MenuRun);
    f.end(Command::Commit);
    assert_eq!(label(&db), "changed");
}

#[test]
fn stop_inside_a_write_transaction_aborts_it_and_only_rollback_goes_on() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let db = f.dir.path().join("a.db");
    let console = f.console("a");
    f.open(&console, &format!("update t set label = 'x' where x = 1; {ENDLESS};"));
    f.allow_writes();
    f.sql.run(Command::RunFile, &mut f.editor).unwrap();
    f.settle(|s, _| s.running().is_some_and(|(_, r)| r.start > 0));
    std::thread::sleep(Duration::from_millis(100));
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert_eq!(f.states(), [State::Done, State::Stopped]);
    let notice = f.sql.notice().unwrap();
    assert!(notice.starts_with("Stopped after") && notice.ends_with("; the transaction was aborted: Rollback"), "{notice}");
    assert_eq!(f.status(), "a · SQLite · transaction aborted: Rollback");
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Aborted)));
    assert_eq!(f.sql.ready(&Command::Run, &f.editor), Err(ABORTED));
    assert_eq!(f.sql.ready(&Command::Commit, &f.editor), Err(ABORTED));
    assert_eq!(f.sql.ready(&Command::RefreshSchema, &f.editor), Err(ABORTED));
    assert_eq!(label(&db), "one");
    f.end(Command::Rollback);
    assert_eq!(f.sql.notice(), Some("Rolled back a"));
    assert_eq!(f.status(), "a · SQLite · writes allowed");
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done], "the connection runs again");
    f.end(Command::Rollback);
    assert_eq!(label(&db), "one");
}

/// Compare Schemas waits for a side's write transaction to end; Allow Writes and Read-Only wait for a compare.
#[test]
fn compare_schemas_is_refused_while_a_side_has_a_write_transaction_open() {
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    let bin = f.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff"), "").unwrap();
    f.sql.config.exe = Some(bin.join("lenz-sql"));
    let console = f.console("a");
    f.open(&console, "alter table t add column note text;");
    f.allow_writes();
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Open)));
    f.sql.run(Command::CompareSchemas, &mut f.editor).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::Compare(c)) if (c.left, c.right) == (0, 1)));
    assert_eq!(f.sql.choices(&f.editor).unwrap().1[3].1, Err(COMPARE_IN_TRANSACTION));
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err(COMPARE_IN_TRANSACTION));
    assert!(f.sql.comparing.is_none());
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();

    // Rolled back: the compare reads the schema others see, both sides alike.
    f.end(Command::Rollback);
    f.sql.run(Command::CompareSchemas, &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::ReadOnly, &f.editor), Err(COMPARING));
    f.settle(|s, _| s.comparing.is_none());
    let launch = f.sql.take_launch().expect("Lenz Diff starts");
    let t = |side: &str| std::fs::read_to_string(Path::new(side).join("tables/t.sql")).unwrap();
    assert_eq!(t(&launch.args[1]), t(&launch.args[2]));
    assert!(!t(&launch.args[1]).contains("note"), "the rolled-back column is not compared");
}

/// An open write transaction refuses editing or deleting its own connection only; the others edit, save and delete
/// while it stays open.
#[test]
fn a_transaction_refuses_editing_its_own_connection_only() {
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "update t set label = 'changed' where x = 1;");
    f.allow_writes();
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Open)));
    assert_eq!(f.sql.ready(&Command::EditConnection, &f.editor), Ok(()), "b can still be edited");
    f.sql.run(Command::EditConnection, &mut f.editor).unwrap();
    let choices = f.sql.connection_choices();
    assert_eq!(choices.iter().map(|(label, ready)| (label.split(" — ").next().unwrap(), *ready)).collect::<Vec<_>>(),
        [("a", Err(ITS_TRANSACTION)), ("b", Ok(()))]);
    assert_eq!(f.sql.run(Command::MenuPick(0), &mut f.editor), Err(ITS_TRANSACTION));
    assert!(matches!(f.sql.dialog(), Some(Dialog::Connections { .. })), "the list stays for another choice");
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::Form(_))));
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(f.sql.notice(), Some("Saved b"));
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Open)), "saving b leaves a's transaction open");
    // Deleting b likewise; a's row refuses in the panel too.
    f.sql.run(Command::DeleteConnection, &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::MenuPick(0), &mut f.editor), Err(ITS_TRANSACTION));
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(0), &mut f.editor).unwrap();
    assert!(f.sql.notice().unwrap().starts_with("Deleted b"));
    assert_eq!(f.sql.transaction(&f.editor), Some(("a", Tx::Open)));
    // With every connection in a transaction, the command itself refuses.
    assert_eq!(f.sql.ready(&Command::EditConnection, &f.editor), Err(IN_TRANSACTION));
    let row = f.sql.panel.rows().iter().position(|r| r.is_connection() && r.connection == "a").unwrap();
    assert_eq!(f.sql.ready(&Command::PanelEdit(row), &f.editor), Err(ITS_TRANSACTION));
    f.end(Command::Rollback);
    assert_eq!(f.sql.ready(&Command::PanelEdit(row), &f.editor), Ok(()));
}
