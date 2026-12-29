//! Explain Plan and Run and Explain: asking the database for a statement's plan, its result tab, and its place in the
//! file's text.
use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, Instant};

use code_core::session::{Command as Code, Selection, Session};
use sqlparser::tokenizer::{Token, Tokenizer};

use crate::connections::Kind;
use crate::plan::{self, tab::{Do, Made, Tab}};
use crate::result::Value;
use crate::work::{NO_RESULT, Reading};
use crate::{Area, Dialog, Editor, Event, Mode, Ready, Results, Sql, State, Statement, Waiting, active_file, meta, split};

const NO_PLAN: &str = "No plan is shown: use Explain Plan first";
const CHANGES: &str = "Run and Explain would carry out this change. Explain Plan shows its plan without running it";
const QUERIES: &str = "Only a query has a plan with real numbers";

/// Whether Run and Explain may run `sql`: one statement that only reads, as far as its words tell. A function it calls
/// may write, as with Run.
pub(crate) fn measurable(sql: &str, kind: Kind) -> Ready {
    match kind {
        Kind::Sqlite => return Err("SQLite does not count a plan's steps here"),
        Kind::Redshift => return Err("Redshift has no real numbers in its plan"),
        Kind::Postgresql | Kind::Duckdb => {}
    }
    let Ok(tokens) = Tokenizer::new(split::dialect(kind), sql).tokenize() else { return Err("Lenz SQL cannot read this statement, nor tell whether it changes anything") };
    let tokens: Vec<&Token> = tokens.iter().filter(|t| !matches!(t, Token::Whitespace(_))).collect();
    let word = |i: usize| match tokens.get(i) { Some(Token::Word(w)) if w.quote_style.is_none() => Some(w.value.to_ascii_uppercase()), _ => None };
    let is = |i: usize, of: &[&str]| word(i).is_some_and(|w| of.contains(&w.as_str()));
    let first = tokens.iter().take_while(|t| matches!(t, Token::LParen)).count();
    if !is(first, &["SELECT", "WITH", "VALUES", "TABLE", "FROM"]) {
        return Err(if is(first, &["SHOW", "DESCRIBE", "DESC", "SUMMARIZE", "EXPLAIN", "PRAGMA", "SET", "RESET", "USE", "BEGIN", "COMMIT", "ROLLBACK", "END"]) { QUERIES } else { CHANGES });
    }
    // Between a common table expression and what follows it these may stand, and hide where that begins.
    let loose = (0..tokens.len()).any(|i| is(i, &["CYCLE", "SEARCH"]));
    let changes = (0..tokens.len()).any(|i| {
        if is(i, &["INTO"]) { return true; }
        if !is(i, &["INSERT", "UPDATE", "DELETE", "MERGE"]) || !matches!(tokens.get(i + 1), Some(Token::Word(_))) { return false; }
        let before = i.checked_sub(1);
        before.and_then(|b| tokens.get(b)).is_some_and(|t| matches!(t, Token::LParen | Token::RParen)) || loose && !before.is_some_and(|b| is(b, &["FOR", "KEY"]))
    });
    if changes { Err(CHANGES) } else { Ok(()) }
}

/// Where the shown plan's statement stands in its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stands {
    pub statement: u64,
    /// Its first byte and 0-based line; `None` when its text changed.
    pub at: Option<(usize, usize)>,
}

impl Sql {
    /// The one statement at the caret or selected, to explain.
    fn explained(&self, editor: &Session) -> Result<(Range<usize>, String), &'static str> {
        let none = "No statement here to explain";
        let (range, text) = self.caret_statement(editor).ok_or(none)?;
        let kind = self.active_link(editor).map_or(Kind::Sqlite, |l| l.connection.kind);
        match split::statements(&text, kind).as_slice() {
            [] => Err(none),
            [one] => Ok((range.start + one.start..range.start + one.end, text.get(one.clone()).unwrap_or_default().to_owned())),
            _ => Err("Select one statement to explain"),
        }
    }

    pub(crate) fn explain_ready(&self, mode: Mode, editor: &Session) -> Ready {
        self.runnable(editor)?;
        let (_, sql) = self.explained(editor)?;
        if mode == Mode::Measure { measurable(&sql, self.active_link(editor).ok_or(crate::NO_CONNECTION)?.connection.kind)?; }
        Ok(())
    }

    /// Explains the statement at the caret or selected; its parameters are asked for first.
    pub(crate) fn explain_run(&mut self, mode: Mode, editor: &Session) {
        let Ok((range, sql)) = self.explained(editor) else { return };
        let state = editor.state();
        let Some((file, view)) = state.active().and_then(|t| Some((t.source().to_path_buf(), state.view(t.id())?))) else { return };
        self.launch(Waiting { file, key: view.snapshot().key(), statements: vec![(range, sql)], values: None, saved: Vec::new(), mode }, false);
    }

    /// Opens the Plan tab of `waiting`'s statement and asks for its plan, by itself or with the statement's run.
    /// `written`: its text before its parameters got their values.
    pub(crate) fn plan_open(&mut self, waiting: Waiting, written: Option<String>, link: u64) {
        let Some((range, sql)) = waiting.statements.into_iter().next() else { return };
        let Some(l) = self.links.iter().find(|l| l.serial == link) else { return };
        let (kind, name) = (l.connection.kind, l.connection.name.clone());
        let measured = waiting.mode == Mode::Measure;
        if measured && let Err(why) = measurable(&sql, kind) { self.notice = Some(why.to_owned()); return; }
        let views = l.catalog.as_ref().and_then(|c| meta::views_query(kind, &sql, c));
        self.serial += 1;
        let mut s = Statement::new(self.serial, range, sql, Instant::now());
        self.serial += 1;
        s.written = written.filter(|w| *w != s.sql);
        s.plan = Some(Box::new(Tab::new(kind, measured, self.serial)));
        s.state = if measured { State::Queued } else { State::Running };
        let (id, request, asked) = (s.id, self.serial, meta::plan_query(kind, &s.sql, false));
        if measured {
            // The run takes the session from any result still open on it.
            if let Some(results) = self.results.get(&waiting.file) { self.close(results); }
            self.end_cursors(&name);
        }
        let results = self.results.entry(waiting.file.clone()).or_insert_with(|| Results { statements: Vec::new(), shown: 0, connection: name, total: None });
        // It takes the place of the file's last plan, unless that is kept.
        match results.statements.iter_mut().enumerate().find(|(_, o)| o.plan.is_some() && !o.kept) {
            Some((i, old)) => { *old = s; results.shown = i; }
            None => { results.statements.push(s); results.shown = results.statements.len() - 1; }
        }
        self.area = Area::Results;
        if let Some(sql) = views {
            self.serial += 1;
            self.reads.insert(self.serial, Reading::PlanViews { statement: id });
            if let Some(l) = self.links.iter().find(|l| l.serial == link) { l.db.read(self.serial, vec![sql]); }
        }
        if measured {
            self.begin(waiting.file, waiting.key, link, id);
        } else {
            self.reads.insert(request, Reading::Plan { statement: id, link, text: false });
            if let Some(l) = self.links.iter().find(|l| l.serial == link) { l.db.read(request, vec![asked]); }
            self.notice = Some("Explaining…".into());
        }
    }

    /// The definitions of the views a statement names, for finding the places of its steps.
    pub(crate) fn plan_views(&mut self, statement: u64, tables: Result<Vec<crate::db::Table>, String>) {
        // Without them a step of a view is only not marked.
        let Some(tab) = self.find(statement).and_then(|s| s.plan.as_mut()) else { return };
        tab.views = tables.unwrap_or_default().into_iter().flatten().filter_map(|row| match row.as_slice() { [Some(name), Some(text), ..] => Some((name.clone(), text.clone())), _ => None }).collect();
    }

    /// The database's answer to Explain Plan; `text`: it was asked for its own text already.
    pub(crate) fn plan_read(&mut self, request: u64, statement: u64, link: u64, text: bool, tables: Result<Vec<crate::db::Table>, String>) {
        let open = self.links.iter().any(|l| l.serial == link);
        let Some(s) = self.find(statement) else { return };
        let (sql, at) = (s.sql.clone(), s.at);
        let Some(kind) = s.plan.as_ref().filter(|t| t.working == Some(request)).map(|t| t.kind) else { return };
        match tables {
            Ok(tables) => {
                let rows = tables.into_iter().next().unwrap_or_default();
                let answer = if text { meta::plan(kind, &rows) } else { meta::plan_answer(kind, &rows) };
                self.plan_make(statement, link, answer, at.elapsed());
            }
            // An older version may know its text only.
            Err(_) if !text && matches!(kind, Kind::Postgresql | Kind::Duckdb) && open => {
                self.reads.insert(request, Reading::Plan { statement, link, text: true });
                if let Some(l) = self.links.iter().find(|l| l.serial == link) { l.db.read(request, vec![meta::explain_query(kind, &sql)]); }
            }
            Err(e) => {
                s.state = State::Failed(e);
                s.elapsed = Some(at.elapsed());
                if let Some(tab) = &mut s.plan { tab.working = None; }
                self.notice = Some("Cannot explain this statement".into());
            }
        }
    }

    /// The plan that came with a run's statement in place of its rows.
    pub(crate) fn plan_page(&mut self, statement: u64, link: u64, rows: Vec<Vec<Value>>, elapsed: Duration) {
        let Some(kind) = self.find(statement).and_then(|s| Some(s.plan.as_ref()?.kind)) else { return };
        let rows: crate::db::Table = rows.into_iter().map(|r| r.into_iter().map(|v| match v { Value::Null => None, Value::Text(t) => Some(t), v => Some(v.display().into_owned()) }).collect()).collect();
        self.plan_make(statement, link, meta::plan_answer(kind, &rows), elapsed);
    }

    /// Reads the plan and finds the places of its steps, beside the frame.
    fn plan_make(&mut self, statement: u64, link: u64, answer: String, elapsed: Duration) {
        let catalog = self.links.iter().find(|l| l.serial == link).and_then(|l| l.catalog.clone());
        let outbox = self.outbox.clone();
        let Some(s) = self.find(statement) else { return };
        let sql = s.text().to_owned();
        let Some(tab) = s.plan.as_mut() else { return };
        let Some(request) = tab.working else { return };
        let (kind, measured, views) = (tab.kind, tab.measured, std::mem::take(&mut tab.views));
        let sent = std::thread::Builder::new().name("lenz-sql-plan".into()).spawn(move || {
            let made = Made::new(plan::read(kind, &sql, &answer, measured, catalog.as_deref(), &views), answer, &sql);
            let _ = outbox.send_blocking(Event::Planned { statement, request, made: Box::new(made), elapsed });
        });
        if let Err(e) = sent {
            tab.working = None;
            s.state = State::Failed(format!("Cannot read the plan: {e}"));
        }
    }

    /// A plan is made; one asked for again meanwhile, or whose tab closed, is dropped.
    pub(crate) fn planned(&mut self, statement: u64, request: u64, made: Made, elapsed: Duration) {
        let Some(s) = self.find(statement) else { return };
        let Some(tab) = s.plan.as_mut().filter(|t| t.working == Some(request)) else { return };
        tab.take(made);
        let measured = tab.measured;
        (s.state, s.elapsed) = (State::Done, Some(elapsed));
        s.replan();
        if !measured { self.notice = Some("Explained: nothing ran".into()); }
    }

    /// Whether a plan is on its way, in any file.
    pub(crate) fn plan_busy(&self) -> bool { self.results.values().flat_map(|r| &r.statements).any(|s| s.state == State::Running && s.plan.is_some()) }

    pub(crate) fn plan_ready(&self, what: Do, editor: &Session) -> Ready {
        let s = self.results(editor).and_then(Results::shown).ok_or(NO_RESULT)?;
        let tab = s.plan.as_ref().ok_or(NO_PLAN)?;
        if s.state != State::Done { return Err(if tab.working.is_some() { "The plan is on its way" } else { "The database gave no plan" }); }
        if what == Do::Text { return Ok(()); }
        let plan = tab.plan.as_ref().ok_or("Lenz SQL cannot read this plan: its text is shown")?;
        match what {
            Do::Text => Ok(()),
            Do::Every if plan.steps.iter().any(|s| s.quiet) => Ok(()),
            Do::Every => Err("Every step is shown"),
            Do::Step(i) => plan.steps.get(i).map(|_| ()).ok_or("No such step"),
            Do::Notes | Do::Place => {
                if let Some(why) = plan.unplaced { return Err(why); }
                if self.stands(editor, s).is_none() { return Err("The statement changed since: explain it again"); }
                if what == Do::Place { tab.place(*s.order.get(s.cursor.0).ok_or("No step is selected")?)?; }
                Ok(())
            }
        }
    }

    pub(crate) fn plan_run(&mut self, what: Do, editor: &mut dyn Editor) {
        match what {
            Do::Text => {
                let Some(tab) = self.results(editor.session()).and_then(Results::shown).and_then(|s| s.plan.as_ref()) else { return };
                self.dialog = Some(Dialog::Pages { title: "Query Plan".into(), pages: tab.pages(), page: 0 });
            }
            Do::Every => self.with_shown(editor.session(), |s| {
                let Some(tab) = &mut s.plan else { return };
                let step = s.order.get(s.cursor.0).and_then(|r| tab.step(*r)).map(|(i, _)| i);
                tab.every = !tab.every;
                s.replan();
                if let Some(step) = step { s.select_step(step); }
            }),
            Do::Notes => self.with_shown(editor.session(), |s| if let Some(tab) = &mut s.plan { tab.noted = !tab.noted; }),
            Do::Step(i) => {
                self.with_shown(editor.session(), |s| s.select_step(i));
                self.area = Area::Results;
                if self.plan_ready(Do::Place, editor.session()).is_ok() { self.reveal_step(editor); }
            }
            Do::Place => {
                self.reveal_step(editor);
                self.area = Area::Editor;
            }
        }
    }

    /// Puts the caret at the selected step's place.
    fn reveal_step(&mut self, editor: &mut dyn Editor) {
        let session = editor.session();
        let Some((at, place)) = self.results(session).and_then(Results::shown).and_then(|s| Some((self.stands(session, s)?, s.plan.as_ref()?.place(*s.order.get(s.cursor.0)?).ok()?))) else { return };
        let head = at.0 + place.start;
        // Its row is selected already, among several of that place.
        self.told.caret = active_file(session).map(|f| (f, head));
        editor.dispatch(Code::Select(Selection { anchor: head, head }));
    }

    /// Where statement `s` of the active file stands in its text now: its first byte and line.
    pub(crate) fn stands(&self, editor: &Session, s: &Statement) -> Option<(usize, usize)> {
        if let Some(known) = self.standing.as_ref().filter(|(_, k)| k.statement == s.id) {
            let (key, known) = known;
            if self.snapshot_key(editor) == Some(*key) { return known.at; }
        }
        self.gutters.get(&active_file(editor)?).filter(|g| Some(g.key) == self.snapshot_key(editor))?.find(s.text(), s.range.start)
    }

    /// The plan whose notes the active file has: the shown one, else its last.
    fn noted<'a>(&self, results: &'a Results) -> Option<&'a Statement> {
        let is = |s: &&Statement| s.state == State::Done && s.plan.as_ref().is_some_and(|t| t.plan.is_some());
        results.shown().filter(is).or_else(|| results.statements.iter().rev().find(is))
    }

    /// Keeps the notes, the lit place and the selected step current with the text, the plan and the caret.
    pub(crate) fn tell_plan(&mut self, editor: &mut dyn Editor) {
        let session = editor.session();
        let file = active_file(session);
        let found = file.as_ref().and_then(|f| self.noted(self.results.get(f)?)).map(|s| (s.id, s.plan.as_ref().is_some_and(|t| t.noted)));
        let key = found.and_then(|_| self.snapshot_key(session));
        self.standing = match (found, key, self.standing.take()) {
            (Some((id, _)), Some(key), Some(old)) if old.0 == key && old.1.statement == id => Some(old),
            (Some((id, _)), Some(key), _) => file.as_ref().and_then(|f| self.results.get(f)?.statements.iter().find(|s| s.id == id)).map(|s| (key, Stands { statement: id, at: self.stands(session, s) })),
            _ => None,
        };
        let at = self.standing.as_ref().and_then(|(_, k)| k.at);
        // The caret in the statement selects its step.
        let caret = file.clone().zip(session.state().selection().map(|s| s.head));
        if caret != self.told.caret {
            if self.area == Area::Editor && let (Some((file, caret)), Some((start, _))) = (&caret, at) {
                let shown = self.results.get_mut(file).and_then(Results::shown_mut).filter(|s| Some(s.id) == found.map(|f| f.0));
                if let Some(s) = shown && let Some(row) = caret.checked_sub(start).and_then(|c| s.plan.as_ref()?.row_at(c)) && let Some(row) = s.order.iter().position(|r| *r == row) {
                    (s.cursor.0, s.anchor) = (row, None);
                }
            }
            self.told.caret = caret;
        }
        let now = file.zip(found.filter(|f| f.1)).zip(at).map(|((file, (id, _)), (_, line))| (file, id, line));
        if now == self.told.notes { return; }
        if let Some((path, ..)) = &self.told.notes && now.as_ref().is_none_or(|n| n.0 != *path) { editor.dispatch(Code::SetHostNotes { path: path.clone(), notes: Vec::new() }); }
        if let Some((path, id, line)) = &now {
            let notes = self.results.get(path).and_then(|r| r.statements.iter().find(|s| s.id == *id)).and_then(|s| s.plan.as_ref()).map_or(Vec::new(), |t| t.notes.iter().map(|n| code_core::host::HostNote { line: n.line + line, ..n.clone() }).collect());
            editor.dispatch(Code::SetHostNotes { path: path.clone(), notes });
        }
        self.told.notes = now;
    }

    /// What key `key` means in the grid while it shows a plan.
    pub fn plan_key(&self, key: char, editor: &Session) -> Option<crate::Command> {
        self.results(editor).and_then(Results::shown)?.plan.as_ref()?;
        Some(crate::Command::Plan(match key { 'g' => Do::Place, 'm' => Do::Every, 'n' => Do::Notes, 't' => Do::Text, _ => return None }))
    }

    /// The selected step's place, while the plan has the keys.
    pub(crate) fn lit(&self, editor: &Session) -> Option<(std::path::PathBuf, Range<usize>)> {
        if self.area != Area::Results { return None; }
        let s = self.results(editor).and_then(Results::shown).filter(|s| s.state == State::Done)?;
        let place = s.plan.as_ref()?.place(*s.order.get(s.cursor.0)?).ok()?;
        let (start, _) = self.stands(editor, s)?;
        Some((active_file(editor)?, start + place.start..start + place.end))
    }
}

impl Statement {
    /// Its plan's rows anew: other steps are shown.
    pub(crate) fn replan(&mut self) {
        let Some(tab) = &mut self.plan else { return };
        self.view = crate::result::View::default();
        self.rows = Arc::new(tab.rows(true));
        (self.cursor, self.anchor) = ((0, self.cursor.1.min(self.rows.columns().len().saturating_sub(1))), None);
        self.reorder();
    }

    /// Selects the row of step `step`, or of the one it is folded into; a filter that hides it goes.
    pub(crate) fn select_step(&mut self, step: usize) {
        let Some(row) = self.plan.as_ref().and_then(|t| t.row_of(step)) else { return };
        if !self.order.contains(&row) {
            self.view = crate::result::View::default();
            self.reorder();
        }
        if let Some(at) = self.order.iter().position(|r| *r == row) { (self.cursor.0, self.anchor) = (at, None); }
    }

    /// The part of cell `column` of fetched row `row` that a bar fills behind its number.
    pub fn bar(&self, row: usize, column: usize) -> Option<f32> { self.plan.as_ref()?.bar(&self.rows, row, column) }

    /// The controls above its rows: a comparison's or a plan's.
    pub fn chips(&self) -> Vec<crate::diff::Chip> {
        match (&self.diff, &self.plan) {
            (Some(diff), _) => diff.chips(),
            (_, Some(tab)) if matches!(self.state, State::Done | State::Queued | State::Running) => tab.chips(),
            _ => Vec::new(),
        }
    }

    /// The lines above its rows, the most telling first, where there is room for `most`: the last says how many are left
    /// out.
    pub fn lines(&self, most: usize) -> Vec<crate::plan::tab::Line> {
        let mut lines = match &self.plan {
            Some(tab) if self.state == State::Done => tab.lines(),
            _ => self.strip().into_iter().map(|(text, opens)| crate::plan::tab::Line { text, opens, warn: false }).collect(),
        };
        let left = lines.len().saturating_sub(most);
        lines.truncate(most);
        if left > 0 && let Some(last) = lines.last_mut() { last.text += &format!(" · {left} more"); }
        lines
    }

    /// The characters column `column` is drawn with at least and at most, where it has its own.
    pub fn width(&self, column: usize) -> Option<(usize, usize)> { Some(self.plan.as_ref()?.width(&self.rows.columns().get(column)?.name)) }
}
