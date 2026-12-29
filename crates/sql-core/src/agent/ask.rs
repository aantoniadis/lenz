//! Ask Agent About This: what the user points at, a statement, cells, a chart or a table, goes along with their next
//! prompt. The prompt itself takes only a file and its lines, so it gets the statement's, where a file has it.
use super::*;
use crate::{Area, Results, State, panel::Item, statement::Statement};

/// The most values, and the most characters of a statement, that go along.
const CELLS: usize = 200;
const SQL: usize = 20_000;

/// What goes along with the next prompt.
pub(super) struct About {
    /// What it is, in a few words, for the status bar.
    title: String,
    words: String,
}

/// What is asked about: the connections it is of, and the lines that show it.
struct Asked { about: About, connections: Vec<String>, lines: Option<(PathBuf, (u32, u32))> }

fn fenced(sql: &str) -> String {
    let sql = sql.trim();
    let cut = sql.char_indices().nth(SQL).map_or(sql, |(at, _)| sql.get(..at).unwrap_or(sql));
    format!("```sql\n{cut}{}\n```", if cut.len() < sql.len() { "\n-- (cut here: it is longer)" } else { "" })
}

/// `text` on one line of at most `most` characters.
fn short(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(most) { Some((at, _)) => format!("{}…", text.get(..at).unwrap_or_default().trim_end()), None => text }
}

fn count(n: usize, one: &str) -> String { if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") } }

/// The first and last line of `range` in `text`, from zero.
fn lines(text: &str, range: &std::ops::Range<usize>) -> (u32, u32) {
    let line = |at: usize| text.get(..at).map_or(0, |t| t.matches('\n').count()) as u32;
    (line(range.start), line(range.end))
}

/// The database's words on why `s` failed, if it did; without them where they may hold values the agent may not see.
fn failure(s: &Statement, connection: &Connection) -> Option<String> {
    let State::Failed(error) = &s.state else { return None };
    Some(if connection.agent_rows() { format!("It failed: {}", cut(&discreet(error, connection))) }
        else { "It failed. The user keeps this connection's rows from you, and the database's words may hold values, so they are not here.".into() })
}

/// The selected values of `s` as rows, with their columns.
fn cells(s: &Statement) -> String {
    let (rows, columns) = s.selection();
    let columns = columns.start..columns.end.min(s.rows.columns().len()).min(columns.start + CELLS);
    let of = rows.len();
    let given: Vec<String> = rows.filter_map(|r| s.order.get(r).copied()).take((CELLS / columns.len().max(1)).max(1))
        .map(|r| Json::Array(columns.clone().map(|c| s.shown_value(r, c).map_or(Json::Null, told)).collect()).to_string()).collect();
    let names: Vec<&str> = s.rows.columns().get(columns).unwrap_or_default().iter().map(|c| c.name.as_str()).collect();
    let less = if given.len() < of { format!("\nThese are the first {} of {of} selected rows.", given.len()) } else { String::new() };
    format!("{DATA}\n{{\"columns\":{},\"rows\":[\n{}]}}{less}", json!(names), given.join(",\n"))
}

impl Sql {
    /// What Ask Agent About This is about, by the area with the keys; or why there is nothing.
    fn asked(&self, editor: &Session) -> Result<Asked, &'static str> {
        match self.area {
            Area::Panel => self.asked_panel(),
            Area::Results => self.asked_result(editor),
            Area::Editor => self.asked_console(editor),
        }
    }

    fn asked_console(&self, editor: &Session) -> Result<Asked, &'static str> {
        let file = active_file(editor).ok_or("Open an SQL file first")?;
        let connection = self.connection_of(&file).ok_or("This file has no connection")?;
        let (range, sql) = self.caret_statement(editor).filter(|(_, sql)| !sql.trim().is_empty()).ok_or("There is no statement here")?;
        let text = editor_text(editor).unwrap_or_default();
        let (first, last) = lines(&text, &range);
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let failed = self.results(editor).and_then(|r| r.statements.iter().rev().find(|s| !s.earlier && s.sql.trim() == sql.trim())).and_then(|s| failure(s, connection));
        let at = if first == last { format!("line {}", first + 1) } else { format!("lines {}–{}", first + 1, last + 1) };
        let words = format!("They ask about this SQL, {at} of {}:\n{}{}", file.display(), fenced(&sql), failed.as_ref().map_or(String::new(), |f| format!("\n{f}")));
        let title = format!("{}{name}, {at}", if failed.is_some() { "failed statement, " } else { "" });
        Ok(Asked { about: About { title, words }, connections: vec![connection.id.clone()], lines: Some((file, (first, last))) })
    }

    fn asked_result(&self, editor: &Session) -> Result<Asked, &'static str> {
        let file = active_file(editor).ok_or("This file has no result yet")?;
        let connection = self.connection_of(&file).ok_or("This file has no connection")?;
        let s = self.results(editor).and_then(Results::shown).ok_or("This file has no result yet")?;
        if let Some(diff) = &s.diff { return self.asked_diff(s, diff); }
        let name = short(&s.title(), 30);
        let rows = connection.agent_rows();
        let kept = "The user keeps this connection's rows from you, so no value is here.";
        let mut words = format!("They ask about the {} of this statement:\n{}", if s.plan.is_some() { "query plan" } else { "result" }, fenced(&s.sql));
        let title = if let (Some(plot), Some(chart)) = (&s.plot, &s.chart) {
            let settings: Vec<String> = chart.settings(plot).into_iter().map(|setting| chart.picker(setting, s.rows.columns(), plot)).map(|p| format!("{} {}", p.label, p.shown)).collect();
            let ys: Vec<&str> = chart.ys.iter().filter_map(|y| s.rows.columns().get(*y)).map(|c| c.name.as_str()).collect();
            words += &format!("\nThey see it as a {}: {}{}.", if plot.kind == crate::chart::Kind::Pivot { "pivot table" } else { "chart" }, settings.join(", "), if ys.is_empty() { String::new() } else { format!(", Y {}", ys.join(", ")) });
            match &s.mark {
                Some((mark, name)) => {
                    if rows {
                        let points = plot.marked_points(mark, CELLS + 1);
                        let given: Vec<String> = points.iter().take(CELLS).map(|p| json!(p).to_string()).collect();
                        let less = if points.len() > CELLS { format!("\nThese are the first {CELLS} of them.") } else { String::new() };
                        words += &format!("\nThey marked {name} on it. {DATA}\n[\n{}]{less}", given.join(",\n"));
                    } else { words += &format!("\nThey marked places on it. {kept}"); }
                    format!("chart, {}", short(name, 40))
                }
                None => format!("chart of {name}"),
            }
        } else if let Some(failed) = failure(s, connection) {
            words += &format!("\n{failed}");
            format!("failed statement, {name}")
        } else if s.order.is_empty() || s.rows.columns().is_empty() {
            words += "\nIt has no rows to show.";
            name
        } else {
            let (r, c) = s.selection();
            let (r, c) = (r.len(), c.len());
            words += &if rows { format!("\nThey point at {}. {}", if r * c == 1 { "this value".into() } else { format!("these values, {} of {}", count(r, "row"), count(c, "column")) }, cells(s)) } else { format!("\n{kept}") };
            format!("{} of {name}", if !rows { "result".into() } else if r * c == 1 { "1 value".into() } else { format!("{r} × {c} values") })
        };
        // The file has the statement still, where the run read it.
        let lines = editor_text(editor).filter(|t| !s.earlier && t.get(s.range.clone()) == Some(s.sql.as_str())).map(|t| (file, lines(&t, &s.range)));
        Ok(Asked { about: About { title, words }, connections: vec![connection.id.clone()], lines })
    }

    /// A comparison goes along as its two statements, what differs in numbers, and the rows pointed at or the first.
    fn asked_diff(&self, s: &Statement, diff: &crate::diff::Diff) -> Result<Asked, &'static str> {
        let of = |side: &crate::diff::Side| self.connections.iter().find(|c| c.id == side.connection.0);
        let [before, after] = &diff.sides;
        let mut words = "They ask about a comparison of two results.".to_owned();
        for (word, side) in [("Before", before), ("After", after)] { words += &format!("\n{word}, on the connection `{}`:\n{}", side.connection.0, fenced(&side.sql)); }
        let key = diff.key_names();
        words += &format!("\nOf its rows: {}. {}", diff.verdict(), if key.is_empty() { "Whole rows were matched.".to_owned() } else { format!("Rows were matched by {}.", key.join(", ")) });
        if [before, after].into_iter().all(|side| of(side).is_some_and(Connection::agent_rows)) {
            let (rows, columns) = s.selection();
            // One value pointed at says little of a difference: then its rows go along from the first.
            let lines: Vec<usize> = if rows.len() * columns.len() > 1 { s.order.get(rows).unwrap_or_default().to_vec() } else { s.order.clone() };
            let width = s.rows.columns().len();
            let given: Vec<String> = lines.iter().take((CELLS / width.max(1)).max(1)).map(|&r| Json::Array((0..width.min(CELLS)).map(|c| {
                let value = s.shown_value(r, c).map_or(Json::Null, told);
                match s.was(r, c) { Some(was) => json!({ "before": told(was), "after": value }), None => value }
            }).collect()).to_string()).collect();
            let names: Vec<&str> = s.rows.columns().iter().take(CELLS).map(|c| c.name.as_str()).collect();
            let less = if given.len() < lines.len() { format!("\nThese are the first {} of {} rows.", given.len(), lines.len()) } else { String::new() };
            words += &format!("\n{DATA}\n{{\"columns\":{},\"rows\":[\n{}]}}{less}", json!(names), given.join(",\n"));
        } else { words += "\nThe user keeps the rows of one of these connections from you, so no value is here."; }
        let mut connections = vec![after.connection.0.clone(), before.connection.0.clone()];
        connections.retain(|id| self.connections.iter().any(|c| c.id == *id));
        connections.dedup();
        Ok(Asked { about: About { title: format!("comparison, {}", short(s.title().trim_start_matches("± "), 40)), words }, connections, lines: None })
    }

    fn asked_panel(&self) -> Result<Asked, &'static str> {
        let row = self.panel.selected_row().filter(|r| !r.connection.is_empty()).ok_or("Select a connection, table or column first")?;
        let title = match &row.item {
            Item::Relation(name) => format!("table {name}"),
            Item::View(name) => format!("view {name}"),
            Item::Namespace(name) => format!("schema {name}"),
            Item::Column(_) => {
                // Its row stands below its table's.
                let table = self.panel.rows().iter().find_map(|r| match &r.item { Item::Relation(name) | Item::View(name) if row.id.strip_prefix(r.id.as_str()).is_some_and(|rest| rest.starts_with('/')) => Some(name), _ => None });
                format!("column {}{}", table.map_or(String::new(), |t| format!("{t}.")), row.label)
            }
            _ => format!("connection {}", self.connections.iter().find(|c| c.id == row.connection).map_or(row.connection.as_str(), |c| c.name.as_str())),
        };
        let words = format!("They ask about the {title}, on the connection `{}`.", row.connection);
        Ok(Asked { about: About { title: short(&title, 48), words }, connections: vec![row.connection.clone()], lines: None })
    }

    pub(crate) fn agent_ask_ready(&self, editor: &Session) -> Ready {
        if !self.ai { return Err("Turn on AI Features first"); }
        if !editor.agent_connected() { return Err("Start Claude Code or pi first"); }
        self.asked(editor).map(|_| ())
    }

    /// Attaches what the user points at to their next prompt, and puts them where they write it.
    pub(crate) fn agent_ask_about(&mut self, editor: &mut dyn Editor) {
        let Ok(asked) = self.asked(editor.session()) else { return };
        for id in &asked.connections { if !self.agent_reaches(id, editor.session()) { self.agent_reach_toggle(id, editor.session()); } }
        self.desk.about = Some(asked.about);
        self.area = Area::Editor;
        editor.dispatch(Code::PointAgent(asked.lines));
    }

    /// What goes along with the next prompt, for the status bar; a click takes it back.
    pub fn agent_about(&self) -> Option<String> { self.desk.about.as_ref().filter(|_| self.ai).map(|a| format!("About: {} ×", a.title)) }

    /// Hands over what goes along with this prompt.
    pub(super) fn take_about(&mut self) -> Option<String> { self.desk.about.take().map(|a| a.words) }
}

fn editor_text(editor: &Session) -> Option<String> {
    let state = editor.state();
    let view = state.active().and_then(|t| state.view(t.id()))?;
    let snapshot = view.snapshot();
    snapshot.copy_range(0..snapshot.len_bytes())
}
