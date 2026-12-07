//! The core through its command seam, with real notebook files and real SQLite databases.
use super::*;

struct Fixture {
    dir: tempfile::TempDir,
    sql: Sql,
    editor: Session,
}

fn config(dir: &Path) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    Config::under(Some(config.join(APP_ID)), Some(state.join(APP_ID)), Some(dir.join("cache").join(APP_ID)), ThemePaths::shared_under(&config, &state), ThemeOverrides::default(), true)
}

/// Lenz SQL on notebook `text` (none: no file argument), with connections to the given databases.
fn fixture(text: Option<&str>, databases: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut list = String::new();
    for (name, setup) in databases {
        let path = dir.path().join(format!("{name}.db"));
        rusqlite::Connection::open(&path).unwrap().execute_batch(setup).unwrap();
        list += &format!("[[connection]]\nname = \"{name}\"\nkind = \"sqlite\"\npath = {:?}\n", path.display().to_string());
    }
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), list).unwrap();
    let path = dir.path().join("notes.sql");
    if let Some(text) = text { std::fs::write(&path, text).unwrap(); }
    let (sql, editor) = Sql::new(config(dir.path()), text.map(|_| path.as_path()));
    Fixture { dir, sql, editor }
}

impl Fixture {
    fn path(&self) -> PathBuf { self.dir.path().join("notes.sql") }

    /// Applies replies until `done` holds.
    fn settle(&mut self, done: impl Fn(&Sql, &Session) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            self.sql.drain(&mut self.editor);
            while let Ok(c) = self.editor.completions().try_recv() { self.editor.dispatch(c); }
            if done(&self.sql, &self.editor) { return; }
            assert!(Instant::now() < until, "not settled; status {:?}", self.sql.status());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn connect(&mut self, i: usize) {
        self.sql.run(Command::Connect, &mut self.editor).unwrap();
        self.sql.run(Command::MenuPick(i), &mut self.editor).unwrap();
        self.settle(|s, _| s.connection().is_some_and(|(_, opening)| !opening));
    }

    fn run(&mut self, command: Command) {
        self.sql.run(command, &mut self.editor).unwrap();
        self.settle(|s, _| !s.busy());
    }

    /// Replaces the focused cell's text through its editor, as typing would.
    fn type_text(&mut self, text: &str) {
        let tab = self.editor.state().active().unwrap().id();
        let snapshot = self.editor.state().view(tab).unwrap().snapshot().clone();
        self.editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![code_core::text::TextEdit { range: 0..snapshot.len_bytes(), text: text.into() }], kind: code_core::text::EditKind::Replace });
    }

    fn select(&mut self, range: std::ops::Range<usize>) {
        self.editor.dispatch(Code::Select(code_core::session::Selection { anchor: range.start, head: range.end }));
    }

    fn states(&self, cell: usize) -> Vec<State> { self.sql.book().cells()[cell].results.iter().map(|s| s.state.clone()).collect() }
}

const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";

#[test]
fn the_empty_state_says_why_commands_wait_and_renders_one_empty_cell() {
    let mut f = fixture(None, &[]);
    assert!(f.sql.connections().is_empty());
    assert_eq!(f.sql.book().cells().len(), 1);
    assert_eq!(&*f.sql.cell_text(0, &f.editor), "");
    assert_eq!(f.sql.availability(&Command::Connect, &f.editor), Err("No connections yet: add one to connections.toml"));
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err(NOT_CONNECTED));
    assert_eq!(f.sql.run(Command::Save, &mut f.editor), Err(book::NO_FILE));
    assert_eq!(f.sql.run(Command::Stop, &mut f.editor), Err("Nothing is running"));
    assert_eq!(f.sql.run(Command::DeleteCell, &mut f.editor), Err("A notebook keeps at least one cell"));
    assert_eq!(f.sql.run(Command::Dismiss, &mut f.editor), Err("No dialog is open"));
    assert_eq!(f.sql.run(Command::Quit, &mut f.editor), Ok(Effect::Quit), "nothing to save");
    f.sql.run(Command::ShowCommands, &mut f.editor).unwrap();
    let rows: Vec<_> = MENU.iter().map(|c| (c.label(), f.sql.ready(c, &f.editor).is_ok())).collect();
    assert!(rows.contains(&("Run Cell", false)) && rows.contains(&("New SQL Cell", true)) && rows.contains(&("Quit", true)), "{rows:?}");
    f.sql.run(Command::MenuMove(Move::Last), &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: MENU.len() - 1 }));
    f.sql.run(Command::MenuMove(Move::Down), &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: MENU.len() - 1 }), "clamped");
    assert_eq!(f.sql.run(Command::MenuPick(MENU.len()), &mut f.editor), Err("No such command"));
    assert_eq!(f.sql.run(Command::NewSqlCell, &mut f.editor), Err("Close the dialog first"), "a dialog holds the notebook's commands");
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    assert!(!f.dir.path().join("config/lenz-code").exists() && !f.dir.path().join("state/lenz-code").exists(), "the editor keeps out of Lenz Code's folders");
}

#[test]
fn saving_changes_only_edited_cells_and_a_file_changed_on_disk_is_not_overwritten() {
    let text = "-- intro\r\n-- %%\r\nselect 1;\r\n-- %% md\r\n# Notes\r\n-- %%\r\nselect 3;\r\n";
    let mut f = fixture(Some(text), &[]);
    assert_eq!(f.sql.book().cells().iter().map(|c| c.kind).collect::<Vec<_>>(), [CellKind::Sql, CellKind::Sql, CellKind::Markdown, CellKind::Sql]);
    assert_eq!(f.sql.run(Command::Save, &mut f.editor), Err("No changes to save"));
    f.sql.run(Command::FocusCell(1), &mut f.editor).unwrap();
    // Enter in the editor gives a bare LF; the file keeps CRLF.
    f.type_text("select 10;\nselect 11;");
    f.sql.run(Command::FocusCell(3), &mut f.editor).unwrap();
    f.type_text("select 30;");
    f.sql.run(Command::PreviousCell, &mut f.editor).unwrap();
    assert_eq!(&*f.sql.cell_text(1, &f.editor), "select 10;\nselect 11;", "a cell keeps its text when it stops being the editor");
    f.sql.run(Command::Save, &mut f.editor).unwrap();
    assert_eq!(std::fs::read_to_string(f.path()).unwrap(), "-- intro\r\n-- %%\r\nselect 10;\r\nselect 11;\r\n-- %% md\r\n# Notes\r\n-- %%\r\nselect 30;\r\n");
    assert_eq!(f.sql.run(Command::Save, &mut f.editor), Err("No changes to save"));

    f.type_text("# Changed");
    std::fs::write(f.path(), "someone else's text").unwrap();
    assert!(f.sql.run(Command::Save, &mut f.editor).is_ok());
    assert!(f.sql.notice().unwrap().contains("changed on disk"), "{:?}", f.sql.notice());
    assert_eq!(std::fs::read_to_string(f.path()).unwrap(), "someone else's text");
    assert_eq!(f.sql.run(Command::Quit, &mut f.editor), Ok(Effect::None));
    assert_eq!(f.sql.dialog(), Some(&Dialog::Unsaved), "unsaved cells ask before quitting");
    assert_eq!(f.sql.run(Command::DiscardAndQuit, &mut f.editor), Ok(Effect::Quit));
}

#[test]
fn a_new_file_is_created_on_save_and_deleting_a_cell_discards_its_buffer() {
    let mut f = fixture(None, &[]);
    let path = f.path();
    (f.sql, f.editor) = Sql::new(config(f.dir.path()), Some(&path));
    f.type_text("select 1;");
    f.sql.run(Command::NewMarkdownCell, &mut f.editor).unwrap();
    f.type_text("# Notes");
    f.sql.run(Command::NewSqlCell, &mut f.editor).unwrap();
    f.type_text("select 2;");
    f.sql.run(Command::PreviousCell, &mut f.editor).unwrap();
    f.sql.run(Command::DeleteCell, &mut f.editor).unwrap();
    assert_eq!(f.sql.book().focused(), 1);
    assert_eq!(f.editor.state().tabs().len(), 2, "the deleted cell's buffer is gone without a prompt");
    f.sql.run(Command::Save, &mut f.editor).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "select 1;\n-- %%\nselect 2;");
}

#[test]
fn a_failing_statement_stops_its_cell_and_results_keep_values_and_types() {
    let mut f = fixture(Some("select x, label from t order by x; select nope; select 3;"), &[("a", NUMBERS)]);
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err("Still connecting").or(Err(NOT_CONNECTED)));
    f.connect(0);
    f.run(Command::Run);
    assert!(matches!(&f.states(0)[..], [State::Done, State::Failed(e), State::Skipped] if e.contains("no such column")), "{:?}", f.states(0));
    let cell = &f.sql.book().cells()[0];
    let first = &cell.results[0];
    assert_eq!(first.rows.len(), 3);
    assert_eq!(first.rows.type_label(0), "INTEGER");
    assert_eq!(first.rows.rows()[1][1], result::Value::Text(String::new()));
    assert_eq!(first.rows.rows()[2][1], result::Value::Null);
    assert!(first.summary().starts_with("3 rows · ") && first.summary().contains("client time"), "{}", first.summary());
    assert!(cell.total.unwrap() >= first.elapsed.unwrap());
    assert!(f.sql.notice().unwrap().starts_with("Ran 2 statements in"), "{:?}", f.sql.notice());
    // History: newest first, statements and timings only.
    f.sql.run(Command::History, &mut f.editor).unwrap();
    assert_eq!(f.sql.history().iter().map(|e| e.sql.as_str()).collect::<Vec<_>>(), ["select nope", "select x, label from t order by x"]);
    f.sql.run(Command::Filter("LABEL".into()), &mut f.editor).unwrap();
    assert_eq!(f.sql.history().len(), 1);
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(f.sql.book().focused(), 1, "a history entry opens as a new cell");
    assert_eq!(&*f.sql.cell_text(1, &f.editor), "select x, label from t order by x");
    let files: Vec<_> = std::fs::read_dir(f.dir.path().join("state/lenz-sql/history")).unwrap().map(|e| e.unwrap().path()).collect();
    let saved = std::fs::read_to_string(&files[0]).unwrap();
    assert!(saved.contains("select nope") && !saved.contains("\"one\""), "{saved}");
}

#[test]
fn run_selection_sends_only_the_selected_text() {
    let text = "select 1; select 2 + 2; select 3;";
    let mut f = fixture(Some(text), &[("a", NUMBERS)]);
    f.connect(0);
    assert_eq!(f.sql.availability(&Command::RunSelection, &f.editor), Err("Select text in the focused cell first"));
    let second = text.find("select 2").unwrap();
    f.select(second..second + "select 2 + 2;".len());
    f.run(Command::Run);
    let results = &f.sql.book().cells()[0].results;
    assert_eq!(results.iter().map(|s| s.sql.as_str()).collect::<Vec<_>>(), ["select 2 + 2"]);
    assert_eq!(results[0].range, second..second + "select 2 + 2".len(), "the range is in the cell's text");
    assert_eq!(results[0].rows.rows()[0][0], result::Value::Integer(4));
    f.select(second..second + "select 2".len());
    f.run(Command::RunSelection);
    assert_eq!(f.sql.book().cells()[0].results[0].rows.rows()[0][0], result::Value::Integer(2), "a partial selection sends exactly that text");
}

#[test]
fn stop_during_run_all_ends_the_query_skips_later_cells_and_keeps_earlier_results() {
    let long = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";
    let text = format!("-- %%\nselect x from t;\n-- %% md\n# Notes\n-- %%\nselect 1; {long}; select 2;\n-- %%\nselect 4;\n");
    let mut f = fixture(Some(&text), &[("a", NUMBERS)]);
    f.connect(0);
    f.sql.run(Command::RunAll, &mut f.editor).unwrap();
    f.settle(|s, _| s.running().is_some_and(|(cell, _)| cell == s.book().cells()[2].id));
    std::thread::sleep(Duration::from_millis(150));
    f.sql.drain(&mut f.editor);
    let status = f.sql.status().unwrap();
    assert!(status.starts_with("Cell 3 · Running statement 2 of 3 · "), "{status}");
    let (_, range) = f.sql.running().unwrap();
    assert_eq!(&f.sql.book().cells()[2].ran[range], long, "the running statement's text, for highlighting");
    let stopped = Instant::now();
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert!(stopped.elapsed() < Duration::from_secs(1), "{:?}", stopped.elapsed());
    assert_eq!(f.states(0), [State::Done], "earlier results stay");
    assert_eq!(f.states(2), [State::Done, State::Stopped, State::Skipped]);
    assert!(f.sql.book().cells()[2].results[1].summary().starts_with("Stopped after"));
    assert!(f.states(3).is_empty(), "a later cell does not run");
    assert!(f.sql.notice().unwrap().starts_with("Stopped after"));
    f.run(Command::RunCell);
    assert_eq!((f.states(0), f.sql.notice()), (vec![State::Done], Some("Ran 1 statement in 0.0 s client time")), "the connection runs again after Stop");
}

#[test]
fn results_page_on_demand_and_keep_their_cursor_through_another_cells_stop() {
    let many = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 1000000) select i, 'row ' || i from n";
    let mut f = fixture(Some(&format!("{many};\n-- %%\nselect 1;")), &[("a", NUMBERS)]);
    f.connect(0);
    f.run(Command::RunCell);
    let first = &f.sql.book().cells()[0].results[0];
    assert_eq!((first.rows.len(), first.rows.more), (result::PAGE, true));
    assert_eq!(first.rows.type_label(0), "integer", "derived from values without a declared type");
    f.run(Command::FetchMore);
    let first = &f.sql.book().cells()[0].results[0];
    assert_eq!(first.rows.len(), 2 * result::PAGE);
    assert!(first.summary().contains(" + fetched in "), "{}", first.summary());
    f.sql.run(Command::Sort(0), &mut f.editor).unwrap();
    f.sql.run(Command::Sort(0), &mut f.editor).unwrap();
    assert_eq!(f.sql.book().cells()[0].results[0].order[0], 2 * result::PAGE - 1, "descending");
    f.sql.run(Command::SelectValue { row: 0, column: 1 }, &mut f.editor).unwrap();
    f.sql.run(Command::ViewValue, &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Value { title: "'row ' || i · row 1000".into(), text: "row 1000".into() }));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    // A long run in another cell, stopped: cell 1's open result still fetches.
    f.sql.run(Command::NextCell, &mut f.editor).unwrap();
    f.type_text("with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n");
    f.sql.run(Command::RunCell, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert_eq!(f.states(1), [State::Stopped]);
    f.sql.run(Command::PreviousCell, &mut f.editor).unwrap();
    f.run(Command::FetchMore);
    assert_eq!(f.sql.book().cells()[0].results[0].rows.len(), 3 * result::PAGE);
}

#[test]
fn writes_are_refused_by_the_database_and_the_files_bytes_stay() {
    let mut f = fixture(Some("insert into t values (4, 'four');"), &[("a", NUMBERS)]);
    let db = f.dir.path().join("a.db");
    let before = std::fs::read(&db).unwrap();
    f.connect(0);
    f.run(Command::Run);
    assert!(matches!(&f.states(0)[..], [State::Failed(e)] if e.contains("readonly")), "{:?}", f.states(0));
    drop(f.sql);
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn the_focused_cell_completes_from_the_connected_schema() {
    let mut f = fixture(Some("select * from "), &[("a", NUMBERS)]);
    assert_eq!(f.editor.disabled(code_core::session::CommandId::Completion), Some(code_core::session::HOST_NO_DIALECT));
    f.connect(0);
    f.sql.run(Command::FocusCell(0), &mut f.editor).unwrap();
    f.select(14..14);
    assert_eq!(f.editor.disabled(code_core::session::CommandId::Completion), None);
    f.editor.dispatch(Code::Complete);
    f.settle(|_, e| e.state().completion().is_some());
    let labels: Vec<_> = f.editor.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "t"), "{labels:?}");
}

#[test]
fn grid_moves_clamp_fetch_at_the_last_row_and_keys_return_to_the_editor_without_a_result() {
    let many = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 1000) select i, i * 2 from n";
    let mut f = fixture(Some(&format!("-- %%\nselect 1;\n-- %%\n{many};\nselect 5;\n")), &[("a", NUMBERS)]);
    f.connect(0);
    assert_eq!(f.sql.ready(&Command::SwitchArea, &f.editor), Err("This cell has no result yet"));
    // Up on the first line of the second cell goes to the first; Down on the last line comes back.
    f.sql.run(Command::NextCell, &mut f.editor).unwrap();
    f.select(0..0);
    f.sql.run(Command::EdgeUp, &mut f.editor).unwrap();
    assert_eq!(f.sql.book().focused(), 0);
    assert_eq!(f.sql.ready(&Command::EdgeUp, &f.editor), Err("This is the first cell"));
    f.sql.run(Command::EdgeDown, &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::EdgeDown, &f.editor), Err("The caret is not on the cell's last line"), "the caret starts on line 1 of 3");
    f.run(Command::RunCell);
    f.sql.run(Command::SwitchArea, &mut f.editor).unwrap();
    assert_eq!(f.sql.area(), Area::Results);
    f.sql.run(Command::MoveValue(GridMove::Left), &mut f.editor).unwrap();
    f.sql.run(Command::MoveValue(GridMove::Up), &mut f.editor).unwrap();
    assert_eq!(f.sql.book().cells()[1].results[0].cursor, (0, 0), "clamped at the top left");
    f.sql.run(Command::MoveValue(GridMove::Right), &mut f.editor).unwrap();
    f.sql.run(Command::MoveValue(GridMove::Right), &mut f.editor).unwrap();
    f.sql.run(Command::MoveValue(GridMove::PageDown(12)), &mut f.editor).unwrap();
    assert_eq!(f.sql.book().cells()[1].results[0].cursor, (12, 1), "clamped to the last column");
    // The last fetched row asks for the next page, once.
    f.sql.run(Command::MoveValue(GridMove::Last), &mut f.editor).unwrap();
    assert!(f.sql.book().cells()[1].results[0].fetching);
    f.settle(|s, _| !s.book().cells()[1].results[0].fetching);
    assert_eq!(f.sql.book().cells()[1].results[0].rows.len(), 1000);
    assert_eq!(f.sql.book().cells()[1].results[0].cursor.0, result::PAGE - 1, "the selection stays where it was");
    // The filter is typed in the grid and kept when done.
    f.sql.run(Command::EditFilter, &mut f.editor).unwrap();
    f.sql.run(Command::Filter("99".into()), &mut f.editor).unwrap();
    assert_eq!(f.sql.filtering(), Some("99"));
    f.sql.run(Command::EndFilter, &mut f.editor).unwrap();
    assert_eq!((f.sql.filtering(), f.sql.book().cells()[1].results[0].view.filter.as_str()), (None, "99"));
    f.sql.run(Command::NextResult, &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::NextResult, &f.editor), Err("This is the last result"));
    f.sql.run(Command::PreviousResult, &mut f.editor).unwrap();
    assert_eq!(f.sql.book().cells()[1].shown, 0);
    // Another cell without results takes the keys back to its editor.
    f.sql.run(Command::PreviousCell, &mut f.editor).unwrap();
    assert_eq!(f.sql.area(), Area::Editor);
}

#[test]
fn stop_ends_a_slow_fetch_and_the_rows_fetched_stay() {
    // 599 rows at once, then a search that never ends: the second page never fills.
    let sparse = "with recursive n(i) as (select 1 union all select i + 1 from n) select i from n where i < 600 or i % 1000000000000 = 0";
    let mut f = fixture(Some(&format!("{sparse};\n-- %%\nselect 1 union all select 2;")), &[("a", NUMBERS)]);
    f.connect(0);
    f.run(Command::RunCell);
    assert_eq!(f.sql.ready(&Command::Stop, &f.editor), Err("Nothing is running"));
    f.sql.run(Command::FetchMore, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(f.sql.busy());
    let stopped = Instant::now();
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert!(stopped.elapsed() < Duration::from_secs(1), "{:?}", stopped.elapsed());
    let s = &f.sql.book().cells()[0].results[0];
    // The stopped page is dropped; the pages before it stay.
    assert_eq!((s.rows.len(), s.rows.more, s.state.clone()), (result::PAGE, false, State::Done));
    assert_eq!(f.sql.notice(), Some("Stopped fetching; the rows fetched stay"));
    // The connection runs on, and that stop does not end a later fetch.
    f.sql.run(Command::NextCell, &mut f.editor).unwrap();
    f.run(Command::RunCell);
    assert_eq!(f.states(1), [State::Done]);
    assert_eq!(f.sql.book().cells()[1].results[0].rows.len(), 2);
}
