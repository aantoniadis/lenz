//! Saved charts: an ordinary `.sql` file whose comment lines above the statement hold the chart, its columns by name:
//!
//! ```sql
//! -- chart: Revenue by country
//! -- area, x placed_at by month, y sum total, series country, stacked
//! select placed_at, country, total from orders;
//! ```
//!
//! A statement with such lines draws its chart wherever it runs. Lenz writes the second line again when the user changes
//! the chart, and leaves alone one it cannot read. The connection's saved charts are in its consoles folder's `charts`.
use std::path::{Path, PathBuf};

use code_core::session::{Command as Code, Session};
use lenz_content::field_edit::Cursor;

use crate::{Area, Command, Dialog, Editor, Prompt, PromptField, PromptKind, Results, Sql, TextField, active_file, connections::Kind as Engine, chart::{Chart, Kind, Measure, Setting, Sort, Stack, TOPS}, colors::{Colors, Hue}, dates::Period, group::Aggregate, pivot::{Set, Share}, result::{Column, Rows}, statement::Statement};

/// The folder of a connection's saved charts, in its consoles folder.
pub(crate) const CHARTS: &str = "charts";
/// What the line with a chart's title starts with, after the dashes.
const TITLE: &str = "chart:";
/// The longest file name a title gives, in characters.
const NAME: usize = 80;

pub(crate) const SORTS: [(&str, Sort); 3] = [("fetched", Sort::Fetched), ("value", Sort::Value), ("name", Sort::Name)];

/// A result's column, as a chart's text or an agent names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    /// By name: as it is written, else the one that differs in case alone.
    Name(String),
    /// By its place from one, for a name two columns have.
    Place(usize),
}

impl Named {
    pub(crate) fn at(&self, rows: &Rows) -> Result<usize, String> {
        let name = match self {
            Named::Place(n) => return n.checked_sub(1).filter(|i| *i < rows.columns().len()).ok_or_else(|| format!("There is no column #{n}.")),
            Named::Name(name) => name,
        };
        let at = |same: &dyn Fn(&str) -> bool| rows.columns().iter().enumerate().filter(|(_, c)| same(&c.name)).map(|(i, _)| i).collect::<Vec<_>>();
        let exact = at(&|c| c == name);
        let found = if exact.is_empty() { at(&|c| c.eq_ignore_ascii_case(name)) } else { exact };
        match found.as_slice() {
            [one] => Ok(*one),
            [] => Err(format!("There is no column `{name}`.")),
            _ => Err(format!("Several columns are called `{name}`: name them apart with AS.")),
        }
    }
}

/// A chart as an agent or a file's text describes it, its columns by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) kind: Option<Kind>,
    pub(crate) x: Option<Named>,
    pub(crate) ys: Vec<Named>,
    pub(crate) series: Option<Named>,
    pub(crate) value: Option<Measure>,
    pub(crate) by: Option<Period>,
    pub(crate) sort: Option<Sort>,
    pub(crate) top: Option<usize>,
    pub(crate) stack: Option<Stack>,
    pub(crate) colors: Option<Colors>,
    pub(crate) inks: Vec<(String, Hue)>,
    /// A pivot's own: the columns inside X, how each value column becomes one, and the rest.
    pub(crate) within: Vec<Named>,
    pub(crate) hows: Vec<(Named, Aggregate)>,
    pub(crate) share: Option<Share>,
    pub(crate) bare: bool,
    pub(crate) shaded: bool,
    /// The heading that orders the lines, and whether the least come first.
    pub(crate) order: Option<(String, bool)>,
}

impl Wish {
    /// The chart for `s`'s rows, or why they cannot be drawn so.
    pub(crate) fn on(&self, s: &Statement) -> Result<Chart, String> {
        let rows = &s.rows;
        if self.kind == Some(Kind::Pivot) { return self.pivot_on(s); }
        if !self.within.is_empty() || !self.hows.is_empty() || self.share.is_some() || self.bare || self.shaded || self.order.is_some() { return Err("Only a pivot table has these settings.".into()); }
        let mut chart = s.first_chart();
        if let Some(kind) = self.kind { chart.kind = kind; }
        if let Some(x) = &self.x {
            chart.x = x.at(rows)?;
            chart.ys.retain(|y| *y != chart.x || chart.kind == Kind::Histogram);
        }
        if let Some(series) = &self.series {
            let at = series.at(rows)?;
            chart.series = Some(at);
            chart.ys.retain(|y| *y != at);
        }
        if !self.ys.is_empty() { chart.ys = self.ys.iter().map(|y| y.at(rows)).collect::<Result<_, _>>()?; }
        if let Some(value) = self.value { chart.value = value; }
        if let Some(stack) = self.stack { chart.stack = stack; }
        if let Some(sort) = self.sort { chart.sort = sort; }
        (chart.by, chart.top, chart.colors) = (self.by, self.top, self.colors.unwrap_or_default());
        chart.inks.clone_from(&self.inks);
        // Without rows no column shows what it holds.
        if rows.is_empty() { return Ok(chart); }
        let named = |i: usize| rows.columns().get(i).map_or("?", |c| c.name.as_str());
        for &y in &chart.ys { chart.y_ready(rows, y).map_err(|why| format!("`{}` as a Y column: {why}.", named(y)))?; }
        let plot = chart.plot(rows, &s.order);
        if let Some(why) = plot.problem { return Err(format!("{why}.")); }
        let set = [self.series.as_ref().map(|_| ("series", Command::ChartSeries(chart.series))), self.value.map(|v| ("value", Command::ChartValue(v))), self.by.map(|b| ("by", Command::ChartBy(Some(b)))),
            self.sort.map(|s| ("sort", Command::ChartSort(s))), self.top.map(|t| ("top", Command::ChartTop(Some(t)))), self.stack.map(|s| ("stack", Command::ChartStack(s))), self.colors.map(|c| ("colors", Command::ChartColors(c)))];
        for (name, command) in set.into_iter().flatten() { chart.setting_ready(&command, rows, &plot).map_err(|why| format!("`{name}`: {why}."))?; }
        Ok(chart)
    }

    /// The pivot table for `s`'s rows: as described, or the first one when nothing says what it is of. Without values it
    /// counts the rows.
    fn pivot_on(&self, s: &Statement) -> Result<Chart, String> {
        let rows = &s.rows;
        let mut chart = s.first_pivot();
        if let Some(x) = &self.x { chart = Chart { kind: Kind::Pivot, x: x.at(rows)?, by: chart.by, ..Chart::default() }; }
        if self.within.len() > 2 { return Err("A pivot table has three row columns at most.".into()); }
        for (i, c) in self.within.iter().enumerate() { chart.pivot.within[i] = Some(c.at(rows)?); }
        if let Some(series) = &self.series { chart.series = Some(series.at(rows)?); }
        if !self.ys.is_empty() { chart.ys = self.ys.iter().map(|y| y.at(rows)).collect::<Result<_, _>>()?; }
        let named = |i: usize| rows.columns().get(i).map_or("?", |c| c.name.as_str());
        let mut seen = vec![chart.x];
        for c in chart.pivot.within.iter().flatten().chain(&chart.series).chain(&chart.ys) {
            if seen.contains(c) { return Err(format!("`{}` has two places in the pivot table.", named(*c))); }
            seen.push(*c);
        }
        if chart.ys.len() > crate::pivot::MAX_VALUES { return Err(format!("A pivot table has {} values at most.", crate::pivot::MAX_VALUES)); }
        if self.top.is_some() || self.stack.is_some() { return Err("A pivot table has no `top` and no `stack`.".into()); }
        if let Some(value) = self.value { chart.value = value; }
        for (y, how) in &self.hows { chart.pivot.hows.push((y.at(rows)?, *how)); }
        if self.by.is_some() { chart.by = self.by; }
        chart.sort = self.sort.unwrap_or(Sort::Name);
        chart.colors = self.colors.unwrap_or_default();
        chart.inks.clone_from(&self.inks);
        let p = &mut chart.pivot;
        (p.share, p.bare, p.shaded, p.order) = (self.share.unwrap_or_default(), self.bare, self.shaded, self.order.clone());
        if rows.is_empty() { return Ok(chart); }
        let plot = chart.plot(rows, &s.order);
        if let Some(why) = plot.problem { return Err(format!("{why}.")); }
        let sets = chart.pivot.hows.iter().map(|(y, how)| (named(*y), Set::Of(*y, *how))).chain(self.share.map(|s| ("show", Set::Share(s))));
        for (name, set) in sets { chart.setting_ready(&Command::Pivot(set), rows, &plot).map_err(|why| format!("`{name}`: {why}."))?; }
        chart.tidy();
        Ok(chart)
    }

    /// The settings a file's line gives, or what in it is none.
    pub(crate) fn parse(line: &str) -> Result<Self, String> {
        let mut wish = Self::default();
        for (n, setting) in settings(line)?.iter().enumerate() {
            let words: Vec<String> = setting.iter().map(|w| if w.quoted { String::new() } else { w.text.to_lowercase() }).collect();
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let whole = words.join(" ");
            let no = || format!("“{}” is no setting of a chart.", setting.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
            if n == 0 && let Some(kind) = Kind::ALL.into_iter().find(|k| k.label().to_lowercase() == whole) { wish.kind = Some(kind); continue; }
            if let Some(stack) = [Stack::Beside, Stack::Stacked, Stack::Percent].into_iter().find(|s| s.label().to_lowercase() == whole) { wish.stack = Some(stack); continue; }
            let column = |i: usize| setting.get(i).map(Word::column).ok_or_else(no);
            match words.as_slice() {
                ["x", _] => wish.x = Some(column(1)?),
                ["x", _, "by", period] => {
                    wish.x = Some(column(1)?);
                    wish.by = Some(Period::ALL.into_iter().find(|p| p.label().to_lowercase() == *period).ok_or_else(no)?);
                }
                ["rows", _] => wish.x = Some(column(1)?),
                ["inside", _] => wish.within.push(column(1)?),
                ["columns", _] => wish.series = Some(column(1)?),
                ["by", period] => wish.by = Some(Period::ALL.into_iter().find(|p| p.label().to_lowercase() == *period).ok_or_else(no)?),
                ["show", share] => wish.share = Some(Share::ALL.into_iter().find(|s| s.word() == *share).ok_or_else(no)?),
                ["no", "totals"] => wish.bare = true,
                ["shaded"] => wish.shaded = true,
                ["order", _] => wish.order = Some((setting[1].text.clone(), false)),
                ["order", _, "up"] => wish.order = Some((setting[1].text.clone(), true)),
                ["y", how @ .., _] => {
                    if !how.is_empty() {
                        let how = how.join(" ");
                        if wish.kind == Some(Kind::Pivot) {
                            let how = Aggregate::ALL.into_iter().find(|a| a.label().to_lowercase() == how).ok_or_else(no)?;
                            wish.hows.push((column(setting.len() - 1)?, how));
                        } else { wish.value = Some(if how == "each" { Measure::Each } else { Measure::With(Aggregate::ALL.into_iter().find(|a| a.label().to_lowercase() == how).ok_or_else(no)?) }); }
                    }
                    wish.ys.push(column(setting.len() - 1)?);
                }
                ["series", _] => wish.series = Some(column(1)?),
                ["sort", by] => wish.sort = Some(SORTS.into_iter().find(|(w, _)| w == by).ok_or_else(no)?.1),
                ["colors", name] => wish.colors = Some(Colors::ALL.into_iter().find(|c| c.word() == *name).ok_or_else(no)?),
                ["color", _, _] => crate::colors::set(&mut wish.inks, &setting[1].text, Some(Hue::parse(&setting[2].text).ok_or_else(no)?)),
                ["top", n] => wish.top = Some(n.parse().ok().filter(|n| TOPS.contains(n)).ok_or_else(no)?),
                _ => return Err(no()),
            }
        }
        Ok(wish)
    }
}

struct Word { text: String, quoted: bool }

impl Word {
    fn column(&self) -> Named {
        match self.text.strip_prefix('#').filter(|_| !self.quoted).and_then(|n| n.parse().ok()) { Some(n) => Named::Place(n), None => Named::Name(self.text.clone()) }
    }
}

/// The words of a line, apart at its commas; a name in double quotes is one word, a quote in it doubled.
fn settings(line: &str) -> Result<Vec<Vec<Word>>, String> {
    let (mut out, mut chars) = (vec![Vec::new()], line.chars().peekable());
    while let Some(&c) = chars.peek() {
        if c == ',' { out.push(Vec::new()); chars.next(); continue; }
        if c.is_whitespace() { chars.next(); continue; }
        let mut text = String::new();
        let quoted = c == '"';
        if quoted {
            chars.next();
            loop {
                match chars.next() {
                    Some('"') if chars.peek() == Some(&'"') => { chars.next(); text.push('"'); }
                    Some('"') => break,
                    Some(c) => text.push(c),
                    None => return Err("A name's closing quote is missing.".into()),
                }
            }
        } else {
            while let Some(c) = chars.next_if(|c| *c != ',' && !c.is_whitespace()) { text.push(c); }
        }
        if let Some(last) = out.last_mut() { last.push(Word { text, quoted }); }
    }
    if out.iter().any(Vec::is_empty) { return Err("A setting is missing between two commas.".into()); }
    Ok(out)
}

/// `chart` as a file's line, with the settings that count for these rows.
pub(crate) fn line(chart: &Chart, columns: &[Column], used: &[Setting]) -> String {
    let quoted = |name: &str| {
        let plain = name.chars().all(|c| c.is_alphanumeric() || c == '_') && !name.starts_with(|c: char| c.is_ascii_digit()) && !name.is_empty();
        if plain { name.to_owned() } else { format!("\"{}\"", name.replace('"', "\"\"")) }
    };
    let named = |i: usize| {
        let name = columns.get(i).map_or("", |c| c.name.as_str());
        if name.is_empty() || name.contains(char::is_control) || columns.iter().filter(|c| c.name == name).count() > 1 { return format!("#{}", i + 1); }
        quoted(name)
    };
    let uses = |setting| used.contains(&setting);
    let mut parts = vec![chart.kind.label().to_lowercase()];
    if chart.kind == Kind::Pivot {
        parts.push(format!("rows {}", named(chart.x)));
        parts.extend(chart.pivot.within.iter().flatten().map(|c| format!("inside {}", named(*c))));
        parts.extend(chart.across().map(|c| format!("columns {}", named(c))));
        if uses(Setting::By) { parts.extend(chart.by.map(|p| format!("by {}", p.label().to_lowercase()))); }
        for y in &chart.ys {
            let how = chart.pivot.hows.iter().find(|(c, _)| c == y).map(|(_, how)| *how).or(match chart.value { Measure::With(how) => Some(how), _ => None });
            parts.push(format!("y {}{}", how.map_or(String::new(), |h| format!("{} ", h.label().to_lowercase())), named(*y)));
        }
        if chart.pivot.share != Share::Value { parts.push(format!("show {}", chart.pivot.share.word())); }
        if chart.sort == Sort::Value { parts.push("sort value".into()); }
        if let Some((head, up)) = chart.pivot.order.as_ref().filter(|(h, _)| !h.contains(char::is_control)) { parts.push(format!("order \"{}\"{}", head.replace('"', "\"\""), if *up { " up" } else { "" })); }
        if chart.pivot.bare { parts.push("no totals".into()); }
        if chart.pivot.shaded { parts.push("shaded".into()); }
        if uses(Setting::Colors) && chart.colors != Colors::Theme { parts.push(format!("colors {}", chart.colors.word())); }
        if uses(Setting::Colors) { parts.extend(chart.inks.iter().filter(|(name, _)| !name.contains(char::is_control)).map(|(name, hue)| format!("color {} {}", quoted(name), hue.word()))); }
        return parts.join(", ");
    }
    let by = chart.by.filter(|_| uses(Setting::By)).map_or(String::new(), |p| format!(" by {}", p.label().to_lowercase()));
    parts.push(format!("x {}{by}", named(chart.x)));
    let mut how = match chart.value {
        _ if !uses(Setting::Value) => String::new(),
        Measure::Auto => String::new(),
        Measure::Each => "each ".into(),
        Measure::With(a) => format!("{} ", a.label().to_lowercase()),
    };
    for &y in &chart.ys { parts.push(format!("y {}{}", std::mem::take(&mut how), named(y))); }
    if let Some(series) = chart.series.filter(|_| uses(Setting::Series)) { parts.push(format!("series {}", named(series))); }
    if uses(Setting::Stack) && chart.stack != Stack::Beside { parts.push(chart.stack.label().to_lowercase()); }
    if uses(Setting::Sort) && let Some((sort, _)) = SORTS.iter().find(|(_, s)| *s == chart.sort && *s != Sort::Fetched) { parts.push(format!("sort {sort}")); }
    if uses(Setting::Top) && let Some(top) = chart.top { parts.push(format!("top {top}")); }
    if uses(Setting::Colors) {
        if chart.colors != Colors::Theme { parts.push(format!("colors {}", chart.colors.word())); }
        parts.extend(chart.inks.iter().filter(|(name, _)| !name.contains(char::is_control)).map(|(name, hue)| format!("color {} {}", quoted(name), hue.word())));
    }
    parts.join(", ")
}

/// The chart a file's lines above a statement hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub title: String,
    pub(crate) wish: Result<Wish, String>,
    /// The file's text from the title's line to the statement, by which it is found again after other edits.
    pub(crate) head: String,
    /// Why the chart is not drawn as the lines say.
    pub(crate) problem: Option<String>,
}

/// What a comment line says, without its dashes.
fn comment(line: &str) -> Option<&str> { line.trim().strip_prefix("--").map(str::trim) }

/// The chart lines above the statement at `start` of `text`, with nothing but comments between them.
pub(crate) fn above(text: &str, start: usize) -> Option<Saved> {
    let before = text.get(..start)?;
    // The statement starts its line.
    let block = before.trim_end_matches([' ', '\t']);
    if !block.is_empty() && !block.ends_with('\n') { return None; }
    let mut at = block.len();
    let mut title = None;
    for line in block.split_inclusive('\n').rev() {
        let Some(said) = comment(line) else { break };
        at -= line.len();
        if said.get(..TITLE.len()).is_some_and(|t| t.eq_ignore_ascii_case(TITLE)) { title = Some((at, said.get(TITLE.len()..).unwrap_or_default().trim().to_owned())); break; }
    }
    let (at, title) = title?;
    let head = before.get(at..)?.to_owned();
    let wish = Wish::parse(head.lines().nth(1).and_then(comment).unwrap_or_default());
    Some(Saved { title, wish, head, problem: None })
}

/// `head` with `settings` as its second line: what is above and below it stays.
pub(crate) fn rewritten(head: &str, settings: &str) -> String {
    head.split_inclusive('\n').enumerate().map(|(i, line)| if i == 1 {
        let ending = line.strip_prefix(line.trim_end_matches(['\r', '\n'])).unwrap_or_default();
        format!("-- {settings}{ending}")
    } else { line.to_owned() }).collect()
}

/// `title` on one line, as a comment can hold it.
pub(crate) fn title_line(title: &str) -> String { title.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ") }

/// A saved chart's file: the title, the settings, what an agent assumed, the statement.
pub(crate) fn file_text(title: &str, settings: &str, assumptions: &[String], sql: &str) -> String {
    let assumes: String = assumptions.iter().map(|a| format!("-- Assumes: {}\n", title_line(a))).collect();
    // After a comment at its end, a semicolon on that line would be part of it.
    let end = if sql.lines().next_back().is_some_and(|l| l.contains("--")) { "\n;" } else { ";" };
    format!("-- {TITLE} {}\n-- {settings}\n{assumes}{sql}{end}\n", title_line(title))
}

/// Where a chart called `title` is kept in `folder`: its title without what a file name cannot hold.
pub(crate) fn file(folder: &Path, title: &str) -> PathBuf { named(&folder.join(CHARTS), title, "sql") }

/// The file of `folder` that `title` names.
pub(crate) fn named(folder: &Path, title: &str, ending: &str) -> PathBuf {
    let name: String = title_line(title).chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).take(NAME).collect();
    let name = name.trim_matches(['.', ' ']);
    folder.join(format!("{}.{ending}", if name.is_empty() { "chart" } else { name }))
}

/// Writes `text` to a new file at `path`; one there already stays.
pub(crate) fn keep(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() { std::fs::create_dir_all(folder)?; }
    std::io::Write::write_all(&mut std::fs::OpenOptions::new().write(true).create_new(true).open(path)?, text.as_bytes())
}

impl Sql {
    /// Where the chart `name` of a result of `file` is kept.
    pub(crate) fn chart_file(&self, of: &Path, name: &str) -> Option<PathBuf> { Some(file(&self.consoles.join(&self.connection_of(of)?.id), name)) }

    pub(crate) fn ask_chart_name(&mut self, editor: &Session) {
        let Some(file) = active_file(editor) else { return };
        let (Some(s), Some(connection)) = (self.results(editor).and_then(Results::shown), self.connection_of(&file)) else { return };
        let title = s.answer.as_ref().map(|a| a.title.clone()).or_else(|| s.saved.as_ref().map(|c| c.title.clone())).filter(|t| !t.is_empty()).or_else(|| s.source.as_ref().map(|t| t.table.name().to_owned())).unwrap_or_default();
        let end = title.len();
        self.dialog = Some(Dialog::Prompt(Prompt { kind: PromptKind::SaveChart { file, statement: s.id }, title: "Save Chart".into(),
            note: format!("Keeps the statement and its chart as an SQL file, under Charts of {} in the Database panel.", connection.name),
            fields: vec![PromptField { label: "Name".into(), value: title, choices: Vec::new() }], focus: 0, submit: "Save" }));
        // Typing replaces the name proposed.
        self.field_cursor = Some((TextField::Prompt(0), Cursor { anchor: Some(0), caret: Some(end) }));
    }

    /// Writes the chart of result `statement` to its own file; one there already stays.
    pub(crate) fn save_chart(&mut self, of: &Path, statement: u64, title: &str) {
        let Some(path) = self.chart_file(of, title) else { return };
        let text = self.results.get(of).and_then(|r| r.statements.iter().find(|s| s.id == statement))
            .and_then(|s| Some(file_text(title, &s.chart_line()?, s.answer.as_ref().map_or(&[], |a| a.assumptions.as_slice()), s.text())));
        let Some(text) = text else { self.notice = Some("Not saved: its result is gone".into()); return };
        if let Err(e) = keep(&path, &text) { self.notice = Some(format!("Not saved: {}: {e}", path.display())); return; }
        self.notice = Some(format!("Saved chart {}", title_line(title)));
        let Some(id) = self.connection_of(of).map(|c| c.id.clone()) else { return };
        // Under its connection's Charts, which open for it; the panel keeps what is selected in it otherwise.
        self.panel.select_id(format!("{id}/{CHARTS}/{}", path.file_name().unwrap_or_default().to_string_lossy()), &[id.clone(), format!("{id}/{CHARTS}")]);
        self.panel.read_consoles(&self.consoles);
        self.panel_dirty = true;
    }

    pub(crate) fn delete_chart(&mut self) {
        let Some(crate::panel::Item::Chart(file)) = self.panel.selected_row().map(|r| r.item.clone()) else { return };
        let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        self.notice = Some(match code_core::trash::trash(&file, self.config.trash.as_deref()) { Ok(_) => format!("Moved chart {name} to the trash"), Err(e) => format!("Chart {name} stays: {e}") });
        self.panel.read_consoles(&self.consoles);
        self.panel_dirty = true;
    }

    /// Opens a saved chart's file and reads its rows, so its chart shows; a file that may write, or holds more than the
    /// chart, waits for the user to run it.
    pub(crate) fn open_chart(&mut self, id: &str, path: PathBuf, editor: &mut dyn Editor) {
        let kind = self.connections.iter().find(|c| c.id == id).map_or(Engine::Sqlite, |c| c.kind);
        let writes = self.links.iter().any(|l| l.connection.id == id && l.writes);
        let runs = std::fs::read_to_string(&path).is_ok_and(|text| match crate::split::statements(&text, kind).as_slice() {
            [only] => !writes || text.get(only.clone()).is_some_and(crate::export::plain_read),
            _ => false,
        });
        editor.dispatch(Code::Open(path.clone()));
        self.open(id);
        self.area = Area::Editor;
        if runs { self.pending_run = Some(path); } else { self.notice = Some("Run it to see its chart: it is more than one query, or may write".into()); }
    }

    /// After a change of the shown chart: the line in its file says the same, as an edit the user can undo.
    pub(crate) fn rewrite_chart(&mut self, editor: &mut dyn Editor) {
        let session = editor.session();
        let Some(s) = self.results(session).and_then(Results::shown).filter(|s| !s.earlier) else { return };
        let (Some(line), Some(saved)) = (s.chart_line(), s.saved.as_ref().filter(|c| c.wish.is_ok())) else { return };
        let (old, new) = (saved.head.clone(), rewritten(&saved.head, &line));
        if old == new { return; }
        let (id, whole) = (s.id, format!("{old}{}", s.text()));
        let state = session.state();
        let Some((tab, view)) = state.active().and_then(|t| Some((t.id(), state.view(t.id())?))) else { return };
        let snapshot = view.snapshot();
        let text = snapshot.copy_range(0..snapshot.len_bytes()).unwrap_or_default();
        let at = text.find(&whole).filter(|at| text.rfind(&whole) == Some(*at) && view.edit_disabled().is_none());
        let Some(at) = at else { self.notice = Some("The chart's line in the file stays as it was: the file changed since it ran, or cannot be edited".into()); return };
        let marked = self.mark.as_ref().is_some_and(|(_, _, key)| *key == snapshot.key());
        let edit = code_core::text::TextEdit { range: at..at + old.len(), text: new.clone().into() };
        editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![edit], kind: code_core::text::EditKind::Replace });
        // What stands below moved with it; the marks of the run stay on their lines.
        let key = self.snapshot_key(editor.session());
        if marked && let (Some(key), Some(mark)) = (key, &mut self.mark) { mark.2 = key; }
        if let Some(file) = active_file(editor.session()) && let Some(results) = self.results.get_mut(&file) {
            let moved = |i: usize| if i >= at + old.len() { i + new.len() - old.len() } else { i };
            for s in results.statements.iter_mut().filter(|s| !s.earlier) { s.range = moved(s.range.start)..moved(s.range.end); }
            if let Some(saved) = results.statements.iter_mut().find(|s| s.id == id).and_then(|s| s.saved.as_mut()) { (saved.wish, saved.head, saved.problem) = (Wish::parse(&line), new.clone(), None); }
        }
        self.agent_rewrote(&old, &new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(names: &[&str]) -> Vec<Column> { names.iter().map(|n| Column { name: (*n).into(), declared: None }).collect() }

    #[test]
    fn a_pivot_is_the_same_after_its_line_is_read_again() {
        use crate::pivot::Pivot;
        let names = columns(&["placed_at", "total", "Net, \"after\" tax", "country", "same", "same", "line\nbreak"]);
        let of = |c: &Named| match c { Named::Place(n) => n - 1, Named::Name(name) => names.iter().position(|c| c.name == *name).unwrap() };
        for (within, series, hows) in [([None, None], None, vec![]), ([Some(2), Some(4)], Some(6), vec![(1, Aggregate::CountDistinct), (5, Aggregate::Average)]), ([Some(6), None], Some(5), vec![(1, Aggregate::Min)])] {
            for (share, bare, shaded, order, by, sort) in [(Share::Value, false, false, None, None, Sort::Fetched), (Share::Row, true, true, Some(("Paid, \"ok\" · sum of total".to_owned(), true)), Some(Period::Month), Sort::Fetched),
                (Share::All, false, true, Some(("rows".into(), false)), None, Sort::Fetched), (Share::Column, true, false, None, Some(Period::Hour), Sort::Value)] {
                let ys = if hows.is_empty() { vec![] } else { hows.iter().map(|h| h.0).collect::<Vec<_>>() };
                let chart = Chart { kind: Kind::Pivot, x: 0, ys: ys.clone(), series, by, sort, pivot: Pivot { within, hows: hows.clone(), share, bare, shaded, order: order.clone(), closed: vec!["gone".into()], had: None }, ..Chart::default() };
                let text = line(&chart, &names, &[Setting::By, Setting::Colors]);
                let wish = Wish::parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
                assert_eq!((wish.kind, wish.x.as_ref().map(of), wish.series.as_ref().map(of), wish.ys.iter().map(of).collect::<Vec<_>>()), (Some(Kind::Pivot), Some(0), series, ys), "{text}");
                assert_eq!((wish.within.iter().map(of).collect::<Vec<_>>(), wish.hows.iter().map(|(c, h)| (of(c), *h)).collect::<Vec<_>>()), (within.into_iter().flatten().collect(), hows.clone()), "{text}");
                assert_eq!((wish.share.unwrap_or_default(), wish.bare, wish.shaded, wish.order, wish.by, wish.sort.unwrap_or_default()), (share, bare, shaded, order, by, sort), "{text}");
            }
        }
    }

    #[test]
    fn a_chart_is_the_same_after_its_line_is_read_again() {
        let names = columns(&["placed_at", "total", "Net, \"after\" tax", "country", "same", "same", "line\nbreak", "#2", "Straße"]);
        let all = [Setting::Series, Setting::Stack, Setting::Value, Setting::By, Setting::Sort, Setting::Top, Setting::Colors];
        let mut n = 0;
        for kind in Kind::ALL.into_iter().filter(|k| *k != Kind::Pivot) {
            for value in [Measure::Auto, Measure::Each].into_iter().chain(Aggregate::ALL.map(Measure::With)) {
                for (x, ys, series) in [(0, vec![1], None), (3, vec![1, 2, 5], Some(4)), (6, vec![7], Some(8)), (0, vec![], None)] {
                    for (stack, sort, top, by) in [(Stack::Beside, Sort::Fetched, None, None), (Stack::Stacked, Sort::Value, Some(10), Some(Period::Month)), (Stack::Percent, Sort::Name, Some(5), Some(Period::Hour))] {
                        let chart = Chart { kind, x, ys: ys.clone(), series, value, by, sort, top, stack, colors: crate::colors::Colors::ALL[n % 6], inks: vec![("New \"York\", US".into(), Hue::Teal), ("sum".into(), Hue::Own(0xa1b2c3))], ..Chart::default() };
                        let text = line(&chart, &names, &all);
                        assert!(!text.contains('\n'));
                        let wish = Wish::parse(&text).unwrap_or_else(|e| panic!("{text}: {e}"));
                        let of = |c: &Named| match c { Named::Place(n) => n - 1, Named::Name(name) => names.iter().position(|c| c.name == *name).unwrap() };
                        assert_eq!((wish.kind, wish.x.as_ref().map(of), wish.ys.iter().map(of).collect::<Vec<_>>(), wish.series.as_ref().map(of)), (Some(kind), Some(x), ys.clone(), series), "{text}");
                        assert_eq!((wish.value.unwrap_or_default(), wish.by, wish.sort.unwrap_or_default(), wish.top, wish.stack.unwrap_or_default()),
                            (if ys.is_empty() { Measure::Auto } else { value }, by, sort, top, stack), "{text}");
                        assert_eq!((wish.colors.unwrap_or_default(), &wish.inks), (chart.colors, &chart.inks), "{text}");
                        n += 1;
                    }
                }
            }
        }
        assert_eq!(n, 11 * 8 * 4 * 3);
        assert_eq!(line(&Chart { kind: Kind::Area, x: 0, ys: vec![1], series: Some(3), value: Measure::With(Aggregate::Sum), by: Some(Period::Month), stack: Stack::Stacked, ..Chart::default() }, &names, &all),
            "area, x placed_at by month, y sum total, series country, stacked");
    }

    #[test]
    fn a_line_that_is_no_chart_says_what_is_wrong() {
        for (text, why) in [("bars, x a", "“bars” is no setting"), ("bar, x a by fortnight", "“x a by fortnight”"), ("bar, y median a", "“y median a”"), ("bar,, x a", "missing between"), ("bar, x \"a", "closing quote"),
            ("bar, top 7", "“top 7”"), ("bar, x", "“x”"), ("", "missing"), ("bar, series a b", "“series a b”"), ("bar, colors odd", "“colors odd”"), ("bar, color a bluish", "“color a bluish”"), ("bar, color a", "“color a”")] {
            let said = Wish::parse(text).unwrap_err();
            assert!(said.contains(why), "{text}: {said}");
        }
        // Words of the settings name columns too.
        assert_eq!(Wish::parse("BAR, X x BY Year, y y, series series").unwrap(), Wish { kind: Some(Kind::Bar), x: Some(Named::Name("x".into())), by: Some(Period::Year), ys: vec![Named::Name("y".into())], series: Some(Named::Name("series".into())), ..Wish::default() });
        assert_eq!(Wish::parse("line, y sum").unwrap().ys, [Named::Name("sum".into())]);
    }

    #[test]
    fn the_lines_above_a_statement_are_its_chart_and_only_the_settings_are_written_again() {
        let text = "select 1;\n\n-- Chart: Sales\r\n-- bar, x a\r\n-- Assumes: All of it\nselect a from t;\nselect 2;\n";
        let at = text.find("select a").unwrap();
        let saved = above(text, at).unwrap();
        assert_eq!((saved.title.as_str(), saved.wish.is_ok()), ("Sales", true));
        assert_eq!(rewritten(&saved.head, "line, x a"), "-- Chart: Sales\r\n-- line, x a\r\n-- Assumes: All of it\n");
        for (text, find) in [(text, "select 1"), (text, "select 2"), ("-- chart: A\n-- bar\n\nselect a", "select a"), ("-- chart: A\n-- bar\nselect 0; select a", "select a"), ("select a", "select a")] {
            assert!(above(text, text.find(find).unwrap()).is_none(), "{text}");
        }
        assert!(above("-- chart: A\nselect a", 12).unwrap().wish.is_err());
    }

    #[test]
    fn a_title_gives_a_file_name_any_system_takes() {
        let name = |title: &str| file(Path::new("/c/shop"), title).to_string_lossy().into_owned();
        assert_eq!(name("Revenue by country"), "/c/shop/charts/Revenue by country.sql");
        assert_eq!(name("../../etc/passwd"), "/c/shop/charts/-..-etc-passwd.sql");
        assert_eq!((name(" ... "), name("a\nb: c?")), ("/c/shop/charts/chart.sql".into(), "/c/shop/charts/a b- c-.sql".into()));
        assert!(name(&"é".repeat(500)).chars().count() < 110);
        assert_eq!(file_text("A\nB", "bar, x a", &["x\n; drop".into()], "select 1 -- one"), "-- chart: A B\n-- bar, x a\n-- Assumes: x ; drop\nselect 1 -- one\n;\n");
    }
}
