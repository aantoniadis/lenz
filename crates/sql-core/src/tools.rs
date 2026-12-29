//! The list and form dialogs and what they do: Find Table or Column, Snippets, Copy As, bind parameters, the
//! Production questions, Save as Snippet, Format SQL, CSV import, and SQL that Generate SQL delivers.
use std::path::PathBuf;

use code_core::session::{Command as Code, Session};

use crate::chart::Kind;
use crate::{
    Command, Dialog, Editor, Event, PickKind, PickRow, Prompt, PromptField, PromptKind, Ready, Results, Sql, Waiting, active_file, export,
    import::{self, Delimiter, Reader}, meta::{self, TableRef}, table, RUNNING, STALE_TARGETS,
};

pub(crate) const IMPORTING: &str = "An import is on its way: wait for it or Stop it";
const HEADER: [&str; 2] = ["First row names the columns", "No header row"];
const EMPTY: [&str; 2] = ["NULL", "Empty text"];
/// Copy As's formats: every export format but Excel's, which is not text.
const COPY_FORMATS: [export::Format; 7] = [export::Format::Csv, export::Format::Tsv, export::Format::Json, export::Format::JsonLines,
    export::Format::Markdown, export::Format::Html, export::Format::Sql];
/// Find shows at most this many rows.
const FOUND: usize = 300;

/// A table, view or column Find lists, and where the Database panel shows it.
struct Found {
    label: String,
    detail: String,
    connection: String,
    schema: Option<String>,
    id: String,
    ancestors: Vec<String>,
}

/// A CSV import on its way: batches of rows as INSERTs, one at a time.
pub(crate) struct Importing {
    pub(crate) link: u64,
    reader: Reader,
    table: String,
    columns: Vec<String>,
    map: Vec<Option<usize>>,
    empty_null: bool,
    /// The first record, when it is data rather than a header.
    held: Option<Vec<String>>,
    /// The CREATE TABLE still to send, for a new table.
    create: Option<String>,
    pub(crate) sent: Option<u64>,
    /// Rows in the batch sent.
    batch: usize,
    rows: usize,
    pub(crate) stopping: bool,
    new_table: bool,
}

/// The chart kinds `filter` names.
fn chart_kinds(filter: &str) -> impl Iterator<Item = Kind> {
    let filter = filter.trim().to_lowercase();
    Kind::ALL.into_iter().filter(move |k| k.label().to_lowercase().contains(&filter))
}

impl Sql {
    /// Every table, view and, when `filter` is given, column of the schemas read so far whose name holds it.
    fn found(&self, filter: &str) -> Vec<Found> {
        let filter = filter.trim().to_lowercase();
        let mut out = Vec::new();
        for l in &self.links {
            let Some(catalog) = &l.catalog else { continue };
            let c = &l.connection;
            let tables = format!("{}/schema", c.id);
            for r in &catalog.relations {
                let (schema, name) = match crate::panel::split_schema(&r.name).filter(|_| !c.kind.file()) { Some((s, n)) => (Some(s), n), None => (None, r.name.as_str()) };
                let parent = schema.map_or_else(|| tables.clone(), |s| format!("{tables}/{s}"));
                let id = format!("{parent}/{name}");
                let mut ancestors = vec![c.id.clone(), tables.clone()];
                if schema.is_some() { ancestors.push(parent.clone()); }
                let kind = if r.view { "view" } else { "table" };
                if filter.is_empty() || r.name.to_lowercase().contains(&filter) {
                    out.push(Found { label: r.name.clone(), detail: format!("{} · {kind}", c.name), connection: c.id.clone(), schema: schema.map(str::to_owned), id: id.clone(), ancestors: ancestors.clone() });
                }
                if filter.is_empty() { continue; }
                for col in r.columns.iter().filter(|col| col.name.to_lowercase().contains(&filter)) {
                    let mut ancestors = ancestors.clone();
                    ancestors.push(id.clone());
                    out.push(Found { label: format!("{}.{}", r.name, col.name), detail: format!("{} · {} column", c.name, col.data_type), connection: c.id.clone(),
                        schema: schema.map(str::to_owned), id: format!("{id}/{}", col.name), ancestors });
                }
                if out.len() >= FOUND { return out; }
            }
        }
        out
    }

    /// The snippets the filter keeps, by their index in the list.
    pub(crate) fn snippet_rows(&self) -> Vec<usize> {
        let filter = match &self.dialog { Some(Dialog::Pick(p)) => p.filter.to_lowercase(), _ => String::new() };
        self.snippets.list().iter().enumerate().filter(|(_, s)| filter.is_empty() || s.name.to_lowercase().contains(&filter) || s.sql.to_lowercase().contains(&filter))
            .map(|(i, _)| i).collect()
    }

    /// The open list dialog: its title, rows and selected row.
    pub fn pick(&self, editor: &Session) -> Option<(String, Vec<PickRow>, usize)> {
        let Some(Dialog::Pick(p)) = &self.dialog else { return None };
        let row = |label: String, detail: String| PickRow { label, detail, ..PickRow::default() };
        let (title, rows) = match p.kind {
            PickKind::Objects => {
                let mut rows: Vec<PickRow> = self.found(&p.filter).into_iter().map(|f| row(f.label, f.detail)).collect();
                if rows.is_empty() {
                    let why = if self.links.iter().all(|l| l.catalog.is_none()) { "Expand a connection's Schema to read it first" } else { "Nothing has this name" };
                    rows.push(PickRow { label: "No tables or columns found".into(), ready: Err(why), ..PickRow::default() });
                }
                ("Find Table or Column".to_owned(), rows)
            }
            PickKind::Snippets => {
                let list = self.snippets.list();
                let mut rows: Vec<PickRow> = self.snippet_rows().into_iter().map(|i| {
                    let sql = list[i].sql.split_whitespace().collect::<Vec<_>>().join(" ");
                    row(list[i].name.clone(), sql.chars().take(80).collect())
                }).collect();
                if rows.is_empty() { rows.push(PickRow { label: "No snippets yet".into(), ready: Err("Save one with Save as Snippet…"), ..PickRow::default() }); }
                ("Snippets".to_owned(), rows)
            }
            PickKind::CopyAs => {
                let ready = self.ready(&Command::Copy, editor);
                ("Copy As".to_owned(), COPY_FORMATS.iter().map(|f| PickRow { label: f.label().to_owned(), ready, ..PickRow::default() }).collect())
            }
            PickKind::ChartKind { .. } => {
                let mut rows: Vec<PickRow> = chart_kinds(&p.filter).map(|k| row(k.label().to_owned(), k.about().to_owned())).collect();
                if rows.is_empty() { rows.push(PickRow { label: "No kinds found".into(), ready: Err("Change the text above"), ..PickRow::default() }); }
                ("Chart Kind".to_owned(), rows)
            }
            PickKind::Sessions | PickKind::CompareData => self.pick_extra(p.kind)?,
            PickKind::Compared => ("Compare With".to_owned(), self.rival_rows(editor)),
            PickKind::Colors(_) | PickKind::Ink { .. } => self.pick_colors(p, editor)?,
            PickKind::Dashboards | PickKind::DashCharts | PickKind::DashEvery => {
                let (title, rows) = self.dash_rows(p.kind, &p.filter)?;
                (title.to_owned(), rows.into_iter().map(|(label, detail, ready)| PickRow { label, detail, ready, ..PickRow::default() }).collect())
            }
        };
        let selected = p.selected.min(rows.len().saturating_sub(1));
        Some((title, rows, selected))
    }

    /// The list of chart kinds, on the shown chart's.
    pub(crate) fn choose_chart_kind(&mut self, editing: bool, editor: &Session) {
        let now = self.results(editor).and_then(Results::shown).and_then(|s| s.chart.as_ref()).map(|c| c.kind);
        let selected = Kind::ALL.iter().position(|k| Some(*k) == now).unwrap_or(0);
        self.dialog = Some(Dialog::Pick(crate::Pick { kind: PickKind::ChartKind { editing }, selected, filter: String::new() }));
    }

    /// The open list's selected row chosen.
    pub(crate) fn choose_pick(&mut self, editor: &mut dyn Editor) {
        let Some(Dialog::Pick(p)) = self.dialog.clone() else { return };
        match p.kind {
            PickKind::Objects => {
                let Some(f) = self.found(&p.filter).into_iter().nth(p.selected) else { return };
                if let Some(schema) = &f.schema && self.panel.is_hidden(&f.connection, schema) { self.panel.set_hidden(&f.connection, schema, false); }
                if !self.panel.shown { self.panel.set_shown(true); }
                self.panel.select_id(f.id, &f.ancestors);
                self.panel_dirty = true;
                self.area = crate::Area::Panel;
                self.dialog = None;
            }
            PickKind::Snippets => {
                let Some(i) = self.snippet_rows().get(p.selected).copied() else { return };
                let sql = self.snippets.list()[i].sql.clone();
                self.dialog = None;
                editor.dispatch(Code::InsertText { text: sql, kind: code_core::text::EditKind::Paste });
            }
            PickKind::CopyAs => {
                let Some(format) = COPY_FORMATS.get(p.selected).copied() else { return };
                self.dialog = None;
                self.copy_as(format, editor.session());
            }
            PickKind::ChartKind { editing } => {
                let Some(kind) = chart_kinds(&p.filter).nth(p.selected) else { return };
                self.dialog = editing.then_some(Dialog::Chart { selected: 0 });
                self.apply(Command::ChartKind(kind), editor);
            }
            PickKind::Colors(_) | PickKind::Ink { .. } => self.choose_color(&p, editor),
            PickKind::Compared => self.choose_rival(p.selected, editor.session()),
            // Enter cancels the selected session's query; the list stays.
            PickKind::Sessions => self.session_action(false),
            PickKind::CompareData => {
                self.dialog = None;
                self.start_data_compare(p.selected);
            }
            PickKind::Dashboards | PickKind::DashCharts | PickKind::DashEvery => self.dash_choose(p.kind, p.selected, &p.filter, editor),
        }
    }

    /// The grid's selection on the clipboard in `format`, with its column names.
    fn copy_as(&mut self, format: export::Format, editor: &Session) {
        let Some(s) = self.results(editor).and_then(Results::shown) else { return };
        let (rows, columns) = s.selection();
        let columns = columns.start..columns.end.min(s.rows.columns().len());
        let names: Vec<String> = columns.clone().map(|c| s.rows.columns()[c].name.clone()).collect();
        let table = s.source.as_ref().map_or_else(|| "result".to_owned(), |src| src.table.sql.clone());
        let written = export::Writer::new(Vec::new(), format, &names, &table).and_then(|mut w| {
            for r in rows.filter_map(|r| s.order.get(r).copied()) {
                let values: Vec<_> = columns.clone().map(|c| s.copied_value(r, c).map_or(crate::result::Value::Null, std::borrow::Cow::into_owned)).collect();
                w.row(&values)?;
            }
            w.finish()
        });
        match written {
            Ok((n, bytes)) => {
                self.clipboard = Some(String::from_utf8_lossy(&bytes).into_owned());
                self.notice = Some(format!("Copied {n} {} as {}", if n == 1 { "row" } else { "rows" }, format.label()));
            }
            Err(e) => self.notice = Some(format!("Cannot copy: {e}")),
        }
    }

    pub(crate) fn delete_snippet(&mut self) {
        let Some(Dialog::Pick(p)) = &self.dialog else { return };
        let Some(i) = self.snippet_rows().get(p.selected).copied() else { return };
        let name = self.snippets.list()[i].name.clone();
        self.notice = Some(match self.snippets.remove(i) { Ok(()) => format!("Deleted snippet {name}"), Err(e) => format!("Snippets not saved: {e}") });
        if let Some(Dialog::Pick(p)) = &mut self.dialog { p.selected = p.selected.saturating_sub(1); }
    }

    /// Asks for the values of a run's bind parameters `names`, offering the ones typed last.
    pub(crate) fn ask_parameters(&mut self, waiting: Waiting, names: Vec<String>) {
        let explain = waiting.mode == crate::Mode::Explain;
        let fields = names.into_iter().map(|n| PromptField { value: self.params.get(&n).cloned().unwrap_or_default(), label: n, choices: Vec::new() }).collect();
        self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::Parameters(waiting), title: "Bind Parameters".into(),
            note: if explain { "Type each value as SQL: 42, 'text', NULL. The statement is explained with them in its text." } else { "Type each value as SQL: 42, 'text', NULL. The statement runs with them in its text." }.into(), fields, focus: 0, submit: if explain { "Explain" } else { "Run" } }));
    }

    pub(crate) fn ask_snippet_name(&mut self, editor: &Session) {
        let Some((_, sql)) = self.caret_statement(editor) else { return };
        let name: String = sql.split_whitespace().take(5).collect::<Vec<_>>().join(" ").chars().take(40).collect();
        self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::SaveSnippet { sql: sql.trim().to_owned() }, title: "Save as Snippet".into(),
            note: "Snippets are kept for every connection; Snippets… inserts one at the caret.".into(),
            fields: vec![PromptField { label: "Name".into(), value: name, choices: Vec::new() }], focus: 0, submit: "Save" }));
    }

    /// Whether the open form dialog's button can be pressed now, else why not.
    pub fn prompt_ready(&self, editor: &Session) -> Ready {
        let Some(Dialog::Prompt(p)) = &self.dialog else { return Err("No form is open") };
        let fresh = |w: &Waiting| if active_file(editor).as_ref() == Some(&w.file) && self.snapshot_key(editor) == Some(w.key) { Ok(()) } else { Err(STALE_TARGETS) };
        match &p.kind {
            PromptKind::Parameters(w) => {
                fresh(w)?;
                if p.fields.iter().any(|f| f.value.trim().is_empty()) { return Err("Give every parameter a value (NULL for none)"); }
                self.runnable(editor)
            }
            PromptKind::ConfirmRun(w) => fresh(w).and_then(|()| self.runnable(editor)),
            PromptKind::ConfirmApply => self.ready(&Command::ApplyEdits, editor),
            PromptKind::SaveSnippet { .. } if p.fields.first().is_none_or(|f| f.value.trim().is_empty()) => Err("Give the snippet a name"),
            PromptKind::SaveSnippet { .. } => Ok(()),
            PromptKind::SaveChart { file, .. } => {
                let name = p.fields.first().map_or("", |f| f.value.trim());
                if name.is_empty() { return Err("Give the chart a name"); }
                match self.chart_file(file, name) { None => Err("Its connection is gone"), Some(f) if f.exists() => Err("There is a chart of this name"), Some(_) => Ok(()) }
            }
            PromptKind::Under { .. } => Self::under_ready(p.fields.first().map_or("", |f| f.value.as_str())),
            PromptKind::ColumnFilter { .. } | PromptKind::Terminate { .. } => Ok(()),
            PromptKind::NewDashboard { .. } | PromptKind::DashText { .. } | PromptKind::DashValues { .. } => self.dash_prompt_ready(p),
            PromptKind::Import { connection, table } => {
                if p.fields.first().is_none_or(|f| f.value.trim().is_empty()) { return Err("Give the file to import"); }
                if !self.import_path(&p.fields[0].value).is_file() { return Err("No such file"); }
                if table.is_none() && p.fields.get(4).is_none_or(|f| f.value.trim().is_empty()) { return Err("Name the new table"); }
                self.writable(connection)
            }
        }
    }

    /// The open form dialog's button pressed.
    pub(crate) fn submit_prompt(&mut self, editor: &mut dyn Editor) {
        if let Err(why) = self.prompt_ready(editor.session()) { self.notice = Some(why.into()); return; }
        let Some(Dialog::Prompt(p)) = self.dialog.take() else { return };
        match p.kind {
            PromptKind::NewDashboard { .. } | PromptKind::DashText { .. } | PromptKind::DashValues { .. } => self.dash_submit(p, editor),
            PromptKind::Parameters(mut w) => {
                let values: Vec<(String, String)> = p.fields.iter().map(|f| (f.label.clone(), f.value.trim().to_owned())).collect();
                for (n, v) in &values { self.params.insert(n.clone(), v.clone()); }
                w.values = Some(values);
                self.launch(w, false);
            }
            PromptKind::ConfirmRun(w) => self.launch(w, true),
            PromptKind::ConfirmApply => self.confirm_apply(editor.session()),
            PromptKind::SaveSnippet { sql } => {
                let name = p.fields[0].value.trim().to_owned();
                self.notice = Some(match self.snippets.add(name.clone(), sql) { Ok(()) => format!("Saved snippet {name}"), Err(e) => format!("Snippet kept until Lenz SQL quits: {e}") });
            }
            PromptKind::SaveChart { file, statement } => self.save_chart(&file, statement, p.fields.first().map_or("", |f| f.value.trim())),
            PromptKind::Import { connection, table } => self.start_import(&connection, table, &p.fields),
            PromptKind::Under { statement } => self.set_under(statement, p.fields.first().map_or("", |f| f.value.as_str())),
            PromptKind::ColumnFilter { statement, column } => {
                let text = p.fields.first().map_or(String::new(), |f| f.value.trim().to_owned());
                if let Some(s) = self.results.values_mut().flat_map(|r| r.statements.iter_mut()).find(|s| s.id == statement) {
                    if text.is_empty() { s.view.columns.remove(&column); } else { s.view.columns.insert(column, text); }
                    (s.cursor.0, s.anchor) = (0, None);
                    s.reorder();
                }
                self.area = crate::Area::Results;
            }
            PromptKind::Terminate { link, pid } => self.terminate_session(link, &pid),
        }
    }

    /// Steps the focused field's choice.
    pub(crate) fn cycle_prompt(&mut self, forward: bool) {
        let Some(Dialog::Prompt(p)) = &mut self.dialog else { return };
        let Some(f) = p.fields.get_mut(p.focus).filter(|f| !f.choices.is_empty()) else { return };
        let n = f.choices.len();
        let at = f.choices.iter().position(|c| *c == f.value).unwrap_or(0);
        f.value = f.choices[if forward { (at + 1) % n } else { (at + n - 1) % n }].clone();
        self.refresh_prompt();
    }

    /// The import form's note, again from its fields: how the file's columns go to the table's.
    pub(crate) fn refresh_prompt(&mut self) {
        let Some(Dialog::Prompt(p)) = &self.dialog else { return };
        let PromptKind::Import { connection, table } = &p.kind else { return };
        let note = self.import_plan(connection, table.as_ref(), &p.fields).map_or_else(|e| e, |(_, columns, map, header)| {
            let names: Vec<String> = match &header {
                Some(h) => h.iter().zip(&map).map(|(h, m)| match m { Some(c) => format!("{h} → {}", columns[*c]), None => format!("{h} (skipped)") }).collect(),
                None => map.iter().enumerate().map(|(i, m)| match m { Some(c) => format!("column {} → {}", i + 1, columns[*c]), None => format!("column {} (skipped)", i + 1) }).collect(),
            };
            format!("Columns: {}", names.join(", "))
        });
        if let Some(Dialog::Prompt(p)) = &mut self.dialog { p.note = note; }
    }

    /// The import form's file, `~/` and a relative path in the home folder.
    fn import_path(&self, text: &str) -> PathBuf {
        let text = text.trim();
        let home = self.config.exports.clone().unwrap_or_default();
        match text.strip_prefix("~/") { Some(rest) => home.join(rest), None if PathBuf::from(text).is_absolute() => PathBuf::from(text), None => home.join(text) }
    }

    /// Whether connection `id` allows writes now, for an import.
    fn writable(&self, id: &str) -> Ready {
        const READ_ONLY: &str = "The connection is read-only: Allow Writes… first, then import";
        let link = self.links.iter().find(|l| l.connection.id == id).ok_or(READ_ONLY)?;
        if !link.writes { return Err(READ_ONLY); }
        if link.tx == crate::Tx::Aborted { return Err(crate::ABORTED); }
        if self.importing.is_some() { return Err(IMPORTING); }
        if self.applying.is_some() { return Err(crate::work::APPLYING); }
        if self.run.is_some() { return Err(RUNNING); }
        Ok(())
    }

    pub(crate) fn import_ready(&self, command: &Command, editor: &Session) -> Ready {
        match command {
            Command::ImportCsv => {
                let (c, _, view) = self.panel_table().ok_or(crate::work::NO_PANEL_TABLE)?;
                if view { return Err(table::A_VIEW); }
                self.writable(&c.id)
            }
            _ => self.target(editor).ok_or("Select a connection in the Database panel first").and_then(|c| self.writable(&c.id)),
        }
    }

    pub(crate) fn ask_import(&mut self, command: Command, editor: &Session) {
        let (connection, table) = match command {
            Command::ImportCsv => match self.panel_table() { Some((c, t, _)) => (c.id.clone(), Some(t)), None => return },
            _ => match self.target(editor) { Some(c) => (c.id.clone(), None), None => return },
        };
        let text = |label: &str, value: &str| PromptField { label: label.into(), value: value.into(), choices: Vec::new() };
        let choice = |label: &str, choices: Vec<String>| PromptField { label: label.into(), value: choices[0].clone(), choices };
        let mut fields = vec![text("File", "~/"), choice("Delimiter", Delimiter::ALL.iter().map(|d| d.label().to_owned()).collect()),
            choice("Header", HEADER.iter().map(|h| (*h).to_owned()).collect()), choice("Empty fields", EMPTY.iter().map(|e| (*e).to_owned()).collect())];
        if table.is_none() { fields.push(text("New table", "")); }
        let title = match &table { Some(t) => format!("Import CSV into {}", t.sql), None => "Import CSV as New Table".to_owned() };
        self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::Import { connection, table }, title, note: String::new(), fields, focus: 0, submit: "Import" }));
        self.refresh_prompt();
    }

    /// The import's reader (past its header), the table's columns, where each file column goes, and the header.
    #[allow(clippy::type_complexity)]
    fn import_plan(&self, connection: &str, table: Option<&TableRef>, fields: &[PromptField]) -> Result<(Reader, Vec<String>, Vec<Option<usize>>, Option<Vec<String>>), String> {
        let value = |i: usize| fields.get(i).map_or("", |f| f.value.as_str());
        let path = self.import_path(value(0));
        if value(0).trim().is_empty() || !path.is_file() { return Err("Give a CSV or TSV file to see how its columns go to the table's".into()); }
        let delimiter = Delimiter::ALL.into_iter().find(|d| d.label() == value(1)).unwrap_or(Delimiter::Auto);
        let mut reader = Reader::open(&path, delimiter)?;
        let first = reader.record()?.ok_or("The file is empty")?;
        let header = (value(2) == HEADER[0]).then(|| first.clone());
        let columns: Vec<String> = match table {
            Some(t) => {
                let link = self.links.iter().find(|l| l.connection.id == connection).ok_or("The connection is not open")?;
                let kind = link.connection.kind;
                link.catalog.as_ref().and_then(|c| c.relations.iter().find(|r| TableRef::of_catalog(kind, &r.name).as_ref() == Some(t)))
                    .map(|r| r.columns.iter().map(|c| c.name.clone()).collect()).ok_or("The table's columns are not read: Refresh Schema")?
            }
            None => match &header {
                Some(h) => h.iter().enumerate().map(|(i, n)| if n.trim().is_empty() { format!("column{}", i + 1) } else { n.trim().to_owned() }).collect(),
                None => (1..=first.len()).map(|i| format!("column{i}")).collect(),
            },
        };
        let map = if table.is_some() { import::mapping(header.as_deref(), first.len(), &columns) } else { (0..columns.len()).map(Some).collect() };
        if map.iter().all(Option::is_none) { return Err("No column of the file matches one of the table's".into()); }
        if header.is_none() { return Ok((Reader::open(&path, delimiter)?, columns, map, None)); }
        Ok((reader, columns, map, header))
    }

    fn start_import(&mut self, connection: &str, table: Option<TableRef>, fields: &[PromptField]) {
        let (reader, columns, map, header) = match self.import_plan(connection, table.as_ref(), fields) {
            Ok(plan) => plan,
            Err(e) => { self.notice = Some(format!("Cannot import: {e}")); return; }
        };
        let Some(link) = self.links.iter().find(|l| l.connection.id == connection).map(|l| l.serial) else { return };
        let new_table = table.is_none();
        let name = match &table {
            Some(t) => t.sql.clone(),
            None => {
                let typed = fields.get(4).map_or("", |f| f.value.trim());
                if typed.contains('"') { typed.to_owned() } else { typed.split('.').map(meta::quote).collect::<Vec<_>>().join(".") }
            }
        };
        let create = new_table.then(|| import::create(&name, &columns));
        let empty_null = fields.get(3).is_none_or(|f| f.value == EMPTY[0]);
        let _ = header;
        self.importing = Some(Importing { link, reader, table: name.clone(), columns, map, empty_null, held: None, create, sent: None, batch: 0, rows: 0, stopping: false, new_table });
        self.notice = Some(format!("Importing into {name}… (Stop ends it)"));
        self.import_next();
    }

    /// Sends the import's next statement: the new table, then a batch of rows; at the end, finishes it.
    fn import_next(&mut self) {
        let Some(i) = &mut self.importing else { return };
        if i.stopping { return self.finish_import(Some("stopped".into())); }
        let sql = match i.create.take() {
            Some(create) => { i.batch = 0; create }
            None => {
                let mut rows: Vec<Vec<String>> = i.held.take().into_iter().collect();
                while rows.len() < import::BATCH {
                    match i.reader.record() {
                        Ok(Some(row)) => rows.push(row),
                        Ok(None) => break,
                        Err(e) => return self.finish_import(Some(e)),
                    }
                }
                i.batch = rows.len();
                match import::insert(&i.table, &i.columns, &i.map, &rows, i.empty_null) {
                    Some(sql) => sql,
                    None => return self.finish_import(None),
                }
            }
        };
        self.serial += 1;
        let id = self.serial;
        let Some(link) = self.links.iter().find(|l| l.serial == i.link) else { return self.finish_import(Some("Its connection closed".into())) };
        link.db.run(id, sql);
        i.sent = Some(id);
    }

    /// A reply to the import's statement.
    pub(crate) fn import_reply(&mut self, event: Event) {
        let Some(i) = &mut self.importing else { return };
        i.sent = None;
        match event {
            Event::Failed { error, .. } => self.finish_import(Some(error)),
            _ => { i.rows += i.batch; self.import_next(); }
        }
    }

    fn finish_import(&mut self, error: Option<String>) {
        let Some(i) = self.importing.take() else { return };
        let n = i.rows;
        self.notice = Some(match &error {
            Some(e) => format!("Import into {} stopped after {n} rows: {e}", i.table),
            None => format!("Imported {n} {} into {}; Commit or Rollback ends the transaction", if n == 1 { "row" } else { "rows" }, i.table),
        });
        // A new table joins the schema.
        if i.new_table && let Some(l) = self.links.iter_mut().find(|l| l.serial == i.link) {
            self.serial += 1;
            l.schema = self.serial;
            l.db.catalog(self.serial);
        }
        if error.is_none() { self.auto_commit(i.link); }
    }

    /// Formats the selection, or the statement at the caret, as one undoable edit.
    pub(crate) fn format_sql(&mut self, editor: &mut dyn Editor) {
        let session = editor.session();
        let Some((range, sql)) = self.caret_statement(session) else { return };
        let kind = active_file(session).and_then(|f| self.connection_of(&f)).map_or(crate::connections::Kind::Sqlite, |c| c.kind);
        let Some(formatted) = crate::format::format(&sql, kind) else { self.notice = Some("Cannot format: the SQL does not read as tokens".into()); return };
        if formatted == sql { self.notice = Some("Already formatted".into()); return; }
        let state = session.state();
        let Some((tab, key)) = state.active().and_then(|t| Some((t.id(), state.view(t.id())?.snapshot().key()))) else { return };
        let edit = code_core::text::TextEdit { range, text: formatted.into() };
        editor.dispatch(Code::Edit { tab, expected: key, edits: vec![edit], kind: code_core::text::EditKind::Replace });
        self.notice = Some("Formatted".into());
    }

    /// SQL Generate SQL wrote: at the caret of the active file when it runs on the same connection, else copied.
    pub(crate) fn deliver_insert(&mut self, editor: &mut dyn Editor) {
        let Some((id, text)) = self.insert.take() else { return };
        let session = editor.session();
        let here = active_file(session).and_then(|f| self.connection_of(&f)).is_some_and(|c| c.id == id)
            && session.state().active().and_then(|t| session.state().view(t.id())).is_some_and(|v| v.edit_disabled().is_none());
        if here {
            editor.dispatch(Code::InsertText { text, kind: code_core::text::EditKind::Paste });
            self.notice = Some("Inserted at the caret".into());
        } else {
            let name = self.connections.iter().find(|c| c.id == id).map_or(String::new(), |c| c.name.clone());
            self.clipboard = Some(text);
            self.notice = Some(format!("Copied: paste it in a console of {name}"));
        }
    }
}
