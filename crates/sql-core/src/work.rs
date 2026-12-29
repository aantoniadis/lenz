//! Tables as tables: table views opened from the Database panel, tables described for Object Details and Generate
//! SQL, results whose rows edit their table (typing, NULL, deleting, Apply by primary key), foreign keys followed,
//! whole results counted and fetched, query plans, and the value viewer.
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};

use code_core::session::Command as Code;

use crate::{
    Area, Command, Dialog, Editor, Event, Page, Prompt, PromptField, PromptKind, Ready, Results, RunKind, Sql, Tx, Viewer, active_file, connections::Connection, export,
    highlight::Lang,
    is_sql, meta::{self, TableInfo, TableRef}, result::{Value, ViewMode}, table, RUNNING, EXPORTING,
};
use code_core::session::Session;

/// A table described, or being described, on a link.
#[derive(Clone, Debug)]
pub(crate) enum Described {
    Loading,
    Ready(Arc<TableInfo>),
    Missing,
}

/// What a read on its way is for.
#[derive(Clone, Debug)]
pub(crate) enum Reading {
    /// A table's description; `then` what to do with it.
    Info { link: u64, table: TableRef, then: Then },
    /// The row count of a result.
    Count { statement: u64 },
    /// A statement's query plan.
    Explain { kind: crate::connections::Kind },
    /// The server's sessions.
    Sessions { link: u64 },
    /// A session's query cancelled or the session ended; the list read again after.
    SessionAction { link: u64 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// The results that read the table become editable.
    Nothing,
    Details,
    Generate(table::Generate),
    /// One of the tables of the schema diagram on its way.
    Diagram,
}

/// One statement Apply sends: a row's new values, its deletion, or a new row.
#[derive(Clone, Debug)]
pub(crate) struct Change {
    row: usize,
    cells: Vec<(usize, Value)>,
    delete: bool,
    /// A row to insert: its values, by result column.
    insert: Option<Vec<Value>>,
    sql: String,
}

/// A schema diagram being read: the link, the tables still to describe, and those described.
pub(crate) struct Diagramming {
    pub(crate) link: u64,
    pub(crate) waiting: usize,
    pub(crate) tables: Vec<Arc<TableInfo>>,
    pub(crate) title: String,
}

/// A side of a data compare: its link, its export, the file written, how it went (rows or why not) and its
/// connection's name.
pub(crate) type Side = (u64, u64, PathBuf, Option<Result<usize, String>>, String);

/// Compare Data on its way: each side's link, export number, file and whether it is written.
pub(crate) struct DataCompare {
    pub(crate) sides: Vec<Side>,
}

/// The most tables a schema diagram describes.
pub const DIAGRAM_TABLES: usize = 60;

/// Edits being applied, a statement at a time.
pub(crate) struct Applying {
    link: u64,
    file: PathBuf,
    statement: u64,
    table: String,
    queue: VecDeque<Change>,
    sent: Option<(u64, Change)>,
    applied: usize,
    /// Rows the table no longer had as fetched: their edits stay staged.
    missed: usize,
    removed: BTreeSet<usize>,
}

pub(crate) const NO_PANEL_TABLE: &str = "Select a table or view in the Database panel first";
pub(crate) const NO_RESULT: &str = "No result is shown";
pub(crate) const APPLYING: &str = "Edits are being applied";
pub(crate) const NOT_DESCRIBED: &str = "Its table could not be described: a temporary table, or no access to the catalog";
const NO_EDITS: &str = "This result has no edits";
pub(crate) const NOT_A_SERVER: &str = "Only a PostgreSQL connection lists its sessions";
const NO_REFERENCE: &str = "This column references no table";

/// A table view's file name for `table`: its parts, joined by dots, safe as one file name.
fn view_file(table: &TableRef) -> String {
    let name: String = table.parts.join(".").chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | ' ') { c } else { '_' }).collect();
    format!("{}.sql", name.trim_start_matches('.'))
}

/// Whether `path` is a table view's file.
pub(crate) fn is_table_view(path: &Path) -> bool { path.parent().and_then(Path::file_name).is_some_and(|n| n == ".tables") }

impl Sql {
    /// The table or view selected in the Database panel: its connection, name and whether it is a view.
    pub(crate) fn panel_table(&self) -> Option<(&Connection, TableRef, bool)> {
        let row = self.panel.selected_row().filter(|_| self.panel.shown)?;
        let (name, view) = match &row.item { crate::panel::Item::Relation(n) => (n, false), crate::panel::Item::View(n) => (n, true), _ => return None };
        let c = self.connections.iter().find(|c| c.id == row.connection)?;
        Some((c, TableRef::of_catalog(c.kind, name)?, view))
    }

    /// Whether a table view of connection `c` can open and run now.
    fn table_view_ready(&self, c: &Connection) -> Ready {
        if self.run.is_some() { return Err(RUNNING); }
        if self.exporting.is_some() { return Err(EXPORTING); }
        if self.failed.contains_key(&c.id) { return Err(crate::NOT_OPENED); }
        Ok(())
    }

    /// The table Object Details describes: the panel's selected one while the panel has the keys, else the shown
    /// result's, else the panel's; with its link.
    fn details_target(&self, editor: &Session) -> Result<(u64, TableRef), &'static str> {
        let panel = || self.panel_table().and_then(|(c, t, _)| Some((self.links.iter().find(|l| l.connection.id == c.id)?.serial, t)));
        let shown = || {
            let s = self.results(editor).and_then(Results::shown)?;
            Some((self.result_link(editor)?.serial, s.source.as_ref()?.table.clone()))
        };
        if self.area == Area::Panel { return panel().ok_or(NO_PANEL_TABLE); }
        shown().or_else(panel).ok_or("Select a table in the Database panel, or show a result of one table")
    }

    /// The shown result's cursor cell, as its fetched row and column, if it can be typed in; else why not.
    fn cell_ready(&self, editor: &Session) -> Result<(usize, usize), &'static str> {
        let s = self.results(editor).and_then(Results::shown).ok_or(NO_RESULT)?;
        if self.applying.is_some() { return Err(APPLYING); }
        let e = s.edit.as_ref().ok_or(s.read_only().unwrap_or(table::NO_SOURCE))?;
        let (row, column) = s.cursor;
        let index = *s.order.get(row).ok_or("No value is selected")?;
        e.column_ready(column)?;
        Ok((index, column))
    }

    /// Whether the shown result's edits can be applied now, else why not.
    fn apply_ready(&self, editor: &Session) -> Ready {
        let s = self.results(editor).and_then(Results::shown).ok_or(NO_RESULT)?;
        if s.edits.is_empty() && s.edits.typing.is_none() { return Err(NO_EDITS); }
        if self.applying.is_some() { return Err(APPLYING); }
        if self.run.is_some() { return Err(RUNNING); }
        if self.importing.is_some() { return Err(crate::tools::IMPORTING); }
        let link = self.result_link(editor).ok_or("The result's connection is closed: run it again")?;
        if !link.writes { return Err("The connection is read-only: Allow Writes… first, then Apply"); }
        if link.tx == Tx::Aborted { return Err(crate::ABORTED); }
        if link.ending.is_some() { return Err("A Commit or Rollback is on its way"); }
        Ok(())
    }

    /// The text field's statement at the caret, or the selection: its text, for Explain, Format and Save as Snippet.
    pub(crate) fn caret_statement(&self, editor: &Session) -> Option<(std::ops::Range<usize>, String)> {
        let state = editor.state();
        let view = state.active().and_then(|t| state.view(t.id()))?;
        let snapshot = view.snapshot();
        let text = snapshot.copy_range(0..snapshot.len_bytes())?;
        if let Some(r) = crate::selection(editor) { return Some((r.clone(), text.get(r)?.to_owned())); }
        let kind = active_file(editor).and_then(|f| self.connection_of(&f)).map_or(crate::connections::Kind::Sqlite, |c| c.kind);
        let caret = state.selection().map_or(0, |s| s.head);
        let range = crate::at_caret(&crate::split::statements(&text, kind), caret)?;
        Some((range.clone(), text.get(range)?.to_owned()))
    }

    pub(crate) fn work_ready(&self, command: &Command, editor: &Session) -> Ready {
        let shown = self.results(editor).and_then(Results::shown);
        match command {
            Command::OpenTable => self.panel_table().ok_or(NO_PANEL_TABLE).and_then(|(c, ..)| self.table_view_ready(c)),
            Command::ObjectDetails => self.details_target(editor).map(|_| ()),
            Command::GenerateSql(g) => {
                let (c, _, view) = self.panel_table().ok_or(NO_PANEL_TABLE)?;
                if view && matches!(g, table::Generate::Insert | table::Generate::Update | table::Generate::Delete) { return Err(table::A_VIEW); }
                match self.links.iter().find(|l| l.connection.id == c.id) {
                    Some(l) if l.catalog.is_some() => Ok(()),
                    _ => Err(self.not_open(&c.id).unwrap_or("Still connecting")),
                }
            }
            Command::FollowReference => {
                let s = shown.ok_or(NO_RESULT)?;
                let e = s.edit.as_ref().ok_or(s.read_only().unwrap_or(table::NO_SOURCE))?;
                let (row, column) = s.cursor;
                let values = s.order.get(row).and_then(|&r| s.rows.rows().get(r)).ok_or("No value is selected")?;
                e.reference(column, values).ok_or(NO_REFERENCE)?;
                let c = self.result_link(editor).map(|l| &l.connection).ok_or("The result's connection is closed: run it again")?;
                self.table_view_ready(c)
            }
            Command::EditCell => self.cell_ready(editor).map(|_| ()),
            Command::CommitCell | Command::CancelCell => shown.filter(|s| s.edits.typing.is_some()).map(|_| ()).ok_or("No value is being typed"),
            Command::SetNull => {
                let (_, column) = self.cell_ready(editor)?;
                let s = shown.ok_or(NO_RESULT)?;
                let not_null = s.edit.as_ref().and_then(|e| e.info.columns.get(e.columns.get(column).copied().flatten()?)).is_some_and(|c| c.not_null);
                if not_null { Err("The column does not take NULL") } else { Ok(()) }
            }
            Command::DeleteRows => {
                let s = shown.ok_or(NO_RESULT)?;
                if self.applying.is_some() { return Err(APPLYING); }
                s.edit.as_ref().ok_or(s.read_only().unwrap_or(table::NO_SOURCE))?.key.as_ref().map_err(|e| *e)?;
                if s.order.is_empty() { Err("No rows to delete") } else { Ok(()) }
            }
            Command::RevertEdits => {
                let s = shown.ok_or(NO_RESULT)?;
                let (rows, columns) = s.selection();
                let any = rows.filter_map(|r| s.order.get(r)).any(|&r| s.edits.deleted.contains(&r) || columns.clone().any(|c| s.edits.cells.contains_key(&(r, c))));
                if any { Ok(()) } else { Err("The selection has no edits") }
            }
            Command::ApplyEdits => self.apply_ready(editor),
            Command::DiscardEdits => shown.filter(|s| !s.edits.is_empty() || s.edits.typing.is_some()).map(|_| ()).ok_or(NO_EDITS),
            Command::CountRows => {
                let s = shown.filter(|s| !s.rows.columns().is_empty()).ok_or("No result to count")?;
                if let Some(why) = s.unlinked() { return Err(why); }
                if !export::plain_read(&s.sql) { return Err("Only a plain read (SELECT, VALUES) is counted"); }
                if self.reads.values().any(|r| matches!(r, Reading::Count { statement } if *statement == s.id)) { return Err("Counting…"); }
                match self.result_link(editor) {
                    Some(l) if l.catalog.is_some() => Ok(()),
                    _ => Err("The result's connection is closed: run it again"),
                }
            }
            Command::FetchAll if shown.is_some_and(|s| s.fetch_all) => Err("Fetching every row…"),
            Command::FetchAll => self.ready(&Command::FetchMore, editor),
            Command::CopyAs => self.ready(&Command::Copy, editor),
            Command::ExplainPlan => {
                self.runnable(editor)?;
                self.caret_statement(editor).filter(|(_, sql)| !sql.trim().is_empty()).map(|_| ()).ok_or("No statement here to explain")
            }
            Command::FormatSql | Command::SaveSnippet => {
                let file = active_file(editor).filter(|f| is_sql(f)).ok_or(crate::NO_FILE)?;
                let _ = file;
                if *command == Command::FormatSql && let Some(why) = editor.state().active().and_then(|t| editor.state().view(t.id())).and_then(|v| v.edit_disabled()) { return Err(why); }
                self.caret_statement(editor).filter(|(_, sql)| !sql.trim().is_empty()).map(|_| ()).ok_or("No statement here")
            }
            Command::Snippets => editor.state().active().and_then(|t| editor.state().view(t.id())).ok_or(crate::NO_FILE)
                .and_then(|v| v.edit_disabled().map_or(Ok(()), Err)),
            Command::FindObject => Ok(()),
            Command::ImportCsv | Command::ImportCsvTable => self.import_ready(command, editor),
            Command::InsertRow => {
                let s = shown.ok_or(NO_RESULT)?;
                if self.applying.is_some() { return Err(APPLYING); }
                let e = s.edit.as_ref().ok_or(s.read_only().unwrap_or(table::NO_SOURCE))?;
                if e.info.view { return Err(table::A_VIEW); }
                if e.columns.iter().any(Option::is_none) { return Err("The result has computed columns: open the table to add rows"); }
                Ok(())
            }
            Command::DuplicateRow => {
                self.work_ready(&Command::InsertRow, editor)?;
                let s = shown.ok_or(NO_RESULT)?;
                s.order.get(s.cursor.0).map(|_| ()).ok_or("No row is selected")
            }
            Command::PreviewChanges => shown.filter(|s| !s.edits.is_empty()).map(|_| ()).ok_or(NO_EDITS),
            Command::FilterColumn | Command::FilterByValue => {
                let s = shown.filter(|s| !s.rows.columns().is_empty()).ok_or("No result to filter")?;
                if *command == Command::FilterByValue && s.order.get(s.cursor.0).is_none_or(|&r| s.diff.is_none() && r >= s.rows.len()) { return Err("No fetched value is selected"); }
                Ok(())
            }
            Command::ClearColumnFilters => shown.filter(|s| !s.view.columns.is_empty() || s.view.only.is_some()).map(|_| ()).ok_or("No column is filtered"),
            Command::Sessions => {
                let c = self.target(editor).ok_or("Select a connection in the Database panel first")?;
                if c.kind != crate::connections::Kind::Postgresql { return Err(NOT_A_SERVER); }
                match self.links.iter().find(|l| l.connection.id == c.id) {
                    Some(l) if l.catalog.is_some() => Ok(()),
                    Some(_) => Err("Still connecting"),
                    None => Err("Open the connection first: expand its Schema or open a console"),
                }
            }
            Command::CompareData => {
                let (c, _, _) = self.panel_table().ok_or(NO_PANEL_TABLE)?;
                if self.connections.iter().all(|o| o.id == c.id) { return Err("Add another connection to compare with"); }
                if self.data_compare.is_some() { return Err("A data compare is on its way"); }
                Ok(())
            }
            Command::SchemaDiagram => {
                let c = self.target(editor).ok_or("Select a connection in the Database panel first")?;
                match self.links.iter().find(|l| l.connection.id == c.id) {
                    Some(l) if l.catalog.as_ref().is_some_and(|c| !c.relations.is_empty()) => if self.diagramming.is_some() { Err("A diagram is being read") } else { Ok(()) },
                    Some(l) if l.catalog.is_some() => Err("The schema has no tables"),
                    _ => Err("Expand the connection's Schema first, to read it"),
                }
            }
            _ => Err("Not a table command"),
        }
    }

    pub(crate) fn work_apply(&mut self, command: Command, editor: &mut dyn Editor) {
        match command {
            Command::OpenTable => {
                let Some((c, table, _)) = self.panel_table().map(|(c, t, v)| (c.id.clone(), t, v)) else { return };
                self.open_table_view(&c, &table, None, editor);
            }
            Command::ObjectDetails => if let Ok((link, table)) = self.details_target(editor.session()) { self.describe(link, table, Then::Details); },
            Command::GenerateSql(g) => {
                let Some((link, table)) = self.panel_table().and_then(|(c, t, _)| Some((self.links.iter().find(|l| l.connection.id == c.id)?.serial, t))) else { return };
                self.describe(link, table, Then::Generate(g));
            }
            Command::FollowReference => {
                let session = editor.session();
                let Some(s) = self.results(session).and_then(Results::shown) else { return };
                let (row, column) = s.cursor;
                let Some((target, sql)) = s.edit.as_ref().zip(s.order.get(row).and_then(|&r| s.rows.rows().get(r))).and_then(|(e, values)| e.reference(column, values)) else { return };
                let Some(c) = self.result_link(session).map(|l| l.connection.clone()) else { return };
                let Some(table) = table::source_of(&format!("SELECT * FROM {target}"), c.kind).map(|s| s.table) else { return };
                self.open_table_view(&c.id, &table, Some(format!("{sql};")), editor);
            }
            Command::EditCell => {
                let Ok((index, column)) = self.cell_ready(editor.session()) else { return };
                self.area = Area::Results;
                self.field_cursor = None;
                self.with_shown(editor.session(), |s| {
                    let text = match s.shown_value(index, column) { Some(Value::Null) | None => String::new(), Some(v) => export::text(v) };
                    s.edits.typing = Some((index, column, text));
                });
            }
            Command::CommitCell => self.with_shown(editor.session(), commit_typing),
            Command::CancelCell => self.with_shown(editor.session(), |s| s.edits.typing = None),
            Command::SetNull => self.with_shown(editor.session(), |s| {
                let (rows, columns) = s.selection();
                for r in rows.filter_map(|r| s.order.get(r).copied()).collect::<Vec<_>>() {
                    for c in columns.clone() {
                        if s.edit.as_ref().is_none_or(|e| e.column_ready(c).is_err()) { continue; }
                        stage(s, r, c, Value::Null);
                    }
                }
            }),
            Command::DeleteRows => self.with_shown(editor.session(), |s| {
                let (rows, _) = s.selection();
                let rows: Vec<usize> = rows.filter_map(|r| s.order.get(r).copied()).collect();
                // A row not inserted yet simply goes.
                let len = s.rows.len();
                let mut added: Vec<usize> = rows.iter().filter_map(|r| r.checked_sub(len)).collect();
                added.sort_unstable();
                for i in added.into_iter().rev() { if i < s.edits.added.len() { s.edits.added.remove(i); } }
                let fetched: Vec<usize> = rows.into_iter().filter(|r| *r < len).collect();
                let all = fetched.iter().all(|r| s.edits.deleted.contains(r));
                for r in fetched { if all { s.edits.deleted.remove(&r); } else { s.edits.deleted.insert(r); } }
                s.anchor = None;
                s.reorder();
            }),
            Command::RevertEdits => self.with_shown(editor.session(), |s| {
                let (rows, columns) = s.selection();
                let len = s.rows.len();
                let rows: Vec<usize> = rows.filter_map(|r| s.order.get(r).copied()).collect();
                let mut added: Vec<usize> = rows.iter().filter_map(|r| r.checked_sub(len)).collect();
                added.sort_unstable();
                for i in added.into_iter().rev() { if i < s.edits.added.len() { s.edits.added.remove(i); } }
                for r in rows.into_iter().filter(|r| *r < len) {
                    s.edits.deleted.remove(&r);
                    for c in columns.clone() { s.edits.cells.remove(&(r, c)); }
                }
                s.anchor = None;
                s.reorder();
            }),
            Command::DiscardEdits => self.with_shown(editor.session(), |s| s.edits = table::Edits::default()),
            Command::ApplyEdits => {
                self.with_shown(editor.session(), commit_typing);
                let production = self.result_link(editor.session()).is_some_and(|l| l.connection.production);
                if production {
                    let (name, n) = (self.result_link(editor.session()).map_or(String::new(), |l| l.connection.name.clone()),
                        self.results(editor.session()).and_then(Results::shown).map_or(0, |s| s.edits.count()));
                    self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::ConfirmApply, title: format!("Apply to {name}?"),
                        note: format!("{name} is tagged Production. Apply changes {n} {}.", if n == 1 { "row" } else { "rows" }), fields: Vec::new(), focus: 0, submit: "Apply" }));
                } else {
                    self.start_apply(editor.session());
                }
            }
            Command::CountRows => {
                let session = editor.session();
                let (Some(s), Some(link)) = (self.results(session).and_then(Results::shown), self.result_link(session)) else { return };
                let (statement, sql, serial) = (s.id, s.sql.trim().trim_end_matches(';').to_owned(), link.serial);
                self.serial += 1;
                let id = self.serial;
                if let Some(link) = self.links.iter().find(|l| l.serial == serial) { link.db.read(id, vec![format!("SELECT count(*) FROM ({sql}) AS lenz_count")]); }
                self.reads.insert(id, Reading::Count { statement });
                self.notice = Some("Counting rows…".into());
            }
            Command::FetchAll => {
                self.with_shown(editor.session(), |s| s.fetch_all = true);
                let fetching = self.results(editor.session()).and_then(Results::shown).is_some_and(|s| s.fetching);
                if !fetching && self.ready(&Command::FetchMore, editor.session()).is_ok() { self.apply(Command::FetchMore, editor); }
            }
            Command::ValueMode => self.cycle_viewer(),
            Command::CopyValue => {
                if let Some(Dialog::Value { text, cell: Some(v), .. }) = &self.dialog {
                    let raw = self.viewed_value(v).map_or_else(|| text.clone(), |value| value.viewed(ViewMode::Text));
                    self.clipboard = Some(raw);
                    self.notice = Some("Copied the value".into());
                }
            }
            Command::EditValue => {
                let Some(Dialog::Value { cell: Some(v), .. }) = self.dialog.take() else { return };
                let text = self.viewed_value(&v).map_or(String::new(), |value| if *value == Value::Null { String::new() } else { export::text(value) });
                self.area = Area::Results;
                self.field_cursor = None;
                self.with_shown(editor.session(), |s| s.edits.typing = Some((v.row, v.column, text)));
            }
            Command::ExplainPlan => {
                let session = editor.session();
                let (Some((_, sql)), Some(link)) = (self.caret_statement(session), self.active_link(session)) else { return };
                let (kind, serial) = (link.connection.kind, link.serial);
                self.serial += 1;
                let id = self.serial;
                if let Some(link) = self.links.iter().find(|l| l.serial == serial) { link.db.read(id, vec![meta::explain_query(kind, &sql)]); }
                self.reads.insert(id, Reading::Explain { kind });
                self.notice = Some("Explaining…".into());
            }
            Command::FormatSql => self.format_sql(editor),
            Command::SaveSnippet => self.ask_snippet_name(editor.session()),
            Command::Snippets => self.dialog = Some(Dialog::Pick(crate::Pick { kind: crate::PickKind::Snippets, selected: 0, filter: String::new() })),
            Command::DeleteSnippet => self.delete_snippet(),
            Command::FindObject => self.dialog = Some(Dialog::Pick(crate::Pick { kind: crate::PickKind::Objects, selected: 0, filter: String::new() })),
            Command::CopyAs => self.dialog = Some(Dialog::Pick(crate::Pick { kind: crate::PickKind::CopyAs, selected: 0, filter: String::new() })),
            Command::ImportCsv | Command::ImportCsvTable => self.ask_import(command, editor.session()),
            Command::InsertRow | Command::DuplicateRow => {
                let session = editor.session();
                let Some(s) = self.results(session).and_then(Results::shown) else { return };
                let width = s.rows.columns().len();
                let values: Vec<Value> = if command == Command::DuplicateRow {
                    let Some(&row) = s.order.get(s.cursor.0) else { return };
                    // The copy leaves the key to be typed: a duplicate key would be refused.
                    let key: Vec<usize> = s.edit.as_ref().and_then(|e| e.key.clone().ok()).unwrap_or_default();
                    (0..width).map(|c| if key.contains(&c) { Value::Null } else { s.shown_value(row, c).cloned().unwrap_or(Value::Null) }).collect()
                } else { vec![Value::Null; width] };
                self.area = Area::Results;
                self.field_cursor = None;
                self.with_shown(session, |s| {
                    s.edits.added.push(values);
                    s.reorder();
                    let row = s.order.len() - 1;
                    (s.cursor, s.anchor) = ((row, 0), None);
                    // The first column takes the typing at once.
                    let index = s.rows.len() + s.edits.added.len() - 1;
                    let text = match s.shown_value(index, 0) { Some(Value::Null) | None => String::new(), Some(v) => export::text(v) };
                    s.edits.typing = Some((index, 0, text));
                });
            }
            Command::PreviewChanges => {
                let session = editor.session();
                let Some(s) = self.results(session).and_then(Results::shown) else { return };
                let (changes, skipped) = changes(s);
                let mut text = changes.iter().map(|c| format!("{};", c.sql)).collect::<Vec<_>>().join("\n");
                if skipped > 0 { text.push_str(&format!("\n\n-- {skipped} edits cannot be written: their rows have no key value")); }
                let title = format!("Pending Changes · {}", s.edits.count());
                self.dialog = Some(Dialog::Pages { title, pages: vec![Page { label: "SQL".into(), text, lang: Lang::Sql }], page: 0 });
            }
            Command::FilterColumn => {
                let session = editor.session();
                let Some(s) = self.results(session).and_then(Results::shown) else { return };
                let column = s.cursor.1;
                let name = s.rows.columns().get(column).map_or(String::new(), |c| c.name.clone());
                let value = s.view.columns.get(&column).cloned().unwrap_or_default();
                self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::ColumnFilter { statement: s.id, column }, title: format!("Filter {name}"),
                    note: "Rows whose value holds this text (case ignored); =text for exactly it, NULL for NULL; empty shows every row.".into(),
                    fields: vec![PromptField { label: "Holds".into(), value, choices: Vec::new() }], focus: 0, submit: "Filter" }));
            }
            Command::FilterByValue => self.with_shown(editor.session(), |s| {
                let (row, column) = s.cursor;
                let Some(&r) = s.order.get(row) else { return };
                let filter = match s.shown_value(r, column) { Some(Value::Null) | None => "NULL".to_owned(), Some(v) => format!("={}", v.display()) };
                s.view.columns.insert(column, filter);
                (s.cursor.0, s.anchor) = (0, None);
                s.reorder();
            }),
            Command::ClearColumnFilters => self.with_shown(editor.session(), |s| { s.view.columns.clear(); s.view.only = None; s.anchor = None; s.reorder(); }),
            Command::Sessions => {
                let Some(link) = self.target(editor.session()).and_then(|c| self.links.iter().find(|l| l.connection.id == c.id)).map(|l| l.serial) else { return };
                self.read_sessions(link);
                self.dialog = Some(Dialog::Pick(crate::Pick { kind: crate::PickKind::Sessions, selected: 0, filter: String::new() }));
            }
            Command::CancelSession | Command::TerminateSession => self.session_action(command == Command::TerminateSession),
            Command::CompareData => self.dialog = Some(Dialog::Pick(crate::Pick { kind: crate::PickKind::CompareData, selected: 0, filter: String::new() })),
            Command::SchemaDiagram => self.start_diagram(editor.session()),
            _ => {}
        }
    }

    /// Opens connection `id`'s table view of `table`: its file in the connection's `.tables` folder, with `sql`
    /// (a SELECT of every row by default) when it is not open yet or `sql` is given, then runs it once loaded.
    pub(crate) fn open_table_view(&mut self, id: &str, table: &TableRef, sql: Option<String>, editor: &mut dyn Editor) {
        let path = self.consoles.join(id).join(".tables").join(view_file(table));
        let state = editor.session().state();
        let open = state.tabs().iter().find(|t| t.source() == path.as_path()).map(|t| t.id());
        match (open, sql) {
            (Some(_), None) => {}
            (Some(tab), Some(sql)) => {
                let Some(snapshot) = state.view(tab).map(|v| v.snapshot()) else { return };
                let edit = code_core::text::TextEdit { range: 0..snapshot.len_bytes(), text: format!("{sql}\n").into() };
                editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![edit], kind: code_core::text::EditKind::Replace });
            }
            (None, sql) => {
                let text = sql.unwrap_or_else(|| table::select(&table.sql, None, None));
                let written = path.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&path, format!("{text}\n")));
                if let Err(e) = written { self.notice = Some(format!("Cannot open the table view: {}: {e}", path.display())); return; }
            }
        }
        editor.dispatch(Code::OpenRetained(path.clone()));
        self.open(id);
        self.pending_run = Some(path);
        self.area = Area::Editor;
        self.notice = Some(format!("Opening {}…", table.sql));
    }

    /// Runs the table view waiting for its file, once it is the active file and loaded and its connection open.
    pub(crate) fn run_pending(&mut self, editor: &Session) {
        let Some(path) = self.pending_run.clone() else { return };
        let state = editor.state();
        let Some(tab) = state.tabs().iter().find(|t| t.source() == path.as_path()) else { self.pending_run = None; return };
        if state.active().map(|t| t.id()) != Some(tab.id()) || !tab.loaded() { return; }
        match self.runnable(editor) {
            Ok(()) => {
                self.pending_run = None;
                self.start(RunKind::File, editor);
                self.area = Area::Results;
            }
            Err("Still connecting") => {}
            Err(why) => { self.pending_run = None; self.notice = Some(why.into()); }
        }
    }

    /// A table view's Sort, while its result has rows left to fetch: its ORDER BY changes and it runs again, so the
    /// order is the whole table's. Returns whether it did.
    pub(crate) fn sort_on_server(&mut self, column: usize, editor: &mut dyn Editor) -> bool {
        let session = editor.session();
        let Some(file) = active_file(session).filter(|f| is_table_view(f)) else { return false };
        let Some(s) = self.results(session).and_then(Results::shown).filter(|s| s.rows.more && s.source.is_some()) else { return false };
        if self.runnable(session).is_err() { return false; }
        let Some(kind) = self.connection_of(&file).map(|c| c.kind) else { return false };
        let next = match s.view.sort { Some((c, true)) if c == column => Some(false), Some((c, false)) if c == column => None, _ => Some(true) };
        let Some(name) = s.rows.columns().get(column).map(|c| c.name.clone()) else { return false };
        let Some(sql) = table::reorder(&s.sql, kind, next.map(|asc| (name.as_str(), asc))) else { return false };
        let state = session.state();
        let Some((tab, snapshot)) = state.active().and_then(|t| Some((t.id(), state.view(t.id())?.snapshot()))) else { return false };
        let edit = code_core::text::TextEdit { range: 0..snapshot.len_bytes(), text: format!("{sql}\n").into() };
        editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![edit], kind: code_core::text::EditKind::Replace });
        self.next_sort = next.map(|asc| (file, column, asc));
        self.start(RunKind::File, editor.session());
        true
    }

    /// Describes `table` on link `link`, then does `then` with it; a description already read is used at once.
    pub(crate) fn describe(&mut self, link: u64, table: TableRef, then: Then) {
        let Some(l) = self.links.iter_mut().find(|l| l.serial == link) else { return };
        match l.tables.get(&table.sql) {
            Some(Described::Ready(info)) => {
                let info = info.clone();
                self.described(link, &table, Some(info), then);
                return;
            }
            Some(Described::Loading | Described::Missing) if then == Then::Nothing => return,
            _ => {}
        }
        self.serial += 1;
        let id = self.serial;
        l.tables.insert(table.sql.clone(), Described::Loading);
        l.db.read(id, meta::queries(l.connection.kind, &table));
        self.reads.insert(id, Reading::Info { link, table, then });
        if then != Then::Nothing { self.notice = Some("Reading the table's description…".into()); }
    }

    /// Statement `statement`'s first page arrived on link index `at`: its table is described, to edit it.
    pub(crate) fn describe_result(&mut self, at: usize, statement: u64) {
        let serial = self.links[at].serial;
        let Some(table) = self.find(statement).and_then(|s| s.source.as_ref().map(|src| src.table.clone())) else { return };
        self.describe(serial, table, Then::Nothing);
    }

    /// A description arrived (`None`: the table could not be described): the results reading it learn their
    /// editability, and `then` happens.
    fn described(&mut self, link: u64, table: &TableRef, info: Option<Arc<TableInfo>>, then: Then) {
        let Some(l) = self.links.iter().find(|l| l.serial == link) else { return };
        let name = l.connection.name.clone();
        for s in self.results.values_mut().filter(|r| r.connection == name).flat_map(|r| r.statements.iter_mut()) {
            let Some(source) = s.source.as_ref().filter(|src| src.table.sql == table.sql) else { continue };
            if s.edit.is_some() || s.earlier || s.rows.columns().is_empty() { continue; }
            match &info {
                Some(info) => match table::Editable::new(source, info.clone(), s.rows.columns()) {
                    Some(e) => s.edit = Some(e),
                    None => s.edit_error = Some(table::NO_SOURCE),
                },
                None => s.edit_error = Some(NOT_DESCRIBED),
            }
        }
        let Some(info) = info else {
            if then == Then::Diagram { return self.diagram_table(link, None); }
            if then != Then::Nothing { self.notice = Some(format!("Cannot describe {}: {NOT_DESCRIBED}", table.sql)); }
            return;
        };
        self.panel_dirty = true;
        match then {
            Then::Nothing => {}
            Then::Details => {
                let title = format!("{} {}", if info.view { "View" } else { "Table" }, table.sql);
                let pages = info.pages().into_iter().map(|(label, text, lang)| Page { label, text, lang }).collect();
                if self.dialog.is_none() { self.dialog = Some(Dialog::Pages { title, pages, page: 0 }); self.notice = None; }
            }
            Then::Diagram => self.diagram_table(link, Some(info)),
            Then::Generate(g) => {
                let id = self.links.iter().find(|l| l.serial == link).map(|l| l.connection.id.clone()).unwrap_or_default();
                self.insert = Some((id, g.sql(&info)));
            }
        }
    }

    /// A read on its way arrived.
    pub(crate) fn read_done(&mut self, _connection: u64, request: u64, tables: Result<Vec<crate::db::Table>, String>) {
        let Some(reading) = self.reads.remove(&request) else { return };
        match reading {
            Reading::Info { link, table, then } => {
                let info = tables.as_ref().ok().and_then(|t| meta::parse(&table, t)).map(Arc::new);
                if let Some(l) = self.links.iter_mut().find(|l| l.serial == link) {
                    l.tables.insert(table.sql.clone(), info.clone().map_or(Described::Missing, Described::Ready));
                }
                if let (Err(e), true) = (&tables, then != Then::Nothing) { self.notice = Some(format!("Cannot describe {}: {e}", table.sql)); }
                if tables.is_ok() || matches!(then, Then::Nothing | Then::Diagram) { self.described(link, &table, info, then); }
            }
            Reading::Count { statement } => {
                let total = tables.and_then(|t| t.first().and_then(|rows| rows.first()).and_then(|row| row.first()).cloned().flatten()
                    .and_then(|n| n.trim().parse::<u64>().ok()).ok_or_else(|| "no count".to_owned()));
                self.notice = Some(match &total { Ok(n) => format!("{n} rows in the whole result"), Err(e) => format!("Cannot count the rows: {e}") });
                if let Some(s) = self.find(statement) { s.total = Some(total); }
            }
            Reading::Explain { kind } => match tables {
                Ok(t) => {
                    let text = t.first().map(|rows| meta::plan(kind, rows)).unwrap_or_default();
                    if self.dialog.is_none() { self.dialog = Some(Dialog::Pages { title: "Query Plan".into(), pages: vec![Page { label: "Plan".into(), text, lang: Lang::Plain }], page: 0 }); }
                    self.notice = None;
                }
                Err(e) => self.notice = Some(format!("Cannot explain: {e}")),
            },
            Reading::Sessions { link } => match tables {
                Ok(t) => self.sessions = Some((link, t.into_iter().next().unwrap_or_default())),
                Err(e) => { self.sessions = None; self.notice = Some(format!("Cannot list the sessions: {e}")); }
            },
            Reading::SessionAction { link } => {
                self.notice = Some(match tables { Ok(_) => "Done".to_owned(), Err(e) => format!("Refused: {e}") });
                self.read_sessions(link);
            }
        }
    }

    /// The next page of `statement` on link index `at` (Fetch All).
    pub(crate) fn fetch_next(&mut self, at: usize, statement: u64) {
        self.serial += 1;
        let fetch = self.serial;
        let Some(s) = self.find(statement) else { return };
        if !s.rows.more || s.fetching { return; }
        (s.fetching, s.fetch) = (true, fetch);
        self.links[at].db.fetch(statement, fetch);
    }

    /// Starts sending the shown result's edits: each changed row's UPDATE, then each deleted row's DELETE, by key.
    fn start_apply(&mut self, editor: &Session) {
        let Some(file) = active_file(editor) else { return };
        let Some(link) = self.result_link(editor).map(|l| l.serial) else { return };
        let Some(s) = self.results(editor).and_then(Results::shown) else { return };
        let Some(e) = &s.edit else { return };
        let queue: VecDeque<Change> = changes(s).0.into();
        let table = e.info.table.as_ref().map_or(String::new(), |t| t.sql.clone());
        self.applying = Some(Applying { link, file, statement: s.id, table, queue, sent: None, applied: 0, missed: 0, removed: BTreeSet::new() });
        self.notice = Some("Applying edits…".into());
        self.apply_next();
    }

    pub(crate) fn confirm_apply(&mut self, editor: &Session) { self.start_apply(editor); }

    /// Sends Apply's next statement, or ends it.
    fn apply_next(&mut self) {
        let Some(a) = &mut self.applying else { return };
        let Some(change) = a.queue.pop_front() else { return self.finish_apply(None) };
        self.serial += 1;
        let id = self.serial;
        let Some(link) = self.links.iter().find(|l| l.serial == a.link) else { return self.finish_apply(Some("Its connection closed".into())) };
        link.db.run(id, change.sql.clone());
        a.sent = Some((id, change));
    }

    /// Apply ended, after an error when `error`: deleted rows leave the result and the staged edits left keep
    /// their rows.
    fn finish_apply(&mut self, error: Option<String>) {
        let Some(a) = self.applying.take() else { return };
        if let Some(s) = self.results.get_mut(&a.file).and_then(|r| r.statements.iter_mut().find(|s| s.id == a.statement)) && !a.removed.is_empty() {
            Arc::make_mut(&mut s.rows).remove(&a.removed);
            let shift = |r: usize| r - a.removed.range(..r).count();
            s.edits.cells = std::mem::take(&mut s.edits.cells).into_iter().filter(|((r, _), _)| !a.removed.contains(r)).map(|((r, c), v)| ((shift(r), c), v)).collect();
            s.edits.deleted = std::mem::take(&mut s.edits.deleted).into_iter().filter(|r| !a.removed.contains(r)).map(shift).collect();
            s.anchor = None;
            s.reorder();
        }
        let n = a.applied;
        let done = format!("Applied {n} {} to {}", if n == 1 { "change" } else { "changes" }, a.table);
        let missed = if a.missed > 0 { format!("; {} rows were no longer as fetched, their edits stay", a.missed) } else { String::new() };
        self.notice = Some(match &error {
            Some(e) => format!("Apply stopped: {e}; {n} applied, the rest stay staged"),
            None => format!("{done}{missed}; Commit or Rollback ends the transaction"),
        });
        if error.is_none() { self.auto_commit(a.link); }
    }

    /// A reply for Apply's or an import's own statement is taken; any other event is given back.
    pub(crate) fn work_event(&mut self, event: Event) -> Option<Event> {
        let id = match &event { Event::Page { statement, .. } | Event::Failed { statement, .. } => *statement, _ => return Some(event) };
        if self.applying.as_ref().and_then(|a| a.sent.as_ref()).is_some_and(|(sent, _)| *sent == id) {
            let a = self.applying.as_mut()?;
            let (_, change) = a.sent.take()?;
            match event {
                Event::Failed { error, .. } => self.finish_apply(Some(error)),
                Event::Page { changes, .. } => {
                    if changes == Some(0) { a.missed += 1; } else {
                        a.applied += 1;
                        let (file, statement) = (a.file.clone(), a.statement);
                        if change.delete { a.removed.insert(change.row); }
                        else if let Some(values) = change.insert {
                            // The new row joins the fetched ones; it leaves the rows to insert, the first of them.
                            if let Some(s) = self.results.get_mut(&file).and_then(|r| r.statements.iter_mut().find(|s| s.id == statement)) {
                                if !s.edits.added.is_empty() { s.edits.added.remove(0); }
                                Arc::make_mut(&mut s.rows).push(values);
                                s.reorder();
                            }
                        }
                        else if let Some(s) = self.results.get_mut(&file).and_then(|r| r.statements.iter_mut().find(|s| s.id == statement)) {
                            for (c, v) in change.cells {
                                s.edits.cells.remove(&(change.row, c));
                                Arc::make_mut(&mut s.rows).set(change.row, c, v);
                            }
                            s.reorder();
                        }
                    }
                    self.apply_next();
                }
                _ => {}
            }
            return None;
        }
        if self.importing.as_ref().is_some_and(|i| i.sent == Some(id)) { self.import_reply(event); return None; }
        Some(event)
    }

    /// Stop on Apply, an import or Fetch All; whether there was one.
    pub(crate) fn stop_work(&mut self) -> bool {
        let mut stopped = false;
        for (link, sent) in [self.applying.as_ref().map(|a| (a.link, a.sent.as_ref().map(|s| s.0))), self.importing.as_ref().map(|i| (i.link, i.sent))].into_iter().flatten() {
            if let (Some(l), Some(id)) = (self.links.iter().find(|l| l.serial == link), sent) { l.db.stop(id..=id); }
            stopped = true;
        }
        if let Some(a) = &mut self.applying { a.queue.clear(); }
        if let Some(i) = &mut self.importing { i.stopping = true; }
        for s in self.results.values_mut().flat_map(|r| r.statements.iter_mut()).filter(|s| s.fetch_all) { s.fetch_all = false; stopped = true; }
        stopped
    }

    /// With auto-commit, the transaction link `link` has open commits now.
    pub(crate) fn auto_commit(&mut self, link: u64) {
        let Some(l) = self.links.iter_mut().find(|l| l.serial == link) else { return };
        if !l.connection.autocommit || !l.writes || l.tx != Tx::Open || l.ending.is_some() { return; }
        l.ending = Some(true);
        l.db.end(true);
        let name = l.connection.name.clone();
        self.end_cursors(&name);
        self.notice = Some(format!("{}; committing (auto-commit)", self.notice.clone().unwrap_or_default()).trim_start_matches("; ").to_owned());
    }

    /// The shown value in the viewer's cell.
    fn viewed_value(&self, v: &Viewer) -> Option<&Value> {
        self.results.values().flat_map(|r| r.statements.iter()).find(|s| s.id == v.statement)?.shown_value(v.row, v.column)
    }

    /// The value viewer on the grid's cursor cell: JSON indented when it reads as JSON, bytes in hexadecimal.
    pub(crate) fn open_viewer(&mut self, editor: &Session) {
        let Some(s) = self.results(editor).and_then(Results::shown) else { return };
        let (row, column) = s.cursor;
        let Some(&index) = s.order.get(row) else { return };
        let Some(value) = s.shown_value(index, column) else { return };
        let mode = match value {
            Value::Blob(_) => ViewMode::Hex,
            Value::Text(t) if t.trim_start().starts_with(['{', '[']) && serde_json::from_str::<serde_json::Value>(t).is_ok() => ViewMode::Json,
            _ => ViewMode::Text,
        };
        let name = s.rows.columns().get(column).map_or("", |c| c.name.as_str());
        let title = format!("{name} · row {} · {}", index + 1, mode.label());
        self.dialog = Some(Dialog::Value { title, text: viewed(s, index, column, mode).unwrap_or_else(|| value.viewed(mode)), cell: Some(Viewer { statement: s.id, row: index, column, mode }) });
    }

    fn cycle_viewer(&mut self) {
        let Some(Dialog::Value { cell: Some(v), .. }) = &self.dialog else { return };
        let mut v = v.clone();
        v.mode = v.mode.next();
        let Some(value) = self.viewed_value(&v).cloned() else { return };
        let name = self.results.values().flat_map(|r| r.statements.iter()).find(|s| s.id == v.statement)
            .and_then(|s| s.rows.columns().get(v.column)).map_or(String::new(), |c| c.name.clone());
        let title = format!("{name} · row {} · {}", v.row + 1, v.mode.label());
        let text = self.results.values().flat_map(|r| r.statements.iter()).find(|s| s.id == v.statement).and_then(|s| viewed(s, v.row, v.column, v.mode));
        self.dialog = Some(Dialog::Value { title, text: text.unwrap_or_else(|| value.viewed(v.mode)), cell: Some(v) });
    }

    /// Whether the viewer's cell can be typed in.
    pub(crate) fn viewer_edit_ready(&self, editor: &Session) -> Ready {
        let Some(Dialog::Value { cell: Some(v), .. }) = &self.dialog else { return Err("No value is open") };
        let s = self.results(editor).and_then(Results::shown).filter(|s| s.id == v.statement).ok_or("Its result is no longer shown")?;
        if self.applying.is_some() { return Err(APPLYING); }
        s.edit.as_ref().ok_or(s.read_only().unwrap_or(table::NO_SOURCE))?.column_ready(v.column)
    }

    /// The command the run key means where the keys are: Apply in a grid with edits staged, else Run Statement.
    pub fn run_key(&self, editor: &Session) -> Command {
        let edited = self.results(editor).and_then(Results::shown).is_some_and(|s| !s.edits.is_empty() || s.edits.typing.is_some());
        if self.area == Area::Results && self.dialog.is_none() && edited { Command::ApplyEdits } else { Command::Run }
    }

    /// The grid cell being typed in, as its row in the view and its column, for the adapters to draw the field there.
    pub fn typing(&self, editor: &Session) -> Option<(usize, usize)> {
        let s = self.results(editor).and_then(Results::shown)?;
        let (index, column, _) = s.edits.typing.as_ref()?;
        Some((s.order.iter().position(|r| r == index)?, *column))
    }
}

/// A comparison's changed cell, both of its values in `mode`.
fn viewed(s: &crate::Statement, row: usize, column: usize, mode: ViewMode) -> Option<String> { s.diff.as_ref()?.viewed(row, column, |v| v.viewed(mode)) }

/// Stages `value` in row `row`'s `column`: a value as fetched drops the edit; a row to insert takes it.
fn stage(s: &mut crate::Statement, row: usize, column: usize, value: Value) {
    if let Some(added) = row.checked_sub(s.rows.len()) {
        if let Some(cell) = s.edits.added.get_mut(added).and_then(|r| r.get_mut(column)) { *cell = value; }
        return;
    }
    if s.rows.rows().get(row).and_then(|r| r.get(column)) == Some(&value) { s.edits.cells.remove(&(row, column)); } else { s.edits.cells.insert((row, column), value); }
}

/// The statements Apply sends for `s`'s edits, in order (each changed row's UPDATE, each deleted row's DELETE, each
/// new row's INSERT), and how many edits could not be written.
fn changes(s: &crate::Statement) -> (Vec<Change>, usize) {
    let Some(e) = &s.edit else { return (Vec::new(), 0) };
    let (mut out, mut skipped) = (Vec::new(), 0);
    let mut rows: BTreeMap<usize, Vec<(usize, Value)>> = BTreeMap::new();
    for ((r, c), v) in &s.edits.cells { if !s.edits.deleted.contains(r) { rows.entry(*r).or_default().push((*c, v.clone())); } }
    for (row, cells) in rows {
        match s.rows.rows().get(row).and_then(|values| e.update(values, &cells)) {
            Some(sql) => out.push(Change { row, cells, delete: false, insert: None, sql }),
            None => skipped += 1,
        }
    }
    for &row in &s.edits.deleted {
        match s.rows.rows().get(row).and_then(|values| e.delete(values)) {
            Some(sql) => out.push(Change { row, cells: Vec::new(), delete: true, insert: None, sql }),
            None => skipped += 1,
        }
    }
    for values in &s.edits.added {
        let set: Vec<(usize, Value)> = values.iter().cloned().enumerate().collect();
        match e.insert(&set) {
            Some(sql) => out.push(Change { row: usize::MAX, cells: Vec::new(), delete: false, insert: Some(values.clone()), sql }),
            None => skipped += 1,
        }
    }
    (out, skipped)
}

/// The typed text becomes its cell's staged edit, as the fetched value's kind when it reads as one. For a NULL (a new
/// row's cells too) the kind is the column's: its first fetched value's, else its declared type's.
fn commit_typing(s: &mut crate::Statement) {
    let Some((row, column, text)) = s.edits.typing.take() else { return };
    let original = if row >= s.rows.len() { Some(Value::Null) } else { s.rows.rows().get(row).and_then(|r| r.get(column)).cloned() };
    let Some(original) = original else { return };
    let like = if original == Value::Null { column_kind(s, column) } else { original.clone() };
    let value = if text.is_empty() && original == Value::Null { Value::Null } else { table::typed(&text, &like) };
    stage(s, row, column, value);
}

/// A value of the kind column `column` holds: its first fetched value that is not NULL, else one of its declared
/// type's (integer, real or boolean), else NULL (text).
fn column_kind(s: &crate::Statement, column: usize) -> Value {
    if let Some(v) = s.rows.rows().iter().filter_map(|r| r.get(column)).find(|v| **v != Value::Null) { return v.clone(); }
    let declared = s.edit.as_ref().and_then(|e| {
        let name = e.column_name(column)?;
        e.info.columns.iter().find(|c| c.name == name).map(|c| c.data_type.to_ascii_uppercase())
    }).unwrap_or_default();
    if declared.contains("INT") { Value::Integer(0) }
    else if ["REAL", "FLOA", "DOUB", "NUMERIC", "DECIMAL"].iter().any(|t| declared.contains(t)) { Value::Real(0.0) }
    else if declared.contains("BOOL") { Value::Boolean(false) }
    else { Value::Null }
}
