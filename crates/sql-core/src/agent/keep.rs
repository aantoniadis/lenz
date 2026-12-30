//! `save_chart` and `save_dashboard`: an agent keeps charts as the user's own files, and lays them out. A chart's query
//! runs once before it is saved, on the agents' session. A chart of the user's is never replaced, and a dashboard is
//! changed as an edit of its text that is seen, not saved, and undone.
use super::*;
use crate::{colors::{self, Colors, Hue, Named}, dash::{self, file::{self, COLUMNS, HEIGHTS, MIN_WIDTH, Parameter, Place, Sheet, Show, Takes, Tile}, values::PERIODS}, saved::{self, CHARTS}, statement::Statement};

/// The charts a dashboard gets at most.
const CHARTS_MOST: usize = 24;
/// The dashboards that wait to be seen.
const PAGES: usize = 16;

const NO_ROWS: &str = "The query runs but gives no rows, so its chart cannot be checked, and it was not saved. Look at its filters, or give `parameters` values that have rows.";
const THERE: &str = "There is a chart of that name already, which the user made or changed. It stays as it is: take another title.";

fn parameters(what: &str) -> Json {
    json!({ "type": "array", "description": what, "items": { "type": "object", "additionalProperties": false, "required": ["name", "value"], "properties": {
        "name": { "type": "string", "description": "As in the SQL, without the colon. For a period any name: it gives :from and :to." },
        "kind": { "enum": Takes::ALL.map(Takes::word), "description": "text unless you say." },
        "values": { "type": "array", "items": { "type": "string" }, "description": "The choices of a list." },
        "value": { "type": "string", "description": format!("The value. For a period one of {}, or two dates: 2026-01-01 to 2026-03-31.", PERIODS.join(", ")) },
    } } })
}

/// What `save_chart` offers.
pub(super) fn chart_tool(place: Json) -> Tool {
    let mut schema = show::tool(place).schema;
    let chart = schema["properties"]["chart"].take();
    Tool {
        name: "save_chart", label: "Save Chart in Lenz SQL",
        description: "Saves a query with its chart as a file of the user's, under Charts of its connection in Lenz SQL. Use it when they ask to keep a chart, or for the charts of a dashboard. \
The query runs once first, to see that its chart can be drawn. In the SQL, `:name` stands for a value the user can change on a dashboard, and `placed_at >= :from and placed_at < :to` follows the dashboard's period. \
The same title replaces a chart you saved, never one of the user's. You get its name for `save_dashboard`.".into(),
        schema: json!({ "type": "object", "additionalProperties": false, "required": ["title", "sql"], "properties": {
            "connection": schema["properties"]["connection"].take(),
            "title": { "type": "string", "description": "What it shows, as a heading: Monthly revenue by country." },
            "sql": { "type": "string", "description": "One statement that only reads, laid out for a person to read. Let it group the rows where it can: a chart reads 200,000 at most." },
            "assumptions": schema["properties"]["assumptions"].take(),
            "chart": chart,
            "parameters": parameters("Values for the :names in the SQL, for this one run. They are not saved."),
        } }),
        snippet: "Save a query with its chart in Lenz SQL",
        guideline: format!("Use {} to keep a chart of the user's data, rather than writing a file yourself", Tool::in_pi("save_chart")),
        harmless: "Lenz SQL only adds the chart, and replaces none of the user's", wait: WAIT, late: LATE_TOOL,
    }
}

/// What `save_dashboard` offers.
pub(super) fn dashboard_tool() -> Tool {
    let colors = json!({ "enum": Colors::ALL.map(|c| show::word(c.label())), "description": "The palette. Leave it out unless the user asked." });
    let color = json!({ "type": "object", "additionalProperties": { "type": "string" }, "description": "Colors by the name of a series: { \"Greece\": \"red\" }." });
    Tool {
        name: "save_dashboard", label: "Save Dashboard in Lenz SQL",
        description: format!("Makes a dashboard of saved charts in Lenz SQL, or changes one, and shows it to the user, who saves or undoes it. Save its charts with `save_chart` first; `schema` lists those there are. \
Without `charts` you get the dashboard of this title as it is now; to change it, give all of its charts again with your changes, since they replace the ones it has. \
Charts stand in reading order on a page {COLUMNS} columns wide. The most important one comes first and is the widest, with what explains it beside or below. \
Six good charts say more than twelve. Pointing at a date marks it in every chart, and a click on a bar filters the others by a column of the same name, so give the same thing the same column name in each query."),
        schema: json!({ "type": "object", "additionalProperties": false, "required": ["title"], "properties": {
            "title": { "type": "string" },
            "charts": { "type": "array", "minItems": 1, "maxItems": CHARTS_MOST, "items": { "type": "object", "additionalProperties": false, "properties": {
                "chart": { "type": "string", "description": "A saved chart, by the name `save_chart` or `schema` gives." },
                "text": { "type": "string", "description": "Words of your own instead of a chart, such as a heading for those below." },
                "title": { "type": "string", "description": "A title here, in place of the chart's own." },
                "show": { "enum": Show::ALL.map(Show::word), "description": "chart unless you say. table: its rows. figures: each of its numbers in the last whole period, with the change from the one before; its query has a date first." },
                "width": { "type": "integer", "minimum": MIN_WIDTH, "maximum": COLUMNS, "description": "In columns: half the page unless you say." },
                "height": { "type": "integer", "minimum": HEIGHTS.0, "maximum": HEIGHTS.1, "description": "In lines of text: 12 unless you say, 3 for a text." },
                "place": { "enum": Place::ALL.map(Place::word), "description": "Against the one before it: beside unless you say, below in the same column, or at the start of a new row." },
                "colors": colors, "color": color,
            } } },
            "parameters": parameters("What the :names in the charts' SQL stand for; the user can change them on the page."),
            "refresh": { "enum": file::EVERY, "description": "Minutes between readings. Leave it out unless the user asked." },
            "colors": colors, "color": color,
        } }),
        snippet: "Make or change a dashboard of saved charts in Lenz SQL",
        guideline: format!("Use {} when the user asks for a dashboard of their data, rather than writing a page yourself", Tool::in_pi("save_dashboard")),
        harmless: "Lenz SQL shows it as a change the user saves or undoes", wait: WAIT, late: LATE_TOOL,
    }
}

/// A dashboard the user has not seen yet.
struct Page {
    path: PathBuf,
    title: String,
    mark: char,
    /// What its file held when the agent wrote it, and what it is to hold.
    from: String,
    text: String,
    opened: bool,
}

/// What agents keep in files.
#[derive(Default)]
pub(super) struct Kept {
    pages: Vec<Page>,
    /// The user asked for those that wait.
    asked: bool,
    /// The charts agents saved in this window, as they wrote them.
    charts: HashMap<PathBuf, String>,
    /// The dashboards agents know, as they last saw them.
    seen: HashMap<PathBuf, String>,
}

impl Kept {
    /// What the status bar says of the dashboard that waits.
    pub(super) fn waiting(&self) -> Option<String> { self.pages.last().filter(|p| !p.opened).map(|p| format!("{} New dashboard: {}", p.mark, p.title)) }
    pub(super) fn ask(&mut self) { self.asked = !self.pages.is_empty(); }
}

/// The colours of parts by their names.
fn inks(given: Option<&Json>) -> Result<Named, String> {
    let mut out = Named::new();
    for (part, hue) in given.and_then(Json::as_object).into_iter().flatten() {
        let hue = hue.as_str().and_then(Hue::parse).ok_or_else(|| format!("`color` of {}: name a color, such as red, or write it as #1a73e8.", show::one_line(part)))?;
        colors::set(&mut out, part, Some(hue));
    }
    Ok(out)
}

/// The one of `all` that `given` names, or none where nothing is given.
fn one<T: Copy>(name: &str, given: Option<&Json>, all: &[(String, T)]) -> Result<Option<T>, String> {
    let Some(given) = given.filter(|g| !g.is_null()) else { return Ok(None) };
    let asked = given.as_str().map(show::word);
    all.iter().find(|(word, _)| Some(word) == asked.as_ref()).map(|(_, v)| Some(*v))
        .ok_or_else(|| format!("`{name}` is one of {}.", all.iter().map(|(w, _)| w.as_str()).collect::<Vec<_>>().join(", ")))
}

fn palette(given: &Json) -> Result<Option<Colors>, String> { one("colors", given.get("colors"), &Colors::ALL.map(|c| (show::word(c.label()), c))) }

/// The parameters an agent gave, each with a value of its kind.
pub(super) fn values(given: &Json) -> Result<Vec<Parameter>, String> {
    given.get("parameters").and_then(Json::as_array).into_iter().flatten().map(|p| {
        let text = |v: &Json| match v { Json::String(s) => s.clone(), Json::Null => String::new(), other => other.to_string() };
        let name = p.get("name").map(text).unwrap_or_default().trim().trim_start_matches([':', '@', '$']).to_owned();
        if name.is_empty() { return Err("A parameter has no `name`.".to_owned()); }
        let takes = one("kind", p.get("kind"), &Takes::ALL.map(|t| (t.word().to_owned(), t)))?.unwrap_or_default();
        let p = Parameter { name, takes, values: p.get("values").and_then(Json::as_array).into_iter().flatten().map(text).collect(), value: p.get("value").map(text).unwrap_or_default() };
        dash::values::check(&p).map_err(|why| format!("{why}."))?;
        Ok(p)
    }).collect()
}

/// `sql` with a literal for each `:name`, as a dashboard runs it.
pub(super) fn filled(sql: &str, kind: Kind, parameters: &[Parameter]) -> Result<String, String> {
    let found = crate::params::placeholders(sql, kind);
    let bare = |name: &str| name.trim_start_matches([':', '@', '$']).to_owned();
    let mut given = HashMap::new();
    for name in crate::params::names(&found) {
        let value = dash::values::literal(&bare(&name), parameters, kind, dash::board::today()).map_err(|why| format!("{why}. Give it in `parameters`."))?;
        given.insert(name, value);
    }
    let sql = crate::params::substitute(sql, &found, |n| given.get(n).cloned());
    if !crate::export::plain_read(&sql) { return Err("A saved chart is a query: it starts with SELECT, WITH, VALUES or TABLE.".into()); }
    Ok(sql)
}

impl Sql {
    /// The first page of a `save_chart`'s rows: the chart is drawn from them, and kept when it can be.
    pub(super) fn agent_keeps(&mut self, at: usize, mut run: Running, page: (Vec<Column>, Vec<Vec<Value>>, bool), elapsed: Duration) {
        let Ask::Show(show) = &run.job.ask else { return };
        let Some(seat) = self.desk.seats.get(at) else { return };
        if page.2 { seat.db.close(run.id); }
        let (connection, reply) = (seat.connection.clone(), run.job.reply.take());
        let (agent, count) = (run.job.agent, page.1.len() as u64);
        self.agent_ran(at, agent, show.sql.clone(), elapsed, Some(count), if reply.is_some() { Outcome::Done } else { Outcome::Stopped });
        let Some(reply) = reply else { return };
        let mut s = Statement::new(run.id, 0..0, show.sql.clone(), run.since);
        s.page(Some(page.0), page.1, page.2, None, elapsed);
        reply.send(self.agent_chart(agent, &connection, show, s).map_err(|why| discreet(&why, &connection)));
    }

    fn agent_chart(&mut self, agent: Agent, connection: &Connection, show: &show::Show, mut s: Statement) -> Result<String, String> {
        let columns = || s.rows.columns().iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", ");
        let names = columns();
        if s.rows.is_empty() { return Err(NO_ROWS.into()); }
        s.chart = Some(match show.wish() {
            Some(wish) => wish.on(&s).map_err(|why| format!("Not saved, as its chart cannot be drawn: {why} The columns are {names}."))?,
            None => s.first_chart(),
        });
        s.replot();
        let title = show.title();
        let written = show.written().unwrap_or(&show.sql);
        // Rows that no chart draws are kept for a table.
        let text = match s.chart_line() { Some(line) => saved::file_text(title, &line, show.assumptions(), written), None => show::plain_block(title, show.assumptions(), written) };
        let path = saved::file(&self.consoles.join(&connection.id), title);
        let there = std::fs::read_to_string(&path).ok();
        let ours = there.as_ref().is_some_and(|t| self.desk.answers.kept.charts.get(&path) == Some(t));
        let kept = if ours { std::fs::write(&path, &text) } else { saved::keep(&path, &text) };
        kept.map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { THERE.to_owned() } else { format!("It could not be saved: {e}") })?;
        self.desk.answers.kept.charts.insert(path.clone(), text);
        self.notice = Some(format!("{} saved the chart {title}, under Charts of {}", agent.name(), connection.name));
        self.panel.read_consoles(&self.consoles);
        self.panel_dirty = true;
        let drawn = s.chart_line().map_or("It has no numbers to draw, so it is for a table.".to_owned(), |line| format!("It is drawn as: {line}."));
        Ok(format!("Saved as `{}`. {drawn} Its columns are {names}.", chart_name(&connection.id, &path)))
    }

    /// The saved charts of the connections agents reach, by the names their tools take.
    pub(super) fn agent_charts(&self, editor: &Session) -> Vec<String> {
        self.agent_reach(editor).iter().flat_map(|c| dash::files(&self.consoles.join(&c.id).join(CHARTS), "sql").into_iter().map(|p| chart_name(&c.id, &p))).collect()
    }

    /// A `save_dashboard`: gives the one of its title, or has the user see it with the charts given.
    pub(super) fn agent_dashboard(&mut self, agent: Agent, given: &Json, editor: &Session) -> Result<String, String> {
        let title = show::one_line(given.get("title").and_then(Json::as_str).unwrap_or_default());
        if title.is_empty() { return Err("`title` is missing: the dashboard's name.".into()); }
        let path = self.dash_file(&title);
        let folder = self.dash_folder();
        // What waits to be seen is what it is.
        let waits = self.desk.answers.kept.pages.iter().find(|p| p.path == path);
        let now = waits.map(|p| p.text.clone()).or_else(|| opened(&path, editor)).or_else(|| std::fs::read_to_string(&path).ok());
        let old = now.as_deref().map(|t| file::parse(t).map_err(|why| format!("The dashboard “{title}” cannot be read: {why}. Ask the user to correct it with Show Dashboard Code."))).transpose()?;
        let Some(charts) = given.get("charts").filter(|c| !c.is_null()) else {
            let (Some(text), Some(sheet)) = (now, old) else {
                let all: Vec<String> = self.dashboards().iter().map(|p| format!("“{}”", dash::stem(p))).collect();
                return Err(format!("There is no dashboard “{title}”. {}", if all.is_empty() { "The user has none yet: give `charts` to make it.".to_owned() } else { format!("There are {}.", all.join(", ")) }));
            };
            self.desk.answers.kept.seen.insert(path, text);
            return Ok(described(&title, &sheet, &folder, &self.consoles).to_string());
        };
        // Its charts were not the agent's to replace before it saw them.
        if let (Some(text), Some(sheet)) = (&now, &old) && self.desk.answers.kept.seen.get(&path) != Some(text) {
            let said = format!("There is a dashboard “{title}” already, or the user changed it since, so nothing was done. It is now:\n{}\nGive all of its charts with your changes to replace them, or take another title.", described(&title, sheet, &folder, &self.consoles));
            self.desk.answers.kept.seen.insert(path, text.clone());
            return Err(said);
        }
        let charts = charts.as_array().filter(|c| !c.is_empty()).ok_or("`charts` is a list of charts, with one at least.")?;
        if charts.len() > CHARTS_MOST { return Err(format!("At most {CHARTS_MOST} charts: a page of more is not read.")); }
        let known = self.agent_charts(editor);
        let tiles = charts.iter().enumerate().map(|(i, c)| self.agent_tile(c, &folder, &known, old.as_ref()).map_err(|why| format!("Chart {}: {why}", i + 1))).collect::<Result<Vec<_>, _>>()?;
        let kept = old.unwrap_or_default();
        let sheet = Sheet {
            title: Some(kept.title).filter(|t| !t.is_empty()).unwrap_or_else(|| title.clone()),
            refresh: given.get("refresh").and_then(Json::as_u64).and_then(|n| u16::try_from(n).ok()).filter(|n| file::EVERY.contains(n)).or(kept.refresh),
            colors: palette(given)?.unwrap_or(kept.colors),
            inks: if given.get("color").is_some() { inks(given.get("color"))? } else { kept.inks },
            parameters: if given.get("parameters").is_some() { values(given)? } else { kept.parameters },
            tiles,
        };
        for (i, t) in sheet.tiles.iter().enumerate().filter(|(_, t)| t.file.is_some()) {
            self.dash_source(&folder, t, &sheet, &mut Vec::new()).map_err(|why| format!("Chart {}: {why}. Nothing was done.", i + 1))?;
        }
        let text = file::written(&sheet);
        let from = waits.map(|p| p.from.clone()).or(now).unwrap_or_else(|| file::fresh(&sheet.title));
        let answers = &mut self.desk.answers;
        answers.kept.seen.insert(path.clone(), text.clone());
        answers.kept.pages.retain(|p| p.path != path);
        answers.kept.pages.push(Page { path, title: title.clone(), mark: show::sign(agent), from, text, opened: false });
        if answers.kept.pages.len() > PAGES { answers.kept.pages.remove(0); }
        let seen = if answers.near { "The user sees it now" } else { "The user is elsewhere in Lenz SQL and opens it from the status bar" };
        Ok(format!("The dashboard “{title}” is ready. {seen}. It is not saved yet: that, or undoing it, is theirs."))
    }

    /// A place on the page as an agent describes it.
    fn agent_tile(&self, given: &Json, folder: &Path, known: &[String], old: Option<&Sheet>) -> Result<Tile, String> {
        let text = |name: &str| given.get(name).and_then(Json::as_str).map(str::trim).filter(|t| !t.is_empty());
        let (file, connection) = match (text("chart"), text("text")) {
            (Some(name), _) => {
                let bare = name.strip_suffix(".sql").unwrap_or(name);
                let was = old.and_then(|o| o.tiles.iter().find(|t| t.file.as_deref().is_some_and(|f| f == name || tile_name(f, folder, &self.consoles) == bare)));
                match known.iter().find(|k| *k == bare) {
                    Some(k) => (Some(dash::between(folder, &self.consoles.join(format!("{k}.sql")))), None),
                    None => { let was = was.ok_or_else(|| format!("there is no saved chart `{}`. There are {}.", show::one_line(name), if known.is_empty() { "none".to_owned() } else { known.join(", ") }))?; (was.file.clone(), was.connection.clone()) }
                }
            }
            (None, Some(_)) => (None, None),
            (None, None) => return Err("give a `chart`, or a `text`.".into()),
        };
        let size = |name: &str, lo: u64, hi: u64, or: u64| match given.get(name).filter(|n| !n.is_null()) {
            None => Ok(or),
            Some(n) => n.as_u64().filter(|n| (lo..=hi).contains(n)).ok_or_else(|| format!("`{name}` is a number from {lo} to {hi}.")),
        };
        let fresh = Tile::of(file);
        Ok(Tile {
            width: size("width", MIN_WIDTH.into(), COLUMNS.into(), fresh.width.into())? as u8,
            height: size("height", HEIGHTS.0.into(), HEIGHTS.1.into(), fresh.height.into())? as u16,
            text: if fresh.file.is_none() { text("text").map(str::to_owned) } else { None },
            title: text("title").map(show::one_line), connection,
            place: one("place", given.get("place"), &Place::ALL.map(|p| (p.word().to_owned(), p)))?.unwrap_or_default(),
            show: one("show", given.get("show"), &Show::ALL.map(|s| (s.word().to_owned(), s)))?.unwrap_or_default(),
            colors: palette(given)?, inks: inks(given.get("color"))?,
            ..fresh
        })
    }

    /// Puts the dashboards that wait into their files' text, once the user is in the agents' panel or asked for them.
    pub(super) fn agent_pages(&mut self, editor: &mut dyn Editor) {
        let near = self.desk.answers.near;
        let kept = &mut self.desk.answers.kept;
        let Some(page) = kept.pages.last_mut() else { kept.asked = false; return };
        if !near && !kept.asked && !page.opened { return; }
        let path = page.path.clone();
        let tab = editor.session().state().tabs().iter().find(|t| t.source() == path.as_path()).map(|t| (t.id(), t.loaded()));
        if !page.opened {
            page.opened = true;
            // A new one is an empty dashboard first, so that its charts are the change the user undoes.
            if tab.is_none() && !path.exists() && let Err(e) = saved::keep(&path, &page.from) {
                self.notice = Some(format!("Cannot make the dashboard {}: {e}", page.title));
                kept.pages.pop();
                return;
            }
            editor.dispatch(Code::OpenRetained(path));
            if near { editor.dispatch(Code::Terminal(code_core::terminal::Command::Focus(true))); }
            self.panel.read_consoles(&self.consoles);
            self.panel_dirty = true;
            return self.agent_pages(editor);
        }
        let Some((tab, loaded)) = tab else {
            // Closed again before it loaded.
            kept.pages.pop();
            return;
        };
        if !loaded { return; }
        let Some(page) = kept.pages.pop() else { return };
        let Some(view) = editor.session().state().view(tab) else { return };
        let snapshot = view.snapshot();
        let now = snapshot.copy_range(0..snapshot.len_bytes()).unwrap_or_default();
        if let Some(why) = view.edit_disabled() { self.notice = Some(format!("The agent's dashboard {} is not shown: {why}", page.title)); }
        else if now.as_str() != page.from { self.notice = Some(format!("{} changed meanwhile, so the agent's version was not put there", page.title)); }
        else if let Some(edit) = dash::difference(&now, &page.text) {
            editor.dispatch(Code::Edit { tab, expected: snapshot.key(), edits: vec![edit], kind: code_core::text::EditKind::Replace });
        }
        // Those before it wait on, each for its turn, while the user asked for them.
    }
}

/// The text of the dashboard at `path` as its open tab has it.
fn opened(path: &Path, editor: &Session) -> Option<String> {
    let state = editor.state();
    let tab = state.tabs().iter().find(|t| t.source() == path && t.loaded())?.id();
    let snapshot = state.view(tab)?.snapshot();
    snapshot.copy_range(0..snapshot.len_bytes()).map(|t| t.to_string())
}

/// A saved chart as the agents' tools name it: `shop/charts/Revenue by country`.
fn chart_name(connection: &str, path: &Path) -> String { format!("{connection}/{CHARTS}/{}", dash::stem(path)) }

/// The chart file of a dashboard in `folder`, by the name the tools give it, or as the dashboard has it.
fn tile_name(file: &str, folder: &Path, consoles: &Path) -> String {
    let path = dash::plain(&folder.join(file));
    path.strip_prefix(consoles).ok().map(|p| p.with_extension("").to_string_lossy().replace('\\', "/")).unwrap_or_else(|| file.to_owned())
}

/// A dashboard as `save_dashboard` takes it.
fn described(title: &str, sheet: &Sheet, folder: &Path, consoles: &Path) -> Json {
    let named = |inks: &Named| Json::Object(inks.iter().map(|(n, h)| (n.clone(), json!(h.word()))).collect());
    let mut out = json!({ "title": title, "charts": sheet.tiles.iter().map(|t| {
        let mut one = match &t.file { Some(f) => json!({ "chart": tile_name(f, folder, consoles) }), None => json!({ "text": t.text }) };
        (one["width"], one["height"], one["place"]) = (json!(t.width), json!(t.height), json!(t.place.word()));
        if t.file.is_some() { one["show"] = json!(t.show.word()); }
        if let Some(title) = &t.title { one["title"] = json!(title); }
        if let Some(c) = t.colors { one["colors"] = json!(show::word(c.label())); }
        if !t.inks.is_empty() { one["color"] = named(&t.inks); }
        one
    }).collect::<Vec<_>>() });
    if !sheet.parameters.is_empty() { out["parameters"] = sheet.parameters.iter().map(|p| json!({ "name": p.name, "kind": p.takes.word(), "values": p.values, "value": p.value })).collect(); }
    if let Some(n) = sheet.refresh { out["refresh"] = json!(n); }
    if sheet.colors != Colors::Theme { out["colors"] = json!(show::word(sheet.colors.label())); }
    if !sheet.inks.is_empty() { out["color"] = named(&sheet.inks); }
    out
}
