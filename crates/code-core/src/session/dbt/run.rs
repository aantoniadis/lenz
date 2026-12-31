//! What dbt does from the editor: the choices of dbt Actions… for the model, test, seed or source at the caret, each with the
//! target it runs on; its SQL as dbt writes it, and its rows; what a change does to the SQL; and what needs what.
//!
//! A build runs in a terminal tab with its results beside, as tests do ([`crate::test_report::DbtTap`]). What is only read
//! runs behind, one at a time, and can be stopped. All of it runs the project's code (its macros, on its warehouse): only
//! in a folder the user trusts, and only when asked.
use super::*;
use crate::{dbt::{Mention, columns::{Columns, Root}, Package, Part, command, graph::{self, Graph}, items::{self, APART}, profile::Profile}, navigation::{Kind as RowKind, Row}, run_config::{self, Configuration, dbt as runner}};
use hierarchy::{Call, Direction, Hierarchy};
use std::{collections::BTreeSet, sync::atomic::AtomicBool, time::{Duration, Instant}};

/// What the folder-trust dialog says of it.
const RUNS: &str = "dbt, which runs this project's macros and models on its warehouse";
/// The most rows shown of a model.
pub(super) const ROWS: usize = 500;
/// The longest text given to dbt as an argument.
const INLINE: usize = 100 << 10;
/// The longest list of what changed that one command takes.
const SELECTED: usize = 100 << 10;

/// What is asked of dbt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// `command` on what is selected, as a run with results.
    Run { command: &'static str, select: Vec<String>, full: bool },
    /// Builds what git says changed, and what uses it.
    Changes { branch: bool },
    Compiled,
    Rows,
    Compare(Against),
    Lineage(Direction),
    /// What the column at the caret is made of, or what is made of it.
    Column(Direction),
    /// The runs after this one are on this target.
    Use(String),
    Stop,
}

/// What a model's compiled SQL is compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    /// The open model as committed last.
    Commit,
    /// Every model the local changes give other SQL, as committed last.
    Changes,
    /// Every model the branch gives other SQL, as where it left its base.
    Branch,
}

/// An [`Act`] with all that its row said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order { act: Act, on: Subject, target: Target }

/// What asks dbt for something: a chosen row, or a command about the caret's place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbtCommand { Do(Box<Order>), Here(Act) }

/// The warehouse a run is on.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Target { name: Option<String>, shown: String, /** Where its profile is. */ profiles: Option<PathBuf> }

/// What the choices are about.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Subject {
    /// The project's folder.
    root: PathBuf,
    what: What,
    /// As it is shown, and as dbt selects it; both empty for the whole project.
    name: String,
    select: String,
    /// Its file and 0-based line there.
    place: Option<(PathBuf, usize)>,
    /// What of the file is not saved, or the selected text: dbt is given this in the file's stead.
    text: Option<(String, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What { Model, Seed, Snapshot, Source, Test, Project }

/// The choices shown, as they were when they opened.
struct Menu { order: Order, others: Vec<String>, unsaved: bool }

/// dbt at work behind the editor; dropped, it stops.
struct Job { id: u64, what: String, wanted: Arc<AtomicBool>, thread: std::thread::JoinHandle<()> }

impl Drop for Job { fn drop(&mut self) { self.wanted.store(false, Ordering::Release); } }

#[derive(Default)]
pub(in crate::session) struct Runs {
    /// Targets chosen here, by project.
    targets: HashMap<PathBuf, String>,
    menu: Option<Menu>,
    /// The line whose mark was clicked, for the choices that open next.
    clicked: Option<(TabId, usize)>,
    job: Option<Job>,
    /// Two files or folders that Lenz Diff is to show, once.
    comparison: Option<(PathBuf, PathBuf)>,
}

/// What a job found.
#[derive(Debug)]
pub enum Done {
    Compiled(PathBuf),
    Rows { file: PathBuf, rows: usize },
    Differ { before: PathBuf, after: PathBuf, files: usize },
    /// Said, and nothing more.
    Said(String),
    /// What to build.
    Build { select: Vec<String>, models: usize, project: bool },
}

impl Runs {
    /// Stops the work, at the end of the session: dbt is told while there is still a program to tell it, and then cancels
    /// what it asked the warehouse for by itself.
    pub(in crate::session) fn close(&mut self) {
        let Some(job) = &self.job else { return };
        job.wanted.store(false, Ordering::Release);
        let until = Instant::now() + Duration::from_millis(500);
        while !job.thread.is_finished() && Instant::now() < until { std::thread::sleep(Duration::from_millis(5)); }
        self.job = None;
    }
}

const GONE: &str = "the project no longer has it: ask again";
/// The columns that the one `key` tells of is made of, or, `down`, that are made of it, each with its own key; `Err`: why none.
#[allow(clippy::type_complexity)]
fn next_columns(files: &super::Files, columns: &Columns, graph: &Graph, key: &serde_json::Value, down: bool) -> Option<Result<Vec<(graph::Link, serde_json::Value)>, &'static str>> {
    let next = if let Some(of) = key.get("of") {
        let Some(root) = graph.find(of).zip(key["column"].as_str()).map(|(id, column)| Root { id, column: column.to_owned() }).filter(|r| columns.has(r)) else { return Some(Err(GONE)) };
        columns.next(&root, down)?
    } else {
        // The caret's own place: the text there may have changed since.
        let path = PathBuf::from(key["in"].as_str()?);
        let (line, byte, name) = (key["line"].as_u64()? as usize, key["byte"].as_u64()? as usize, key["name"].as_str()?);
        let text = files.text(&path)?;
        let start = lenz_content::lines::line_starts(&text).get(line).copied().unwrap_or(text.len());
        if text.get(start + byte..start + byte + name.len()) != Some(name) { return Some(Err(GONE)); }
        let Some(found) = columns.at(&path, start + byte).filter(|f| f.relation.is_none()) else { return Some(Err("that is no column that the project's files tell of")) };
        match (found.gives.or_else(|| found.root.clone()), down) {
            (Some(root), true) => columns.next(&root, true)?,
            (None, true) => return Some(Err("only this query has that column: Find Usages shows where")),
            // What is read here is the first it is made of; in YAML it is the column itself.
            (_, false) => match found.root { Some(root) if found.passed && !crate::dbt::yaml_file(&path) => vec![root], Some(root) => columns.next(&root, false)?, None => found.roots },
        }
    };
    Some(Ok(next.into_iter().map(|root| {
        let mut link = graph.link(&root.id);
        // Where it is written, unless the model only passes it on.
        let own = columns.written(&root).filter(|t| link.at.as_ref().is_none_or(|at| at.path == t.path));
        let key = serde_json::json!({ "of": graph.key(&root.id), "column": root.column });
        link.name = format!("{}.{}", link.name, root.column);
        link.at = own.or(link.at);
        (link, key)
    }).collect()))
}

#[cfg(test)]
impl Runs {
    pub(in crate::session) fn compared(&mut self) -> Option<(PathBuf, PathBuf)> { self.comparison.take() }
}

impl Act {
    /// The act of a command about the caret's place.
    pub(crate) fn of(id: CommandId) -> Option<Act> {
        Some(match id {
            CommandId::DbtRows => Act::Rows,
            CommandId::DbtCompiled => Act::Compiled,
            CommandId::DbtCompare => Act::Compare(Against::Commit),
            CommandId::DbtCompareBranch => Act::Compare(Against::Branch),
            CommandId::DbtUpstream => Act::Lineage(Direction::Upstream),
            CommandId::DbtDownstream => Act::Lineage(Direction::Downstream),
            CommandId::DbtColumnUpstream => Act::Column(Direction::Upstream),
            CommandId::DbtColumnDownstream => Act::Column(Direction::Downstream),
            CommandId::DbtStop => Act::Stop,
            _ => return None,
        })
    }
}

impl Subject {
    fn whole(&self) -> bool { self.what == What::Project }
    fn is_sql(&self) -> bool { self.has_needs() && !self.is_python() }
    fn has_needs(&self) -> bool { matches!(self.what, What::Model | What::Snapshot | What::Test) }
    fn is_python(&self) -> bool { self.place.as_ref().is_some_and(|(p, _)| p.extension().is_some_and(|e| e == "py")) }

    /// How dbt is asked for its rows; `Err`: why it cannot be.
    fn rows(&self) -> Result<[String; 2], &'static str> {
        let inline = |text: String| Ok(["--inline".to_owned(), text]);
        if let Some((text, _)) = &self.text { return if text.len() > INLINE { Err("Its text is too long to run unsaved: save the file first") } else { inline(text.clone()) }; }
        match self.what {
            What::Project => Err(NOTHING),
            // What the warehouse has, not what would be put there.
            What::Model if self.is_python() => inline(format!("select * from {{{{ ref('{}') }}}}", self.name)),
            What::Snapshot => inline(format!("select * from {{{{ ref('{}') }}}}", self.name)),
            What::Source => inline(format!("select * from {{{{ source('{}', '{}') }}}}", self.name.split_once('.').map_or("", |n| n.0), self.name.split_once('.').map_or("", |n| n.1))),
            What::Model | What::Seed | What::Test => Ok(["--select".to_owned(), self.select.clone()]),
        }
    }
}

const NO_COLUMN: &str = "Place the caret on a column in a dbt project's SQL, or on its name in the YAML";
const NOTHING: &str = "Open a model, seed, snapshot or test of a dbt project, or place the caret on one in its YAML";
const NO_PROJECT: &str = "There is no dbt project in the open folder";

impl Order {
    fn with(&self, act: Act) -> Order { Order { act, ..self.clone() } }

    /// The run it starts, below the opened folder `within`.
    fn configuration(&self, command: &'static str, select: &[String], full: bool, what: &str, within: &Path) -> Configuration {
        let name = format!("dbt {command}{}{what} · {}", if what.is_empty() { "" } else { " " }, self.target.name.as_deref().unwrap_or("default target"));
        let cwd = self.on.root.strip_prefix(within).ok().filter(|p| !p.as_os_str().is_empty()).map(|p| p.to_string_lossy().into_owned());
        Configuration { cwd, args: if full { vec!["--full-refresh".into()] } else { Vec::new() }, ..runner::new(&name, command, select, self.target.name.as_deref()) }
    }

    fn row(&self, label: String, said: &str, disabled: Option<&'static str>) -> Row {
        let detail = if said.is_empty() { self.target.shown.clone() } else { format!("{} · {said}", self.target.shown) };
        Row { label, detail, kind: RowKind::Action, disabled, on: None, shortcut: None, run: None, running: None, target: crate::navigation::Target::Dbt(Box::new(self.clone())) }
    }

    fn run(&self, label: String, command: &'static str, select: &[&str], full: bool, disabled: Option<&'static str>) -> Row {
        let select: Vec<String> = select.iter().map(|s| (*s).to_owned()).collect();
        let c = self.configuration(command, &select, full, "", Path::new(""));
        let line = format!("{}{}", (c.kind.line)(&c), if full { " --full-refresh" } else { "" });
        self.with(Act::Run { command, select, full }).row(label, &line, disabled)
    }
}

impl Menu {
    /// Every choice, the likeliest first; with `typed`, one that runs what was typed last.
    fn rows(&self, job: Option<&str>, typed: &str) -> Vec<Row> {
        let (o, on) = (&self.order, &self.order.on);
        let (name, select) = (&on.name, on.select.as_str());
        let unsaved = self.unsaved.then_some("Save the file first");
        let mut out = Vec::new();
        let elsewhere = |row: Row, detail: &str| Row { detail: detail.to_owned(), ..row };
        if let Some(what) = job { out.push(elsewhere(o.with(Act::Stop).row(format!("Stop: {what}"), "", None), "")); }
        let (up, down) = (format!("+{select}"), format!("{select}+"));
        match on.what {
            What::Project => {}
            What::Test => out.push(o.run(format!("Test {name}"), "test", &[select], false, unsaved)),
            What::Source => {
                out.push(o.run(format!("Test {name}"), "test", &[select], false, unsaved));
                out.push(o.run(format!("Build what uses {name}"), "build", &[&down], false, unsaved));
            }
            What::Model | What::Seed | What::Snapshot => {
                out.push(o.run(format!("Build {name}"), "build", &[select], false, unsaved));
                out.push(o.run(format!("Build {name} and what uses it"), "build", &[&down], false, unsaved));
                if on.what != What::Seed { out.push(o.run(format!("Build {name} and what it needs"), "build", &[&up], false, unsaved)); }
                // YAML does not say of a name which of dbt's commands makes it.
                if on.is_file() { out.push(o.run(format!("Run {name} without its tests"), match on.what { What::Seed => "seed", What::Snapshot => "snapshot", _ => "run" }, &[select], false, unsaved)); }
                out.push(o.run(format!("Test {name}"), "test", &[select], false, unsaved));
                if on.what != What::Snapshot { out.push(o.run(format!("Build {name} from scratch"), "build", &[select], true, unsaved)); }
            }
        }
        if !on.whole() {
            let what = match (&on.text, on.what) { (Some((_, true)), _) => "Show rows of the selected SQL".to_owned(), (Some(_), _) => format!("Show rows of {name} as it is, unsaved"), (None, What::Test) => format!("Show the rows that fail {name}"), _ => format!("Show rows of {name}") };
            out.push(o.with(Act::Rows).row(what, &format!("the first {ROWS}"), on.rows().err()));
            if on.is_sql() {
                out.push(o.with(Act::Compiled).row(format!("Show the SQL that dbt makes of {name}"), "dbt compile", unsaved));
                if on.what != What::Test { out.push(o.with(Act::Compare(Against::Commit)).row(format!("Compare the SQL of {name} with the last commit's"), "both compiled", unsaved)); }
            }
            if on.what != What::Test {
                if on.has_needs() { out.push(elsewhere(o.with(Act::Lineage(Direction::Upstream)).row(format!("What {name} needs"), "", None), "from the project's files")); }
                out.push(elsewhere(o.with(Act::Lineage(Direction::Downstream)).row(format!("What uses {name}"), "", None), "from the project's files"));
            }
        }
        for (label, act) in [("Build local changes and what uses them", Act::Changes { branch: false }), ("Build branch changes and what uses them", Act::Changes { branch: true }),
            ("Compare the SQL of local changes with the last commit's", Act::Compare(Against::Changes)), ("Compare the SQL of branch changes with the base's", Act::Compare(Against::Branch))] {
            out.push(o.with(act).row(label.to_owned(), "what git says changed", None));
        }
        out.push(o.run("Build the whole project".into(), "build", &[], false, None));
        out.extend(self.others.iter().map(|t| elsewhere(o.with(Act::Use(t.clone())).row(format!("Use target {t} from now on"), "", None), "until Lenz closes; nothing runs now")));
        if !typed.is_empty() {
            let mut words: Vec<&str> = typed.split_whitespace().collect();
            if words.first() == Some(&"dbt") { words.remove(0); }
            let command = words.first().and_then(|w| runner::COMMANDS.iter().find(|c| *c == w)).copied();
            if command.is_some() { words.remove(0); }
            words.retain(|w| !matches!(*w, "--select" | "-s"));
            // Any other option belongs in a configuration, which shows it.
            let wrong = words.iter().any(|w| w.starts_with('-')).then_some("Only what to select: Edit Run Configurations takes options");
            let command = command.unwrap_or("build");
            out.push(o.run(format!("{command} “{}”", words.join(" ")), command, &words, false, wrong));
        }
        out
    }
}

impl Subject {
    /// Whether it is all of its file.
    fn is_file(&self) -> bool { self.place.as_ref().is_some_and(|(p, _)| !matches!(p.extension().and_then(|e| e.to_str()), Some("yml" | "yaml"))) }
}

impl State {
    /// Whether the open folder holds a dbt project.
    pub(crate) fn has_dbt(&self) -> bool { self.found.has(&runner::GROUP) }

    /// Whether the run controls of `tab` lead to dbt's choices.
    pub(crate) fn dbt_runs(&self, tab: &Tab) -> bool {
        // Of Python, dbt runs only its models.
        let model = || tab.tests.as_ref().and_then(|t| t.iter().next()).is_some_and(|t| t.item.style == highlight::TestStyle::Dbt);
        !tab.untitled() && self.host.is_none() && tab.source.extension().is_some_and(|e| ["sql", "yml", "yaml", "csv"].iter().any(|x| e == *x) || (e == "py" && model())) && self.dbt_root(&tab.source).is_some()
    }

    /// The project's own dbt project: that of the active file, else the one nearest to the opened folder.
    fn dbt_home(&self) -> Option<PathBuf> {
        if let Some(root) = self.active().filter(|t| !t.untitled()).and_then(|t| self.dbt_root(&t.source)) { return Some(root); }
        let project = self.project.as_ref().filter(|_| self.host.is_none() && self.has_dbt())?;
        let paths = project.paths();
        let file = paths.iter().filter(|p| p.rsplit('/').next() == Some(dbt::PROJECT_FILE) && !p.split('/').any(|f| f == "dbt_packages")).min_by_key(|p| (p.matches('/').count(), p.len()))?;
        Some(project.root().join(&**file).parent()?.to_owned())
    }
}

impl Session {
    pub(in crate::session) fn dbt_disabled(&self, id: CommandId) -> Option<&'static str> {
        if id == CommandId::DbtStop { return self.dbt.runs.job.is_none().then_some("dbt does nothing behind the editor now"); }
        if self.state.project.is_none() { return Some("Open a project folder first"); }
        if id == CommandId::DbtActions || id == CommandId::DbtCompareBranch { return self.state.dbt_home().is_none().then_some(NO_PROJECT); }
        // A hierarchy of it that is shown turns around.
        if matches!(id, CommandId::DbtUpstream | CommandId::DbtDownstream) && self.state.results.as_ref().and_then(|r| r.hierarchy.as_ref()).is_some_and(|h| h.direction.is_dbt()) { return None; }
        if matches!(id, CommandId::DbtColumnUpstream | CommandId::DbtColumnDownstream) { return (!self.state.dbt_answers()).then_some(NO_COLUMN); }
        let Some(tab) = self.state.active().filter(|t| self.state.dbt_runs(t)) else { return Some(NOTHING) };
        let dirty = self.state.tab_dirty(tab.id);
        (dirty && matches!(id, CommandId::DbtCompiled | CommandId::DbtCompare)).then_some("Save the file first")
    }

    /// Whether a click on the run control on 0-based `line` of the active file opens dbt's choices, which are then of what
    /// is there: every run of dbt says first where it runs.
    pub fn dbt_choose_at(&mut self, line: usize) -> bool {
        let Some(id) = self.state.active().filter(|t| self.state.dbt_runs(t)).map(|t| t.id) else { return false };
        self.dbt.runs.clicked = Some((id, line));
        true
    }

    /// What is at `line` of the active file, else at its caret, else the whole project.
    fn dbt_subject(&self, line: Option<usize>) -> Option<Subject> {
        let root = self.state.dbt_home()?;
        let whole = Subject { root: root.clone(), what: What::Project, name: String::new(), select: String::new(), place: None, text: None };
        let Some(tab) = self.state.active().filter(|t| self.state.dbt_runs(t)) else { return Some(whole) };
        let path = tab.source.clone();
        let Some(part) = Package::above(&path).and_then(|p| p.part(&path)) else { return Some(whole) };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let clicked = line.is_some();
        let line = line.or_else(|| self.caret_line(tab));
        let (what, name, at) = match part {
            _ if crate::dbt::yaml_file(&path) => {
                let Some(test) = tab.tests.as_ref().zip(line).and_then(|(tests, line)| if clicked { tests.starting(line) } else { tests.at(line) }) else { return Some(whole) };
                let name = test.item.name.clone();
                (if name.contains(APART) { What::Test } else if items::selector(&name).starts_with("source:") { What::Source } else { What::Model }, name, test.item.first_line as usize)
            }
            Part::Models => (What::Model, stem, 0),
            Part::Seeds => (What::Seed, stem, 0),
            Part::Tests | Part::Snapshots => {
                let Some(test) = tab.tests.as_ref().and_then(|tests| line.and_then(|l| tests.at(l)).or_else(|| tests.iter().next())) else { return Some(whole) };
                (if part == Part::Tests { What::Test } else { What::Snapshot }, test.item.name.clone(), test.item.first_line as usize)
            }
            Part::Macros | Part::Analyses => return Some(whole),
        };
        let select = items::selector(&name);
        // The test's own name says enough.
        let name = name.rsplit_once(APART).map_or(name.clone(), |(_, test)| test.to_owned());
        let view = self.state.view(tab.id);
        let sql = matches!(part, Part::Models | Part::Tests) && path.extension().is_some_and(|e| e == "sql");
        let text = view.filter(|_| sql).and_then(|v| {
            let snapshot = v.snapshot();
            let picked = v.tab().selection().map(|s| s.range()).filter(|r| !r.is_empty() && !clicked).and_then(|r| snapshot.copy_range(r)).filter(|t| !t.trim().is_empty()).map(|t| (t, true));
            picked.or_else(|| v.dirty().then(|| snapshot.copy_range(0..snapshot.len_bytes()).map(|t| (t, false))).flatten())
        });
        Some(Subject { root, what, name, select, place: Some((path, at)), text })
    }

    pub(super) fn dbt_env(&self, root: &Path) -> Result<run_config::Env, String> {
        let within = self.state.project.as_ref().ok_or(NO_PROJECT)?.root();
        run_config::env_for(&runner::DBT, &self.state.found, self.state.semantics.settings(), within, (root, root), &[])
    }

    /// The target that runs in `root` are on, and the others its profile has.
    fn dbt_target(&self, root: &Path) -> (Target, Vec<String>) {
        let env = self.dbt_env(root).unwrap_or_default();
        let profile = match Profile::read(root, &runner::variables(&env)) {
            Ok(profile) => profile,
            Err(why) => return (Target { name: None, shown: format!("the default target ({why})"), profiles: None }, Vec::new()),
        };
        let chosen = self.dbt.runs.targets.get(root).filter(|t| profile.outputs.iter().any(|o| o.name == **t)).cloned();
        let name = chosen.or_else(|| profile.default.clone());
        let shown = name.as_deref().map_or_else(|| "the profile's default target".to_owned(), |n| profile.shown(n));
        let others = profile.outputs.iter().map(|o| o.name.clone()).filter(|n| Some(n) != name.as_ref()).collect();
        (Target { name, shown, profiles: Some(profile.dir) }, others)
    }

    /// The choices open: what they are about, and where it would run, is read once.
    pub(in crate::session) fn dbt_menu_opens(&mut self) {
        let clicked = self.dbt.runs.clicked.take().filter(|(tab, _)| self.state.active == Some(*tab)).map(|(_, line)| line);
        self.dbt.runs.menu = self.dbt_subject(clicked).map(|on| {
            let (target, others) = self.dbt_target(&on.root);
            let unsaved = self.state.active().filter(|_| !on.whole()).is_some_and(|t| self.state.tab_dirty(t.id));
            Menu { order: Order { act: Act::Rows, on, target }, others, unsaved }
        });
    }

    pub(in crate::session) fn dbt_rows(&self, typed: &str) -> Vec<Row> {
        self.dbt.runs.menu.as_ref().map(|m| m.rows(self.dbt.runs.job.as_ref().map(|j| j.what.as_str()), typed.trim())).unwrap_or_default()
    }

    /// Why no dbt runs in `root` now. A folder never asked about is asked about.
    pub(in crate::session) fn dbt_ready(&mut self, root: &Path) -> Result<(), String> {
        let real = std::fs::canonicalize(root).map_err(|e| format!("{}: {e}", root.display()))?;
        if self.state.semantics.settings().trust(&real) == semantics::provider::Trust::Trusted { return Ok(()); }
        self.want_trust(&real, RUNS);
        Err("This folder is restricted, and dbt runs its code: Folder Trust… lets it".into())
    }

    /// Why a run in `root` would not be of what the editor shows: dbt reads every saved file of its project.
    pub(in crate::session) fn dbt_unsaved(&self, root: &Path) -> Result<(), String> {
        match self.state.tabs.iter().find(|t| t.source.starts_with(root) && self.state.tab_dirty(t.id) && self.state.dbt_runs(t)) {
            Some(tab) => Err(format!("Save {} first", tab.title())),
            None => Ok(()),
        }
    }

    pub(in crate::session) fn dbt_command(&mut self, command: DbtCommand) -> Effect {
        let order = match command {
            DbtCommand::Do(order) => *order,
            DbtCommand::Here(Act::Stop) => return self.dbt_stop(),
            DbtCommand::Here(Act::Lineage(direction)) if self.state.results.as_ref().and_then(|r| r.hierarchy.as_ref()).is_some_and(|h| h.direction.is_dbt()) => return self.hierarchy_direction(direction),
            DbtCommand::Here(Act::Column(direction)) => return self.dbt_column_lineage(direction),
            DbtCommand::Here(act) => {
                let Some(on) = self.dbt_subject(None) else { return self.dbt_said(NO_PROJECT) };
                if on.whole() && !matches!(act, Act::Changes { .. } | Act::Compare(Against::Branch | Against::Changes)) { return self.dbt_said(NOTHING); }
                Order { act, target: self.dbt_target(&on.root).0, on }
            }
        };
        let Some(within) = self.state.project.as_ref().map(|p| p.root().to_owned()) else { return self.dbt_said(NO_PROJECT) };
        match order.act.clone() {
            Act::Run { command, select, full } => self.launch(order.configuration(command, &select, full, &select.join(" "), &within), false),
            Act::Changes { branch } => self.dbt_work(&order, format!("finding what the {} changes touch", if branch { "branch's" } else { "local" }), Work::Changes { branch }),
            Act::Rows => self.dbt_work(&order, format!("reading rows of {} on {}", order.on.name, order.target.shown), Work::Rows),
            Act::Compiled => self.dbt_work(&order, format!("compiling {} for {}", order.on.name, order.target.shown), Work::Compiled),
            Act::Compare(against) => self.dbt_work(&order, format!("compiling both versions for {}", order.target.shown), Work::Compare(against)),
            Act::Lineage(direction) => self.dbt_lineage(&order.on, direction),
            Act::Column(direction) => self.dbt_column_lineage(direction),
            Act::Use(target) => {
                self.dbt.runs.targets.insert(order.on.root.clone(), target);
                let shown = self.dbt_target(&order.on.root).0.shown;
                self.dbt_said(&format!("dbt runs on {shown} until Lenz closes"))
            }
            Act::Stop => self.dbt_stop(),
        }
    }

    fn dbt_said(&mut self, text: &str) -> Effect { self.command(Command::Notice(format!("dbt: {text}"))) }

    fn dbt_stop(&mut self) -> Effect {
        match self.dbt.runs.job.take() { Some(job) => self.dbt_said(&format!("stopped {}", job.what)), None => self.dbt_said("nothing runs behind the editor") }
    }

    /// Starts `work` behind the editor in place of what runs there.
    fn dbt_work(&mut self, order: &Order, what: String, work: Work) -> Effect {
        let changes = matches!(work, Work::Changes { .. });
        let ready = if changes || matches!(work, Work::Rows) { Ok(()) } else { self.dbt_unsaved(&order.on.root) };
        if let Err(why) = ready.and_then(|()| self.dbt_ready(&order.on.root)) { return self.dbt_said(&why); }
        let rows = match (&work, order.on.rows()) { (Work::Rows, Err(why)) => return self.dbt_said(why), (_, rows) => rows.ok() };
        let env = match self.dbt_env(&order.on.root) { Ok(env) => env, Err(why) => return self.dbt_said(&why) };
        let folder = match self.test_runs.private_dir() { Ok(dir) => dir.join("dbt"), Err(e) => return self.dbt_said(&e.to_string()) };
        let within = self.state.project.as_ref().map(|p| p.root().to_owned()).unwrap_or_default();
        let reading = self.dbt_reading_of(&order.on.root, &within);
        self.semantic_seq += 1;
        let id = self.semantic_seq;
        let wanted = Arc::new(AtomicBool::new(true));
        let task = Task { order: order.clone(), work, rows, env, folder: folder.join(folder_name(&order.on.root)), within, reading, bases: self.branch_bases.clone(), cache: self.index_cache_dir.clone(), wanted: wanted.clone() };
        let (tx, says) = (self.tx.clone(), what.clone());
        let started = std::thread::Builder::new().name("dbt".into()).spawn(move || {
            if let Some(done) = task.run() { let _ = tx.send_blocking(Completion::Dbt { request: id, reply: Reply::Done(Box::new(done)) }); }
        });
        let thread = match started { Ok(thread) => thread, Err(e) => return self.dbt_said(&e.to_string()) };
        self.dbt.runs.job = Some(Job { id, what, wanted, thread });
        self.dbt_said(&format!("{says}…"))
    }

    /// The work behind the editor is over.
    pub(super) fn dbt_done(&mut self, request: u64, done: Result<(Order, Done), String>) -> Effect {
        let Some(job) = self.dbt.runs.job.take_if(|j| j.id == request) else { return Effect::default() };
        let (order, done) = match done { Ok(done) => done, Err(why) => return self.dbt_said(&format!("{} failed: {why}", job.what)) };
        let (name, target) = (order.on.name.clone(), order.target.shown.clone());
        match done {
            Done::Said(text) => self.dbt_said(&text),
            Done::Compiled(file) => {
                self.dbt_beside(file, Split::Columns, false);
                self.dbt_said(&format!("the SQL of {name} for {target}"))
            }
            Done::Rows { file, rows } => {
                self.dbt_beside(file, Split::Rows, true);
                let what = if rows == ROWS { format!("the first {ROWS} rows") } else if rows == 1 { "1 row".into() } else { format!("{rows} rows") };
                let of = match &order.on.text { Some((_, true)) => "the selected SQL".to_owned(), Some(_) => format!("{name}, unsaved"), None => name };
                self.dbt_said(&format!("{what} of {of} on {target}"))
            }
            Done::Differ { before, after, files } => {
                self.dbt.runs.comparison = Some((before, after));
                self.dbt_said(&format!("the SQL of {files} model{} differs for {target}", if files == 1 { "" } else { "s" }))
            }
            Done::Build { select, models, project } => {
                if project { self.dbt_said("dbt_project.yml changed too: only a build of the whole project has all that this does"); }
                let what = format!("{models} change{}", if models == 1 { "" } else { "s" });
                let within = self.state.project.as_ref().map(|p| p.root().to_owned()).unwrap_or_default();
                self.launch(order.configuration("build", &select, false, &what, &within), false)
            }
        }
    }

    /// Shows `file` in the other pane, which is made when there is none; the keys stay where they are.
    fn dbt_beside(&mut self, file: PathBuf, split: Split, table: bool) {
        let pane = self.state.focused;
        let mut copy = None;
        if self.state.settings.split.is_none() {
            let before = self.state.active;
            self.command(Command::Split(split));
            copy = self.state.active.filter(|id| Some(*id) != before);
        } else { self.focus_pane(1 - pane); }
        // One that is open already is read again.
        let open = self.state.tabs.iter().any(|t| t.source == file);
        self.open_file(file.clone(), true);
        if open { self.command(Command::Reload); }
        if let Some(copy) = copy.filter(|id| self.state.active != Some(*id)) { self.command(Command::CloseTab(copy)); }
        if table && let Some(tab) = self.state.active.and_then(|id| self.tab_mut(id)).filter(|t| t.source == file) && tab.csv.is_none() { tab.csv = Some(crate::csv::View::default()); }
        self.focus_pane(pane);
    }

    pub(in crate::session) fn dbt_comparison_pending(&self) -> bool { self.dbt.runs.comparison.is_some() }

    pub(in crate::session) fn take_dbt_comparison(&mut self, exe: &Path, terminal: bool) -> Option<Result<lenz_content::open::Launch, String>> {
        let (before, after) = self.dbt.runs.comparison.take()?;
        Some(self.compare_launch_as("Compare Compiled SQL", &before, &after, exe, terminal))
    }

    /// Runs what `picked` are results of again, as the last run was: on its target, with its options. `None`: that was not dbt.
    pub(in crate::session) fn dbt_rerun(&mut self, picked: &[(PathBuf, crate::test_results::Entry)], failed: bool) -> Option<Effect> {
        let last = self.test_runs.last_configuration()?;
        // Another language's tests may be listed beside.
        if !runner::is(last.kind) || !picked.iter().all(|(file, _)| self.state.dbt_root(file).is_some()) { return None; }
        let mut c = last.clone();
        // What kept the project from running is no one's own.
        if !picked.iter().any(|(_, e)| e.extent == crate::test_results::Extent::Package) {
            let names: BTreeSet<String> = picked.iter().map(|(_, e)| items::selector(&e.name)).collect();
            if names.is_empty() { return None; }
            let what = match (failed, names.first()) { (false, Some(name)) if names.len() == 1 => name.clone(), _ => format!("{} that did not pass", names.len()) };
            c.name = format!("dbt {} {what} · {}", c.text("command").unwrap_or("build"), c.text("target").unwrap_or("default target"));
            c.values.insert("select", run_config::Value::List(names.into_iter().collect()));
            c.values.remove("exclude");
        }
        Some(self.launch(c, false))
    }

    /// The tree of what `on` needs, or of what uses it.
    fn dbt_lineage(&mut self, on: &Subject, direction: Direction) -> Effect {
        let Some((path, line)) = on.place.clone() else { return self.dbt_said(NOTHING) };
        let Some(doc) = self.state.current().filter(|d| d.source() == path) else { return self.dbt_said("its file is not read yet") };
        let key = match (on.what, on.name.split_once('.')) {
            (What::Source, Some((source, table))) => serde_json::json!({ "source": source, "table": table }),
            // A name in YAML may be that of a version.
            _ if crate::dbt::yaml_file(&path) => serde_json::json!({ "ref": on.name }),
            _ => serde_json::json!({ "path": path, "line": line }),
        };
        let line = line.min(doc.line_count().saturating_sub(1));
        let text = doc.line_range(line).and_then(|r| doc.copy_range(r.start..doc.floor_char_boundary(r.end.min(r.start + search::SNIPPET_CHARS)))).unwrap_or_default();
        let what = match on.what { What::Model => "model", What::Seed => "seed", What::Snapshot => "snapshot", What::Source => "source", What::Test | What::Project => "" };
        let range = serde_json::json!({ "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 0 } });
        self.dbt_tree(path, line, text, serde_json::json!({ "range": range, "name": on.name, "dbt": key, "what": what, "root": on.root }), direction)
    }

    /// The tree of what the column at the caret is made of, or of what is made of it.
    fn dbt_column_lineage(&mut self, direction: Direction) -> Effect {
        let Some((file, at)) = self.state.active.and_then(|tab| self.state.dbt_file(tab)).zip(self.state.selection().map(|s| s.range().start)) else { return self.dbt_said(NO_COLUMN) };
        let Some((None, word)) = super::asked(&file, at) else { return self.dbt_said(NO_COLUMN) };
        let line = file.snapshot.line_of(word.start);
        let (Some(whole), Some(name)) = (file.snapshot.line_range(line), file.snapshot.copy_range(word.clone())) else { return Effect::default() };
        let text = file.snapshot.copy_range(whole.start..file.snapshot.floor_char_boundary(whole.end.min(whole.start + search::SNIPPET_CHARS))).unwrap_or_default();
        let range = serde_json::json!({ "start": { "line": line, "character": word.start - whole.start }, "end": { "line": line, "character": word.end - whole.start } });
        let path = file.snapshot.source().to_owned();
        let key = serde_json::json!({ "in": path, "line": line, "byte": word.start - whole.start, "name": name });
        self.dbt_tree(path, line, text, serde_json::json!({ "range": range, "name": name, "dbt": key, "what": "column", "root": file.root }), direction)
    }

    /// Shows the tree that starts at `of`, on `line` of `path`.
    fn dbt_tree(&mut self, path: PathBuf, line: usize, text: String, of: serde_json::Value, direction: Direction) -> Effect {
        let (uri, range, name) = (semantics::lsp::file_uri(&path), of["range"].clone(), of["name"].as_str().unwrap_or_default().to_owned());
        let root = Call { source: None, item: serde_json::json!({ "uri": uri, "selectionRange": range, "name": name, "dbt": of["dbt"], "what": of["what"], "root": of["root"] }), name: name.clone(), kind: 0, decl: None, calls: 1, at: serde_json::json!({ "uri": uri, "range": range }) };
        let site = search::Hit { path: path.to_string_lossy().into(), line, range: 0..0, text: text.trim_end().into(), decl: None, origin: None };
        self.search_seq += 1;
        let id = self.search_seq;
        self.search_latest.store(id, Ordering::Relaxed);
        let mut results = self.new_results(id, ResultsKind::Hierarchy, String::new(), Scope::Project, None, 0, false);
        results.provider = Some(PROVIDER.into());
        results.hierarchy = Some(Hierarchy::new(root, site, direction, 0, hierarchy::Source::Project));
        results.done = true;
        results.rebuild_hierarchy();
        self.replace_results(results);
        self.unfold_call(0)
    }

    /// The level below node `item` of a lineage, for hierarchy request `request`.
    pub(in crate::session) fn dbt_level(&mut self, item: serde_json::Value, direction: Direction, request: u64) {
        let (Some(root), Some(within)) = (item["root"].as_str().map(PathBuf::from), self.state.project.as_ref().map(|p| p.root().to_owned())) else { return };
        let reading = self.dbt_reading_of(&root, &within);
        let shown = self.dbt_shown(&root);
        let (versions, latest, tx) = (self.versions.clone(), self.hierarchy_latest.clone(), self.tx.clone());
        self.jobs.submit(Priority::Visible, move || {
            let current = || latest.load(Ordering::Acquire) == request;
            let mut failure = None;
            let level = reading.files(&current).and_then(|files| {
                let down = direction == Direction::Downstream;
                let next = files.columns(&current, |columns, graph| {
                    if item["dbt"].get("in").is_some() || item["dbt"].get("of").is_some() { return next_columns(&files, columns, graph, &item["dbt"], down); }
                    let Some(id) = graph.find(&item["dbt"]) else { return Some(Err(GONE)) };
                    let next = if down { graph.used_by(&id, &current)? } else { graph.needs(&id) };
                    Some(Ok(next.iter().map(|id| (graph.link(id), graph.key(id))).collect()))
                })?;
                let next = match next { Ok(next) => next, Err(why) => { failure = Some(why.to_owned()); return Some(Vec::new()) } };
                let links: Vec<(graph::Link, Call, serde_json::Value)> = next.into_iter().filter_map(|(link, key)| {
                    let at = link.at.as_ref()?;
                    let (uri, range) = (semantics::lsp::file_uri(&at.path), serde_json::json!({ "start": { "line": at.place.line, "character": at.place.start }, "end": { "line": at.place.line, "character": at.place.end } }));
                    let place = serde_json::json!({ "uri": uri, "range": range });
                    let call = Call { source: None, item: serde_json::json!({ "uri": uri, "selectionRange": range, "name": link.name, "dbt": key, "what": link.what, "root": root }), name: link.name.clone(), kind: 0, decl: None, calls: 1, at: place.clone() };
                    Some((link, call, place))
                }).collect();
                let paths: std::collections::HashSet<&Path> = links.iter().filter_map(|(l, ..)| l.at.as_ref()).map(|t| t.path.as_path()).collect();
                let open: HashMap<PathBuf, Arc<Document>> = shown.iter().filter(|s| paths.contains(s.source())).filter_map(|s| Some((s.source().to_owned(), Arc::new(s.materialize_while(current)?)))).collect();
                let read = |path: &Path| match read(path) {
                    Ok((stamp, bytes)) => Ok((stamp, Arc::new(decode_read(path.to_owned(), versions.fetch_add(1, Ordering::Relaxed) + 1, &bytes)))),
                    Err(ReadError::Unstable) => Err("it is changing on disk".to_string()),
                    Err(ReadError::Failed(e)) => Err(e),
                };
                let mut level = Vec::new();
                for (_, mut call, place) in links {
                    if !current() { return None; }
                    let mut found = semantics::targets_while(&serde_json::json!([place]), 1, semantics::lsp::Encoding::Utf8, PROVIDER, 0, &open, &read, &current);
                    let Some(target) = found.found.pop() else { continue };
                    call.source = target.stamp.is_none().then(|| semantics::SourceVersion::new(&target.doc));
                    level.push((call, target));
                }
                semantics::capture_target_digests(level.iter_mut().map(|(_, target)| target));
                Some(level)
            });
            if !current() { return; }
            let (level, error) = match level { Some(level) => (level, failure), None => (Vec::new(), Some("this folder's dbt_project.yml cannot be read".into())) };
            let _ = tx.send_blocking(Completion::HierarchyLevel { request, level, limited: false, indexing: false, error });
        });
    }
}

/// A folder's name for what is made of the project at `root`.
fn folder_name(root: &Path) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    root.hash(&mut hash);
    format!("{:x}", hash.finish())
}

/// `name` as part of a file's name.
fn file_name(name: &str) -> String { name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).take(100).collect() }

#[derive(Clone, Copy, Debug)]
enum Work { Changes { branch: bool }, Rows, Compiled, Compare(Against) }

/// All that a job needs, away from the session.
struct Task { order: Order, work: Work, rows: Option<[String; 2]>, env: run_config::Env, /** What it makes goes there. */ folder: PathBuf, within: PathBuf, reading: Reading, bases: lenz_content::branch_bases::BranchBases, cache: PathBuf, wanted: Arc<AtomicBool> }

impl Task {
    fn wanted(&self) -> bool { self.wanted.load(Ordering::Acquire) }

    /// `None`: it was stopped.
    fn run(self) -> Option<Result<(Order, Done), String>> {
        let done = match self.work {
            Work::Changes { branch } => self.changes(branch).map(|r| r.map(|(t, _)| {
                // Of what only YAML says something new, the tests and settings are its own; the rest changes what uses it too.
                let select: Vec<String> = t.changed.iter().map(|n| format!("{n}+")).chain(t.said.iter().cloned()).collect();
                match () {
                    _ if select.is_empty() && t.project => Done::Said("only dbt_project.yml changed: build the whole project to see what that does".into()),
                    _ if select.is_empty() => Done::Said("no model, seed, snapshot or test changed".into()),
                    _ if select.iter().map(|s| s.len() + 1).sum::<usize>() > SELECTED => Done::Said("more changed than one command takes: build the whole project".into()),
                    _ => Done::Build { models: select.len(), select, project: t.project },
                }
            })),
            Work::Rows => self.show(),
            Work::Compiled => self.compile(&self.order.on.root, &self.folder.join("now"), &self.selection()).map(|r| r.and_then(|dir| self.made(&dir).map(Done::Compiled))),
            Work::Compare(against) => self.compare(against),
        };
        done.filter(|_| self.wanted()).map(|r| r.map(|done| (self.order, done)))
    }

    fn selection(&self) -> Vec<String> { if self.order.on.select.is_empty() { Vec::new() } else { vec![self.order.on.select.clone()] } }

    /// dbt with `command`'s own arguments `more`, in the project at `root`, writing only below `target`.
    fn dbt(&self, command: &str, more: &[String], root: &Path, target: &Path) -> Option<Result<String, String>> {
        if let Err(e) = std::fs::create_dir_all(target) { return Some(Err(e.to_string())); }
        let mut args: Vec<String> = more.to_vec();
        // Its statistics leave a file of their own beside the profile.
        args.extend(["--quiet", "--no-send-anonymous-usage-stats", "--log-level-file", "error", "--log-path"].map(str::to_owned));
        args.extend([target.join("logs").to_string_lossy().into_owned(), "--target-path".into(), target.to_string_lossy().into_owned()]);
        // Beside the project it would be looked for in another folder.
        if let Some(dir) = &self.order.target.profiles { args.extend(["--profiles-dir".to_owned(), dir.to_string_lossy().into_owned()]); }
        let c = Configuration { args, cwd: Some(root.to_string_lossy().into_owned()), ..runner::new("dbt", command, &[], self.order.target.name.as_deref()) };
        let plan = match run_config::plan(&c, &self.within, &self.env, &self.cache) { Ok(plan) => plan, Err(why) => return Some(Err(why)) };
        command::run(&plan, &|| self.wanted())
    }

    fn show(&self) -> Option<Result<Done, String>> {
        let Some(what) = &self.rows else { return Some(Err(NOTHING.into())) };
        let more: Vec<String> = what.iter().cloned().chain(["--limit".into(), ROWS.to_string(), "--output".into(), "json".into()]).collect();
        let out = match self.dbt("show", &more, &self.order.on.root, &self.folder.join("now"))? { Ok(out) => out, Err(why) => return Some(Err(why)) };
        // A test that passes may print nothing.
        let (table, rows) = match command::rows(&out) { Ok(found) => found, Err(_) if out.trim().is_empty() => (String::new(), 0), Err(why) => return Some(Err(why)) };
        if rows == 0 { return Some(Ok(Done::Said(format!("{} has no rows on {}", if self.order.on.what == What::Test { "The test" } else { "It" }, self.order.target.shown)))); }
        let target = self.order.target.name.as_deref().unwrap_or("default");
        let file = self.folder.join("rows").join(format!("{} ({}).csv", file_name(&self.order.on.name), file_name(target)));
        Some(write_private(&file, table.as_bytes()).map(|()| Done::Rows { file, rows }))
    }

    /// Compiles `select` (all when empty) of the project at `root`, and returns the folder with only that.
    fn compile(&self, root: &Path, target: &Path, select: &[String]) -> Option<Result<PathBuf, String>> {
        let made = target.join("compiled");
        let _ = std::fs::remove_dir_all(&made);
        // What dbt parsed before saves it most of the work.
        let parsed = target.join("partial_parse.msgpack");
        if !parsed.exists() && std::fs::create_dir_all(target).is_ok() {
            let own = dbt::target_folder(&self.order.on.root, &[], &runner::variables(&self.env)).join("partial_parse.msgpack");
            if own.is_file() { let _ = std::fs::copy(own, parsed); }
        }
        let more: Vec<String> = if select.is_empty() { Vec::new() } else { std::iter::once("--select".to_owned()).chain(select.iter().cloned()).collect() };
        Some(self.dbt("compile", &more, root, target)?.map(|_| made))
    }

    /// The file that dbt made for what the order is about, in `made`.
    fn made(&self, made: &Path) -> Result<PathBuf, String> {
        let on = &self.order.on;
        let known = on.place.as_ref().and_then(|(path, _)| {
            let package = Package::above(path)?;
            graph::compiled(made.parent()?, &package.name, path.strip_prefix(&package.root).ok()?, &on.name)
        });
        if let Some(file) = known { return Ok(file); }
        let all = sql_files(made);
        let stem = |p: &PathBuf| p.file_stem().is_some_and(|s| s == on.name.as_str());
        match (all.iter().find(|p| stem(p)), all.as_slice()) {
            (Some(file), _) => Ok(file.clone()),
            (None, [only]) => Ok(only.clone()),
            _ => Err(format!("dbt made no SQL for {}: it may be disabled, or not known to it", on.name)),
        }
    }

    /// What the files that git says changed touch, and the commit they are compared with.
    fn changes(&self, branch: bool) -> Option<Result<(graph::Touched, String), String>> {
        let root = &self.order.on.root;
        let found = test_runs::changed_files(root, branch, &self.bases).and_then(|(files, _)| Ok((files, if branch { test_runs::fork(root, &self.bases)?.0 } else { "HEAD".to_owned() })));
        let (files, rev) = match found { Ok(found) => found, Err(why) => return Some(Err(why)) };
        let current = || self.wanted();
        let Some(project) = self.reading.project(&current) else { return current().then(|| Err("this folder's dbt_project.yml cannot be read".into())) };
        let files: Vec<PathBuf> = files.iter().map(|f| root.join(f)).collect();
        let old = |path: &Path| {
            let file = path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
            lenz_content::git::run(root, &["show", &format!("{rev}:./{file}")]).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
        };
        Graph::new(&project).touched(&files, &old, &current).map(|t| Ok((t, rev.clone())))
    }

    fn compare(&self, against: Against) -> Option<Result<Done, String>> {
        let root = &self.order.on.root;
        let (select, rev) = match against {
            Against::Commit => (self.selection(), "HEAD".to_owned()),
            Against::Changes | Against::Branch => match self.changes(against == Against::Branch)? {
                Ok((t, rev)) => {
                    // The project's own file may change them all.
                    if !t.project && t.changed.is_empty() { return Some(Ok(Done::Said("no model, seed or snapshot changed".into()))); }
                    (if t.project { Vec::new() } else { t.changed.into_iter().collect() }, rev)
                }
                Err(why) => return Some(Err(why)),
            },
        };
        let base = self.folder.join("base");
        let package = match Package::read(root, root) { Some(package) => package, None => return Some(Err("this folder's dbt_project.yml cannot be read".into())) };
        if let Err(why) = command::export(root, &rev, &base, &package.installed) { return Some(Err(why)); }
        if !self.wanted() { return None; }
        let after = match self.compile(root, &self.folder.join("now"), &select)? { Ok(dir) => dir, Err(why) => return Some(Err(why)) };
        let before = match self.compile(&base, &self.folder.join("before"), &select)? { Ok(dir) => dir, Err(why) => return Some(Err(format!("as it was: {why}"))) };
        Some(self.differing(against, &before.join(&package.name), &after.join(&package.name)))
    }

    /// Leaves in `before` and `after` what differs.
    fn differing(&self, against: Against, before: &Path, after: &Path) -> Result<Done, String> {
        let names = |dir: &Path| -> BTreeSet<PathBuf> { sql_files(dir).into_iter().filter_map(|p| Some(p.strip_prefix(dir).ok()?.to_owned())).collect() };
        let all: BTreeSet<PathBuf> = names(before).into_iter().chain(names(after)).collect();
        if all.is_empty() { return Ok(Done::Said("dbt made no SQL for that".into())); }
        let out = self.folder.join("compared");
        let _ = std::fs::remove_dir_all(&out);
        let mut differ = Vec::new();
        for name in &all {
            let text = |dir: &Path| std::fs::read(dir.join(name)).unwrap_or_default();
            let (old, new) = (text(before), text(after));
            if old.trim_ascii() == new.trim_ascii() { continue; }
            for (side, text) in [("before", old), ("after", new)] { write_private(&out.join(side).join(name), &text)?; }
            differ.push(name.clone());
        }
        let (before, after) = (out.join("before"), out.join("after"));
        Ok(match differ.as_slice() {
            [] => Done::Said(format!("the SQL is the same as {}'s ({} compiled)", if against == Against::Branch { "the base" } else { "the last commit" }, all.len())),
            [one] => Done::Differ { before: before.join(one), after: after.join(one), files: 1 },
            _ => Done::Differ { before, after, files: differ.len() },
        })
    }
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(dir) = path.parent() { std::fs::create_dir_all(dir).map_err(|e| e.to_string())?; }
    std::fs::write(path, bytes).map_err(|e| e.to_string())
}

/// The SQL files below `dir`, by name.
fn sql_files(dir: &Path) -> Vec<PathBuf> {
    let (mut out, mut waiting) = (Vec::new(), vec![dir.to_owned()]);
    while let Some(dir) = waiting.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() { waiting.push(entry.path()); } else if kind.is_file() && entry.path().extension().is_some_and(|e| e == "sql") { out.push(entry.path()); }
        }
    }
    out.sort();
    out
}

/// What a `ref` names, for the graph.
pub(crate) fn named(name: &str) -> Mention {
    let (name, version) = match name.rsplit_once(".v") { Some((n, v)) if v.starts_with(|c: char| c.is_ascii_digit()) => (n, Some(v.to_owned())), _ => (name, None) };
    Mention::Ref { package: None, name: name.to_owned(), version }
}
