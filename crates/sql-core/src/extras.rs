//! The server's sessions (PostgreSQL: who is connected, running what, for how long; cancel a query or end a session),
//! a schema diagram (tables, their keys and the foreign keys between them), and Compare Data (a table's rows on two
//! connections, written ordered and opened in Lenz Diff).
use std::sync::Arc;

use code_core::session::Session;

use crate::{
    Diagram, DiagramTable, Dialog, Pick, PickKind, PickRow, Prompt, PromptKind, Ready, Sql,
    meta::{TableInfo, TableRef},
    work::{DIAGRAM_TABLES, DataCompare, Diagramming, Reading, Then},
};

/// PostgreSQL's client sessions: pid, user, database, state, wait, seconds in the query, the query, this one.
const SESSIONS: &str = "SELECT pid::text, coalesce(usename, ''), coalesce(datname, ''), coalesce(state, ''), coalesce(wait_event_type, ''), \
    coalesce(extract(epoch FROM now() - query_start)::int::text, ''), left(regexp_replace(coalesce(query, ''), '\\s+', ' ', 'g'), 300), \
    CASE WHEN pid = pg_backend_pid() THEN '1' ELSE '0' END FROM pg_stat_activity WHERE backend_type = 'client backend' \
    ORDER BY state = 'active' DESC, query_start NULLS LAST";

impl Sql {
    /// Reads the sessions of link `link` again.
    pub(crate) fn read_sessions(&mut self, link: u64) {
        let Some(l) = self.links.iter().find(|l| l.serial == link) else { return };
        self.serial += 1;
        l.db.read(self.serial, vec![SESSIONS.to_owned()]);
        self.reads.insert(self.serial, Reading::Sessions { link });
    }

    /// The sessions list's rows: user and database, state, time in the query, and the query; this session marked.
    pub(crate) fn session_rows(&self) -> Vec<PickRow> {
        let Some((_, rows)) = &self.sessions else {
            return vec![PickRow { label: "Reading the sessions…".into(), ready: Err("Wait for the list"), ..PickRow::default() }];
        };
        let text = |row: &Vec<Option<String>>, i: usize| row.get(i).cloned().flatten().unwrap_or_default();
        rows.iter().map(|r| {
            let this = text(r, 7) == "1";
            let state = match (text(r, 3).as_str(), text(r, 4).as_str()) { ("", _) => "—".to_owned(), (s, "") => s.to_owned(), (s, w) => format!("{s}, waiting on {w}") };
            let time = match text(r, 5).parse::<u64>() { Ok(s) if s >= 60 => format!(" · {}:{:02} min", s / 60, s % 60), Ok(s) => format!(" · {s} s"), Err(_) => String::new() };
            PickRow {
                label: format!("{} {}@{} · {state}{time}{}", text(r, 0), text(r, 1), text(r, 2), if this { " · this session" } else { "" }),
                detail: text(r, 6),
                ready: if this { Err("This is Lenz SQL's own session") } else { Ok(()) },
                ..PickRow::default()
            }
        }).collect()
    }

    /// Whether session row `i` can be cancelled or ended (`terminate`).
    pub(crate) fn session_ready(&self, i: usize, terminate: bool) -> Ready {
        let rows = self.session_rows();
        let row = rows.get(i).ok_or("No session is selected")?;
        row.ready?;
        if !terminate && self.sessions.as_ref().and_then(|(_, r)| r.get(i)).and_then(|r| r.get(3).cloned().flatten()).as_deref() != Some("active") {
            return Err("It runs no query");
        }
        Ok(())
    }

    /// Cancels the selected session's query, or asks before ending the session (`terminate`).
    pub(crate) fn session_action(&mut self, terminate: bool) {
        let Some(Dialog::Pick(Pick { selected, .. })) = &self.dialog else { return };
        let Some((link, pid)) = self.sessions.as_ref().and_then(|(l, rows)| Some((*l, rows.get(*selected)?.first().cloned().flatten()?))) else { return };
        if !pid.chars().all(|c| c.is_ascii_digit()) { return; }
        if terminate {
            self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::Terminate { link, pid: pid.clone() }, title: format!("End session {pid}?"),
                note: "Its open transaction rolls back and its connection closes.".into(), fields: Vec::new(), focus: 0, submit: "End Session" }));
            return;
        }
        self.session_call(link, &format!("SELECT pg_cancel_backend({pid})"));
        self.notice = Some(format!("Cancelling session {pid}'s query…"));
    }

    /// Runs a session function on link `link`, then lists the sessions again.
    pub(crate) fn session_call(&mut self, link: u64, sql: &str) {
        let Some(l) = self.links.iter().find(|l| l.serial == link) else { return };
        self.serial += 1;
        l.db.read(self.serial, vec![sql.to_owned()]);
        self.reads.insert(self.serial, Reading::SessionAction { link });
    }

    /// Ends session `pid` once asked.
    pub(crate) fn terminate_session(&mut self, link: u64, pid: &str) {
        self.session_call(link, &format!("SELECT pg_terminate_backend({pid})"));
        self.notice = Some(format!("Ending session {pid}…"));
        self.dialog = Some(Dialog::Pick(Pick { kind: PickKind::Sessions, selected: 0, filter: String::new() }));
    }

    /// The connections Compare Data offers for the selected panel table: every other one.
    pub(crate) fn compare_data_rows(&self) -> Vec<PickRow> {
        let Some((c, table, _)) = self.panel_table() else { return Vec::new() };
        self.connections.iter().filter(|o| o.id != c.id).map(|o| {
            // A connection whose schema was read says whether it has the table.
            let has = self.links.iter().find(|l| l.connection.id == o.id).and_then(|l| l.catalog.as_ref())
                .map(|cat| cat.relations.iter().any(|r| r.name.rsplit('.').next().is_some_and(|n| n.trim_matches('"').eq_ignore_ascii_case(table.name()))));
            PickRow { label: format!("{} ({})", o.name, o.kind.label()), detail: format!("compare {} on both", table.name()),
                ready: if has == Some(false) { Err("Its schema has no table of this name") } else { Ok(()) }, ..PickRow::default() }
        }).collect()
    }

    /// Compares the selected panel table's rows with the same table on the `i`th other connection: both are written
    /// as CSV ordered by every column, then Lenz Diff opens on the two files.
    pub(crate) fn start_data_compare(&mut self, i: usize) {
        let Some((c, table, _)) = self.panel_table().map(|(c, t, v)| (c.clone(), t, v)) else { return };
        let Some(other) = self.connections.iter().filter(|o| o.id != c.id).nth(i).cloned() else { return };
        let width = self.links.iter().find(|l| l.connection.id == c.id).and_then(|l| l.catalog.as_ref())
            .and_then(|cat| cat.relations.iter().find(|r| TableRef::of_catalog(c.kind, &r.name).as_ref() == Some(&table))).map_or(1, |r| r.columns.len().max(1));
        let order = (1..=width).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
        let folder = self.config.compare.join("data");
        if let Err(e) = std::fs::create_dir_all(&folder) { self.notice = Some(format!("Cannot compare: {}: {e}", folder.display())); return; }
        let mut sides = Vec::new();
        for connection in [&c, &other] {
            self.open(&connection.id);
            let Some(link) = self.links.iter().find(|l| l.connection.id == connection.id) else { self.notice = Some(format!("Cannot open {}", connection.name)); return };
            // The other side names the table as its own catalog does, else as the first does.
            let name = if connection.id == c.id { table.sql.clone() } else {
                link.catalog.as_ref().and_then(|cat| cat.relations.iter().find(|r| r.name.rsplit('.').next().is_some_and(|n| n.trim_matches('"').eq_ignore_ascii_case(table.name()))))
                    .and_then(|r| TableRef::of_catalog(connection.kind, &r.name)).map_or_else(|| crate::meta::quote(table.name()), |t| t.sql)
            };
            self.serial += 1;
            let file = folder.join(format!("{}.{}.csv", crate::connections::folder_name(&connection.id), crate::connections::folder_name(table.name())));
            link.db.export(self.serial, format!("SELECT * FROM {name} ORDER BY {order}"), crate::export::Format::Csv, file.clone());
            sides.push((link.serial, self.serial, file, None, connection.name.clone()));
        }
        self.data_compare = Some(DataCompare { sides });
        self.notice = Some(format!("Reading {} on {} and {}…", table.name(), c.name, other.name));
    }

    /// An export of Compare Data arrived; with both, Lenz Diff opens on them. Returns whether it was one of its.
    pub(crate) fn data_compared(&mut self, export: u64, outcome: Result<usize, String>) -> bool {
        let Some(d) = &mut self.data_compare else { return false };
        let Some(side) = d.sides.iter_mut().find(|s| s.1 == export) else { return false };
        side.3 = Some(outcome);
        if d.sides.iter().any(|s| s.3.is_none()) { return true; }
        let Some(d) = self.data_compare.take() else { return true };
        if let Some((name, e)) = d.sides.iter().find_map(|s| match &s.3 { Some(Err(e)) => Some((s.4.clone(), e.clone())), _ => None }) {
            self.notice = Some(format!("Compare Data: {name}: {e}"));
            return true;
        }
        let exe = self.config.exe.clone().unwrap_or_default();
        match code_core::session::lenz_diff_beside(&exe, self.config.terminal, "Compare Data", "Lenz SQL") {
            Ok(program) => {
                let args = vec!["--no-index".to_owned(), d.sides[0].2.to_string_lossy().into_owned(), d.sides[1].2.to_string_lossy().into_owned()];
                self.launch = Some(lenz_content::open::Launch { program, args, cwd: None });
                let rows = |s: &crate::work::Side| match &s.3 { Some(Ok(n)) => *n, _ => 0 };
                self.notice = Some(format!("Comparing {} ({} rows) with {} ({} rows) in Lenz Diff", d.sides[0].4, rows(&d.sides[0]), d.sides[1].4, rows(&d.sides[1])));
            }
            Err(e) => {
                self.dialog = Some(Dialog::Value { title: "Compare Data".into(), text: e.clone(), cell: None });
                self.notice = Some(e);
            }
        }
        true
    }

    /// Describes the target connection's tables (those the panel shows, up to [`DIAGRAM_TABLES`]) for the diagram.
    pub(crate) fn start_diagram(&mut self, editor: &Session) {
        let Some(c) = self.target(editor).cloned() else { return };
        let Some(link) = self.links.iter().find(|l| l.connection.id == c.id) else { return };
        let serial = link.serial;
        let names: Vec<String> = link.catalog.as_ref().map(|cat| cat.relations.iter().filter(|r| !r.view)
            .filter(|r| crate::panel::split_schema(&r.name).filter(|_| !c.kind.file()).is_none_or(|(s, _)| !self.panel.is_hidden(&c.id, s)))
            .map(|r| r.name.clone()).take(DIAGRAM_TABLES).collect()).unwrap_or_default();
        let tables: Vec<TableRef> = names.iter().filter_map(|n| TableRef::of_catalog(c.kind, n)).collect();
        if tables.is_empty() { self.notice = Some("The schema has no tables".into()); return; }
        self.diagramming = Some(Diagramming { link: serial, waiting: tables.len(), tables: Vec::new(), title: format!("Schema of {}", c.name) });
        self.notice = Some(format!("Reading {} tables…", tables.len()));
        for table in tables { self.describe(serial, table, Then::Diagram); }
    }

    /// A table of the diagram described (or not); with every one, the diagram opens.
    pub(crate) fn diagram_table(&mut self, link: u64, info: Option<Arc<TableInfo>>) {
        let Some(d) = self.diagramming.as_mut().filter(|d| d.link == link) else { return };
        d.waiting = d.waiting.saturating_sub(1);
        if let Some(info) = info { d.tables.push(info); }
        if d.waiting > 0 { return; }
        let Some(d) = self.diagramming.take() else { return };
        self.dialog = Some(Dialog::Diagram(diagram(d.title, &d.tables)));
        self.notice = None;
    }

    pub(crate) fn pick_extra(&self, kind: PickKind) -> Option<(String, Vec<PickRow>)> {
        match kind {
            PickKind::Sessions => Some(("Sessions".to_owned(), self.session_rows())),
            PickKind::CompareData => {
                let name = self.panel_table().map_or(String::new(), |(_, t, _)| t.name().to_owned());
                Some((format!("Compare {name}'s data with"), self.compare_data_rows()))
            }
            _ => None,
        }
    }
}

/// The diagram of `tables`: their columns with keys and references, and a link per foreign key whose table is there.
pub(crate) fn diagram(title: String, tables: &[Arc<TableInfo>]) -> Diagram {
    let mut tables: Vec<&Arc<TableInfo>> = tables.iter().collect();
    tables.sort_by_key(|t| t.table.as_ref().map(|t| t.sql.clone()));
    let name = |t: &TableInfo| t.table.as_ref().map_or(String::new(), |t| t.sql.clone());
    let short = |sql: &str| sql.rsplit('.').next().unwrap_or(sql).trim_matches('"').to_ascii_lowercase();
    let out_tables: Vec<DiagramTable> = tables.iter().map(|t| DiagramTable {
        name: t.table.as_ref().map_or(String::new(), |t| t.parts.join(".")),
        table: t.table.clone(),
        view: t.view,
        columns: t.columns.iter().map(|c| (c.name.clone(), c.data_type.clone(), t.primary_key.contains(&c.name),
            t.foreign_keys.iter().any(|f| f.columns.contains(&c.name)))).collect(),
    }).collect();
    let mut links = Vec::new();
    for (i, t) in tables.iter().enumerate() {
        for fk in &t.foreign_keys {
            let Some(j) = tables.iter().position(|o| short(&name(o)) == short(&fk.table)) else { continue };
            links.push(((i, fk.columns.first().cloned().unwrap_or_default()), (j, fk.references.first().cloned().unwrap_or_default())));
        }
    }
    Diagram { title, tables: out_tables, links, selected: 0 }
}
