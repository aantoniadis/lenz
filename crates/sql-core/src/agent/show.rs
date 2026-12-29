//! `show_result`: an agent's answer as a result tab of the Agent Console, `agent.sql` in the connection's consoles
//! folder. Its rows come through the agents' session. The query goes into the file, through the editor as one edit; the
//! user's own text there stays. An answer waits until the user, elsewhere in Lenz SQL, has it shown.
use std::ops::Range;

use super::*;
use crate::{Results, answer::{Answer as Shown, CHECKS, Check}, chart::{Kind as Draws, Measure, Stack, TOPS}, colors::{Colors, Hue}, dates::Period, group::Aggregate, pivot::Share,
    saved::{self, Named, SORTS, Wish}, statement::{MAX_KEPT, Statement}};

/// The Agent Console's file name.
pub(crate) const CONSOLE: &str = "agent.sql";
/// The agents' answers a file shows at most, and as many wait: the newest.
const ANSWERS: usize = 16;
/// The rows an agent is told of what it shows.
const TOLD: usize = 20;
/// The longest title and assumption, and the most assumptions.
const WORDS: usize = 200;
const ASSUMES: usize = 5;

const HIDDEN_FAILURE: &str = "It failed while running, and the user keeps this connection's rows from agents, so Lenz SQL does not say why: such a message can hold a value. Ask them, or check the query's types and casts.";
const PIVOTS: &str = "PIVOT makes column names of values, and the user keeps this connection's rows from agents. Group the rows instead.";

/// What `show_result` offers.
pub(super) fn tool(place: Json) -> Tool {
    let words = |all: Vec<String>| Json::from(all);
    Tool {
        name: "show_result", label: "Show Result in Lenz SQL",
        description: "Shows the user the answer to their question in Lenz SQL: runs one read-only statement and opens its rows, as a table or a chart, beside its SQL. \
Use it whenever they ask about their data or for a chart, once `query` has told you what you need; they can then sort, filter, export and change it. You get its columns and first rows. \
Give a chart when the answer is a trend, a comparison or a distribution, and let the database do the grouping. The same `id` replaces an earlier answer of yours.".into(),
        schema: json!({ "type": "object", "additionalProperties": false, "required": ["title", "sql"], "properties": {
            "connection": place,
            "id": { "type": "string", "description": "A short name for this answer, such as revenue-by-country. Give it again to replace the answer." },
            "title": { "type": "string", "description": "What it shows, as a heading: Monthly revenue by country, 2026." },
            "sql": { "type": "string", "description": "One statement that only reads, laid out for a person to read." },
            "assumptions": { "type": "array", "items": { "type": "string" }, "maxItems": ASSUMES, "description": "What you took for granted that would change the answer: Revenue is the sum of orders.total. One short sentence each." },
            "chart": { "type": "object", "additionalProperties": false, "description": "How to draw it. Leave out what you do not need: Lenz SQL chooses it by the columns.", "properties": {
                "kind": { "enum": words(Draws::ALL.map(|k| word(k.label())).to_vec()), "description": "Not pie or donut, unless the user asked for one." },
                "x": { "type": "string", "description": "The column along X, a pie's names, or a pivot table's rows." },
                "y": { "type": "array", "items": { "type": "string" }, "description": "The columns drawn, of numbers. A pivot table without them counts the rows." },
                "series": { "type": "string", "description": "A column whose values split the rows into series, or are a pivot table's columns." },
                "inside": { "type": "array", "items": { "type": "string" }, "maxItems": 2, "description": "Pivot table only: the row columns inside x, the outer one first." },
                "values": { "type": "object", "additionalProperties": { "enum": words(Aggregate::ALL.map(|a| word(a.label())).to_vec()) }, "description": "Pivot table only: how a y column's rows become one value, by its name, where they differ." },
                "show": { "enum": words(Share::ALL.map(|s| s.word().to_owned()).to_vec()), "description": "Pivot table only: the values, or their part of the row's, the column's or all of the total." },
                "totals": { "type": "boolean", "description": "Pivot table only: totals and subtotals, there unless false." },
                "shade": { "type": "boolean", "description": "Pivot table only: colors the cells by their size." },
                "value": { "enum": words(["each".to_owned()].into_iter().chain(Aggregate::ALL.map(|a| word(a.label()))).collect()), "description": "How rows at one place become one value." },
                "by": { "enum": words(Period::ALL.map(|p| word(p.label())).to_vec()), "description": "Groups dates on X." },
                "sort": { "enum": words(SORTS.map(|s| s.0.to_owned()).to_vec()), "description": "The order of bars." },
                "top": { "enum": TOPS, "description": "Only the greatest so many, the rest as Other." },
                "stack": { "enum": words(STACKS.map(|s| s.0.to_owned()).to_vec()) },
                "colors": { "enum": words(Colors::ALL.map(|c| word(c.label())).to_vec()), "description": "The palette. Leave it out unless the user asked." },
                "color": { "type": "object", "additionalProperties": { "type": "string" }, "description": "A color for one series, bar column or slice by its name, as { \"Greece\": \"red\", \"Other\": \"gray\" }: blue, orange, teal, yellow, pink, green, purple, red, gray or #rrggbb. Only to point one out, or when asked." },
            } },
        } }),
        snippet: "Show the user a query's result as a table or a chart in Lenz SQL",
        guideline: format!("Use {} to answer a question about the user's data, rather than printing a table in the terminal", Tool::in_pi("show_result")),
        harmless: HARMLESS, wait: WAIT, late: LATE_TOOL,
    }
}

const STACKS: [(&str, Stack); 3] = [("beside", Stack::Beside), ("stacked", Stack::Stacked), ("percent", Stack::Percent)];

/// Text of the agent's on one line, at most [`WORDS`] long: nothing in it can end a comment.
pub(super) fn one_line(text: &str) -> String {
    let line = text.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(WORDS) { Some((at, _)) => format!("{}…", line.get(..at).unwrap_or_default()), None => line }
}

/// A label as an agent's argument spells it: `count_distinct`.
pub(super) fn word(label: &str) -> String { label.to_lowercase().replace([' ', '-'], "_") }

/// The chart an agent asked for, its columns by name.
fn wish(given: &Json) -> Result<Wish, String> {
    let given = given.as_object().ok_or("`chart` is an object.")?;
    fn one<T>(name: &str, given: &Json, all: impl IntoIterator<Item = (String, T)>) -> Result<T, String> {
        let asked = given.as_str().map(word).ok_or_else(|| format!("`chart.{name}` is a word."))?;
        let mut names = Vec::new();
        for (word, value) in all {
            if word == asked { return Ok(value); }
            names.push(word);
        }
        Err(format!("There is no `chart.{name}` {asked}: it is one of {}.", names.join(", ")))
    }
    let text = |name: &str, given: &Json| given.as_str().map(|c| Named::Name(c.to_owned())).ok_or_else(|| format!("`chart.{name}` is a column's name."));
    let mut wish = Wish::default();
    for (name, given) in given {
        match name.as_str() {
            "kind" => wish.kind = Some(one(name, given, Draws::ALL.map(|k| (word(k.label()), k)))?),
            "x" => wish.x = Some(text(name, given)?),
            "y" => wish.ys = match given.as_array() { Some(list) => list.iter().map(|y| text(name, y)).collect::<Result<_, _>>()?, None => vec![text(name, given)?] },
            "series" => wish.series = Some(text(name, given)?),
            "inside" => wish.within = given.as_array().ok_or("`chart.inside` is a list of columns.")?.iter().map(|c| text(name, c)).collect::<Result<_, _>>()?,
            "values" => for (y, how) in given.as_object().ok_or("`chart.values` is an object: a column's name and how its rows become one.")? {
                wish.hows.push((Named::Name(y.clone()), one(name, how, Aggregate::ALL.map(|a| (word(a.label()), a)))?));
            },
            "show" => wish.share = Some(one(name, given, Share::ALL.map(|s| (s.word().to_owned(), s)))?),
            "totals" => wish.bare = !given.as_bool().ok_or("`chart.totals` is true or false.")?,
            "shade" => wish.shaded = given.as_bool().ok_or("`chart.shade` is true or false.")?,
            "value" => wish.value = Some(one(name, given, [("each".to_owned(), Measure::Each)].into_iter().chain(Aggregate::ALL.map(|a| (word(a.label()), Measure::With(a)))))?),
            "by" => wish.by = Some(one(name, given, Period::ALL.map(|p| (word(p.label()), p)))?),
            "sort" => wish.sort = Some(one(name, given, SORTS.map(|(w, s)| (w.to_owned(), s)))?),
            "stack" => wish.stack = Some(one(name, given, STACKS.map(|(w, s)| (w.to_owned(), s)))?),
            "colors" => wish.colors = Some(one(name, given, Colors::ALL.map(|c| (word(c.label()), c)))?),
            "color" => for (part, hue) in given.as_object().ok_or("`chart.color` is an object: a series' name and its color.")? {
                let hue = hue.as_str().and_then(Hue::parse).ok_or_else(|| format!("`chart.color` of {}: name a color, such as red, or write it as #1a73e8.", one_line(part)))?;
                crate::colors::set(&mut wish.inks, part, Some(hue));
            },
            "top" => wish.top = Some(given.as_u64().and_then(|n| usize::try_from(n).ok()).filter(|n| TOPS.contains(n)).ok_or_else(|| format!("`chart.top` is one of {TOPS:?}."))?),
            other => return Err(format!("`chart` has no {other}.")),
        }
    }
    Ok(wish)
}

/// A `show_result` that waits or runs.
#[derive(Debug)]
pub(super) struct Show {
    id: String,
    title: String,
    pub(super) sql: String,
    assumptions: Vec<String>,
    chart: Option<Wish>,
    /// Its EXPLAIN passed: a failure from now on may quote a value.
    prepared: bool,
    /// For `save_chart`: the statement as its file has it, where `sql` has its values.
    keeps: Option<String>,
    /// Why the chart asked for is not drawn.
    problem: Option<String>,
    /// The last fetch of its rows, once the first page came.
    pub(super) fetching: Option<u64>,
}

impl Show {
    pub(super) fn of(given: &Json, connection: &Connection) -> Result<Self, String> {
        let text = |name: &str| given.get(name).and_then(Json::as_str).unwrap_or_default();
        let title = one_line(text("title"));
        if title.is_empty() { return Err("`title` is missing: what this shows, as a heading.".into()); }
        let sql = readable(text("sql"), connection.kind)?;
        if !connection.agent_rows() && pivots(&sql, connection.kind) { return Err(PIVOTS.into()); }
        let id = Some(one_line(text("id"))).filter(|i| !i.is_empty()).unwrap_or_else(|| title.clone());
        let assumptions: Vec<String> = given.get("assumptions").and_then(Json::as_array).map(|a| a.iter().filter_map(Json::as_str).map(one_line).filter(|a| !a.is_empty()).collect()).unwrap_or_default();
        if assumptions.len() > ASSUMES { return Err(format!("At most {ASSUMES} assumptions: name the ones that would change the answer.")); }
        let chart = given.get("chart").filter(|c| !c.is_null()).map(wish).transpose()?;
        Ok(Self { id, title, sql, assumptions, chart, prepared: false, keeps: None, problem: None, fetching: None })
    }

    /// A chart to save: its statement runs with the parameters' values, and is kept without.
    pub(super) fn to_keep(given: &Json, connection: &Connection) -> Result<Self, String> {
        let mut show = Self::of(given, connection)?;
        let sql = keep::filled(&show.sql, connection.kind, &keep::values(given)?)?;
        show.keeps = Some(std::mem::replace(&mut show.sql, sql));
        Ok(show)
    }

    pub(super) fn wish(&self) -> Option<&Wish> { self.chart.as_ref() }
    pub(super) fn title(&self) -> &str { &self.title }
    pub(super) fn assumptions(&self) -> &[String] { &self.assumptions }
    /// The statement as the file to keep has it.
    pub(super) fn written(&self) -> Option<&str> { self.keeps.as_deref() }

    /// What to send: with the rows kept from agents an EXPLAIN goes first, whose errors hold no value.
    pub(super) fn next(&self, rows: bool) -> String {
        let explains = ["SELECT", "WITH", "VALUES", "TABLE", "FROM", "("].iter().any(|w| self.sql.get(..w.len()).is_some_and(|s| s.eq_ignore_ascii_case(w)));
        if rows || self.prepared || !explains { self.sql.clone() } else { format!("EXPLAIN {}", self.sql) }
    }

    /// What the agent hears of a failure, when its rows are kept from it.
    pub(super) fn failure(&self, error: String, connection: &Connection) -> String {
        if connection.agent_rows() { return error; }
        // DuckDB reads a file's start to prepare a query, and says what it found there.
        let of_the_query = connection.kind != Kind::Duckdb || ["Parser Error", "Binder Error", "Catalog Error"].iter().any(|e| error.contains(e));
        if self.next(false) != self.sql && of_the_query { error } else { HIDDEN_FAILURE.into() }
    }
}

fn pivots(sql: &str, kind: Kind) -> bool {
    kind == Kind::Duckdb && Tokenizer::new(split::dialect(kind), sql).tokenize().is_ok_and(|t| t.iter().any(|t| matches!(t, Token::Word(w) if w.quote_style.is_none() && w.value.eq_ignore_ascii_case("pivot"))))
}

/// An answer the user has not seen: its result, and the connection it is of.
struct Held { connection: String, statement: Statement }

/// The agents' answers.
#[derive(Default)]
pub(super) struct Answers {
    held: Vec<Held>,
    /// The Agent Console opens to take them: whether it was asked to.
    placing: Option<bool>,
    /// The user is in the agents' panel, where an answer comes to the front by itself.
    pub(super) near: bool,
    /// What agents save.
    pub(super) kept: keep::Kept,
    /// What the Agent Consoles hold of each answer, as Lenz wrote it, by connection and id.
    written: HashMap<(String, String), String>,
    /// What each agent ran since the user's last prompt, or its last answer.
    checks: Vec<(Agent, Check)>,
}

impl Answers {
    pub(super) fn prompted(&mut self, agent: Agent) { self.checks.retain(|(a, _)| *a != agent); }

    pub(super) fn checked(&mut self, agent: Agent, check: Check) {
        self.checks.push((agent, check));
        if self.checks.iter().filter(|(a, _)| *a == agent).count() > CHECKS && let Some(first) = self.checks.iter().position(|(a, _)| *a == agent) { self.checks.remove(first); }
    }

    fn take_checks(&mut self, agent: Agent) -> Vec<Check> { self.checks.extract_if(.., |(a, _)| *a == agent).map(|(_, c)| c).collect() }

    #[cfg(test)]
    pub(super) fn held(&self) -> usize { self.held.len() }

    /// The answer that waits for the user, the newest one.
    fn waiting(&self) -> Option<&Shown> { self.held.last().filter(|_| self.placing.is_none())?.statement.answer.as_deref() }
}

/// An agent's sign beside what it made.
pub(super) fn sign(agent: Agent) -> char { if agent == Agent::Pi { 'π' } else { '✻' } }

/// A saved query that has no chart.
pub(super) fn plain_block(title: &str, assumptions: &[String], sql: &str) -> String { lines(title, assumptions, None, sql) }

/// An answer's text in the Agent Console: its title and assumptions as comments, then its statement.
fn block(answer: &Shown, chart: Option<&str>, sql: &str) -> String {
    lines(&answer.title, &answer.assumptions, chart, sql)
}

fn lines(title: &str, assumptions: &[String], chart: Option<&str>, sql: &str) -> String {
    let mut text = match chart { Some(line) => format!("-- chart: {title}\n-- {line}\n"), None => format!("-- {title}\n") };
    for a in assumptions { text += &format!("-- Assumes: {a}\n"); }
    // [`readable`] leaves no comment at its end, which would take the semicolon.
    format!("{text}{sql};\n")
}

/// Where `block`, holding `sql`, goes in `text`: in place of `old`, as Lenz wrote it, else at the end; as one edit, with
/// the statement's place after it. A statement of the user's that has no semicolon gets one, since the two would be one.
fn placed(text: &str, old: Option<&str>, block: &str, sql: &str, kind: Kind) -> (Range<usize>, String, Range<usize>) {
    let gap = if text.is_empty() || text.ends_with("\n\n") { "" } else if text.ends_with('\n') { "\n" } else { "\n\n" };
    let end = text.len()..text.len();
    let old = old.and_then(|old| { let at = text.find(old)?; (text.rfind(old) == Some(at)).then(|| (at..at + old.len(), String::new(), "")) });
    let ways = old.into_iter().chain([(end.clone(), gap.to_owned(), ""), (end.clone(), format!("\n;\n{gap}"), ""), (0..0, String::new(), "\n")]);
    let inside = block.rfind(sql).unwrap_or_default();
    let mut first = None;
    for (at, before, after) in ways {
        let start = at.start + before.len() + inside;
        let insert = format!("{before}{block}{after}");
        let whole = format!("{}{insert}{}", text.get(..at.start).unwrap_or_default(), text.get(at.end..).unwrap_or_default());
        let way = (at, insert, start..start + sql.len());
        if split::statements(&whole, kind).contains(&way.2) { return way; }
        first.get_or_insert(way);
    }
    first.unwrap_or((end, block.to_owned(), 0..0))
}

impl Sql {
    /// The agents' session of this number, if it is open.
    fn agent_seat(&mut self, session: u64) -> Option<&mut Seat> { self.desk.seats.iter_mut().find(|s| s.serial == session) }

    /// Every result of the agents', those that wait too.
    fn agent_statements(&mut self) -> impl Iterator<Item = &mut Statement> {
        self.results.values_mut().flat_map(|r| r.statements.iter_mut()).chain(self.desk.answers.held.iter_mut().map(|h| &mut h.statement)).filter(|s| s.answer.is_some())
    }

    /// The next page of an agent's result, asked for as fetch `fetch`.
    pub(crate) fn agent_fetch(&mut self, session: u64, statement: u64, fetch: u64) {
        if let Some(seat) = self.agent_seat(session) { seat.db.fetch(statement, fetch); }
    }

    pub(crate) fn agent_stop_fetch(&mut self, session: u64, fetch: u64) {
        if let Some(seat) = self.agent_seat(session) { seat.db.stop_fetch(fetch); }
    }

    /// Ends the cursor of an agent's result the user closed.
    pub(crate) fn agent_close(&self, statement: u64) { for seat in &self.desk.seats { seat.db.close(statement); } }

    /// Whether a page is on its way through this session: nothing else runs there meanwhile.
    pub(super) fn agent_fetching(&mut self, session: u64) -> bool { self.agent_statements().any(|s| s.fetching && s.answer.as_ref().is_some_and(|a| a.session == session)) }

    /// Before another statement runs in this session, whose database keeps one result open: the others end.
    pub(super) fn agent_cursors_end(&mut self, session: u64) {
        for s in self.agent_statements().filter(|s| s.answer.as_ref().is_some_and(|a| a.session == session)) { s.rows.end(); }
    }

    /// The results whose session closed fetch no more.
    pub(super) fn agent_ended(&mut self) {
        let open: Vec<u64> = self.desk.seats.iter().map(|s| s.serial).collect();
        for s in self.agent_statements().filter(|s| (s.rows.more || s.fetching) && s.answer.as_ref().is_some_and(|a| !open.contains(&a.session))) {
            s.rows.end();
            (s.fetching, s.fetch_all) = (false, false);
        }
    }

    /// The first page of a `show_result`: its EXPLAIN's, after which the statement itself runs, or its rows, which make
    /// the result.
    #[expect(clippy::too_many_arguments, reason = "a page's parts")]
    pub(super) fn agent_shows(&mut self, at: usize, mut run: Running, columns: Vec<Column>, rows: Vec<Vec<Value>>, more: bool, changes: Option<u64>, elapsed: Duration) {
        let Ask::Show(show) = &mut run.job.ask else { return };
        let Some(seat) = self.desk.seats.get_mut(at) else { return };
        if show.next(seat.connection.agent_rows()) != show.sql {
            show.prepared = true;
            if more { seat.db.close(run.id); }
            if run.job.reply.is_some() { seat.queue.push_front(run.job); }
            return;
        }
        if show.keeps.is_some() { return self.agent_keeps(at, run, (columns, rows, more), elapsed); }
        let (agent, session, connection) = (run.job.agent, seat.serial, seat.connection.id.clone());
        let (sql, count) = (show.sql.clone(), rows.len() as u64);
        if run.job.reply.is_none() {
            if more { seat.db.close(run.id); }
            self.agent_ran(at, agent, sql, elapsed, Some(count), Outcome::Stopped);
            return;
        }
        let mut s = Statement::new(run.id, 0..0, sql.clone(), run.since);
        s.answer = Some(Box::new(Shown { id: show.id.clone(), session, mark: sign(agent), by: agent.name(), title: show.title.clone(),
            assumptions: std::mem::take(&mut show.assumptions), checks: self.desk.answers.take_checks(agent) }));
        s.page(Some(columns), rows, more, changes, elapsed);
        if let Some(wish) = show.chart.as_ref().filter(|_| !s.rows.is_empty()) {
            match wish.on(&s) {
                Ok(chart) => { s.chart = Some(chart); s.replot(); }
                Err(why) => show.problem = Some(why),
            }
        }
        // A chart of the first page alone would mislead.
        let all = s.rows.more && s.plot.is_some();
        if all {
            self.serial += 1;
            (s.fetching, s.fetch, s.fetch_all) = (true, self.serial, true);
            show.fetching = Some(self.serial);
            self.agent_fetch(session, run.id, self.serial);
        }
        // The one it replaces, if the user has not seen it yet.
        let replaced: Vec<Held> = self.desk.answers.held.extract_if(.., |h| h.connection == connection && h.statement.answer.as_ref().map(|a| &a.id) == Some(&show.id)).collect();
        for old in replaced { self.agent_close(old.statement.id); }
        self.desk.answers.held.push(Held { connection, statement: s });
        if self.desk.answers.held.len() > ANSWERS { let old = self.desk.answers.held.remove(0); self.agent_close(old.statement.id); }
        self.agent_ran(at, agent, sql, elapsed, Some(count), Outcome::Done);
        // The answer itself is no query before the next one.
        self.desk.answers.prompted(agent);
        if all { if let Some(seat) = self.agent_seat(session) { seat.now = Some(run); } }
        else { self.agent_reports(run, at, false); }
    }

    /// A later page of an agent's result, or why it did not come.
    pub(super) fn agent_page(&mut self, at: usize, statement: u64, page: Result<(Vec<Vec<Value>>, bool, Duration), String>) {
        let Some(session) = self.desk.seats.get(at).map(|s| s.serial) else { return };
        self.serial += 1;
        let fetch = self.serial;
        let Some(s) = self.agent_statements().find(|s| s.id == statement) else { return };
        let (mut failed, mut next, mut close) = (None, false, false);
        match page {
            Ok((rows, more, elapsed)) => {
                let keep = s.page(None, rows, more, None, elapsed);
                (next, close) = (keep && s.fetch_all, more && !keep);
                if !keep { s.fetch_all = false; }
                if next { (s.fetching, s.fetch) = (true, fetch); }
            }
            Err(error) => failed = Some(s.fetch_failed(&error)),
        }
        let Some(seat) = self.agent_seat(session) else { return };
        if close { seat.db.close(statement); }
        if next {
            seat.db.fetch(statement, fetch);
            if let Some(Running { job: Job { ask: Ask::Show(show), .. }, .. }) = seat.now.as_mut().filter(|n| n.id == statement) { show.fetching = Some(fetch); }
        } else if let Some(run) = seat.now.take_if(|n| n.id == statement) {
            self.agent_reports(run, at, false);
        }
        if let Some(why) = failed { self.notice = Some(why); }
    }

    /// Answers the calls whose rows still come when their time is over; the rows go on coming, for the user.
    pub(super) fn agent_overdue(&mut self, now: Instant) {
        for at in 0..self.desk.seats.len() {
            let due = |n: &mut Running| n.job.until <= now && matches!(&n.job.ask, Ask::Show(s) if s.fetching.is_some());
            if let Some(run) = self.desk.seats[at].now.take_if(due) { self.agent_reports(run, at, true); }
        }
    }

    /// Tells the agent what the user has of its answer.
    fn agent_reports(&mut self, mut run: Running, at: usize, coming: bool) {
        let (Ask::Show(show), Some(reply)) = (&run.job.ask, run.job.reply.take()) else { return };
        let Some(connection) = self.desk.seats.get(at).map(|s| s.connection.clone()) else { return };
        let near = self.desk.answers.near;
        let Some(s) = self.agent_statements().find(|s| s.id == run.id) else { return reply.send(Err("The user closed this answer already.".into())) };
        let mut said = if near { format!("The user sees “{}” now, in {CONSOLE}.", show.title) }
            else { format!("“{}” is ready. The user is elsewhere in Lenz SQL and opens it from the status bar.", show.title) };
        let n = s.rows.len();
        let rows = connection.agent_rows();
        if let Some(plot) = &s.plot {
            let kind = if plot.kind == Draws::Pivot { "pivot table".to_owned() } else { format!("{} chart", plot.kind.label()) };
            if !rows { said += &format!(" They see a {kind}."); } else {
                said += &format!(" Its {kind} is");
                said += &if coming { format!(" of the first {n} rows so far: the rest still comes.") } else if s.rows.truncated { format!(" of the first {n} rows only: the result is larger than Lenz SQL holds. Group the rows in the database.") }
                    else if s.rows.cut { format!(" of the first {n} rows only: reading the rest was stopped.") } else { format!(" of all {n} rows.") };
            }
            if plot.more_series > 0 || plot.more > 0 || plot.series.iter().any(|s| s.other) { said += " It leaves out, or folds into Other, what would not fit: fewer series or categories read better."; }
        }
        let names = || s.rows.columns().iter().map(|c| c.declared.as_ref().map_or_else(|| c.name.clone(), |t| format!("{} ({t})", c.name))).collect::<Vec<_>>().join(", ");
        if let Some(why) = &show.problem {
            let said = format!("The user has the rows as a table, but not the chart: {why} The columns are {}. Call show_result again with the same id, `{}`.", names(), show.id);
            return reply.send(Err(discreet(&said, &connection)));
        }
        said += &if rows { format!("\n{}", answer(&connection.id, s.rows.columns(), s.rows.rows(), TOLD, s.rows.more)) }
            else { format!("\nThe user keeps this connection's rows from you. The columns are {}. {}", names(), if n == 0 { "There were no rows." } else { "There were rows." }) };
        reply.send(Ok(discreet(&said, &connection)));
    }

    /// Puts the answers that wait into their Agent Console, once the user is in the agents' panel or asked for them.
    pub(super) fn agent_place(&mut self, editor: &mut dyn Editor) {
        let near = editor.session().state().terminal().focused() && self.dialog.is_none() && !editor.modal();
        self.desk.answers.near = near;
        let Some(id) = self.desk.answers.held.last().map(|h| h.connection.clone()) else { self.desk.answers.placing = None; return };
        if near && self.desk.answers.placing.is_none() { self.desk.answers.placing = Some(false); }
        let Some(asked) = self.desk.answers.placing else { return };
        let Some((name, kind)) = self.connections.iter().find(|c| c.id == id).map(|c| (c.name.clone(), c.kind)) else {
            self.desk.answers.held.retain(|h| h.connection != id);
            return;
        };
        let file = self.consoles.join(&id).join(CONSOLE);
        let state = editor.session().state();
        let tab = state.tabs().iter().find(|t| t.source() == file.as_path()).map(|t| (t.id(), t.loaded()));
        if !asked {
            if tab.is_none() && let Err(e) = made(&file) {
                self.desk.answers.held.retain(|h| h.connection != id);
                self.notice = Some(format!("Cannot write the agent's answer: {}: {e}", file.display()));
                return;
            }
            self.desk.answers.placing = Some(true);
            editor.dispatch(Code::OpenRetained(file.clone()));
            // The keys stay with the agent the user talks to.
            if near { editor.dispatch(Code::Terminal(code_core::terminal::Command::Focus(true))); }
            return self.agent_place(editor);
        }
        let Some((tab, loaded)) = tab else {
            // Closed again before it loaded: the answers wait as before.
            self.desk.answers.placing = None;
            if near { self.desk.answers.held.retain(|h| h.connection != id); }
            return;
        };
        if !loaded { return; }
        for held in self.desk.answers.held.extract_if(.., |h| h.connection == id).collect::<Vec<_>>() {
            let mut s = held.statement;
            let Some(answer) = &s.answer else { continue };
            let key = (id.clone(), answer.id.clone());
            let text = block(answer, s.chart_line().as_deref(), &s.sql);
            let Some(view) = editor.session().state().view(tab) else { continue };
            if let Some(why) = view.edit_disabled() { self.notice = Some(format!("The answer's SQL is not in {CONSOLE}: {why}")); }
            else {
                let snapshot = view.snapshot();
                let before = snapshot.copy_range(0..snapshot.len_bytes()).unwrap_or_default();
                let (range, insert, place) = placed(&before, self.desk.answers.written.get(&key).map(String::as_str), &text, &s.sql, kind);
                let edit = code_core::text::TextEdit { range, text: insert.into() };
                editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![edit], kind: code_core::text::EditKind::Replace });
                // The whole block in view, with the caret on its statement.
                if let Some(view) = editor.session().state().view(tab) {
                    let line = view.snapshot().line_of(place.start - text.rfind(&s.sql).unwrap_or_default().min(place.start));
                    editor.dispatch(Code::GoToLine(lenz_content::goto::LineColumn { line: line as u32 + 1, column: None }));
                }
                editor.dispatch(Code::Select(code_core::session::Selection { anchor: place.start, head: place.start }));
                s.saved = editor.session().state().view(tab).and_then(|v| { let now = v.snapshot(); saved::above(&now.copy_range(0..now.len_bytes())?, place.start) }).map(Box::new);
                s.range = place;
                self.desk.answers.written.insert(key, text);
            }
            self.agent_tab(&file, &name, s);
        }
        self.desk.answers.placing = None;
        if !near { self.area = crate::Area::Results; }
    }

    /// The user changed the chart of an answer: its block is found by its new text from now on.
    pub(crate) fn agent_rewrote(&mut self, old: &str, new: &str) {
        for text in self.desk.answers.written.values_mut().filter(|t| t.starts_with(old)) { *text = format!("{new}{}", text.get(old.len()..).unwrap_or_default()); }
    }

    /// Shows `s` in `file`'s results: in the place of the answer of the same id, else after the others.
    fn agent_tab(&mut self, file: &Path, connection: &str, s: Statement) {
        let results = self.results.entry(file.to_owned()).or_insert_with(|| Results { statements: Vec::new(), shown: 0, connection: connection.to_owned(), total: None });
        let id = s.answer.as_ref().map(|a| a.id.clone());
        let replaces = results.statements.iter().position(|o| !o.kept && o.answer.is_some() && o.answer.as_ref().map(|a| a.id.clone()) == id);
        let mut gone = Vec::new();
        results.shown = match replaces {
            Some(i) => { gone.push(std::mem::replace(&mut results.statements[i], s).id); i }
            None => { results.statements.push(s); results.statements.len() - 1 }
        };
        // The oldest go, but for the one shown and the ones the user keeps.
        loop {
            let answers = || results.statements.iter().enumerate().filter(|(_, s)| s.answer.is_some() && !s.kept);
            if answers().count() <= ANSWERS && answers().map(|(_, s)| s.rows.held()).sum::<usize>() <= MAX_KEPT { break; }
            let Some(i) = answers().map(|(i, _)| i).find(|i| *i != results.shown) else { break };
            gone.push(results.statements.remove(i).id);
            if results.shown > i { results.shown -= 1; }
        }
        for id in gone { self.agent_close(id); }
    }

    /// What the status bar says of an answer that waits, where a click is [`Command::ShowAnswer`].
    pub fn answer_waiting(&self) -> Option<String> { self.desk.answers.waiting().map(|a| format!("{} New answer: {}", a.mark, a.title)).or_else(|| self.desk.answers.kept.waiting()) }

    pub(super) fn agent_answer_ready(&self, command: &Command, editor: &Session) -> Ready {
        match command {
            Command::ShowAnswer if self.answer_waiting().is_some() => Ok(()),
            Command::ShowAnswer => Err("No answer of an agent waits"),
            _ => self.results(editor).and_then(Results::shown).filter(|s| s.answer.is_some()).map(|_| ()).ok_or("The shown result is not an agent's answer"),
        }
    }

    pub(super) fn agent_answer_run(&mut self, command: &Command, editor: &Session) {
        if *command == Command::ShowAnswer {
            if self.desk.answers.waiting().is_some() { self.desk.answers.placing = Some(false); }
            self.desk.answers.kept.ask();
            return;
        }
        let Some((s, answer)) = self.results(editor).and_then(Results::shown).and_then(|s| Some((s, s.answer.as_ref()?))) else { return };
        let (title, pages) = (Command::AboutAnswer.label().to_owned(), answer.pages(&s.sql));
        self.dialog = Some(crate::Dialog::Pages { title, pages, page: 0 });
    }
}

/// The Agent Console's file, empty where there is none.
fn made(file: &Path) -> std::io::Result<()> {
    if let Some(folder) = file.parent() { std::fs::create_dir_all(folder)?; }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(file) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_takes_its_place_in_the_users_text_and_stays_a_statement_of_its_own() {
        let answer = Shown { id: "a".into(), session: 1, mark: '✻', by: "Claude", title: one_line("Revenue\n; drop table t; --\r\u{2028}*/"), assumptions: vec![one_line("One\nselect 2")], checks: Vec::new() };
        let sql = "select 1 -- one\n + 1";
        let text = block(&answer, None, sql);
        assert_eq!(text, "-- Revenue ; drop table t; -- */\n-- Assumes: One select 2\nselect 1 -- one\n + 1;\n");
        for before in ["", "select 9;\n", "select 9", "select 9;", "-- mine\n", "select 'open", "/* open"] {
            for kind in Kind::ALL {
                let (at, insert, place) = placed(before, None, &text, sql, kind);
                let after = format!("{}{insert}{}", &before[..at.start], &before[at.end..]);
                assert_eq!(&after[place.clone()], sql, "{before:?}");
                assert!(split::statements(&after, kind).contains(&place) && after.contains(before), "{before:?} on {kind:?}: {after:?}");
            }
        }
        // In place of the one before, while that is as it was written.
        let (at, insert, _) = placed(&format!("select 9;\n\n{text}select 3;"), Some(&text), "-- New\nselect 2;\n", "select 2", Kind::Sqlite);
        assert_eq!((at, insert.as_str()), (11..11 + text.len(), "-- New\nselect 2;\n"));
        let (at, ..) = placed("-- edited", Some(&text), &text, sql, Kind::Sqlite);
        assert_eq!(at, 9..9);
    }

    #[test]
    fn a_failure_quotes_no_value_of_a_connection_whose_rows_are_kept() {
        let mut c = Connection { id: "a".into(), name: "a".into(), kind: Kind::Postgresql, path: "".into(), server: None, production: true, color: None, autocommit: false, agents: Default::default() };
        let given = json!({ "title": "T", "sql": "select cast(name as int) from t" });
        let mut show = Show::of(&given, &c).unwrap();
        assert_eq!(show.next(false), "EXPLAIN select cast(name as int) from t");
        assert_eq!(show.next(true), show.sql);
        assert_eq!(show.failure("no such column".into(), &c), "no such column", "while it is prepared");
        show.prepared = true;
        assert_eq!(show.failure("invalid input syntax: \"Ada\"".into(), &c), HIDDEN_FAILURE);
        // What cannot be explained says nothing.
        let show = Show::of(&json!({ "title": "T", "sql": "explain analyze select 1" }), &c).unwrap();
        assert_eq!(show.failure("Ada".into(), &c), HIDDEN_FAILURE);
        c.kind = Kind::Duckdb;
        let show = Show::of(&given, &c).unwrap();
        assert_eq!(show.failure("Invalid Input Error: line \"Ada\"".into(), &c), HIDDEN_FAILURE);
        assert_eq!(show.failure("Binder Error: no column".into(), &c), "Binder Error: no column");
        let pivot = json!({ "title": "T", "sql": "from (pivot t on name using count(*))" });
        assert!(Show::of(&pivot, &c).is_err());
        c.production = false;
        assert!(Show::of(&pivot, &c).is_ok());
    }
}
