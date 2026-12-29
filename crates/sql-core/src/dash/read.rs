//! A dashboard's readings: on sessions of its own that only read, one query at a time on each connection.
use std::{path::{Path, PathBuf}, sync::Arc, time::{Duration, Instant}};

use super::{board::{Board, Source, today}, file::{Sheet, Tile}, values};
use crate::{Sql, connections::{Connection, Kind}, db::{Db, Event}, export::plain_read, params, saved, split, statement::Statement};

/// The memory the rows of all dashboards take together at most.
const MOST: usize = 512 << 20;
/// The largest chart file read.
const LARGE: u64 = 1 << 20;
const WROTE: &str = "Allow Writes is on for its connection, and then nothing else can read a DuckDB file: choose Read-Only first";

/// A query of a dashboard, waiting or on its way.
#[derive(Debug)]
pub(super) struct Reading {
    board: PathBuf,
    /// The connection's id and the SQL.
    key: (String, String),
    /// Its rows as they come, once it was sent.
    sent: Option<Statement>,
    /// Nobody waits for it any more; its session does until it ends.
    dropped: bool,
}

impl Reading {
    pub(super) fn of(&self, path: &Path) -> bool { self.board == path }
    pub(super) fn idle(&self) -> bool { self.sent.is_none() }
}

/// A connection's session for dashboards.
pub(super) struct Seat { connection: Connection, serial: u64, db: Db, open: bool }

/// A path without `.` and `..`.
pub(crate) fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part { std::path::Component::ParentDir if out.file_name().is_some() => { out.pop(); } std::path::Component::CurDir => {} part => out.push(part) }
    }
    out
}

impl Sql {
    /// What tile `t` of the dashboard in `folder` is read from, or why it cannot be; the parameters its SQL names go to
    /// `wanted`.
    pub(crate) fn dash_source(&self, folder: &Path, t: &Tile, sheet: &Sheet, wanted: &mut Vec<String>) -> Result<Source, String> {
        let Some(file) = &t.file else { return Err(String::new()) };
        let path = plain(&folder.join(file));
        if std::fs::metadata(&path).is_ok_and(|m| m.len() > LARGE) { return Err(format!("{} is too large for a chart", path.display())); }
        let text = std::fs::read_to_string(&path).map_err(|e| match e.kind() { std::io::ErrorKind::NotFound => format!("There is no file {file}"), _ => format!("Cannot read {file}: {e}") })?;
        let connection = match (&t.connection, crate::consoles::folder_of(&self.consoles, &path)) {
            (Some(name), _) => self.connections.iter().find(|c| c.name == *name).ok_or_else(|| format!("There is no connection called {name} here: add one with this name"))?,
            (None, Some(id)) => self.connections.iter().find(|c| c.id == id).ok_or("Its connection was deleted")?,
            (None, None) => return Err("Its connection is not known: write connection = \"…\" under this chart".into()),
        };
        let statements = split::statements(&text, connection.kind);
        let [only] = statements.as_slice() else { return Err(if statements.is_empty() { "Its file has no query" } else { "Its file has more than one statement" }.into()) };
        let sql = text.get(only.clone()).unwrap_or_default();
        let chart = saved::above(&text, only.start);
        let found = params::placeholders(sql, connection.kind);
        let bare = |name: &str| name.trim_start_matches([':', '@', '$']).to_owned();
        let names: Vec<String> = params::names(&found).iter().map(|n| bare(n)).collect();
        for name in &names { if !wanted.contains(name) { wanted.push(name.clone()); } }
        let today = today();
        let given: Vec<(String, String)> = names.into_iter().map(|n| { let v = values::literal(&n, &sheet.parameters, connection.kind, today)?; Ok((n, v)) }).collect::<Result<_, String>>()?;
        let sql = params::substitute(sql, &found, |n| given.iter().find(|(name, _)| *name == bare(n)).map(|(_, v)| v.clone()));
        if !plain_read(&sql) { return Err("It is not a query that only reads, so it does not run here".into()); }
        let title = chart.as_ref().map(|c| c.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        Ok(Source { path, connection: connection.id.clone(), sql, title, wish: chart.map(|c| c.wish) })
    }

    /// Reads the charts of the dashboard at `path` that have no rows for their query yet, or all of them (`again`); asks
    /// first where the user has not agreed yet.
    pub(super) fn dash_want(&mut self, path: &Path, again: bool) {
        let own = path.starts_with(self.dash_folder());
        let Some(board) = self.dash.open.get_mut(path) else { return };
        let due = |c: &super::board::Cell| c.source.as_ref().filter(|s| again || c.failed.is_none() && c.from.as_ref().is_none_or(|f| (f.0.as_str(), f.1.as_str()) != s.key())).map(|s| (s.connection.clone(), s.sql.clone()));
        let mut keys: Vec<(String, String)> = Vec::new();
        // In reading order, those in view first.
        let mut order: Vec<usize> = (0..board.cells.len()).collect();
        let seen = |i: &usize| board.slots.get(*i).is_some_and(|s| s.y < board.scroll.saturating_add(board.view.lines) && s.y.saturating_add(s.height) > board.scroll);
        order.sort_by_key(|i| !seen(i));
        for key in order.iter().filter_map(|i| due(&board.cells[*i])) { if !keys.contains(&key) { keys.push(key); } }
        // Before the first reading from a Production connection, or for a dashboard that came from elsewhere.
        let asks: Vec<&Connection> = self.connections.iter().filter(|c| (c.production || !own) && !board.allowed.contains(&c.id) && keys.iter().any(|k| k.0 == c.id)).collect();
        board.asks = (!asks.is_empty()).then(|| {
            let n = keys.iter().filter(|k| asks.iter().any(|c| c.id == k.0)).count();
            let on: Vec<String> = asks.iter().map(|c| if c.production { format!("{} (Production)", c.name) } else { c.name.clone() }).collect();
            format!("This dashboard runs {n} {} on {}.", if n == 1 { "query" } else { "queries" }, on.join(" and "))
        });
        let waits: Vec<String> = asks.iter().map(|c| c.id.clone()).collect();
        keys.retain(|k| !waits.contains(&k.0));
        // What nobody shows any more is not read to its end.
        let wanted: Vec<(String, String)> = board.cells.iter().filter_map(|c| c.source.as_ref()).map(|s| (s.connection.clone(), s.sql.clone())).collect();
        for key in &keys { for cell in board.cells.iter_mut().filter(|c| c.source.as_ref().is_some_and(|s| s.key() == (key.0.as_str(), key.1.as_str()))) { cell.reading = true; } }
        self.dash_drop(|r| r.board == path && !wanted.contains(&r.key));
        for key in keys {
            if self.dash.readings.iter().any(|r| r.board == path && r.key == key && !r.dropped) { continue; }
            self.dash.readings.push(Reading { board: path.to_owned(), key, sent: None, dropped: false });
        }
        self.dash_pump();
    }

    /// Gives up the readings `which` picks: a waiting one goes, a running one is stopped.
    pub(super) fn dash_drop(&mut self, which: impl Fn(&Reading) -> bool) {
        let seats = &self.dash.seats;
        self.dash.readings.retain_mut(|r| {
            if r.dropped || !which(r) { return true; }
            let Some(s) = &r.sent else { return false };
            r.dropped = true;
            if let Some(seat) = seats.iter().find(|s| s.connection.id == r.key.0) { if s.fetching { seat.db.stop_fetch(s.fetch); } else { seat.db.stop(s.id..=s.id); } }
            true
        });
    }

    /// Sends each connection its next query, on a session opened for it.
    pub(super) fn dash_pump(&mut self) {
        let connections = &self.connections;
        self.dash.seats.retain(|s| connections.iter().any(|c| c.id == s.connection.id && c.same_session(&s.connection)));
        let seats = &self.dash.seats;
        // A session that is gone took its query with it.
        for r in &mut self.dash.readings { if r.sent.is_some() && !seats.iter().any(|s| s.connection.id == r.key.0) { r.sent = None; } }
        self.dash.readings.retain(|r| !r.dropped || r.sent.is_some());
        let mut waiting: Vec<String> = Vec::new();
        for r in &self.dash.readings { if !waiting.contains(&r.key.0) { waiting.push(r.key.0.clone()); } }
        // DuckDB's session is a process that holds the file: it goes as soon as it has nothing to do.
        self.dash.seats.retain(|s| s.connection.kind != Kind::Duckdb || waiting.contains(&s.connection.id));
        for id in waiting {
            let Some(connection) = self.connections.iter().find(|c| c.id == id).cloned() else { self.dash_fails(&id, "Its connection was deleted"); continue };
            let written = connection.kind == Kind::Duckdb && self.links.iter().any(|l| l.connection.id == id && l.writes);
            if written { self.dash_leaves(&id); self.dash_fails(&id, WROTE); continue; }
            if !self.dash.seats.iter().any(|s| s.connection.id == id) {
                self.serial += 1;
                match Db::open(&connection, self.serial, &self.secrets(), self.duckdb_cli(), false, self.outbox.clone()) {
                    Ok(db) => self.dash.seats.push(Seat { connection, serial: self.serial, db, open: false }),
                    Err(e) => { self.dash_fails(&id, &e); continue; }
                }
            }
            let (Some(seat), now) = (self.dash.seats.iter().find(|s| s.connection.id == id).filter(|s| s.open), (self.config.clock)()) else { continue };
            if self.dash.readings.iter().any(|r| r.key.0 == id && r.sent.is_some()) { continue; }
            let Some(next) = self.dash.readings.iter_mut().find(|r| r.key.0 == id) else { continue };
            self.serial += 1;
            next.sent = Some(Statement::new(self.serial, 0..0, next.key.1.clone(), now));
            seat.db.run(self.serial, next.key.1.clone());
        }
    }

    /// Every reading on connection `id` ends with `why`.
    fn dash_fails(&mut self, id: &str, why: &str) {
        let (gone, stay): (Vec<Reading>, Vec<Reading>) = std::mem::take(&mut self.dash.readings).into_iter().partition(|r| r.key.0 == id);
        self.dash.readings = stay;
        for r in gone.iter().filter(|r| !r.dropped) { self.dash_done(r, Err(why)); }
    }

    fn dash_done(&mut self, r: &Reading, read: Result<&Statement, &str>) {
        let now = (self.config.clock)();
        if let Some(board) = self.dash.open.get_mut(&r.board) { board.arrived((&r.key.0, &r.key.1), read.map(|s| &s.rows), read.map_or(0, |s| s.id), now); }
    }

    /// Before connection `id` opens for writing: a DuckDB file has one writer and then no other reader.
    pub(crate) fn dash_leaves(&mut self, id: &str) { self.dash.seats.retain(|s| s.connection.id != id || s.connection.kind != Kind::Duckdb); }

    /// The memory the rows of the open dashboards take.
    fn dash_held(&self) -> usize { self.dash.open.values().flat_map(|b| &b.cells).filter_map(|c| c.shown.as_ref()).map(|s| s.rows.held()).sum() }

    /// Takes an event of a dashboard's session, or gives it back.
    pub(crate) fn dash_event(&mut self, event: Event) -> Option<Event> {
        let serial = match &event {
            Event::Due => { self.dash.alarm = false; return None; }
            Event::Opened { connection, .. } | Event::Page { connection, .. } | Event::Failed { connection, .. } => *connection,
            _ => return Some(event),
        };
        let Some(seat) = self.dash.seats.iter_mut().find(|s| s.serial == serial) else { return Some(event) };
        let id = seat.connection.id.clone();
        match event {
            Event::Opened { catalog: Ok(_), .. } => seat.open = true,
            Event::Opened { catalog: Err(e), .. } => {
                self.dash.seats.retain(|s| s.serial != serial);
                self.dash_fails(&id, &e);
            }
            Event::Page { statement, columns, rows, more, changes, elapsed, .. } => {
                let held = self.dash_held();
                let at = self.dash.readings.iter().position(|r| r.sent.as_ref().is_some_and(|s| s.id == statement))?;
                self.serial += 1;
                let fetch = self.serial;
                let seat = self.dash.seats.iter().find(|s| s.serial == serial)?;
                let r = &mut self.dash.readings[at];
                let s = r.sent.as_mut()?;
                let mut keep = !r.dropped && s.page(columns, rows, more, changes, elapsed);
                if keep && held + s.rows.held() > MOST {
                    let rows = Arc::make_mut(&mut s.rows);
                    (rows.truncated, rows.more, keep) = (true, false, false);
                }
                if keep {
                    (s.fetching, s.fetch) = (true, fetch);
                    seat.db.fetch(statement, fetch);
                    return None;
                }
                if more { seat.db.close(statement); }
                let r = self.dash.readings.remove(at);
                if let Some(s) = r.sent.as_ref().filter(|_| !r.dropped) { self.dash_done(&r, Ok(s)); }
            }
            Event::Failed { statement, error, .. } => {
                let at = self.dash.readings.iter().position(|r| r.sent.as_ref().is_some_and(|s| s.id == statement))?;
                let r = self.dash.readings.remove(at);
                if !r.dropped { self.dash_done(&r, Err(crate::restarted(&error).unwrap_or(&error))); }
            }
            _ => {}
        }
        self.dash_pump();
        None
    }

    /// Has a thread wake Lenz while a dashboard in front is read again by itself: once a minute at most.
    pub(super) fn dash_alarm(&mut self, due: Option<Instant>, now: Instant) {
        let Some(due) = due.filter(|_| !self.dash.alarm) else { return };
        let (left, outbox) = (due.saturating_duration_since(now).min(Duration::from_secs(60)) + Duration::from_millis(50), self.outbox.clone());
        self.dash.alarm = std::thread::Builder::new().name("lenz-sql-dashboard".into()).spawn(move || {
            std::thread::sleep(left);
            let _ = outbox.send_blocking(Event::Due);
        }).is_ok();
    }

    /// The page of `text` for `board`, its charts' files read again.
    pub(super) fn dash_take(&self, folder: &Path, text: Arc<str>, board: &mut Board) {
        match super::file::parse(&text) {
            Ok(sheet) => {
                let mut wanted = Vec::new();
                let sources = sheet.tiles.iter().map(|t| self.dash_source(folder, t, &sheet, &mut wanted)).collect();
                (board.problem, board.wanted) = (None, wanted);
                board.take(sheet, sources);
            }
            Err(why) => board.problem = Some(why),
        }
        board.text = text.to_string();
    }
}
