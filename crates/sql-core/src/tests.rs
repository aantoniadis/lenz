//! The core through its command seam, with Lenz Code's session on a real consoles folder and real SQLite databases.
use super::*;

#[cfg(all(feature = "ai", unix))]
mod agent;
mod pivot;
mod saved;
mod dash;
mod diagram;
mod diff;
mod extras;
mod fields;
mod plan;
mod work;
mod writes;

pub(crate) const NUMBERS: &str = "create table t(x integer, label text); insert into t values (1, 'one'), (2, ''), (3, null);";
const ENDLESS: &str = "with recursive n(i) as (select 1 union all select i + 1 from n) select max(i) from n";

struct Fixture {
    dir: tempfile::TempDir,
    sql: Sql,
    editor: Session,
}

fn config(dir: &Path) -> Config {
    let (config, state) = (dir.join("config"), dir.join("state"));
    let mut c = Config::under(Some(config.join(APP_ID)), Some(state.join(APP_ID)), Some(dir.join("cache").join(APP_ID)), Some(dir.join("data").join(APP_ID)),
        ThemePaths::shared_under(&config, &state), ThemeOverrides::default(), true);
    c.exports = Some(dir.to_owned());
    c
}

/// Writes connections to the given databases (name, setup SQL) and starts Lenz SQL with Lenz Code's view on the
/// consoles folder.
fn fixture(databases: &[(&str, &str)]) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut list = String::new();
    for (name, setup) in databases {
        let path = dir.path().join(format!("{name}.db"));
        rusqlite::Connection::open(&path).unwrap().execute_batch(setup).unwrap();
        list += &format!("[[connection]]\nname = \"{name}\"\nkind = \"sqlite\"\npath = {:?}\n", path.display().to_string());
    }
    std::fs::create_dir_all(dir.path().join("config/lenz-sql")).unwrap();
    std::fs::write(dir.path().join("config/lenz-sql/connections.toml"), list).unwrap();
    let (sql, mut editor) = Sql::new(config(dir.path()));
    editor.dispatch(Code::OpenRoot(sql.consoles().to_path_buf()));
    let mut f = Fixture { dir, sql, editor };
    f.settle(|_, e| e.state().tree_rows().next().is_some() || databases.is_empty());
    f
}

impl Fixture {
    fn console(&self, connection: &str) -> PathBuf { self.sql.consoles().join(connection).join(consoles::CONSOLE) }

    /// Applies replies and completions, syncing Lenz SQL with the session, until `done` holds.
    fn settle(&mut self, done: impl Fn(&Sql, &Session) -> bool) {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            self.sql.drain(&mut self.editor);
            while let Ok(c) = self.editor.completions().try_recv() { self.editor.dispatch(c); }
            self.sql.sync(&mut self.editor);
            if done(&self.sql, &self.editor) { return; }
            assert!(Instant::now() < until, "not settled; status {:?}", self.sql.status(&self.editor));
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Opens `path` with `text` in Lenz Code's view and waits for its connection, if it has one.
    fn open(&mut self, path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
        self.editor.dispatch(Code::Open(path.to_path_buf()));
        let path = path.to_path_buf();
        self.settle(move |s, e| e.state().active().is_some_and(|t| t.source() == path && t.loaded())
            && s.connection_of(&path).is_none_or(|c| s.links.iter().any(|l| l.connection.id == c.id && l.catalog.is_some())));
    }

    fn run(&mut self, command: Command) {
        self.sql.run(command, &mut self.editor).unwrap();
        self.settle(|s, _| !s.busy());
    }

    fn caret(&mut self, at: usize) { self.select(at..at); }

    fn select(&mut self, range: Range<usize>) {
        self.editor.dispatch(Code::Select(code_core::session::Selection { anchor: range.start, head: range.end }));
    }

    fn results(&self) -> &Results { self.sql.results(&self.editor).expect("results") }
    fn states(&self) -> Vec<State> { self.results().statements.iter().map(|s| s.state.clone()).collect() }
    fn sqls(&self) -> Vec<&str> { self.results().statements.iter().map(|s| s.sql.as_str()).collect() }
}

#[test]
fn first_start_makes_a_folder_with_a_console_per_connection_and_hides_lenz_codes_own_tools() {
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    assert_eq!(std::fs::read_to_string(f.console("a")).unwrap(), "");
    assert!(f.console("b").exists());
    let rows: Vec<String> = f.editor.state().tree_rows().map(|r| r.name.to_string()).collect();
    assert!(rows.iter().any(|n| n == "a") && rows.iter().any(|n| n == "b"), "{rows:?}");
    let host = host();
    assert!(f.editor.command_menu().iter().all(|a| !host.hides(a.id)));
    assert_eq!(f.editor.disabled(CommandId::GitBranches), Some(code_core::session::HOST_HIDDEN));
    assert!(f.editor.actions().iter().any(|a| a.id == CommandId::Save));
    // Of Lenz Code's AI: the setting, off at first, and nothing of the commands that are about code.
    let offered: Vec<CommandId> = f.editor.command_menu().iter().chain(&f.editor.actions()).map(|a| a.id).collect();
    for id in CommandId::ALL.into_iter().filter(|id| id.is_ai()) {
        assert!(!offered.contains(&id) && f.editor.disabled(id).is_some(), "{id:?}");
    }
    assert!(!f.editor.state().ai_on());
    assert_eq!(offered.contains(&CommandId::AiFeatures), cfg!(all(feature = "ai", unix)));
    f.editor.dispatch(Code::SetAiFeatures(true));
    assert_eq!(f.editor.state().ai_on(), cfg!(all(feature = "ai", unix)), "a build without agents cannot have it turned on");
    let shown: Vec<CommandId> = f.editor.command_menu().iter().chain(&f.editor.actions()).map(|a| a.id).collect();
    for id in [CommandId::AskClaudeAboutThis, CommandId::AskClaudeAboutEntry] { assert!(host.hides(id) && !shown.contains(&id), "{id:?}"); }
    for dir in ["config/lenz-code", "state/lenz-code", "cache/lenz-code"] { assert!(!f.dir.path().join(dir).exists(), "{dir}"); }
    assert!(f.dir.path().join("state/lenz-sql/editor/recent-roots.json").exists() || !f.dir.path().join("state/lenz-code").exists());
}

#[test]
fn without_a_file_or_connection_commands_say_why() {
    let mut f = fixture(&[]);
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err(NO_FILE));
    assert_eq!(f.sql.run(Command::Stop, &mut f.editor), Err("Nothing is running"));
    assert_eq!(f.sql.run(Command::ChooseConnection, &mut f.editor), Err(NO_CONNECTIONS));
    assert_eq!(f.sql.run(Command::Dismiss, &mut f.editor), Err("No dialog is open"));
    assert_eq!(f.sql.run(Command::Quit, &mut f.editor), Ok(Effect::Quit));
    f.sql.run(Command::ShowCommands, &mut f.editor).unwrap();
    let rows: Vec<_> = MENU.iter().map(|c| (c.label(), f.sql.ready(c, &f.editor).is_ok())).collect();
    assert!(rows.contains(&("Run Statement", false)) && rows.contains(&("About Lenz SQL", true)), "{rows:?}");
    f.sql.run(Command::MenuMove(Move::Last), &mut f.editor).unwrap();
    f.sql.run(Command::MenuMove(Move::Down), &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: MENU.len() - 1, filter: String::new() }), "clamped");
    assert_eq!(f.sql.run(Command::MenuPick(MENU.len()), &mut f.editor), Err("No such command"));
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err("Close the dialog first"));
}

#[test]
fn run_takes_the_statement_at_the_caret_or_the_selection_and_marks_it_while_it_runs() {
    let text = "select 1;\nselect 2 + 2;\nselect 3;\n";
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, text);
    assert_eq!(f.editor.sql_dialect_label().as_deref(), Some("a · SQLite · read-only"), "the status item names the connection");
    let second = text.find("select 2").unwrap();
    f.caret(second + 3);
    f.run(Command::Run);
    assert_eq!(f.sqls(), ["select 2 + 2"]);
    assert_eq!(f.results().statements[0].range, second..second + "select 2 + 2".len(), "the range is in the file's text");
    assert_eq!(f.results().statements[0].rows.rows()[0][0], result::Value::Integer(4));
    // After a statement's `;`, and on a blank line after it, the caret still means that statement.
    f.caret(text.find("\nselect 3").unwrap());
    f.run(Command::Run);
    assert_eq!(f.sqls(), ["select 2 + 2"]);
    f.select(second..second + "select 2".len());
    f.run(Command::Run);
    assert_eq!(f.results().statements[0].rows.rows()[0][0], result::Value::Integer(2), "a selection sends exactly that text");
    f.select(0..text.len());
    f.run(Command::Run);
    assert_eq!(f.sqls(), ["select 1", "select 2 + 2", "select 3"], "a selection splits into statements");
    assert_eq!(std::fs::read_to_string(&console).unwrap(), text, "running changes no file bytes");
    assert_eq!(f.editor.state().host_mark(f.editor.state().active().unwrap()), None, "the mark ends with the run");
}

#[test]
fn run_file_stops_at_the_first_error_and_keeps_values_types_and_history() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "select x, label from t order by x; select nope; select 3;");
    f.run(Command::RunFile);
    assert!(matches!(&f.states()[..], [State::Done, State::Failed(e), State::Skipped] if e.contains("no such column")), "{:?}", f.states());
    let first = &f.results().statements[0];
    assert_eq!(first.rows.len(), 3);
    assert_eq!(first.rows.type_label(0), "INTEGER");
    assert_eq!(first.rows.rows()[1][1], result::Value::Text(String::new()));
    assert_eq!(first.rows.rows()[2][1], result::Value::Null);
    assert!(first.summary().starts_with("3 rows · ") && first.summary().contains("client time"), "{}", first.summary());
    assert!(f.sql.notice().unwrap().starts_with("Failed after"), "{:?}", f.sql.notice());
    f.sql.run(Command::History, &mut f.editor).unwrap();
    assert_eq!(f.sql.history(&f.editor).iter().map(|(e, _)| e.sql.as_str()).collect::<Vec<_>>(), ["select nope", "select x, label from t order by x"]);
    f.sql.run(Command::Filter("LABEL".into()), &mut f.editor).unwrap();
    assert_eq!(f.sql.history(&f.editor).len(), 1);
    f.caret(0);
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    let view = f.editor.state().view(f.editor.state().active().unwrap().id()).unwrap();
    assert!(view.snapshot().copy_range(0..view.snapshot().len_bytes()).unwrap().starts_with("select x, label from t order by xselect x"), "a history entry is inserted at the caret");
    let files: Vec<_> = std::fs::read_dir(f.dir.path().join("state/lenz-sql/history")).unwrap().map(|e| e.unwrap().path()).collect();
    let saved = std::fs::read_to_string(&files[0]).unwrap();
    assert!(saved.contains("select nope") && !saved.contains("\"one\""), "{saved}");
}

#[test]
fn stop_during_run_file_ends_the_query_skips_the_rest_and_keeps_finished_results() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    let text = format!("select 1; {ENDLESS}; select 2;");
    f.open(&console, &text);
    f.sql.run(Command::RunFile, &mut f.editor).unwrap();
    f.settle(|s, _| s.running().is_some_and(|(_, r)| r.start > 0));
    std::thread::sleep(Duration::from_millis(150));
    f.sql.drain(&mut f.editor);
    let status = f.sql.status(&f.editor);
    assert!(status.starts_with("Running statement 2 of 3 · "), "{status}");
    let (_, range) = f.sql.running().unwrap();
    assert_eq!(&text[range.clone()], ENDLESS);
    assert_eq!(f.editor.state().host_mark(f.editor.state().active().unwrap()), Some(range), "the running statement is marked");
    let stopped = Instant::now();
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert!(stopped.elapsed() < Duration::from_secs(1), "{:?}", stopped.elapsed());
    assert_eq!(f.states(), [State::Done, State::Stopped, State::Skipped]);
    assert!(f.results().statements[1].summary().starts_with("Stopped after"));
    assert!(f.sql.notice().unwrap().starts_with("Stopped after"));
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done], "the connection runs again after Stop");
}

#[test]
fn closing_a_file_mid_run_ends_the_run_and_drops_its_results() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, ENDLESS);
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let tab = f.editor.state().active().unwrap().id();
    f.editor.dispatch(Code::CloseTab(tab));
    f.settle(|s, _| !s.busy());
    assert!(f.sql.results.is_empty(), "results go with their file");
    assert!(f.sql.notice().unwrap().starts_with("Stopped after"));
    f.open(&console, "select 7");
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done]);
}

#[test]
fn results_page_sort_filter_and_view_values_per_file() {
    let many = "with recursive n(i) as (select 1 union all select i + 1 from n where i < 1000000) select i, 'row ' || i from n";
    let mut f = fixture(&[("a", NUMBERS)]);
    let (one, two) = (f.console("a"), f.sql.consoles().join("a/two.sql"));
    f.open(&one, many);
    f.run(Command::Run);
    assert_eq!((f.results().statements[0].rows.len(), f.results().statements[0].rows.more), (result::PAGE, true));
    f.run(Command::FetchMore);
    let first = &f.results().statements[0];
    assert_eq!(first.rows.len(), 2 * result::PAGE);
    assert!(first.summary().contains(" + fetched in "), "{}", first.summary());
    f.sql.run(Command::Sort(0), &mut f.editor).unwrap();
    f.sql.run(Command::Sort(0), &mut f.editor).unwrap();
    assert_eq!(f.results().statements[0].order[0], 2 * result::PAGE - 1, "descending");
    f.sql.run(Command::SelectValue { row: 0, column: 1 }, &mut f.editor).unwrap();
    assert_eq!(f.sql.area(), Area::Results);
    f.sql.run(Command::ViewValue, &mut f.editor).unwrap();
    assert!(matches!(f.sql.dialog(), Some(Dialog::Value { title, text, cell: Some(_) }) if title == "'row ' || i · row 1000 · Text" && text == "row 1000"));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    f.sql.run(Command::EditFilter, &mut f.editor).unwrap();
    f.sql.run(Command::Filter("99".into()), &mut f.editor).unwrap();
    assert_eq!(f.sql.filtering(&f.editor), Some("99"));
    f.sql.run(Command::EndFilter, &mut f.editor).unwrap();
    // Another file shows its own results (none yet), and keys return to the editor. The first stays open: running
    // in a preview tab kept it, so the next file opens beside it.
    assert!(f.editor.state().active().unwrap().retained(), "a file that ran is no longer a preview");
    f.open(&two, "select 1 union all select 2; select 3;");
    assert!(f.sql.results(&f.editor).is_none());
    assert_eq!(f.sql.area(), Area::Editor);
    assert_eq!(f.sql.ready(&Command::SwitchArea, &f.editor), Err("This file has no result yet"));
    f.run(Command::RunFile);
    f.sql.run(Command::NextResult, &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::NextResult, &f.editor), Err("This is the last result"));
    // The first file's result still fetches its next page.
    f.editor.dispatch(Code::Open(one.clone()));
    f.settle(|_, e| e.state().active().is_some_and(|t| t.source() == one));
    assert_eq!(f.results().statements[0].view.filter, "99", "a file's results keep their view");
    f.run(Command::FetchMore);
    assert_eq!(f.results().statements[0].rows.len(), 3 * result::PAGE);
}

#[test]
fn a_selected_rectangle_copies_as_tab_separated_text() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "select x, label, 'a\tb' as tab from t order by x;");
    f.run(Command::Run);
    let copy = |f: &mut Fixture, command: Command| { f.sql.run(command, &mut f.editor).unwrap(); f.sql.take_clipboard() };
    // One value is its text; NULL and empty text both copy as nothing.
    f.sql.run(Command::SelectValue { row: 0, column: 1 }, &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::Copy).as_deref(), Some("one"));
    assert_eq!(f.sql.notice(), Some("Copied 1 value"));
    f.sql.run(Command::ExtendTo { row: 2, column: 2 }, &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::Copy).as_deref(), Some("one\t\"a\tb\"\n\t\"a\tb\"\n\t\"a\tb\""));
    assert_eq!(f.sql.notice(), Some("Copied 3 × 2 values"));
    assert_eq!(copy(&mut f, Command::CopyWithHeaders).as_deref(), Some("label\ttab\none\t\"a\tb\"\n\t\"a\tb\"\n\t\"a\tb\""));
    // Keys extend from the cursor; a plain move drops the rectangle.
    f.sql.run(Command::SelectValue { row: 1, column: 0 }, &mut f.editor).unwrap();
    f.sql.run(Command::ExtendSelection(GridMove::Down), &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::Copy).as_deref(), Some("2\n3"));
    f.sql.run(Command::MoveValue(GridMove::Up), &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::Copy).as_deref(), Some("2"));
    f.sql.run(Command::SelectRow(2), &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::Copy).as_deref(), Some("3\t\t\"a\tb\""));
    f.sql.run(Command::SelectAllValues, &mut f.editor).unwrap();
    assert_eq!(copy(&mut f, Command::CopyWithHeaders).unwrap().lines().count(), 4);
    // Sorting puts other rows under the rectangle: it narrows to the cursor's value.
    f.sql.run(Command::Sort(0), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().anchor, None);
    assert!(f.sql.take_clipboard().is_none(), "nothing waits once taken");
}

#[test]
fn writes_are_refused_by_the_database() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let db = f.dir.path().join("a.db");
    let before = std::fs::read(&db).unwrap();
    let console = f.console("a");
    f.open(&console, "insert into t values (4, 'four');");
    f.run(Command::Run);
    assert!(matches!(&f.states()[..], [State::Failed(e)] if e.contains("readonly")), "{:?}", f.states());
    drop(f.sql);
    assert_eq!(std::fs::read(&db).unwrap(), before);
}

#[test]
fn a_console_completes_from_its_connections_schema() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "select * from ");
    f.caret(14);
    assert_eq!(f.editor.disabled(CommandId::Completion), None);
    f.editor.dispatch(Code::Complete);
    f.settle(|_, e| e.state().completion().is_some());
    let labels: Vec<_> = f.editor.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
    assert!(labels.iter().any(|l| l == "t"), "{labels:?}");
    // A column of the table named in FROM, after a qualifier too.
    for (n, (text, want)) in [("select * from t where la", "label"), ("select t. from t", "x")].into_iter().enumerate() {
        f.open(&console.with_file_name(format!("complete {n}.sql")), text);
        f.caret(if text.ends_with("la") { text.len() } else { "select t.".len() });
        f.editor.dispatch(Code::Complete);
        f.settle(|_, e| e.state().completion().is_some());
        let labels: Vec<_> = f.editor.state().completion().unwrap().rows().map(|r| r.label.clone()).collect();
        assert!(labels.iter().any(|l| l == want), "{text}: {labels:?}");
        f.editor.dispatch(Code::CloseCompletion);
    }
}

#[test]
fn a_file_outside_the_consoles_asks_for_a_connection_once_and_keeps_it_after_a_restart() {
    let mut f = fixture(&[("a", NUMBERS), ("b", "create table only_b(y);")]);
    let outside = f.dir.path().join("work/report.sql");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "select * from only_b").unwrap();
    f.editor.dispatch(Code::Open(outside.clone()));
    f.settle(|s, _| s.dialog().is_some());
    assert_eq!(f.sql.dialog(), Some(&Dialog::Connections { selected: 0, to: Choose::File(outside.clone()) }));
    assert_eq!(f.sql.ready(&Command::Run, &f.editor), Err(NO_CONNECTION));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();
    f.sql.sync(&mut f.editor);
    assert_eq!(f.sql.dialog(), None, "asked once");
    f.sql.run(Command::ChooseConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.settle(|s, e| s.ready(&Command::Run, e).is_ok());
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done]);
    let (sql, _) = Sql::new(config(f.dir.path()));
    assert_eq!(sql.connection_of(&outside).map(|c| c.name.as_str()), Some("b"), "remembered after a restart");
    assert_eq!(f.sql.ready(&Command::ChooseConnection, &f.editor), Ok(()));
    f.editor.dispatch(Code::Open(f.console("a")));
    f.settle(|_, e| e.state().active().is_some_and(|t| t.source().ends_with("a/console.sql")));
    assert_eq!(f.sql.ready(&Command::ChooseConnection, &f.editor), Err("A console's connection is its folder"));
}

#[test]
fn the_host_keys_are_bound_to_no_command_lenz_code_shows() {
    use code_core::keymap::KeyPress;
    let mut f = fixture(&[]);
    let press = |text: &str| {
        let mut parts: Vec<&str> = text.split('+').collect();
        let key = parts.pop().unwrap().to_ascii_lowercase();
        KeyPress::new(&key, parts.contains(&"Ctrl"), parts.contains(&"Shift"), parts.contains(&"Alt")).unwrap()
    };
    for preset in code_core::keymap::KeymapPreset::ALL {
        f.editor.dispatch(Code::SetKeymapPreset(preset));
        for command in MENU.iter().chain([&Command::ShowCommands, &Command::SwitchArea]) {
            for key in [command.key(false), command.key(true)].into_iter().flatten() {
                assert_eq!(f.editor.key_command(&press(key)), None, "{key} for {command:?} shadows a visible Lenz Code command ({preset:?})");
            }
        }
    }
}

#[test]
fn at_caret_picks_the_statement_in_or_before_the_caret() {
    let s = [2..10, 12..20];
    assert_eq!(at_caret(&s, 0), Some(2..10), "before the first: the first");
    assert_eq!(at_caret(&s, 5), Some(2..10));
    assert_eq!(at_caret(&s, 11), Some(2..10), "between: the one before");
    assert_eq!(at_caret(&s, 12), Some(12..20));
    assert_eq!(at_caret(&s, 99), Some(12..20));
    assert_eq!(at_caret(&[], 3), None);
}

/// The active file's gutter controls as Lenz Code's view shows them: line and glyph.
fn gutter(f: &Fixture) -> Vec<(usize, char)> {
    let tab = f.editor.state().active().unwrap().id();
    f.editor.state().test_controls(tab, 0..1000).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

#[test]
fn the_run_gutter_runs_one_statement_and_keeps_its_outcome_through_edits() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    let text = "select 1;\n\nselect nope;\nselect 3;\n";
    f.open(&console, text);
    assert_eq!(gutter(&f), [(0, '▶'), (2, '▶'), (3, '▶')], "a control on each statement's first line");
    // A click on a control reaches Lenz SQL as Lenz Code's test click on that line; the caret does not move.
    f.caret(0);
    f.editor.dispatch(Code::RunTests(code_core::session::RunScope::Line(3)));
    f.sql.sync(&mut f.editor);
    f.settle(|s, _| !s.busy());
    assert_eq!(f.sqls(), ["select 3"], "only the clicked statement ran");
    assert_eq!(f.editor.state().selection().map(|s| s.head), Some(0));
    assert_eq!(gutter(&f), [(0, '▶'), (2, '▶'), (3, '✓')]);
    f.editor.dispatch(Code::RunTests(code_core::session::RunScope::Line(2)));
    f.settle(|s, _| !s.busy());
    assert_eq!(gutter(&f), [(0, '▶'), (2, '✗'), (3, '▶')], "a run replaces the file's results, and so the marks");
    // Lines inserted above move the mark with its statement; an edit inside it returns it to ▶.
    f.caret(0);
    f.editor.dispatch(Code::InsertText { text: "-- note\n".into(), kind: code_core::text::EditKind::Typing });
    f.sql.sync(&mut f.editor);
    assert_eq!(gutter(&f), [(1, '▶'), (3, '✗'), (4, '▶')]);
    let nope = text.find("nope").unwrap() + "-- note\n".len();
    f.caret(nope);
    f.editor.dispatch(Code::InsertText { text: "x".into(), kind: code_core::text::EditKind::Typing });
    f.sql.sync(&mut f.editor);
    assert_eq!(gutter(&f), [(1, '▶'), (3, '▶'), (4, '▶')]);
    assert_eq!(std::fs::read_to_string(&console).unwrap(), text, "the gutter writes nothing");
}

#[test]
fn the_run_gutter_follows_run_file_and_stop_and_an_outcome_shows_its_result() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, &format!("select 1;\n{ENDLESS};\nselect 2;\n"));
    f.sql.run(Command::RunFile, &mut f.editor).unwrap();
    f.settle(|s, _| s.running().is_some_and(|(_, r)| r.start > 0));
    assert_eq!(gutter(&f), [(0, '✓'), (1, '●'), (2, '▶')], "the running statement shows it; the queued one runs later");
    f.editor.dispatch(Code::RunTests(code_core::session::RunScope::Line(2)));
    f.sql.sync(&mut f.editor);
    assert_eq!(f.sql.notice(), Some(RUNNING), "▶ waits for the run like Run does");
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert_eq!(gutter(&f), [(0, '✓'), (1, '○'), (2, '○')], "stopped and skipped");
    let tab = f.editor.state().active().unwrap().id();
    assert!(f.editor.state().test_control_tooltip(tab, 1).unwrap().starts_with("Stopped after"));
    // A click on an outcome shows that statement's result tab, running nothing.
    for line in [2, 0] {
        f.editor.dispatch(Code::RunTests(code_core::session::RunScope::Line(line)));
        f.sql.sync(&mut f.editor);
        assert_eq!((f.results().shown, f.states()), (line, vec![State::Done, State::Stopped, State::Skipped]));
    }
    assert!(!f.sql.busy());
}

#[test]
fn statements_split_by_their_connections_dialect() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "select $$ a;\nb $$;\nselect 2;\n");
    assert_eq!(gutter(&f), [(0, '▶'), (1, '▶'), (2, '▶')], "SQLite has no dollar quoting");
    let list = std::fs::read_to_string(f.list()).unwrap().replace("kind = \"sqlite\"", "kind = \"duckdb\"");
    std::fs::write(f.list(), list).unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    f.sql.sync(&mut f.editor);
    assert_eq!(gutter(&f), [(0, '▶'), (2, '▶')], "a DuckDB console keeps the $$ body whole");
}

#[test]
fn a_file_without_statements_has_no_gutter() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    f.open(&console, "-- nothing yet\n");
    let tab = f.editor.state().active().unwrap().id();
    assert!(!f.editor.state().has_test_controls(tab));
    f.editor.dispatch(Code::InsertText { text: "select 1;".into(), kind: code_core::text::EditKind::Typing });
    f.sql.sync(&mut f.editor);
    assert!(f.editor.state().has_test_controls(tab));
}

impl Fixture {
    fn list(&self) -> PathBuf { self.dir.path().join("config/lenz-sql/connections.toml") }
    fn form(&self) -> &Form { match self.sql.dialog() { Some(Dialog::Form(form)) => form, other => panic!("no form: {other:?}") } }

    /// Types `text` into the form's `field`, as an adapter does: focus, then the whole new text.
    fn type_in(&mut self, field: Field, text: &str) {
        self.sql.run(Command::FormFocus(Stop::Field(field)), &mut self.editor).unwrap();
        self.sql.run(Command::FormText(text.to_owned()), &mut self.editor).unwrap();
    }
}

#[test]
fn add_connection_tests_and_saves_keeping_the_lists_comments_and_makes_its_console() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let commented = format!("# Mine.\n{}# The end.\n", std::fs::read_to_string(f.list()).unwrap());
    std::fs::write(f.list(), &commented).unwrap();
    rusqlite::Connection::open(f.dir.path().join("config/lenz-sql/sales.db")).unwrap().execute_batch(NUMBERS).unwrap();
    std::fs::write(f.dir.path().join("config/lenz-sql/notes.txt"), "not a database, longer than a header ".repeat(4)).unwrap();
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    assert_eq!(f.form().focus, Stop::Field(Field::Name));
    // Refused with the field's reason; the list keeps its bytes.
    assert_eq!(f.sql.run(Command::FormSave, &mut f.editor), Ok(Effect::None));
    assert_eq!(f.sql.notice(), Some("Name: Required"));
    assert_eq!((f.form().error(Field::Name), f.form().error(Field::Path)), (Some("Required"), Some("Required")));
    f.type_in(Field::Name, "a");
    f.type_in(Field::Path, "missing.db");
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(f.form().error(Field::Name), Some("Another connection has this name"));
    assert!(f.form().error(Field::Path).unwrap().starts_with("No file at"), "{:?}", f.form().error(Field::Path));
    assert_eq!(std::fs::read_to_string(f.list()).unwrap(), commented);
    // Test opens it read-only; a file that is not a database fails.
    f.type_in(Field::Path, "notes.txt");
    f.sql.run(Command::FormTest, &mut f.editor).unwrap();
    assert!(matches!(f.form().test, Probe::Testing(_)));
    assert_eq!(f.sql.run(Command::FormTest, &mut f.editor), Err("Testing…"));
    f.settle(|s, _| !matches!(s.dialog(), Some(Dialog::Form(Form { test: Probe::Testing(_), .. }))));
    assert!(matches!(&f.form().test, Probe::Failed(e) if e.contains("not a database")), "{:?}", f.form().test);
    f.type_in(Field::Path, "sales.db");
    assert_eq!(f.form().test, Probe::Idle, "a Test of another path no longer counts");
    f.sql.run(Command::FormTest, &mut f.editor).unwrap();
    f.settle(|s, _| !matches!(s.dialog(), Some(Dialog::Form(Form { test: Probe::Testing(_), .. }))));
    assert_eq!(f.form().test, Probe::Passed("Opened read-only: 1 table or view".into()));
    // A reply for a path since retyped is dropped.
    f.sql.run(Command::FormTest, &mut f.editor).unwrap();
    f.type_in(Field::Path, "sales.db ");
    f.settle(|_, _| true);
    std::thread::sleep(Duration::from_millis(50));
    f.settle(|_, _| true);
    assert_eq!(f.form().test, Probe::Idle);
    f.type_in(Field::Path, "sales.db");
    // A Test reply after the form closed is dropped.
    f.sql.run(Command::FormTest, &mut f.editor).unwrap();
    f.type_in(Field::Name, "Sales");
    f.sql.run(Command::FormFocus(Stop::Save), &mut f.editor).unwrap();
    f.sql.run(Command::FormSubmit, &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), None);
    assert_eq!(f.sql.notice(), Some("Added Sales"));
    f.settle(|_, _| true);
    assert_eq!(std::fs::read_to_string(f.list()).unwrap(), commented.replace("# The end.\n", "\n[[connection]]\nname = \"Sales\"\nkind = \"sqlite\"\npath = \"sales.db\"\n# The end.\n"));
    assert_eq!(f.sql.connections().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "Sales"]);
    assert!(f.console("Sales").exists(), "its folder and console appear without Reload");
}

#[test]
fn the_form_moves_with_tab_and_lists_every_kind() {
    let mut f = fixture(&[]);
    assert_eq!(f.sql.run(Command::EditConnection, &mut f.editor), Err(NO_CONNECTIONS));
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err("Close the dialog first"));
    for _ in 0..6 { f.sql.run(Command::FormNext, &mut f.editor).unwrap(); }
    assert_eq!(f.form().focus, Stop::Test);
    f.sql.run(Command::FormPrevious, &mut f.editor).unwrap();
    assert_eq!(f.form().focus, Stop::Field(Field::Id));
    f.sql.run(Command::FormKind(connections::Kind::Redshift), &mut f.editor).unwrap();
    assert_eq!(f.form().focus, Stop::Field(Field::Id), "every kind connects: the field stays");
    f.sql.run(Command::FormFocus(Stop::Field(Field::Secret)), &mut f.editor).unwrap();
    assert!(f.sql.run(Command::FormText("none".into()), &mut f.editor).is_err(), "Redshift signs in with a password");
    f.sql.run(Command::FormFocus(Stop::Kind), &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::FormText("x".into()), &mut f.editor), Err("No field has the focus"));
    // A field with choices takes only them.
    f.sql.run(Command::FormKind(connections::Kind::Postgresql), &mut f.editor).unwrap();
    f.sql.run(Command::FormFocus(Stop::Field(Field::Tls)), &mut f.editor).unwrap();
    assert!(f.sql.run(Command::FormText("prefer".into()), &mut f.editor).is_err());
    f.sql.run(Command::FormText("require".into()), &mut f.editor).unwrap();
    assert_eq!(f.form().value(Field::Tls), "require");
    f.sql.run(Command::FormKind(connections::Kind::Sqlite), &mut f.editor).unwrap();
    f.sql.run(Command::FormFocus(Stop::Cancel), &mut f.editor).unwrap();
    f.sql.run(Command::FormSubmit, &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), None);
    assert!(!f.list().exists() || std::fs::read_to_string(f.list()).unwrap().is_empty(), "Cancel writes nothing");
    assert_eq!(f.sql.run(Command::FormNext, &mut f.editor), Err(NO_FORM));
}

#[test]
fn edit_renames_keeping_the_folder_and_delete_keeps_or_trashes_it() {
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    let before = std::fs::read_to_string(f.list()).unwrap();
    f.sql.run(Command::EditConnection, &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Connections { selected: 0, to: Choose::Edit }));
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!((f.form().title(), f.form().value(Field::Name)), ("Edit Connection", "a"));
    assert_eq!(f.form().field_ready(Field::Id), Err("The id names the consoles folder, so it stays"));
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(std::fs::read_to_string(f.list()).unwrap(), before, "saved unchanged: the same bytes");
    f.sql.run(Command::EditConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    f.type_in(Field::Name, "Alpha");
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(f.sql.notice(), Some("Saved Alpha"));
    assert_eq!(std::fs::read_to_string(f.list()).unwrap(), before.replacen("name = \"a\"", "name = \"Alpha\"", 1).replacen(".db\"\n", ".db\"\nid = \"a\"\n", 1));
    let alpha = f.sql.connections().iter().find(|c| c.name == "Alpha").unwrap();
    assert_eq!(alpha.id, "a", "the folder stays");
    // Delete, keeping the folder.
    f.sql.run(Command::DeleteConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(0), &mut f.editor).unwrap();
    assert_eq!(f.sql.dialog(), Some(&Dialog::Delete { selected: 0, id: "a".into(), name: "Alpha".into() }));
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert!(f.sql.notice().unwrap().starts_with("Deleted Alpha; its consoles stay in"), "{:?}", f.sql.notice());
    assert!(f.console("a").exists());
    assert_eq!(f.sql.connections().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["b"]);
    // Delete, trashing the folder: refused while one of its consoles is open.
    let console = f.console("b");
    f.open(&console, "select 1;");
    f.sql.run(Command::DeleteConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    if cfg!(target_os = "linux") {
        assert_eq!(f.sql.run(Command::MenuPick(1), &mut f.editor), Err("Close its consoles first"));
        f.editor.dispatch(Code::CloseTab(f.editor.state().active().unwrap().id()));
        f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
        assert_eq!(f.sql.notice(), Some("Deleted b; its consoles folder is in the trash"));
        assert!(!console.parent().unwrap().exists());
        assert!(f.dir.path().join("data/Trash/files/b/console.sql").exists());
        assert!(f.sql.connections().is_empty());
    }
}

/// The panel's labels and expansion, `▸`/`▾` before a node, two spaces a level.
fn panel_rows(sql: &Sql) -> Vec<String> {
    sql.panel().rows().iter().map(|r| {
        let mark = match r.expanded { Some(true) => "▾ ", Some(false) => "▸ ", None => "" };
        let detail = if r.detail.is_empty() { String::new() } else { format!(" {}", r.detail) };
        format!("{}{mark}{}{detail}", "  ".repeat(r.depth), r.label)
    }).collect()
}

fn row_at(sql: &Sql, label: &str) -> usize {
    sql.panel().rows().iter().position(|r| r.label == label).unwrap_or_else(|| panic!("no row {label}: {:?}", panel_rows(sql)))
}

#[test]
fn the_database_panel_shows_consoles_and_a_schema_read_once_expanded_and_refreshed() {
    use lenz_content::tree::Key;
    let mut f = fixture(&[("Numbers", NUMBERS)]);
    assert_eq!(panel_rows(&f.sql), ["▸ Numbers"]);
    assert_eq!(f.sql.panel().rows()[0].item, panel::Item::Connection(connections::Kind::Sqlite));
    assert_eq!(f.sql.panel().rows()[0].icon(&lenz_content::theme::DARCULA).glyph, 'S');
    f.run(Command::FocusPanel);
    assert_eq!((f.sql.area(), f.sql.panel().selected()), (Area::Panel, Some(0)));
    f.run(Command::PanelKey(Key::Right, 10));
    assert_eq!(panel_rows(&f.sql), ["▾ Numbers", "  ▸ Consoles", "  ▸ Schema"]);
    assert!(f.sql.links.is_empty(), "the schema is read only once its node is expanded");
    f.run(Command::PanelActivate(1));
    assert_eq!(panel_rows(&f.sql)[2], "    console.sql");
    f.run(Command::PanelActivate(2));
    f.settle(|_, e| e.state().active().is_some_and(|t| t.loaded()));
    assert_eq!(active_file(&f.editor), Some(f.console("Numbers")));
    assert_eq!(f.sql.area(), Area::Editor, "an opened console takes the keys");
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| panel_rows(s).iter().any(|r| r == "    ▸ t"));
    f.run(Command::PanelToggle(row_at(&f.sql, "t")));
    assert_eq!(&panel_rows(&f.sql)[4..], ["    ▾ t", "      x INTEGER", "      label TEXT"]);
    assert_eq!(f.sql.run(Command::PanelActivate(row_at(&f.sql, "x")), &mut f.editor), Err("A column has nothing to open"));
    // A table made elsewhere shows after Refresh; an older Refresh's schema arriving late is dropped.
    let db = f.dir.path().join("Numbers.db");
    rusqlite::Connection::open(&db).unwrap().execute_batch("create table u(y)").unwrap();
    f.run(Command::PanelSelect(row_at(&f.sql, "Numbers")));
    // Read before settling: once the schema arrives, its request is cleared.
    f.sql.run(Command::RefreshSchema, &mut f.editor).unwrap();
    let (serial, request) = (f.sql.links[0].serial, f.sql.links[0].schema);
    f.settle(|s, _| panel_rows(s).iter().any(|r| r == "    ▸ u"));
    let empty = Arc::new(Catalog::default());
    f.sql.apply_event(Event::Catalog { connection: serial, request: request - 1, catalog: Ok(empty) });
    f.sql.sync(&mut f.editor);
    assert!(panel_rows(&f.sql).iter().any(|r| r == "    ▸ u"), "stale schema dropped");
    // New Console makes the next free name in the connection's folder and opens it.
    f.run(Command::NewConsole);
    f.settle(|s, e| active_file(e).is_some_and(|p| p.ends_with("Numbers/console 2.sql")) && panel_rows(s).iter().any(|r| r == "    console 2.sql"));
    assert!(f.console("Numbers").with_file_name("console 2.sql").exists());
    assert_eq!(f.sql.panel().selected_row().map(|r| r.label.as_str()), Some("console 2.sql"));
    // Hidden, the panel refuses its keys and changes no file; expansion and the shown state survive a restart.
    let list = std::fs::read(f.dir.path().join("config/lenz-sql/connections.toml")).unwrap();
    f.run(Command::TogglePanel);
    assert_eq!(f.sql.run(Command::PanelKey(Key::Down, 10), &mut f.editor), Err(PANEL_HIDDEN));
    assert_eq!(std::fs::read(f.dir.path().join("config/lenz-sql/connections.toml")).unwrap(), list);
    let (again, _) = Sql::new(config(f.dir.path()));
    assert!(!again.panel().shown);
    assert_eq!(&panel_rows(&again)[..3], ["▾ Numbers", "  ▾ Consoles", "    console 2.sql"]);
    assert!(again.links.iter().any(|l| l.connection.id == "Numbers"), "an expanded schema is read at start");
    // From the panel, Edit goes straight to the selected connection's form.
    f.run(Command::FocusPanel);
    f.run(Command::PanelSelect(0));
    f.run(Command::EditConnection);
    assert!(matches!(f.sql.dialog(), Some(Dialog::Form(_))), "{:?}", f.sql.dialog());
}

/// A connection's row offers its own menu (a right-click or Shift+F10) and an Edit mark (a click or F2), each acting on
/// that row's connection whatever the active file's is.
#[test]
fn a_connections_row_menu_and_edit_mark_act_on_that_connection() {
    let mut f = fixture(&[("Numbers", NUMBERS), ("Other", NUMBERS)]);
    let numbers_console = f.console("Numbers");
    f.open(&numbers_console, "select 1;");
    let other = row_at(&f.sql, "Other");
    f.run(Command::PanelMenu(other));
    assert_eq!((f.sql.area(), f.sql.panel().selected()), (Area::Panel, Some(other)), "the row is selected and takes the keys");
    assert_eq!(f.sql.dialog(), Some(&Dialog::RowMenu { selected: 0 }));
    let (title, rows) = f.sql.row_menu(&f.editor).unwrap();
    assert_eq!(title, "Other");
    assert_eq!(rows.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>(), [PANEL_MENU, &[Command::ImportCsvTable]].concat(), "a connection's own, then import");
    assert_eq!(rows.last().unwrap().1, Err("The connection is read-only: Allow Writes… first, then import"));
    assert_eq!(rows.iter().find(|(c, _)| *c == Command::ReadOnly).unwrap().1, Err("The connection is read-only already"));
    f.run(Command::MenuMove(Move::Down));
    f.run(Command::MenuMove(Move::Up));
    f.run(Command::MenuRun);
    let Some(Dialog::Form(form)) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!(form.value(Field::Name), "Other", "Edit opened Other's form, not the active file's Numbers");
    f.run(Command::Dismiss);
    // The menu's Refresh Schema and New Console act on its row's connection too.
    f.run(Command::PanelMenu(other));
    let new = PANEL_MENU.iter().position(|c| *c == Command::NewConsole).unwrap();
    f.run(Command::MenuPick(new));
    f.settle(|_, e| active_file(e).is_some_and(|p| p.ends_with("Other/console 2.sql")));
    // The Edit mark: straight to the form; refused on a row that is not a connection, or with no connections file.
    let numbers = row_at(&f.sql, "Numbers");
    f.run(Command::PanelEdit(numbers));
    let Some(Dialog::Form(form)) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!(form.value(Field::Name), "Numbers");
    f.run(Command::Dismiss);
    f.run(Command::PanelToggle(numbers));
    let consoles = row_at(&f.sql, "Consoles");
    assert_eq!(f.sql.run(Command::PanelEdit(consoles), &mut f.editor), Err("Only a connection's row edits it"));
    assert!(f.sql.run(Command::PanelMenu(consoles), &mut f.editor).is_ok(), "any row of a connection has its menu");
    // From a child row's menu, Edit is that row's connection's.
    f.run(Command::MenuPick(0));
    let Some(Dialog::Form(form)) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!(form.value(Field::Name), "Numbers");
    f.run(Command::Dismiss);
    assert_eq!(f.sql.run(Command::PanelMenu(99), &mut f.editor), Err(NO_ROW));
}

/// Picks `command` in the row menu of the connection called `name`.
fn pick_in_menu(f: &mut Fixture, name: &str, command: &Command) {
    let row = row_at(&f.sql, name);
    f.run(Command::PanelMenu(row));
    let at = f.sql.row_menu(&f.editor).unwrap().1.iter().position(|(c, ready)| c == command && ready.is_ok()).expect("the menu offers it");
    f.run(Command::MenuPick(at));
}

/// A connection that did not open says why under its row, in full on a click, and opens again with Connect.
#[test]
fn a_failed_connection_says_why_and_connects_from_its_menu() {
    let mut f = fixture(&[("Numbers", NUMBERS)]);
    let db = f.dir.path().join("Numbers.db");
    let aside = f.dir.path().join("aside");
    std::fs::rename(&db, &aside).unwrap();
    let console = f.console("Numbers");
    f.editor.dispatch(Code::Open(console));
    f.settle(|s, e| s.ready(&Command::Run, e) == Err(NOT_OPENED));
    let why = f.sql.failed.values().next().unwrap().clone();
    // Under the connection's row though it is collapsed.
    let row = f.sql.panel().rows().iter().position(|r| r.item == panel::Item::Problem).unwrap();
    assert_eq!((row_at(&f.sql, "Numbers") + 1, f.sql.panel().rows()[row - 1].expanded), (row, Some(false)));
    assert_eq!(f.sql.panel().rows()[row].label, why.lines().next().unwrap());
    f.run(Command::PanelActivate(row));
    assert!(matches!(f.sql.dialog(), Some(Dialog::Value { text, cell: None, .. }) if *text == why), "{:?}", f.sql.dialog());
    f.run(Command::Dismiss);
    std::fs::rename(&aside, &db).unwrap();
    pick_in_menu(&mut f, "Numbers", &Command::Connect);
    f.settle(|s, e| s.ready(&Command::Run, e).is_ok());
    assert!(f.sql.panel().rows().iter().all(|r| r.item != panel::Item::Problem && r.problem.is_none()));
    assert_eq!(f.sql.ready(&Command::Connect, &f.editor), Err("The connection is open already"));
}

/// Disconnect closes the connection until Connect: neither the active file nor a reload opens it.
#[test]
fn a_disconnected_connection_stays_closed_until_connect() {
    let mut f = fixture(&[("Numbers", NUMBERS)]);
    let console = f.console("Numbers");
    f.open(&console, "select 1;");
    f.run(Command::RunFile);
    f.settle(|s, _| !s.busy());
    pick_in_menu(&mut f, "Numbers", &Command::Disconnect);
    f.sql.sync(&mut f.editor);
    f.run(Command::Reload);
    f.sql.sync(&mut f.editor);
    assert!(f.sql.links.is_empty());
    assert_eq!(f.sql.ready(&Command::Run, &f.editor), Err(DISCONNECTED));
    assert!(f.sql.status(&f.editor).ends_with("not connected"));
    assert_eq!(f.results().statements.len(), 1, "its results stay");
    assert!(f.sql.panel().rows().iter().all(|r| r.item != panel::Item::Problem), "nothing went wrong");
    pick_in_menu(&mut f, "Numbers", &Command::Connect);
    f.settle(|s, e| s.ready(&Command::Run, e).is_ok());
}

/// The row menu's Allow Writes and Read-Only switch that row's connection, not the active file's.
#[test]
fn a_row_menus_write_switches_act_on_that_rows_connection() {
    let mut f = fixture(&[("Numbers", NUMBERS), ("Other", NUMBERS)]);
    let numbers_console = f.console("Numbers");
    f.open(&numbers_console, "select 1;");
    let writes = |f: &Fixture, id: &str| f.sql.links.iter().find(|l| l.connection.id == id).map(|l| (l.writes, l.catalog.is_some()));
    let pick = |f: &mut Fixture, command: Command| {
        let other = row_at(&f.sql, "Other");
        f.run(Command::PanelMenu(other));
        f.run(Command::MenuPick(PANEL_MENU.iter().position(|c| *c == command).unwrap()));
        f.settle(|s, _| s.links.iter().all(|l| l.catalog.is_some()));
    };
    pick(&mut f, Command::AllowWrites);
    assert_eq!((writes(&f, "Other"), writes(&f, "Numbers")), (Some((true, true)), Some((false, true))), "Other writes; the active file's Numbers stays read-only");
    pick(&mut f, Command::ReadOnly);
    assert_eq!((writes(&f, "Other"), writes(&f, "Numbers")), (Some((false, true)), Some((false, true))));
}

#[test]
fn without_connections_the_panel_offers_add_connection_and_locates_the_active_console() {
    let mut f = fixture(&[]);
    assert_eq!(panel_rows(&f.sql), ["Add Connection…"]);
    f.run(Command::PanelActivate(0));
    assert!(matches!(f.sql.dialog(), Some(Dialog::Form(_))));
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    assert_eq!(f.sql.run(Command::LocateConsole, &mut f.editor), Err("The active file is not a console"));
    let console = f.console("b");
    f.open(&console, "select 1");
    f.run(Command::LocateConsole);
    assert_eq!(f.sql.area(), Area::Panel);
    assert_eq!(f.sql.panel().selected_row().map(|r| r.id.as_str()), Some("b/consoles/console.sql"));
    assert_eq!(panel_rows(&f.sql), ["▸ a", "▾ b", "  ▾ Consoles", "    console.sql", "  ▸ Schema"]);
    // The filter finds a row by its name; clearing it goes back to the selection before it.
    f.run(Command::FilterPanel);
    f.run(Command::Edit(lenz_content::field_edit::Command::Insert("a".into())));
    assert_eq!(f.sql.panel().selected_row().map(|r| r.label.as_str()), Some("a"));
    f.run(Command::ClearPanelFilter);
    assert_eq!(f.sql.panel().selected_row().map(|r| r.label.as_str()), Some("console.sql"));
    f.run(Command::SwitchArea);
    assert_eq!(f.sql.area(), Area::Editor, "F6 leaves the panel for the editor");
}

const SALES: &str = "create table d(day text, total real, city text); insert into d values ('2026-01-03', 5, 'Oslo'), ('2026-01-01', 2, 'Kyoto'), ('2026-01-02', null, 'Oslo');";

#[test]
fn a_result_shows_its_chart_at_once_changes_it_in_place_and_returns_to_its_table() {
    let mut f = fixture(&[("s", SALES)]);
    let console = f.console("s");
    f.open(&console, "select day, total, city from d;\n");
    f.run(Command::Run);
    f.sql.run(Command::SelectValue { row: 2, column: 1 }, &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::ShowTable, &mut f.editor), Err("The table is shown"));
    assert_eq!(f.sql.ready(&Command::ChartKind(chart::Kind::Bar), f.editor.session()), Err("The table is shown: show the chart first"));
    // Show Chart draws a guessed chart with no dialog: X the first column that is not numeric, Y the numeric ones.
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    assert_eq!((f.sql.dialog(), f.sql.area()), (None, Area::Results));
    assert_eq!(f.sql.ready(&Command::ShowChart, f.editor.session()), Err("The chart is shown"));
    let s = f.results().shown().unwrap();
    let plot = s.plot.clone().unwrap();
    let day = |d: &str| crate::dates::date(d).unwrap();
    assert_eq!((plot.kind, plot.problem), (chart::Kind::Line, None));
    assert_eq!(plot.series.len(), 1);
    assert_eq!(plot.series[0].points, [(day("2026-01-01"), 2.0), (day("2026-01-03"), 5.0)]);
    assert_eq!((plot.x, plot.y, plot.plotted), ((day("2026-01-01"), day("2026-01-03")), (2.0, 5.0), 2));
    // The view's filter narrows the chart, which is drawn again.
    f.sql.run(Command::Filter("Kyoto".into()), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().plotted, 1);
    f.sql.run(Command::Filter(String::new()), &mut f.editor).unwrap();
    f.sql.run(Command::SelectValue { row: 2, column: 1 }, &mut f.editor).unwrap();
    assert!(f.results().shown().unwrap().plot.is_some(), "selecting a value keeps the chart");
    // Each setting changes the drawn chart at once; text as Y and the X column as Y are refused with their reasons.
    f.sql.run(Command::ChartKind(chart::Kind::Bar), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().kind, chart::Kind::Bar);
    assert_eq!(f.sql.run(Command::ChartY(2), &mut f.editor), Err(chart::NOT_NUMERIC));
    assert_eq!(f.sql.run(Command::ChartY(0), &mut f.editor), Err("This is the X column"));
    f.sql.run(Command::ChartSeries(Some(2)), &mut f.editor).unwrap();
    let names: Vec<String> = f.results().shown().unwrap().plot.as_ref().unwrap().series.iter().map(|s| s.name.clone()).collect();
    assert_eq!(names, ["Oslo", "Kyoto"]);
    f.sql.run(Command::ChartSeries(None), &mut f.editor).unwrap();
    f.sql.run(Command::ChartY(1), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().problem, Some("Choose a Y column"), "the chart stays, saying why it is empty");
    f.sql.run(Command::ChartY(1), &mut f.editor).unwrap();
    // An X column moved onto a Y one takes it off the Y columns, until it moves on.
    f.sql.run(Command::ChartX(1), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().chart.as_ref().map(|c| (c.x, c.ys.clone())), Some((1, vec![])));
    f.sql.run(Command::ChartX(0), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().chart.as_ref().map(|c| c.ys.clone()), Some(vec![1]));
    f.sql.run(Command::ChartKind(chart::Kind::Histogram), &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::ChartX(2), f.editor.session()), Err("A histogram bins its Y columns"));
    // Back to the table: the cursor and the chart's settings stay, and Show Chart draws the same chart again.
    f.sql.run(Command::ShowTable, &mut f.editor).unwrap();
    let s = f.results().shown().unwrap();
    assert!(s.plot.is_none() && s.chart.is_some());
    assert_eq!(s.cursor, (2, 1));
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().kind, chart::Kind::Histogram);
    // Edit Chart… shows the same settings as rows; each change is drawn at once, behind the dialog.
    f.sql.run(Command::ChartResult, &mut f.editor).unwrap();
    let (_, rows, selected) = f.sql.choices(&f.editor).unwrap();
    let labels: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(labels, ["Kind: ‹ Histogram ›", "X: ‹ — ›", "Series: ‹ none ›", "Colors: ‹ Theme ›", "[ ] Y: day", "[x] Y: total", "[ ] Y: city", "Done"]);
    assert_eq!(selected, 0);
    assert_eq!(rows[6].1, Err(chart::NOT_NUMERIC));
    let before = f.sql.dialog().cloned();
    assert_eq!(f.sql.run(Command::MenuPick(6), &mut f.editor), Err(chart::NOT_NUMERIC));
    assert_eq!(f.sql.dialog().cloned(), before);
    f.sql.run(Command::MenuMove(Move::Down), &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::MenuCycle(true), &mut f.editor), Err("A histogram bins its Y columns"));
    f.sql.run(Command::MenuMove(Move::First), &mut f.editor).unwrap();
    f.sql.run(Command::MenuCycle(false), &mut f.editor).unwrap();
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().kind, chart::Kind::Scatter, "drawn at once");
    f.sql.run(Command::MenuMove(Move::Last), &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!((f.sql.dialog(), f.sql.area()), (None, Area::Results));
    assert_eq!(f.results().shown().unwrap().plot.as_ref().unwrap().kind, chart::Kind::Scatter);
}

#[test]
fn text_alone_has_no_chart_and_a_lone_number_column_shows_its_histogram() {
    let mut f = fixture(&[("s", SALES)]);
    let console = f.console("s");
    f.open(&console, "select city from d;\nselect total from d;\n");
    f.run(Command::RunFile);
    f.sql.run(Command::ShowResult(0), &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::ShowChart, f.editor.session()), Err(chart::NO_NUMBERS));
    assert_eq!(f.sql.ready(&Command::ChartResult, f.editor.session()), Err(chart::NO_NUMBERS));
    f.sql.run(Command::ShowResult(1), &mut f.editor).unwrap();
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    let plot = f.results().shown().unwrap().plot.clone().unwrap();
    assert_eq!((plot.kind, plot.problem, plot.series[0].points.iter().map(|p| p.1).sum::<f64>()), (chart::Kind::Histogram, None, 2.0));
}

#[test]
fn a_result_exports_its_fetched_rows_or_runs_again_for_all_of_them() {
    let big = "create table big(i integer, label text); with recursive n(i) as (select 1 union all select i + 1 from n where i < 200100) insert into big select i, 'r' || i from n;";
    let mut f = fixture(&[("b", big)]);
    let console = f.console("b");
    f.open(&console, "select i, label from big;\npragma table_info(big);\nwith recursive n(i) as (select 1 union all select i + 1 from n) select i from n;\n");
    f.caret(0);
    f.run(Command::Run);
    let dir = f.dir.path().to_owned();
    let lines = |name: &str| std::fs::read_to_string(dir.join(name)).unwrap().lines().count();
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    let Some(Dialog::Export(e)) = f.sql.dialog().cloned() else { panic!() };
    assert_eq!((e.path.as_str(), e.selected), (dir.join("console-1.csv").to_str().unwrap(), 3));
    // A relative path is refused, and nothing is written.
    f.sql.run(Command::ExportPath("out.csv".into()), &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("Give a full path, or one starting with ~/"));
    // The fetched rows: a page.
    f.sql.run(Command::ExportPath(dir.join("page.csv").display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(lines("page.csv"), 1 + result::PAGE);
    assert_eq!(f.sql.dialog(), None);
    // The whole result, past the bound a result keeps, as JSON Lines.
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    f.sql.run(Command::ExportPath(dir.join("all.csv").display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.sql.run(Command::MenuCycle(true), &mut f.editor).unwrap();
    f.sql.run(Command::MenuCycle(true), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(2), &mut f.editor).unwrap();
    let (_, rows, _) = f.sql.choices(&f.editor).unwrap();
    assert_eq!((rows[0].0.as_str(), rows[1].0.as_str(), rows[2].0.as_str()), (format!("File: {}", dir.join("all.jsonl").display()).as_str(),
        "Format: ‹ JSON Lines ›", "Rows: ‹ Whole result, run again ›"));
    f.sql.run(Command::MenuPick(3), &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::Run, &mut f.editor), Err(EXPORTING));
    f.settle(|s, _| s.exporting.is_none());
    assert_eq!(f.sql.notice(), Some(format!("Exported 200100 rows to {}", dir.join("all.jsonl").display()).as_str()));
    assert_eq!(lines("all.jsonl"), 200_100);
    // An existing file is replaced only on a second choice.
    std::fs::write(dir.join("keep.csv"), "before").unwrap();
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    f.sql.run(Command::ExportPath(dir.join("keep.csv").display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("keep.csv")).unwrap(), "before");
    assert_eq!(f.sql.choices(&f.editor).unwrap().1[3].0, "Replace keep.csv");
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(lines("keep.csv"), 1 + result::PAGE);
    // A statement that is not a plain read exports its fetched rows only, and says so.
    f.caret(console_offset(&f, "pragma"));
    f.run(Command::Run);
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    assert_eq!(f.sql.choices(&f.editor).unwrap().1[2].1, Err(NOT_PLAIN));
    assert_eq!(f.sql.run(Command::MenuPick(2), &mut f.editor), Err(NOT_PLAIN));
    f.sql.run(Command::ExportPath(dir.join("pragma.tsv").display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(3), &mut f.editor).unwrap();
    assert!(f.sql.notice().unwrap().ends_with("(only the fetched rows: the statement is not a plain read)"), "{:?}", f.sql.notice());
    assert_eq!(lines("pragma.tsv"), 3);
    // A stopped whole-result export leaves no file at its target, nor a temporary one.
    f.caret(console_offset(&f, "with recursive"));
    f.run(Command::Run);
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    f.sql.run(Command::ExportPath(dir.join("endless.csv").display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(2), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(3), &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| s.exporting.is_none());
    assert_eq!(f.sql.notice(), Some("Export stopped: no file written"));
    assert!(!dir.join("endless.csv").exists());
    assert!(std::fs::read_dir(&dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains("lenz-export")));
}

fn console_offset(f: &Fixture, text: &str) -> usize {
    std::fs::read_to_string(f.console("b")).unwrap().find(text).unwrap()
}

/// A PostgreSQL connection through the form, against a disposable container (`LENZ_PG_TESTS=1`): Test, Save with
/// its password in `secrets.toml` only, a console run, its schema under its schemas, then Delete takes the password.
#[test]
fn a_postgres_connection_from_the_form_runs_its_console_and_delete_takes_its_password() {
    let Some(db) = crate::postgres::tests::Container::start() else { return };
    db.sql("create schema sales; create table sales.orders(id int); create table t(a int); insert into t values (7)").unwrap();
    let mut f = fixture(&[]);
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    f.sql.run(Command::FormKind(connections::Kind::Postgresql), &mut f.editor).unwrap();
    let port = db.port.to_string();
    for (field, text) in [(Field::Name, "Warehouse"), (Field::Host, "localhost"), (Field::Port, port.as_str()), (Field::Database, "lenz"), (Field::User, "lenz"),
        (Field::Secret, "plaintext"), (Field::Password, "pw"), (Field::Tls, "disable")] {
        f.type_in(field, text);
    }
    f.sql.run(Command::FormTest, &mut f.editor).unwrap();
    f.settle(|s, _| matches!(s.dialog(), Some(Dialog::Form(form)) if !matches!(form.test, Probe::Testing(_))));
    assert!(matches!(&f.form().test, Probe::Passed(t) if t.starts_with("Connected: PostgreSQL 18")), "{:?}", f.form().test);
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    assert_eq!(f.sql.notice(), Some("Added Warehouse"));
    let list = std::fs::read_to_string(f.list()).unwrap();
    assert_eq!(list, format!("[[connection]]\nname = \"Warehouse\"\nkind = \"postgresql\"\nhost = \"localhost\"\nport = {port}\ndatabase = \"lenz\"\nuser = \"lenz\"\ntls = \"disable\"\nsecret = \"plaintext\"\n"));
    let secrets = f.dir.path().join("config/lenz-sql/secrets.toml");
    assert!(std::fs::read_to_string(&secrets).unwrap().contains("Warehouse = \"pw\""));
    #[cfg(unix)]
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(&secrets).unwrap().permissions()) & 0o777, 0o600);
    let console = f.console("Warehouse");
    f.open(&console, "select a from t;\nselect id from sales.orders;\n");
    assert_eq!(f.editor.sql_dialect_label().as_deref(), Some("Warehouse · PostgreSQL · read-only"));
    f.caret(0);
    f.run(Command::Run);
    assert_eq!(f.states(), [State::Done]);
    assert_eq!(f.results().shown().unwrap().rows.rows(), [vec![result::Value::Integer(7)]]);
    let tables = f.sql.links[0].catalog.as_ref().unwrap().relations.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
    assert_eq!(tables, ["public.t", "sales.orders"]);
    // Delete: the password goes with the entry.
    f.editor.dispatch(Code::CloseTab(f.editor.state().active().unwrap().id()));
    f.sql.run(Command::DeleteConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(0), &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert!(f.sql.notice().unwrap().starts_with("Deleted Warehouse; its consoles stay"), "{:?}", f.sql.notice());
    assert!(!std::fs::read_to_string(&secrets).unwrap().contains("Warehouse"));
}

/// A Redshift connection through the form, against a disposable PostgreSQL container with stand-in `SVV_*` views
/// (`LENZ_PG_TESTS=1`): Stop cancels a query, and one that outlives cancel ends its session from a second one, which
/// the notice says, and the next statement runs on the new session.
#[test]
fn stop_on_redshift_cancels_and_ends_a_session_that_outlives_cancel() {
    let Some(db) = crate::postgres::tests::Container::start() else { return };
    db.sql(crate::postgres::tests::SVV).unwrap();
    // The function catches cancel and sleeps again; only ending the session stops it.
    db.sql("create table t(a int); insert into t values (7); create function spin() returns int language plpgsql as $$ begin loop \
        begin perform pg_sleep(1); exception when query_canceled then null; end; end loop; end $$").unwrap();
    let mut f = fixture(&[]);
    f.sql.run(Command::AddConnection, &mut f.editor).unwrap();
    f.sql.run(Command::FormKind(connections::Kind::Redshift), &mut f.editor).unwrap();
    let port = db.port.to_string();
    for (field, text) in [(Field::Name, "Rs"), (Field::Host, "localhost"), (Field::Port, port.as_str()), (Field::Database, "lenz"), (Field::User, "lenz"),
        (Field::Secret, "plaintext"), (Field::Password, "pw"), (Field::Tls, "disable")] {
        f.type_in(field, text);
    }
    f.sql.run(Command::FormSave, &mut f.editor).unwrap();
    let console = f.console("Rs");
    let text = "select pg_sleep(30);\nselect spin();\nselect a from t;\n";
    f.open(&console, text);
    assert_eq!(f.editor.sql_dialect_label().as_deref(), Some("Rs · Redshift · read-only"));
    let pid = || db.sql("select string_agg(pid::text, ',') from pg_stat_activity where usename = 'lenz' and application_name <> 'psql' and pid <> pg_backend_pid()").unwrap();
    let stop = |f: &mut Fixture, at: usize| {
        f.caret(at);
        f.sql.run(Command::Run, &mut f.editor).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        f.sql.run(Command::Stop, &mut f.editor).unwrap();
        let stopped = Instant::now();
        f.settle(|s, _| !s.busy());
        stopped.elapsed()
    };
    f.settle(|s, _| s.links.first().is_some_and(|l| l.catalog.is_some()));
    let before = pid();
    assert!(stop(&mut f, 0) < Duration::from_secs(2));
    assert_eq!(f.states(), [State::Stopped]);
    assert!(f.sql.notice().unwrap().starts_with("Stopped after") && !f.sql.notice().unwrap().contains("Redshift"), "{:?}", f.sql.notice());
    assert_eq!(pid(), before, "cancel ended the query, not the session");
    assert!(stop(&mut f, text.find("spin").unwrap()) < Duration::from_secs(6));
    assert!(f.sql.notice().unwrap().ends_with(crate::postgres::RESTARTED), "{:?}", f.sql.notice());
    assert_ne!(pid(), before, "a new session");
    f.caret(text.find("select a").unwrap());
    f.run(Command::Run);
    assert_eq!(f.results().shown().unwrap().rows.rows(), [vec![result::Value::Integer(7)]]);
}

/// Every file under `dir`, by its path inside it, with its text.
fn files_under(dir: &Path) -> std::collections::BTreeMap<String, String> {
    let mut files = std::collections::BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            if e.path().is_dir() { todo.push(e.path()); continue; }
            files.insert(e.path().strip_prefix(dir).unwrap().display().to_string(), std::fs::read_to_string(e.path()).unwrap());
        }
    }
    files
}

impl Fixture {
    /// Compare Schemas with the dialog's sides as `set` leaves them, until it ends; Lenz Diff's launch, if any.
    fn compare(&mut self, set: impl FnOnce(&mut Compare)) -> Option<lenz_content::open::Launch> {
        self.sql.run(Command::CompareSchemas, &mut self.editor).unwrap();
        if let Some(Dialog::Compare(c)) = &mut self.sql.dialog { set(c); }
        self.sql.run(Command::MenuRun, &mut self.editor).unwrap();
        self.settle(|s, _| s.comparing.is_none());
        self.sql.take_launch()
    }
}

#[test]
fn compare_schemas_writes_one_normalized_file_per_object_and_opens_lenz_diff_on_both_folders() {
    let left = "create table t(id integer primary key, name text not null); create index t_name on t(name); create view v as select id from t;";
    let right = "CREATE TABLE t (\n  id INTEGER PRIMARY KEY,\n  name TEXT NOT NULL\n);\nCREATE INDEX t_name ON t (name);\nCREATE VIEW v AS SELECT id FROM t;";
    let mut f = fixture(&[("A", left), ("B", right)]);
    let bin = f.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    f.sql.config.exe = Some(bin.join("lenz-sql"));

    // Without Lenz Diff the folders are written and the notice says where Lenz looked.
    assert_eq!(f.compare(|_| {}), None);
    let notice = f.sql.notice().unwrap().to_owned();
    assert!(notice.contains("Lenz Diff is not beside Lenz SQL") && notice.contains(&bin.join("lenz-diff").display().to_string()), "{notice}");
    // The status bar cuts a long notice short: a dialog shows it whole.
    assert_eq!(f.sql.dialog(), Some(&Dialog::Value { title: "Compare Schemas".into(), text: notice, cell: None }));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();

    std::fs::write(bin.join("lenz-diff"), "").unwrap();
    let launch = f.compare(|_| {}).expect("Lenz Diff starts");
    let (a, b) = (PathBuf::from(&launch.args[1]), PathBuf::from(&launch.args[2]));
    assert_eq!((launch.program.as_str(), launch.args[0].as_str()), (bin.join("lenz-diff").to_str().unwrap(), "--no-index"));
    assert_eq!(f.sql.notice(), Some("Comparing A (3 objects) with B (3 objects) in Lenz Diff"));
    let (first, second) = (files_under(&a), files_under(&b));
    assert_eq!(first.keys().collect::<Vec<_>>(), ["indexes/t_name.sql", "tables/t.sql", "views/v.sql"]);
    assert_eq!(first, second, "spacing and keyword case make no difference");

    // The same schema writes the same bytes; one added column changes one table file.
    rusqlite::Connection::open(f.dir.path().join("B.db")).unwrap().execute_batch("alter table t add column note text").unwrap();
    f.compare(|_| {}).unwrap();
    assert_eq!(files_under(&a), first);
    let changed: Vec<_> = files_under(&b).into_iter().filter(|(k, v)| first.get(k) != Some(v)).map(|(k, _)| k).collect();
    assert_eq!(changed, ["tables/t.sql"]);

    // A connection with a folder of .sql files: the folder as it is.
    let snapshot = f.dir.path().join("snapshot");
    std::fs::create_dir_all(snapshot.join("tables")).unwrap();
    std::fs::write(snapshot.join("tables/t.sql"), &first["tables/t.sql"]).unwrap();
    let launch = f.compare(|c| { c.right = 2; c.folder = "snapshot".into(); }).unwrap();
    assert_eq!(launch.args[2], snapshot.to_string_lossy());
    f.sql.run(Command::CompareSchemas, &mut f.editor).unwrap();
    if let Some(Dialog::Compare(c)) = &mut f.sql.dialog { c.right = 2; c.folder = "missing".into(); }
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("No such folder"));
    if let Some(Dialog::Compare(c)) = &mut f.sql.dialog { (c.right, c.left) = (0, 0); }
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("Pick two different sides"));
    f.sql.run(Command::Dismiss, &mut f.editor).unwrap();

    // Stopped before its replies come: they are dropped, and Lenz Diff does not start.
    f.sql.run(Command::CompareSchemas, &mut f.editor).unwrap();
    f.sql.run(Command::MenuRun, &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::EditConnection, &mut f.editor), Err(COMPARING));
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    f.sql.drain(&mut f.editor);
    assert_eq!((f.sql.take_launch(), f.sql.notice()), (None, Some("Schema compare stopped")));
}

#[test]
fn reload_that_closes_a_running_or_fetching_connection_ends_its_work() {
    let mut f = fixture(&[("a", NUMBERS)]);
    let console = f.console("a");
    let production = |f: &Fixture, on: bool| {
        let list = std::fs::read_to_string(f.list()).unwrap();
        let list = if on { list.replace(".db\"\n", ".db\"\nproduction = true\n") } else { list.replace("production = true\n", "") };
        std::fs::write(f.list(), list).unwrap();
    };
    f.open(&console, ENDLESS);
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    f.settle(|s, _| s.running().is_some());
    production(&f, true);
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    assert!(f.sql.running().is_none(), "the run ended with its connection");
    assert!(matches!(&f.states()[..], [State::Failed(why)] if why.contains("closed")), "{:?}", f.states());
    f.settle(|s, _| !s.busy());
    // A page on its way when the connection closes: the result fetches no more, and Stop has nothing to do.
    f.open(&console.with_file_name("pages.sql"), "with recursive n(i) as (select 1 union all select i + 1 from n where i < 5000) select i from n");
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    f.sql.run(Command::FetchMore, &mut f.editor).unwrap();
    production(&f, false);
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    let shown = f.sql.results(f.editor.session()).and_then(Results::shown).unwrap();
    assert!(!shown.fetching && !shown.rows.more);
    assert!(f.sql.ready(&Command::Stop, f.editor.session()).is_err());
}

#[test]
fn a_wrong_entry_is_skipped_and_an_unreadable_list_keeps_the_connections() {
    let mut f = fixture(&[("a", NUMBERS), ("b", NUMBERS)]);
    let good = std::fs::read_to_string(f.list()).unwrap();
    std::fs::write(f.list(), good.clone() + "[[connection]]\nname = \"c\"\n\n[[connection]]\nname = \"d\"\nkind = \"postgresql\"\nport = \"5432\"\n").unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    assert_eq!(f.sql.connections().iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["a", "b"]);
    assert!(f.sql.problems().len() == 2 && f.sql.problems()[0].starts_with("c: missing field `kind`") && f.sql.problems()[1].starts_with("d: "), "{:?}", f.sql.problems());
    std::fs::write(f.list(), good + "[[connection]\n").unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    assert_eq!(f.sql.connections().len(), 2, "kept as they were");
    assert!(matches!(f.sql.problems(), [p] if p.contains("connections.toml")), "{:?}", f.sql.problems());
}

#[test]
fn stop_ends_a_duckdb_refresh_that_reads_a_huge_result_first() {
    let Ok(cli) = duckdb::executable(None, Path::new("settings.json")) else { return };
    let mut f = fixture(&[("a", NUMBERS)]);
    let path = f.dir.path().join("a.duckdb");
    assert!(std::process::Command::new(&cli).args(["-no-agent", "-init", "/dev/null"]).arg(&path).arg("create table t(x int)").status().unwrap().success());
    let list = format!("[[connection]]\nname = \"a\"\nkind = \"duckdb\"\npath = {:?}\n", path.display().to_string());
    std::fs::write(f.list(), list).unwrap();
    f.sql.run(Command::Reload, &mut f.editor).unwrap();
    let console = f.console("a");
    f.open(&console, "select i from range(10000000000) r(i)");
    f.sql.run(Command::Run, &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    assert!(f.sql.ready(&Command::Stop, f.editor.session()).is_err());
    f.sql.run(Command::RefreshSchema, &mut f.editor).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    f.sql.drain(&mut f.editor);
    assert_eq!(f.sql.notice(), Some("Refreshing a…"), "still reading the result's rest");
    f.sql.run(Command::Stop, &mut f.editor).unwrap();
    f.settle(|s, _| s.notice().is_some_and(|n| n.starts_with("Cannot refresh a: Query interrupted")));
    assert!(f.sql.ready(&Command::Stop, f.editor.session()).is_err(), "nothing waits now");
}

#[test]
fn a_whole_export_runs_on_the_results_own_connection_after_choose_connection() {
    let mut f = fixture(&[("a", NUMBERS), ("b", "create table t(x integer, label text); insert into t values (9, 'nine');")]);
    let outside = f.dir.path().join("work/report.sql");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "select x from t").unwrap();
    f.editor.dispatch(Code::Open(outside.clone()));
    f.settle(|s, _| s.dialog().is_some());
    f.sql.run(Command::MenuPick(0), &mut f.editor).unwrap();
    f.settle(|s, e| s.ready(&Command::Run, e).is_ok());
    f.run(Command::Run);
    f.sql.run(Command::ChooseConnection, &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(1), &mut f.editor).unwrap();
    f.settle(|s, e| s.ready(&Command::Run, e).is_ok());
    let target = f.dir.path().join("all.csv");
    f.sql.run(Command::ExportResult, &mut f.editor).unwrap();
    f.sql.run(Command::ExportPath(target.display().to_string()), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(2), &mut f.editor).unwrap();
    f.sql.run(Command::MenuPick(3), &mut f.editor).unwrap();
    f.settle(|s, _| s.exporting.is_none());
    assert_eq!(std::fs::read_to_string(&target).unwrap().lines().count(), 1 + 3, "a's rows, as the result shows");
}

const SHOP: &str = "create table orders(id integer, customer_id integer); create table customers(id integer, name text);";

#[test]
fn the_panel_filter_shows_matches_of_every_schema_read_with_their_nodes_and_clears_to_the_tree_as_it_was() {
    use lenz_content::{field_edit::Command as E, tree::Key};
    let mut f = fixture(&[("Shop", SHOP), ("Other", SHOP)]);
    // Shop's schema read, then collapsed; Other's never read.
    f.run(Command::PanelToggle(row_at(&f.sql, "Shop")));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| panel_rows(s).iter().any(|r| r == "    ▸ orders"));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.run(Command::PanelSelect(row_at(&f.sql, "Shop")));
    let tree = panel_rows(&f.sql);
    assert_eq!(tree, ["▾ Shop", "  ▸ Consoles", "  ▸ Schema", "▸ Other"]);
    f.run(Command::FilterPanel);
    assert_eq!(f.sql.text_field(f.editor.session()).map(|v| v.field), Some(TextField::PanelFilter));
    assert_eq!(panel_rows(&f.sql), tree, "an empty filter shows the tree as it is");
    f.run(Command::Edit(E::Insert("CUST".into())));
    // A table with a matching column opens to show only it; a matching table without one stays closed.
    assert_eq!(panel_rows(&f.sql), ["▾ Shop", "  ▾ Schema", "    ▸ customers", "    ▾ orders", "      customer_id INTEGER"]);
    assert_eq!(f.sql.panel().selected_row().map(|r| r.label.as_str()), Some("customers"), "the first match");
    assert_eq!(f.sql.panel().highlight("customer_id"), vec![std::ops::Range { start: 0, end: 4 }], "matched without case");
    // Opened by hand, a closed match shows all its rows; Down steps to the next row shown.
    f.run(Command::PanelToggle(row_at(&f.sql, "customers")));
    assert_eq!(&panel_rows(&f.sql)[2..5], ["    ▾ customers", "      id INTEGER", "      name TEXT"]);
    f.run(Command::PanelKey(Key::Down, 10));
    assert_eq!(f.sql.panel().selected_row().map(|r| r.label.as_str()), Some("id"));
    f.run(Command::Edit(E::Insert("zzz".into())));
    assert_eq!((panel_rows(&f.sql), f.sql.panel().selected()), (vec![panel::NO_MATCHES.to_owned()], None), "the note is not selected");
    f.run(Command::Edit(E::SelectAll));
    f.run(Command::Edit(E::Insert("_id".into())));
    assert_eq!(panel_rows(&f.sql), ["▾ Shop", "  ▾ Schema", "    ▾ orders", "      customer_id INTEGER"], "a typed selection replaced");
    // Clearing restores the tree and the selection from before; the filter changed neither.
    f.run(Command::ClearPanelFilter);
    assert_eq!((panel_rows(&f.sql), f.sql.panel().selected_row().map(|r| r.label.clone())), (tree.clone(), Some("Shop".to_owned())));
    assert_eq!(f.sql.ready(&Command::ClearPanelFilter, f.editor.session()), Err("The Database panel has no filter"));
    // Enter on a match ends the filter there, its nodes expanded in the tree.
    f.run(Command::FilterPanel);
    f.run(Command::Edit(E::Insert("customer_".into())));
    assert_eq!(f.sql.panel().selected_row().map(|r| r.id.as_str()), Some("Shop/schema/orders/customer_id"));
    f.run(Command::PanelKey(Key::Enter, 10));
    assert_eq!(f.sql.panel().filter(), None);
    assert_eq!(panel_rows(&f.sql), ["▾ Shop", "  ▸ Consoles", "  ▾ Schema", "    ▸ customers", "    ▾ orders", "      id INTEGER", "      customer_id INTEGER", "▸ Other"]);
    assert_eq!(f.sql.panel().selected_row().map(|r| r.id.as_str()), Some("Shop/schema/orders/customer_id"));
    // A schema arriving is filtered too; consoles of every connection are searched.
    rusqlite::Connection::open(f.dir.path().join("Shop.db")).unwrap().execute_batch("create table notes(body text)").unwrap();
    std::fs::write(f.sql.consoles().join("Other/notes.sql"), "").unwrap();
    f.run(Command::PanelSelect(row_at(&f.sql, "Shop")));
    // Its reply is not taken in until the filter is typed.
    f.sql.run(Command::RefreshSchema, &mut f.editor).unwrap();
    f.sql.run(Command::FilterPanel, &mut f.editor).unwrap();
    f.sql.run(Command::Edit(E::Insert("note".into())), &mut f.editor).unwrap();
    f.sql.sync(&mut f.editor);
    assert_eq!(panel_rows(&f.sql), ["▾ Other", "  ▾ Consoles", "    notes.sql"], "before the schema arrives");
    f.settle(|s, _| panel_rows(s).iter().any(|r| r == "    ▸ notes"));
    assert_eq!(panel_rows(&f.sql), ["▾ Shop", "  ▾ Schema", "    ▸ notes", "▾ Other", "  ▾ Consoles", "    notes.sql"]);
}

#[test]
fn the_pane_height_and_the_chart_bar_change_through_commands_both_menus_list() {
    let mut f = fixture(&[("s", SALES)]);
    let menu = |c: Command| MENU.contains(&c);
    assert!([Command::TallerPane, Command::ShorterPane, Command::ResetPane, Command::ToggleChartBar].into_iter().all(menu));
    assert_eq!(Command::TallerPane.label(), "Taller Results Pane");
    // The default share, stepped in tenths, and back to the default; Reset has nothing to reset at first.
    assert_eq!((f.sql.layout().share, f.sql.layout().share()), (None, layout::DEFAULT_SHARE));
    assert_eq!(f.sql.ready(&Command::ResetPane, f.editor.session()), Err("The results pane has its default height"));
    f.run(Command::TallerPane);
    assert_eq!(f.sql.layout().share, Some(500));
    f.run(Command::ShorterPane);
    f.run(Command::ShorterPane);
    assert_eq!(f.sql.layout().share, Some(300));
    f.run(Command::PaneShare(90));
    assert_eq!(f.sql.ready(&Command::ShorterPane, f.editor.session()), Err("The results pane is at its shortest step"));
    f.run(Command::PaneShare(4000));
    assert_eq!(f.sql.layout().share, Some(1000), "a share is at most the whole room");
    assert!(f.sql.ready(&Command::TallerPane, f.editor.session()).is_err());
    f.run(Command::ResetPane);
    assert_eq!(f.sql.layout().share, None);
    // The chart bar: hidden and shown only while a chart shows; its width at least the minimum.
    assert_eq!(f.sql.ready(&Command::ToggleChartBar, f.editor.session()), Err("No chart is shown"));
    let console = f.console("s");
    f.open(&console, "select day, total, city from d;\n");
    f.run(Command::Run);
    f.run(Command::ShowChart);
    f.run(Command::ToggleChartBar);
    assert!(!f.sql.layout().bar_shown);
    assert_eq!(f.sql.layout().bar_cells(200.0), None);
    f.run(Command::ToggleChartBar);
    f.run(Command::ChartBarWidth(3));
    assert_eq!(f.sql.layout().bar, layout::MIN_BAR);
    f.run(Command::ChartBarWidth(40));
    assert_eq!(f.sql.layout().bar_cells(200.0), Some(40.0));
}

/// Keep Result holds a result through later runs of its file, with its rows, sort and chart; nothing in it reaches the
/// database any more, the gutter does not speak for it, and closing it or letting it go ends it.
#[test]
fn a_kept_result_stays_when_its_file_runs_again() {
    let mut f = fixture(&[("Numbers", "create table t(x integer primary key, y); with recursive n(i) as (select 1 union all select i + 1 from n where i < 700) insert into t select i, i * 2 from n;")]);
    let console = f.console("Numbers");
    f.open(&console, "select x, y from t;\n");
    assert_eq!(f.sql.ready(&Command::KeepResult, f.editor.session()), Err("This file has no result yet"));
    f.run(Command::Run);
    f.sql.run(Command::Sort(1), &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    f.sql.run(Command::KeepResult, &mut f.editor).unwrap();
    let kept = |f: &Fixture, i: usize| { let s = &f.results().statements[i]; (s.id, s.rows.len(), s.order.clone(), s.chart.clone(), s.plot.clone()) };
    let before = kept(&f, 0);
    assert!(f.results().statements[0].rows.more && f.results().shown().unwrap().line().starts_with("Kept, ran just now · "));

    f.sql.run(Command::Run, &mut f.editor).unwrap();
    assert!(f.sql.running_status().unwrap().contains("statement 1 of 1"), "{:?}", f.sql.running_status());
    f.settle(|s, _| !s.busy());
    assert_eq!((f.results().statements.len(), f.results().shown), (2, 1), "the new result is shown, after the kept one");
    assert_eq!(kept(&f, 0), before);
    assert!(f.results().shown().unwrap().edit.is_some(), "the new one edits its table");
    assert_eq!(f.sql.ready(&Command::FetchMore, f.editor.session()), Ok(()));
    // Replies about the table and the connection leave the kept one as it is.
    f.sql.run(Command::PreviousResult, &mut f.editor).unwrap();
    let s = f.results().shown().unwrap();
    assert!(s.edit.is_none() && s.rows.cut && s.summary().starts_with("500 (the first ones) rows"), "{}", s.summary());
    f.sql.run(Command::ShowTable, &mut f.editor).unwrap();
    for command in [Command::FetchMore, Command::CountRows, Command::EditCell, Command::SetNull] {
        assert_eq!(f.sql.ready(&command, f.editor.session()), Err(statement::EARLIER), "{command:?}");
    }
    f.sql.run(Command::ChartKind(chart::Kind::Bar), &mut f.editor).unwrap_err();
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    assert!(f.results().shown().unwrap().plot.as_ref().unwrap().summary().contains("first 500 rows"));

    // Kept once more it is still one; let go, the next run takes it.
    f.sql.run(Command::KeepResult, &mut f.editor).unwrap();
    assert!(!f.results().shown().unwrap().kept);
    f.run(Command::Run);
    assert_eq!(f.results().statements.len(), 1);

    // A statement without rows is not kept, and what is kept is bounded.
    f.sql.run(Command::KeepResult, &mut f.editor).unwrap();
    f.sql.run(Command::CloseResult(0), &mut f.editor).unwrap();
    assert!(f.sql.results(f.editor.session()).is_none(), "its close ends a kept one");
}

/// Places marked on a chart show the rows behind them, in the view's sort and filter; the chart comes back whole with its
/// mark, and a setting that takes the marked places away takes the mark.
#[test]
fn a_mark_on_a_chart_shows_its_rows_and_comes_back() {
    let mut f = fixture(&[("s", "create table o(city text, n integer); insert into o values ('Oslo', 3), ('Kyoto', 5), ('Oslo', 9), ('Lima', 2), ('Kyoto', 1);")]);
    let console = f.console("s");
    f.open(&console, "select city, n from o;\n");
    f.run(Command::Run);
    let mark = |x: f64| Command::MarkChart(Some(mark::Marked::at(chart::Spot::X(x))));
    assert_eq!(f.sql.ready(&mark(0.0), f.editor.session()), Err("The table is shown: show the chart first"));
    f.sql.run(Command::Sort(1), &mut f.editor).unwrap();
    f.settle(|s, _| !s.busy());
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    assert_eq!(f.sql.ready(&Command::ShowTheseRows, f.editor.session()), Err(NO_MARK));
    let shown = |f: &Fixture| { let s = f.results().shown().unwrap(); (s.order.iter().map(|r| s.rows.rows()[*r][1].display().into_owned()).collect::<Vec<_>>().join(" "), s.mark.as_ref().map(|m| m.1.clone())) };
    assert_eq!(f.sql.run(mark(7.0), &mut f.editor), Err("Nothing to mark there"));
    // By their numbers: Kyoto (1), Lima, Oslo.
    f.sql.run(mark(0.0), &mut f.editor).unwrap();
    f.sql.run(Command::MoveMark { to: GridMove::Right, extend: true }, &mut f.editor).unwrap();
    assert_eq!(shown(&f), ("1 2 3 5 9".into(), Some("Kyoto – Lima".into())));
    let plot = f.results().shown().unwrap().plot.clone();
    f.sql.run(Command::ShowTheseRows, &mut f.editor).unwrap();
    assert_eq!(shown(&f), ("1 2 5".into(), Some("Kyoto – Lima".into())));
    assert!(f.results().shown().unwrap().summary().contains(" · 3 behind Kyoto – Lima"), "{}", f.results().shown().unwrap().summary());
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    assert_eq!((shown(&f), f.results().shown().unwrap().plot == plot), (("1 2 3 5 9".into(), Some("Kyoto – Lima".into())), true));
    // Cleared like a column filter.
    f.sql.run(Command::ShowTheseRows, &mut f.editor).unwrap();
    f.sql.run(Command::ClearColumnFilters, &mut f.editor).unwrap();
    assert_eq!(shown(&f).0, "1 2 3 5 9");
    f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
    f.sql.run(Command::ChartX(1), &mut f.editor).unwrap();
    assert_eq!(shown(&f).1, None, "no such places any more");
    f.sql.run(Command::ChartX(0), &mut f.editor).unwrap();
    f.sql.run(mark(2.0), &mut f.editor).unwrap();
    f.sql.run(Command::MarkChart(None), &mut f.editor).unwrap();
    assert_eq!(f.sql.run(Command::MarkChart(None), &mut f.editor), Err(NO_MARK));
}
