//! The command menu's filter and groups, the grid's menu, rows added and previewed before Apply, column filters and
//! the selection's numbers, Close Result, Collapse All, the panel's key notes, the schema diagram and Compare Data,
//! through the command seam on real SQLite files.
use super::*;
use lenz_content::field_edit::Command as FieldEdit;

const SHOP: &str = "create table c(id integer primary key, name text);
    create table o(id integer primary key, c_id integer references c(id), note text, total real);
    insert into c values (1, 'Ada'), (2, 'Bob');
    insert into o values (1, 1, 'first', 10.5), (2, 2, 'second', 20), (3, 1, 'third', null);";

fn read(db: &Path, sql: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut s = conn.prepare(sql).unwrap();
    s.query_map([], |r| r.get::<_, rusqlite::types::Value>(0)).unwrap().map(|v| format!("{:?}", v.unwrap())).collect()
}

impl Fixture {
    fn shown_now(&self) -> &Statement { self.results().shown().expect("a shown result") }

    /// Expands connection `name` and its Schema, then opens table `table` as a table view.
    fn table_view(&mut self, name: &str, table: &str) {
        self.run(Command::FocusPanel);
        self.run(Command::PanelToggle(row_at(&self.sql, name)));
        self.run(Command::PanelToggle(row_at(&self.sql, "Schema")));
        let wanted = table.to_owned();
        self.settle(move |s, _| s.panel().rows().iter().any(|r| r.label == wanted));
        self.run(Command::PanelSelect(row_at(&self.sql, table)));
        self.run(Command::OpenTable);
        self.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|r| r.state == State::Done && r.edit.is_some()) && !s.busy());
    }

    fn typed(&mut self, text: &str) {
        self.run(Command::Edit(FieldEdit::SelectAll));
        self.run(Command::Edit(FieldEdit::Insert(text.into())));
    }
}

#[test]
fn the_menu_narrows_by_words_under_its_groups_and_a_click_selects_without_choosing() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.run(Command::ShowCommands);
    // Unfiltered, the menu is MENU, its groups in one run each.
    let all: Vec<Command> = f.sql.menu(&f.editor).into_iter().map(|(c, _)| c).collect();
    assert_eq!(all, MENU);
    let groups: Vec<&str> = MENU.iter().map(menu_group).collect();
    let mut runs = groups.clone();
    runs.dedup();
    let mut distinct = runs.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(runs.len(), distinct.len(), "each group is one run: {runs:?}");
    assert_eq!(runs, ["Run", "Results", "Edit Rows", "Database", "Connections", "Library", "Lenz SQL"]);
    // Every word typed must be in the label, case ignored; the selection goes back to the first row.
    f.run(Command::MenuMove(Move::Down));
    f.run(Command::Edit(FieldEdit::Insert("ROW del".into())));
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: 0, filter: "ROW del".into() }));
    assert_eq!(f.sql.menu(&f.editor).into_iter().map(|(c, _)| c).collect::<Vec<_>>(), [Command::DeleteRows]);
    f.run(Command::Edit(FieldEdit::SelectAll));
    f.run(Command::Edit(FieldEdit::Insert("nothing like it".into())));
    assert!(f.sql.menu(&f.editor).is_empty());
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("No such command"));
    f.run(Command::Edit(FieldEdit::SelectAll));
    f.run(Command::Edit(FieldEdit::Insert("about".into())));
    f.run(Command::MenuRun);
    assert_eq!(f.sql.dialog(), Some(&Dialog::About));
    // MenuSelect moves the selection, clamped, and runs nothing.
    f.run(Command::Dismiss);
    f.run(Command::ShowCommands);
    f.run(Command::MenuSelect(3));
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: 3, filter: String::new() }));
    f.run(Command::MenuSelect(10_000));
    assert_eq!(f.sql.dialog(), Some(&Dialog::Commands { selected: MENU.len() - 1, filter: String::new() }));
    f.run(Command::Dismiss);
    assert_eq!(f.sql.run(Command::MenuSelect(0), &mut f.editor), Err("No list is open"));
    assert_eq!(Command::Dismiss.label(), "Close");
}

#[test]
fn the_grid_menu_selects_its_cell_and_runs_its_rows_and_a_result_tab_closes() {
    let mut f = fixture(&[("shop", SHOP)]);
    let console = f.console("shop");
    f.open(&console, "select id, note from o order by id;\nselect name from c order by id;");
    f.caret(0);
    f.run(Command::RunFile);
    f.settle(|s, e| s.results(e).is_some_and(|r| r.statements.iter().all(|s| s.state == State::Done)));
    assert_eq!(f.results().statements.iter().map(Statement::title).collect::<Vec<_>>(), ["o", "c"], "a table's rows are titled by it");
    f.run(Command::ShowResult(0));
    // A selection of the first column's three values; a right-click inside it keeps it.
    f.run(Command::SelectValue { row: 0, column: 0 });
    f.run(Command::ExtendTo { row: 2, column: 0 });
    f.run(Command::GridMenu { row: 1, column: 0 });
    assert_eq!(f.sql.dialog(), Some(&Dialog::GridMenu { selected: 0 }));
    assert_eq!(f.sql.area(), Area::Results);
    assert_eq!(f.shown_now().selection_stats().as_deref(), Some("3 selected · Σ 6 · avg 2 · min 1 · max 3"));
    assert!(f.shown_now().summary().ends_with(" · 3 selected · Σ 6 · avg 2 · min 1 · max 3"), "{}", f.shown_now().summary());
    f.run(Command::MenuRun);
    assert_eq!(f.sql.take_clipboard().as_deref(), Some("1\n2\n3"), "Copy, the menu's first row, copied the selection");
    // One outside it selects the cell first; a row that cannot run says why.
    f.run(Command::GridMenu { row: 2, column: 1 });
    assert_eq!(f.shown_now().cursor, (2, 1));
    assert_eq!(f.shown_now().selection_stats(), None, "one value has no sum");
    let at = GRID_MENU.iter().position(|c| *c == Command::ClearColumnFilters).unwrap();
    assert_eq!(f.sql.run(Command::MenuPick(at), &mut f.editor), Err("No column is filtered"));
    assert!(GRID_MENU.iter().all(|c| c.grid_key().is_none_or(|k| !k.is_empty())));
    f.run(Command::Dismiss);
    // Close Result drops the tab and shows its neighbour; the last one leaves no result.
    f.run(Command::CloseResult(0));
    assert_eq!(f.sqls(), ["select name from c order by id"]);
    assert_eq!(f.results().shown, 0);
    assert_eq!(f.sql.run(Command::CloseResult(3), &mut f.editor), Err("No such result"));
    f.run(Command::CloseResult(0));
    assert!(f.sql.results(&f.editor).is_none_or(|r| r.statements.is_empty()));
}

#[test]
fn rows_added_or_duplicated_are_previewed_then_inserted_by_apply() {
    let mut f = fixture(&[("shop", SHOP)]);
    let db = f.dir.path().join("shop.db");
    f.table_view("shop", "c");
    // Read-only, the bar offers Allow Writes where Apply will be.
    f.run(Command::SelectValue { row: 0, column: 1 });
    f.run(Command::InsertRow);
    assert_eq!(f.sql.apply_control(&f.editor), Command::AllowWrites);
    // The new row follows the fetched ones and takes the typing at its first column.
    assert_eq!((f.shown_now().order.len(), f.shown_now().cursor, f.sql.typing(&f.editor)), (3, (2, 0), Some((2, 0))));
    assert_eq!(f.shown_now().mark(2, 0), table::Mark::Added);
    f.typed("7");
    f.run(Command::CommitCell);
    f.run(Command::SelectValue { row: 2, column: 1 });
    f.run(Command::EditCell);
    f.typed("Cy");
    f.run(Command::CommitCell);
    // Duplicate copies the cursor's row, its key left to type.
    f.run(Command::SelectValue { row: 0, column: 1 });
    f.run(Command::DuplicateRow);
    f.run(Command::CancelCell);
    assert_eq!(f.shown_now().shown_value(3, 1), Some(&result::Value::Text("Ada".into())));
    assert_eq!(f.shown_now().shown_value(3, 0), Some(&result::Value::Null));
    f.run(Command::SelectValue { row: 3, column: 0 });
    f.run(Command::EditCell);
    f.typed("8");
    f.run(Command::CommitCell);
    assert!(f.shown_now().summary().contains("2 rows to insert"), "{}", f.shown_now().summary());
    // Column filters leave rows to insert in view.
    f.run(Command::SelectValue { row: 0, column: 1 });
    f.run(Command::FilterByValue);
    assert_eq!(f.shown_now().view.columns.get(&1).map(String::as_str), Some("=Ada"));
    assert_eq!(f.shown_now().order, [0, 2, 3]);
    f.run(Command::ClearColumnFilters);
    // Preview shows the statements Apply sends, as SQL.
    f.run(Command::PreviewChanges);
    let Some(Dialog::Pages { title, pages, .. }) = f.sql.dialog().cloned() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!(title, "Pending Changes · 2");
    assert_eq!(pages[0].lang, highlight::Lang::Sql);
    assert_eq!(pages[0].text, "INSERT INTO \"c\" (\"id\", \"name\") VALUES (7, 'Cy');\nINSERT INTO \"c\" (\"id\", \"name\") VALUES (8, 'Ada');");
    f.run(Command::Dismiss);
    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.settle(|s, e| s.status(e).ends_with("writes allowed"));
    assert_eq!(f.sql.apply_control(&f.editor), Command::ApplyEdits);
    f.run(Command::ApplyEdits);
    assert!(f.shown_now().edits.is_empty());
    assert_eq!(f.shown_now().rows.len(), 4, "the inserted rows join the fetched ones");
    f.sql.run(Command::Commit, &mut f.editor).unwrap();
    f.settle(|s, _| s.links.iter().all(|l| l.ending.is_none()));
    assert_eq!(read(&db, "select id || ':' || name from c order by id"), ["Text(\"1:Ada\")", "Text(\"2:Bob\")", "Text(\"7:Cy\")", "Text(\"8:Ada\")"]);
}

#[test]
fn a_column_filter_is_typed_and_a_computed_column_adds_no_rows() {
    let mut f = fixture(&[("shop", SHOP)]);
    let console = f.console("shop");
    f.open(&console, "select id, note, upper(note) as loud from o order by id;");
    f.caret(0);
    f.run(Command::Run);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| s.edit.is_some()));
    assert_eq!(f.sql.run(Command::InsertRow, &mut f.editor), Err("The result has computed columns: open the table to add rows"));
    assert_eq!((f.shown_now().column_role(0), f.shown_now().column_role(2)), (Some(table::Role::Key(1)), Some(table::Role::Computed)));
    f.run(Command::SelectValue { row: 0, column: 1 });
    f.run(Command::FilterColumn);
    assert!(matches!(f.sql.dialog(), Some(Dialog::Prompt(Prompt { title, .. })) if title == "Filter note"));
    f.run(Command::Edit(FieldEdit::Insert("IR".into())));
    f.run(Command::MenuRun);
    assert_eq!(f.shown_now().order, [0, 2], "first and third hold ir");
    assert!(f.shown_now().summary().contains("2 shown by 1 column filter"), "{}", f.shown_now().summary());
    // NULL matches NULL alone.
    f.run(Command::SelectValue { row: 0, column: 0 });
    f.run(Command::FilterColumn);
    f.run(Command::Edit(FieldEdit::Insert("=3".into())));
    f.run(Command::MenuRun);
    assert_eq!(f.shown_now().order, [2]);
}

#[test]
fn the_panel_notes_keys_and_references_and_collapses_to_its_connections() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.run(Command::FocusPanel);
    f.run(Command::PanelToggle(row_at(&f.sql, "shop")));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "o"));
    f.run(Command::PanelToggle(row_at(&f.sql, "o")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "c_id"));
    let detail = |f: &Fixture, label: &str| f.sql.panel().rows().iter().find(|r| r.label == label).map(|r| r.detail.clone());
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "c_id" && r.detail.starts_with('→')));
    assert_eq!(detail(&f, "id").as_deref(), Some("PK · INTEGER"));
    assert_eq!(detail(&f, "c_id").as_deref(), Some("→ c · INTEGER"));
    assert_eq!(detail(&f, "note").as_deref(), Some("TEXT"));
    f.run(Command::CollapseAll);
    assert_eq!(panel_rows(&f.sql).len(), 1, "{:?}", panel_rows(&f.sql));
    assert_eq!(f.sql.panel().selected(), Some(0));
}

#[test]
fn the_schema_diagram_links_foreign_keys_and_opens_a_table() {
    let mut f = fixture(&[("shop", SHOP)]);
    assert_eq!(f.sql.ready(&Command::SchemaDiagram, &f.editor), Err("Select a connection in the Database panel first"));
    f.run(Command::FocusPanel);
    f.run(Command::PanelToggle(row_at(&f.sql, "shop")));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "o"));
    f.run(Command::SchemaDiagram);
    f.settle(|s, _| matches!(s.dialog(), Some(Dialog::Diagram(_))));
    let Some(Dialog::Diagram(d)) = f.sql.dialog().cloned() else { unreachable!() };
    assert_eq!(d.title, "Schema of shop");
    assert_eq!(d.tables.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["c", "o"]);
    assert_eq!(d.tables[1].columns[0], ("id".into(), "INTEGER".into(), true, false));
    assert_eq!(d.tables[1].columns[1], ("c_id".into(), "INTEGER".into(), false, true));
    assert_eq!(d.links, [((1, "c_id".into()), (0, "id".into()))]);
    // The arrows move between tables; Enter opens the selected one as a table view.
    f.run(Command::MenuMove(Move::Down));
    f.run(Command::MenuRun);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|r| r.state == State::Done) && !s.busy());
    assert_eq!(f.sql.dialog(), None);
    assert!(active_file(&f.editor).unwrap().ends_with(".tables/o.sql"));
}

#[test]
fn compare_data_writes_both_tables_ordered_and_opens_lenz_diff() {
    let mut f = fixture(&[("shop", SHOP), ("copy", &SHOP.replace("'Bob'", "'Bo'"))]);
    let bin = f.dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("lenz-diff"), "").unwrap();
    f.sql.config.exe = Some(bin.join("lenz-sql"));
    assert_eq!(f.sql.ready(&Command::CompareData, &f.editor), Err(crate::work::NO_PANEL_TABLE));
    f.run(Command::FocusPanel);
    f.run(Command::PanelToggle(row_at(&f.sql, "shop")));
    f.run(Command::PanelToggle(row_at(&f.sql, "Schema")));
    f.settle(|s, _| s.panel().rows().iter().any(|r| r.label == "c"));
    f.run(Command::PanelSelect(row_at(&f.sql, "c")));
    f.run(Command::CompareData);
    let (title, rows, _) = f.sql.pick(&f.editor).unwrap();
    assert_eq!(title, "Compare c's data with");
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["copy (SQLite)"]);
    f.run(Command::MenuRun);
    f.settle(|s, _| s.data_compare.is_none());
    let launch = f.sql.take_launch().expect("Lenz Diff starts");
    assert_eq!(launch.args[0], "--no-index");
    let (a, b) = (std::fs::read_to_string(&launch.args[1]).unwrap(), std::fs::read_to_string(&launch.args[2]).unwrap());
    assert_eq!((a.as_str(), b.as_str()), ("id,name\r\n1,Ada\r\n2,Bob\r\n", "id,name\r\n1,Ada\r\n2,Bo\r\n"));
    assert_eq!(f.sql.notice(), Some("Comparing shop (2 rows) with copy (2 rows) in Lenz Diff"));
}

#[test]
fn sessions_are_postgresql_only_and_need_an_open_connection() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.run(Command::FocusPanel);
    f.run(Command::PanelSelect(row_at(&f.sql, "shop")));
    assert_eq!(f.sql.ready(&Command::Sessions, &f.editor), Err(crate::work::NOT_A_SERVER));
    assert_eq!(f.sql.run(Command::TerminateSession, &mut f.editor), Err("Sessions is not open"));
}
