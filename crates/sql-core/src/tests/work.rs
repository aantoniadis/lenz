//! Table views, edits applied by key, foreign keys, Object Details, Generate SQL, bind parameters, snippets, Format,
//! Explain, Count and Fetch All, Copy As, Find, CSV import and auto-commit, through the command seam on real SQLite
//! files; a second connection reads what other programs see.
use super::*;
use lenz_content::field_edit::Command as FieldEdit;

const SHOP: &str = "create table c(id integer primary key, name text);
    create table o(id integer primary key, c_id integer references c(id), note text, total real);
    insert into c values (1, 'Ada'), (2, 'Bob');
    insert into o values (1, 1, 'first', 10.5), (2, 2, 'second', 20), (3, 1, 'third', null);
    create view v as select * from o;
    create table big(n integer);
    with recursive k(i) as (select 1 union all select i + 1 from k where i < 1200) insert into big select i from k;";

fn read(db: &Path, sql: &str) -> Vec<String> {
    let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let mut s = conn.prepare(sql).unwrap();
    s.query_map([], |r| r.get::<_, rusqlite::types::Value>(0)).unwrap().map(|v| format!("{:?}", v.unwrap())).collect()
}

impl Fixture {
    /// Expands connection `name` and its Schema, waits for its tables, and selects table `table` in the panel.
    fn select_table(&mut self, name: &str, table: &str) {
        if !panel_rows(&self.sql).iter().any(|r| r.ends_with("Schema")) {
            self.run(Command::FocusPanel);
            self.run(Command::PanelToggle(row_at(&self.sql, name)));
        }
        if !panel_rows(&self.sql).iter().any(|r| r.trim_start().trim_start_matches(['▸', '▾', ' ']) == table) {
            self.run(Command::PanelToggle(row_at(&self.sql, "Schema")));
            let table = table.to_owned();
            self.settle(move |s, _| s.panel().rows().iter().any(|r| r.label == table));
        }
        self.run(Command::PanelSelect(row_at(&self.sql, table)));
    }

    /// Opens the selected panel table as a table view and waits for its result.
    fn open_table(&mut self) {
        self.run(Command::OpenTable);
        self.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|r| r.state == State::Done && (r.edit.is_some() || r.edit_error.is_some())) && !s.busy());
    }

    fn shown(&self) -> &Statement { self.results().shown().expect("a shown result") }

    /// Types `text` in place of the text field's.
    fn type_text(&mut self, text: &str) {
        self.run(Command::Edit(FieldEdit::SelectAll));
        self.run(Command::Edit(FieldEdit::Insert(text.into())));
    }

    pub(super) fn text(&self) -> String {
        let state = self.editor.state();
        let snapshot = state.active().and_then(|t| state.view(t.id())).unwrap().snapshot();
        snapshot.copy_range(0..snapshot.len_bytes()).unwrap()
    }
}

#[test]
fn a_table_view_edits_cells_and_deletes_rows_by_key_and_applies_them_in_the_transaction() {
    let mut f = fixture(&[("shop", SHOP)]);
    let db = f.dir.path().join("shop.db");
    f.select_table("shop", "o");
    f.open_table();
    let file = active_file(&f.editor).unwrap();
    assert!(file.ends_with(".tables/o.sql"), "{}", file.display());
    assert_eq!(f.text(), "SELECT * FROM \"o\";\n");
    assert_eq!(f.sql.area(), Area::Results, "the grid takes the keys");
    assert_eq!(f.shown().edit.as_ref().map(|e| e.key.clone()), Some(Ok(vec![0])));
    // A view's rows are not edited; a computed column is not typed in.
    assert_eq!(f.shown().read_only(), None);

    f.run(Command::SelectValue { row: 0, column: 2 });
    f.run(Command::EditCell);
    assert_eq!(f.sql.typing(&f.editor), Some((0, 2)));
    assert_eq!(f.sql.text_field(&f.editor).map(|v| v.shown.into_owned()), Some("first".into()));
    f.type_text("changed");
    f.run(Command::CommitCell);
    assert_eq!(f.shown().mark(0, 2), table::Mark::Edited);
    assert_eq!(f.shown().shown_value(0, 2), Some(&result::Value::Text("changed".into())));
    f.run(Command::SelectValue { row: 1, column: 3 });
    f.run(Command::SetNull);
    f.run(Command::SelectValue { row: 1, column: 0 });
    f.run(Command::EditCell);
    f.type_text("2");
    f.run(Command::CommitCell);
    assert_eq!(f.shown().mark(1, 0), table::Mark::None, "the same value is no edit");
    f.run(Command::SelectValue { row: 2, column: 1 });
    f.run(Command::DeleteRows);
    assert_eq!(f.shown().mark(2, 0), table::Mark::Deleted);
    assert!(f.shown().summary().contains("3 rows edited"), "{}", f.shown().summary());

    assert_eq!(f.sql.run(Command::ApplyEdits, &mut f.editor), Err("The connection is read-only: Allow Writes… first, then Apply"));
    assert_eq!(f.sql.run_key(&f.editor), Command::ApplyEdits, "the run key applies in a grid with edits");
    f.sql.run(Command::AllowWrites, &mut f.editor).unwrap();
    f.settle(|s, e| s.status(e).ends_with("writes allowed"));
    assert_eq!(f.shown().edits.count(), 3, "the edits survive reopening for writes");
    f.run(Command::ApplyEdits);
    assert_eq!(f.sql.notice(), Some("Applied 3 changes to \"o\"; Commit or Rollback ends the transaction"));
    assert_eq!(f.shown().rows.len(), 2, "the deleted row leaves the result");
    assert!(f.shown().edits.is_empty());
    assert_eq!(f.shown().rows.rows()[0][2], result::Value::Text("changed".into()));
    assert_eq!(read(&db, "select note from o order by id"), ["Text(\"first\")", "Text(\"second\")", "Text(\"third\")"], "not committed yet");
    f.sql.run(Command::Commit, &mut f.editor).unwrap();
    f.settle(|s, _| s.links.iter().all(|l| l.ending.is_none()));
    assert_eq!(read(&db, "select coalesce(note, 'null') || ':' || coalesce(total, 'null') from o order by id"), ["Text(\"changed:10.5\")", "Text(\"second:null\")"]);
}

#[test]
fn a_view_or_a_result_without_the_key_says_why_it_is_not_edited() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.select_table("shop", "v");
    f.open_table();
    assert_eq!(f.shown().read_only(), Some(table::A_VIEW));
    assert_eq!(f.sql.run(Command::EditCell, &mut f.editor), Err(table::A_VIEW));
    let console = f.console("shop");
    f.open(&console, "select note, upper(note) from o;\nselect o.id, c.name from o join c on c.id = o.c_id;");
    f.caret(0);
    f.run(Command::Run);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| s.edit.is_some()));
    assert_eq!(f.shown().read_only(), Some(table::KEY_NOT_SHOWN));
    f.run(Command::RunFile);
    f.run(Command::ShowResult(1));
    assert_eq!(f.shown().read_only(), Some(table::NO_SOURCE));
}

#[test]
fn a_foreign_key_opens_its_row_and_the_panel_describes_and_generates() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.select_table("shop", "o");
    f.open_table();
    f.run(Command::SelectValue { row: 1, column: 1 });
    f.run(Command::FollowReference);
    f.settle(|s, e| active_file(e).is_some_and(|p| p.ends_with(".tables/c.sql")) && s.results(e).is_some_and(|r| r.shown().is_some_and(|s| s.state == State::Done)) && !s.busy());
    assert_eq!(f.text(), "SELECT * FROM c WHERE \"id\" = 2;\n");
    assert_eq!(f.shown().rows.rows(), [vec![result::Value::Integer(2), result::Value::Text("Bob".into())]]);
    assert_eq!(f.sql.run(Command::FollowReference, &mut f.editor), Err("This column references no table"));

    f.select_table("shop", "o");
    f.run(Command::ObjectDetails);
    f.settle(|s, _| s.dialog().is_some());
    let Some(Dialog::Pages { title, pages, page: 0 }) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!((title.as_str(), pages.iter().map(|p| p.label.as_str()).collect::<Vec<_>>()), ("Table \"o\"", vec!["Columns", "Keys and Indexes", "DDL"]));
    assert!(pages[0].text.contains("PK 1") && pages[0].text.contains("→ c") && pages[1].text.contains("fk_c_id"), "{pages:?}");
    assert!(pages[2].text.starts_with("CREATE TABLE o") && pages[2].lang == highlight::Lang::Sql);
    f.run(Command::ShowPage(2));
    assert!(matches!(f.sql.dialog(), Some(Dialog::Pages { page: 2, .. })));
    assert_eq!(f.sql.run(Command::ShowPage(3), &mut f.editor), Err("No such page"));
    f.run(Command::Dismiss);

    let console = f.console("shop");
    f.open(&console, "");
    f.select_table("shop", "o");
    f.run(Command::GenerateSql(table::Generate::Update));
    f.settle(|s, _| s.notice() == Some("Inserted at the caret"));
    assert_eq!(f.text(), "UPDATE \"o\"\nSET \"c_id\" = :c_id,\n    \"note\" = :note,\n    \"total\" = :total\nWHERE \"id\" = :id;\n");
}

#[test]
fn parameters_snippets_format_explain_count_fetch_all_and_copy_as() {
    let mut f = fixture(&[("shop", SHOP)]);
    let console = f.console("shop");
    f.open(&console, "select * from o where id = :id;");
    f.caret(0);
    f.run(Command::Run);
    let Some(Dialog::Prompt(p)) = f.sql.dialog() else { panic!("{:?}", f.sql.dialog()) };
    assert_eq!((p.title.as_str(), p.fields.iter().map(|f| f.label.as_str()).collect::<Vec<_>>()), ("Bind Parameters", vec![":id"]));
    assert_eq!(f.sql.run(Command::MenuRun, &mut f.editor), Err("Give every parameter a value (NULL for none)"));
    f.type_text("2");
    f.run(Command::MenuRun);
    assert_eq!(f.sqls(), ["select * from o where id = 2"], "the statement runs with the value in its text");
    assert_eq!(f.results().statements[0].rows.len(), 1);
    f.run(Command::Run);
    let Some(Dialog::Prompt(p)) = f.sql.dialog() else { panic!() };
    assert_eq!(p.fields[0].value, "2", "the value typed last is offered");
    f.run(Command::Dismiss);

    f.run(Command::SaveSnippet);
    f.type_text("by id");
    f.run(Command::MenuRun);
    assert_eq!(f.sql.notice(), Some("Saved snippet by id"));
    f.caret(f.text().len());
    f.run(Command::Snippets);
    let (title, rows, _) = f.sql.pick(&f.editor).unwrap();
    assert_eq!((title.as_str(), rows[0].label.as_str()), ("Snippets", "by id"));
    f.run(Command::MenuRun);
    assert!(f.text().ends_with(";select * from o where id = :id"), "{}", f.text());

    f.open(&console.with_file_name("format.sql"), "select id,note from o where id>1 and note is not null");
    f.caret(0);
    f.run(Command::FormatSql);
    assert_eq!(f.text(), "SELECT id,\n    note\nFROM o\nWHERE id > 1\n  AND note IS NOT NULL");
    f.run(Command::ExplainPlan);
    f.settle(|s, _| s.dialog().is_some());
    assert!(matches!(f.sql.dialog(), Some(Dialog::Pages { title, pages, .. }) if title == "Query Plan" && pages[0].text.contains(" o ")), "{:?}", f.sql.dialog());
    f.run(Command::Dismiss);

    f.open(&console.with_file_name("big.sql"), "select n from big;");
    f.caret(0);
    f.run(Command::Run);
    assert!(f.shown().rows.more);
    f.run(Command::CountRows);
    assert_eq!(f.shown().total, Some(Ok(1200)));
    assert!(f.shown().summary().starts_with("500+ of 1200 rows"), "{}", f.shown().summary());
    f.run(Command::FetchAll);
    f.settle(|s, e| s.results(e).and_then(Results::shown).is_some_and(|s| !s.rows.more && !s.fetching));
    assert_eq!(f.shown().rows.len(), 1200);

    f.run(Command::SelectValue { row: 0, column: 0 });
    f.run(Command::ExtendTo { row: 1, column: 0 });
    f.run(Command::CopyAs);
    f.run(Command::MenuPick(4));
    assert_eq!(f.sql.take_clipboard().as_deref(), Some("| n |\n|---|\n| 1 |\n| 2 |\n"));
}

#[test]
fn find_selects_a_column_in_the_panel() {
    let mut f = fixture(&[("shop", SHOP)]);
    f.select_table("shop", "o");
    f.run(Command::FindObject);
    f.type_text("not");
    let (_, rows, _) = f.sql.pick(&f.editor).unwrap();
    assert_eq!(rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["o.note", "v.note"]);
    f.run(Command::MenuRun);
    assert_eq!((f.sql.dialog(), f.sql.area()), (None, Area::Panel));
    assert_eq!(f.sql.panel().selected_row().map(|r| r.id.as_str()), Some("shop/schema/o/note"));
}

#[test]
fn a_csv_imports_into_a_table_and_as_a_new_one_in_the_transaction() {
    let mut f = fixture(&[("shop", SHOP)]);
    let db = f.dir.path().join("shop.db");
    let csv = f.dir.path().join("more.csv");
    std::fs::write(&csv, "note,id,extra\n\"a, b\",10,x\n,11,y\n").unwrap();
    f.select_table("shop", "o");
    assert_eq!(f.sql.run(Command::ImportCsv, &mut f.editor), Err("The connection is read-only: Allow Writes… first, then import"));
    f.run(Command::AllowWrites);
    f.settle(|s, _| s.links.iter().any(|l| l.writes && l.catalog.is_some()));
    // Reopened, its schema was read again.
    f.select_table("shop", "o");
    f.run(Command::ImportCsv);
    f.type_text(&csv.display().to_string());
    let Some(Dialog::Prompt(p)) = f.sql.dialog() else { panic!() };
    assert_eq!(p.note, "Columns: note → note, id → id, extra (skipped)");
    f.run(Command::MenuRun);
    assert_eq!(f.sql.notice(), Some("Imported 2 rows into \"o\"; Commit or Rollback ends the transaction"));
    f.select_table("shop", "o");
    f.run(Command::ImportCsvTable);
    f.type_text(&csv.display().to_string());
    f.run(Command::PromptFocus(4));
    f.type_text("more");
    f.run(Command::MenuRun);
    f.settle(|s, _| !s.busy());
    f.sql.run(Command::Commit, &mut f.editor).unwrap();
    f.settle(|s, _| s.links.iter().all(|l| l.ending.is_none()));
    assert_eq!(read(&db, "select coalesce(note, 'NULL') from o where id >= 10 order by id"), ["Text(\"a, b\")", "Text(\"NULL\")"]);
    assert_eq!(read(&db, "select extra from more order by id"), ["Text(\"x\")", "Text(\"y\")"]);
}

#[test]
fn auto_commit_commits_each_run_and_apply() {
    let mut f = fixture(&[("shop", SHOP)]);
    let db = f.dir.path().join("shop.db");
    let list = std::fs::read_to_string(f.list()).unwrap().replace(".db\"\n", ".db\"\nauto_commit = true\n");
    std::fs::write(f.list(), list).unwrap();
    f.run(Command::Reload);
    let console = f.console("shop");
    f.open(&console, "update o set note = 'auto' where id = 1;");
    f.run(Command::AllowWrites);
    f.settle(|s, e| s.status(e).ends_with("writes allowed"));
    f.caret(0);
    f.run(Command::Run);
    f.settle(|s, _| s.links.iter().all(|l| l.ending.is_none() && l.tx == Tx::None));
    assert_eq!(read(&db, "select note from o where id = 1"), ["Text(\"auto\")"]);
}

/// A result's first chart plots what it measures: not its table's key and references, nor, in a join no table
/// describes, the columns named as ids. A result with nothing else plots them.
#[test]
fn a_first_chart_leaves_out_the_columns_that_name_rows() {
    for (sql, plotted) in [
        ("select note, id, c_id, total from o", vec!["total"]),
        ("select o.note, o.id, o.c_id, o.total, o.id as customerId, o.total as PAID from o join c on c.id = o.c_id", vec!["total", "PAID"]),
        ("select note, id, c_id from o", vec!["id", "c_id"]),
    ] {
        let mut f = fixture(&[("a", SHOP)]);
        let console = f.console("a");
        f.open(&console, sql);
        f.run(Command::Run);
        f.sql.run(Command::ShowChart, &mut f.editor).unwrap();
        let s = f.results().shown().unwrap();
        let chart = s.chart.as_ref().unwrap();
        assert_eq!(chart.ys.iter().map(|&y| s.rows.columns()[y].name.as_str()).collect::<Vec<_>>(), plotted, "{sql}");
    }
}
