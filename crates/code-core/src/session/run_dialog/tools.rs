//! The *Tools* of the dialog: what each language of each project runs on, and the list that another version is chosen from.
//! Versions are looked for when that list opens, on a worker; what a row says without it is read from a few files.

use super::*;
use crate::run_config::{Asked, Found, GROUPS, Group, environment::{Environment, Installed, Look, Takes, Vars, stand_in, title}};
use crate::semantics::{provider::{self, Chosen, PROVIDERS, Provider, Settings, Tools, find_executable, lookup_bound, path_in, save_tools}, python, runtime::{NEUTRAL, shown_path, version_args_in}};

/// The fields of a *Tools* row: the version its programs run on, and what runs its tests. Each field after them has the id of
/// a test framework, and is what that one's command begins with.
pub const ENVIRONMENT: FieldId = "environment";
pub const RUNNER: FieldId = "runner";
/// Which of its debuggers a language has, for all projects.
pub const DEBUGGER: FieldId = "debugger";

const AUTOMATIC: &str = "Automatic";

/// A row: a language of a project.
#[derive(Clone, Debug)]
pub(super) struct Tool {
    group: &'static Group,
    environment: Option<&'static Environment>,
    /// Its name in the settings of the tools.
    key: &'static str,
    /// Which debugger the settings name for the language, and which they get on Apply. Its rows all have the same.
    debugger: [Option<String>; 2],
    /// The project's folder in the opened one, and as the settings name it, its links resolved.
    dir: String,
    folder: PathBuf,
    /// What the project is called.
    name: String,
    /// The project of this language around it.
    outer: Option<usize>,
    /// What a folder around the opened one has chosen, and its name.
    above: Option<(String, Chosen)>,
    /// Whether the projects inside it show.
    open: bool,
    /// What the settings have for this folder itself, and what they get on Apply.
    saved: Tools,
    now: Tools,
}

impl Tool {
    fn changed(&self) -> bool { self.now != self.saved || self.debugger[0] != self.debugger[1] }

    /// A file name of the language, for the icon.
    fn file(&self) -> &'static str { self.environment.map_or("main.cpp", |e| e.file) }

    fn is_of(&self, group: &Group) -> bool { std::ptr::eq(self.group, group) }

    /// What is wrong with what was typed into it.
    pub(super) fn wrong(&self) -> Option<String> {
        let why = self.now.starts_with.values().find_map(|text| run_config::split_args(text).err()).filter(|_| self.changed())?;
        Some(format!("“{}”: {why}", self.title()))
    }

    /// How the runner with this id is called.
    fn runner_name(&self, id: &str) -> Result<&'static str, String> {
        self.group.runners().find(|k| k.id == id).map(|k| k.label).ok_or_else(|| id.to_owned())
    }

    fn title(&self) -> String { format!("{} · {}", if self.dir.is_empty() { &self.name } else { &self.dir }, self.group.name) }
}

/// What the worker found for a row's list: what Automatic takes, and the versions installed.
#[derive(Clone, Debug)]
pub struct Seen {
    automatic: String,
    installed: Vec<Installed>,
}

/// What choosing a row of an open list does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Pick {
    /// Puts its value in the field.
    #[default]
    Value,
    /// Chooses this for the project; `None`: nothing of its own.
    Version(Option<Chosen>),
    /// The same for what runs its tests, by its id.
    Runner(Option<String>),
    /// The same for the debugger of its language, by the name it has in the settings.
    Debugger(Option<String>),
    /// Turns the filter into the path of a program.
    Program,
    /// Nothing: it says why a path cannot be taken.
    Refused,
}

/// The language of `file` and its project's folder in the opened folder `root`.
fn project_of(file: &Path, root: &Path) -> Option<(&'static Group, String)> {
    let name = file.file_name()?.to_str()?;
    let group = GROUPS.iter().find(|g| g.has_tools() && ((g.file)(name) || g.manifests.contains(&name)))?;
    let inside = |d: &&Path| d.strip_prefix(root).is_ok_and(|dir| !dir.iter().any(|part| part == "node_modules" || part == "testdata"));
    let home = file.ancestors().skip(1).filter(inside).find(|d| group.manifests.iter().any(|m| d.join(m).is_file())).unwrap_or(root);
    Some((group, home.strip_prefix(root).ok()?.to_str()?.to_owned()))
}

/// The language server of `environment`, and the folder it runs for with the files of the project in `dir`.
fn server(environment: &Environment, settings: &Settings, root: &Path, dir: &Path) -> Option<(&'static Provider, PathBuf)> {
    let id = environment.server.as_ref()?.provider;
    let provider = PROVIDERS.iter().find(|p| p.id == id)?;
    let file = dir.join("x");
    let within = lookup_bound(&file, Some(root), settings);
    let top = settings.root_override(provider, Some(root), &file).or_else(|| (provider.root)(&file, Some(root), within.as_deref()))?;
    Some((provider, top))
}

/// The rows for the opened folder `root`: the projects `found`, the one `asked` for, those that something is chosen for
/// already, and the folder that a server runs once for with all the projects in it.
pub(super) fn list(found: &Found, settings: &Settings, root: &Path, asked: Option<(&'static Group, String)>) -> Vec<Tool> {
    if !cfg!(any(target_os = "linux", target_os = "macos")) { return Vec::new() }
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_owned());
    let mut projects: Vec<(&'static Group, String)> = found.projects().iter().map(|p| (p.group, p.dir.clone())).chain(asked).collect();
    for (folder, languages) in settings.tools.as_object().into_iter().flatten() {
        let Some(dir) = Path::new(folder).strip_prefix(&real).ok().and_then(Path::to_str) else { continue };
        let chosen = |g: &Group| g.environment.is_some_and(|e| languages.get(e.key).is_some_and(|tools| ["environment", "runner", "starts_with"].iter().any(|key| tools.get(key).is_some())));
        projects.extend(GROUPS.iter().filter(|g| chosen(g)).map(|&g| (g, dir.to_owned())));
    }
    let tops: Vec<_> = projects.iter().filter_map(|(group, dir)| {
        let (_, top) = server(group.environment?, settings, root, &root.join(dir))?;
        Some((*group, top.strip_prefix(root).ok()?.to_str()?.to_owned()))
    }).collect();
    projects.extend(tops);
    projects.sort_by_cached_key(|(group, dir)| (GROUPS.iter().position(|g| std::ptr::eq(*g, *group)), dir.split('/').map(str::to_owned).collect::<Vec<_>>()));
    projects.dedup_by(|a, b| std::ptr::eq(a.0, b.0) && a.1 == b.1);
    let mut tools: Vec<Tool> = Vec::new();
    for (group, dir) in projects {
        let key = group.environment.map_or("", |e| e.key);
        let folder = real.join(&dir);
        let folder = std::fs::canonicalize(&folder).unwrap_or(folder);
        let outer = tools.iter().rposition(|t| t.is_of(group) && Path::new(&dir).starts_with(&t.dir));
        let saved = settings.own_tools(key, &folder);
        let above = real.parent().filter(|_| outer.is_none()).and_then(|d| settings.environment(key, d))
            .filter(|(_, chosen)| matches!(chosen, Chosen::At(_))).map(|(of, chosen)| (name(of), chosen));
        let named = if dir.is_empty() { name(root) } else { name(Path::new(&dir)) };
        let named_debugger = run_config::both(group).and_then(|(entry, _)| settings.providers.get(entry)?.debugger_name.clone());
        tools.push(Tool { group, environment: group.environment, key, debugger: [named_debugger.clone(), named_debugger], dir, folder, name: named, outer, above, open: false, now: saved.clone(), saved });
    }
    // A choice of its own is not folded away.
    for i in 0..tools.len() {
        if tools.get(i).is_some_and(|t| t.saved != Tools::default()) { unfold(&mut tools, i) }
    }
    tools
}

/// The outermost project around row `i`.
fn top(tools: &[Tool], mut i: usize) -> usize {
    while let Some(outer) = tools.get(i).and_then(|t| t.outer) { i = outer }
    i
}

/// Shows row `i`, if it is of a project inside another one.
fn unfold(tools: &mut [Tool], i: usize) {
    let top = top(tools, i);
    if let Some(t) = tools.get_mut(top).filter(|_| top != i) { t.open = true }
}

/// How the version of a program is known.
enum Version {
    Said(String),
    /// By asking the program, with these variables.
    Ask(PathBuf, Vars),
    Unknown,
}

/// What a project runs on while nothing is chosen: its own environment, the version manager whose stand-in picks one, or the
/// program that is found. An error when the project names an environment that cannot be used.
fn automatic(group: &Group, environment: &Environment, settings: &Settings, look: &Look) -> Result<(String, Version), String> {
    let env = group.env(settings, look.root, look.dir);
    if let Some(own) = env.own.transpose()? {
        let folder = own.program.parent().and_then(Path::parent).filter(|f| ["pyvenv.cfg", "conda-meta"].iter().any(|holds| f.join(holds).exists()));
        let Some(folder) = folder else { return Ok((own.shown, Version::Unknown)) };
        let shown = folder.strip_prefix(look.root).map_or_else(|_| shown_path(folder), |inside| inside.display().to_string());
        return Ok((shown, environment.of_project.map_or(Version::Unknown, |about| Version::Said(about(folder)))));
    }
    let set = |name: &str| env.vars.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.into()).or_else(|| (look.var)(name)).map(PathBuf::from);
    let path = path_in(&env.vars).map(ToOwned::to_owned).or_else(|| (look.var)("PATH")).unwrap_or_default();
    let home = environment.home.filter(|_| environment.home_first).and_then(|(name, _)| set(name));
    let there = home.and_then(|home| environment.programs.iter().map(|p| home.join("bin").join(p)).find(|p| p.is_file()));
    let Some(program) = there.or_else(|| environment.programs.iter().find_map(|p| find_executable(Path::new(p), Some(&path)))) else {
        return Ok((format!("there is no {} on the PATH", environment.programs.first().copied().unwrap_or_default()), Version::Unknown));
    };
    if let Some(manager) = stand_in(&program) { return Ok((manager.to_owned(), Version::Unknown)) }
    Ok(match title(&program) {
        // A program of the project does not run only because a list was opened.
        (name, from) if from.is_empty() => (name, if program.starts_with(look.root) { Version::Unknown } else { Version::Ask(program, env.vars) }),
        (name, from) => (format!("{name} · {from}"), Version::Unknown),
    })
}

/// What follows the id of a runner that this Lenz does not have, and what Automatic says when it finds none.
const UNKNOWN: &str = "unknown to this Lenz";
const NONE: &str = "none found";

/// What runs a project's tests while nothing is chosen, asked for a file that is not there: no text is read. `None` where
/// the language leaves no choice.
fn usual(group: &Group, settings: &Settings, look: &Look) -> Option<Result<Kind, &'static str>> {
    let find = group.runner?;
    Some(find(&Asked { file: &look.dir.join("x"), root: look.root, test: None, chosen: None, settings }, None))
}

/// The folder that holds the opened folder `root`.
fn above(root: &Path) -> Option<PathBuf> {
    Some(std::fs::canonicalize(root).ok()?.parent()?.to_owned())
}

/// What a folder is called.
fn name(folder: &Path) -> String { folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned() }

/// The version in what a program answers: `3.4.1` of `ruby 3.4.1 (2024-12-25 revision …)`.
fn number(said: &str) -> Option<&str> {
    // Java says first what a variable gave it.
    said.lines().filter(|l| !l.starts_with("Picked up "))
        .find_map(|l| l.split(|c: char| !c.is_ascii_digit() && c != '.').find(|w| w.starts_with(|c: char| c.is_ascii_digit())))
        .map(|w| w.trim_end_matches('.'))
}

/// Looks for the versions of a language that a project can take, on a worker.
fn look(group: &Group, environment: &Environment, settings: &Settings, look: &Look) -> Seen {
    let (shown, version) = automatic(group, environment, settings, look).unwrap_or((String::new(), Version::Unknown));
    let version = match version {
        Version::Said(version) => Some(version),
        // Outside the project, whose files a stand-in would read.
        Version::Ask(program, vars) => version_args_in(&program, environment.version, &vars, Some(Path::new(NEUTRAL))).ok().and_then(|said| number(&said).map(str::to_owned)),
        Version::Unknown => None,
    };
    let automatic = version.filter(|v| !v.is_empty()).map_or(shown.clone(), |version| format!("{shown} · {version}"));
    Seen { automatic, installed: environment.list(look) }
}

/// What a filter typed as a path stands for; `None` when it is none.
pub(super) fn typed(environment: &Environment, text: &str, home: Option<&Path>) -> Option<FieldOption> {
    let text = text.trim();
    let path = match text.strip_prefix('~') {
        Some(rest) => home?.join(rest.trim_start_matches('/')),
        None => Some(PathBuf::from(text)).filter(|p| p.has_root())?,
    };
    let path: PathBuf = path.components().collect();
    let name = environment.programs.first().copied().unwrap_or_default();
    let (label, pick) = match environment.at(&path) {
        _ if matches!(text, "/" | "~" | "~/") => (format!("Type the path of {name} or of its folder"), Pick::Refused),
        Ok(_) => (format!("Use {}", path.display()), Pick::Version(Some(Chosen::At(path)))),
        Err(why) => (why, Pick::Refused),
    };
    Some(FieldOption { label, pick, ..FieldOption::default() })
}

/// Where versions are looked for. Tests have a home folder of their own, and no variable but the `PATH`.
fn place<'a>(root: &'a Path, dir: &'a Path, home: &'a Path) -> Look<'a> {
    let here = Look::here(root, dir, home);
    if cfg!(any(test, feature = "test-support")) { Look { system: home, var: &|name| std::env::var_os(name).filter(|_| name == "PATH"), ..here } } else { here }
}

/// How the debugger is called that the settings name so; `None` for Automatic.
fn debugger_name(group: &Group, name: Option<&str>) -> Option<&'static str> {
    let (_, [first, second]) = run_config::both(group)?;
    match name? { run_config::GDB => Some(second.adapter.name), run_config::LLDB => Some(first.adapter.name), _ => None }
}

fn is_gdb(name: &Option<String>) -> bool { name.as_deref() == Some(run_config::GDB) }

impl RunDialog {
    /// The *Tools* row in use, in place of a configuration.
    pub fn tool(&self) -> Option<usize> { self.tool }

    /// The heading over that row's field, and what a file of its language may be called, for the icon.
    pub fn tool_heading(&self) -> Option<(String, &'static str)> {
        self.tools.get(self.tool?).map(|t| (t.title(), t.file()))
    }

    /// Takes configuration `entry`, or else row `tool`, in use.
    pub(super) fn choose(&mut self, entry: Option<usize>, tool: Option<usize>) {
        (self.selected, self.tool) = (entry, tool.filter(|_| entry.is_none()));
        if let Some(i) = self.tool { unfold(&mut self.tools, i) }
    }

    /// The rows of the tree that show: a project inside another one of its language stands under it.
    pub(super) fn tool_rows(&self) -> Vec<TreeRow> {
        let row = |label, depth| TreeRow { depth, label, kind: None, entry: None, changed: false, found: false, broken: false, tool: None, open: None, file: None };
        let shown: Vec<_> = self.tools.iter().enumerate().filter(|(i, t)| t.outer.is_none() || self.tools.get(top(&self.tools, *i)).is_some_and(|top| top.open)).map(|(i, t)| {
            let (label, depth) = match t.outer.and_then(|o| self.tools.get(o)) {
                Some(outer) => (Path::new(&t.dir).strip_prefix(&outer.dir).map_or_else(|_| t.dir.clone(), |inside| inside.display().to_string()), self.outer(i).count() as u16 + 1),
                None => (t.title(), 1),
            };
            let holds = t.outer.is_none() && self.tools.iter().any(|inner| inner.outer == Some(i));
            TreeRow { tool: Some(i), open: holds.then_some(t.open), changed: t.changed(), file: Some(t.file()), ..row(label, depth) }
        }).collect();
        if shown.is_empty() { shown } else { std::iter::once(row("Tools".into(), 0)).chain(shown).collect() }
    }

    /// The projects around row `i`, the nearest first.
    fn outer(&self, i: usize) -> impl Iterator<Item = &Tool> {
        std::iter::successors(self.tools.get(i).and_then(|t| t.outer), |&o| self.tools.get(o).and_then(|t| t.outer)).filter_map(|o| self.tools.get(o))
    }

    /// Shows or folds the projects inside row `i`; folding one of those goes to the project around them.
    pub(super) fn fold(&mut self, i: usize, open: bool) {
        let top = top(&self.tools, i);
        if top != i { if !open { self.choose(None, Some(top)) } return }
        if let Some(t) = self.tools.get_mut(i) { t.open = open }
        if !open && self.tool.is_some_and(|tool| self::top(&self.tools, tool) == i) { self.tool = Some(i) }
    }

    /// Goes to the next row of the tree, or the previous one: of the configurations and of the tools.
    pub(super) fn step(&mut self, forward: bool) {
        let rows: Vec<_> = self.tree().iter().filter(|r| r.entry.is_some() || r.tool.is_some()).map(|r| (r.entry, r.tool)).collect();
        let next = match rows.iter().position(|r| *r == (self.selected(), self.tool)) {
            None => 0,
            Some(at) if forward => (at + 1).min(rows.len().saturating_sub(1)),
            Some(at) => at.saturating_sub(1),
        };
        if let Some(&(entry, tool)) = rows.get(next) { self.choose(entry, tool) }
    }

    pub(super) fn tools_changed(&self) -> bool { self.tools.iter().any(Tool::changed) }

    /// What is chosen for row `i`, by itself or around it.
    fn chosen(&self, i: usize) -> Option<&Chosen> {
        let own = self.tools.get(i)?;
        let around = || self.outer(i).find_map(|t| t.now.environment.as_ref());
        own.now.environment.as_ref().or_else(around).or_else(|| self.tools.get(top(&self.tools, i))?.above.as_ref().map(|(_, chosen)| chosen))
    }

    /// What row `i` takes its version from when it has none of its own: the project or folder around it, and what is chosen there.
    fn follows(&self, i: usize) -> Option<(&str, Option<&Chosen>)> {
        let own = self.tools.get(i)?;
        match own.outer { Some(o) => Some((&self.tools.get(o)?.name, self.chosen(o))), None => own.above.as_ref().map(|(name, chosen)| (name.as_str(), Some(chosen))) }
    }

    /// The runner that is chosen for row `i`, by itself or around it.
    fn runner<'a>(&'a self, i: usize, settings: &'a Settings, root: &Path) -> Option<&'a str> {
        let own = self.tools.get(i)?.now.runner.as_deref();
        own.or_else(|| self.runner_around(i, settings, root)?.1)
    }

    /// The project or folder that row `i` takes its runner from when it has none of its own, and the one chosen there.
    fn runner_around<'a>(&'a self, i: usize, settings: &'a Settings, root: &Path) -> Option<(String, Option<&'a str>)> {
        let own = self.tools.get(i)?;
        match own.outer {
            Some(o) => Some((self.tools.get(o)?.name.clone(), self.runner(o, settings, root))),
            None => settings.runner(own.key, above(root)?.as_path()).filter(|(_, id)| *id != provider::AUTOMATIC).map(|(of, id)| (name(of), Some(id))),
        }
    }

    /// The fields of the row in use.
    pub(super) fn tool_fields(&self) -> Vec<FieldView> {
        if self.tool.is_none() { return Vec::new() }
        // What is typed is not among what was read.
        self.said.iter().map(|f| match f.input {
            FieldInput::Text => { let value = self.beginning(f.id); FieldView { error: run_config::split_args(value).err(), value: value.to_owned(), ..f.clone() } }
            _ => f.clone(),
        }).collect()
    }

    /// What the command of the framework `id` begins with in the row in use, as typed.
    pub(super) fn beginning(&self, id: FieldId) -> &str {
        self.tool.and_then(|i| self.tools.get(i)?.now.starts_with.get(id)).map_or("", String::as_str)
    }

    /// Has the command of the framework `id` begin with `text` in the row in use, which has a field for it.
    pub(super) fn set_beginning(&mut self, id: FieldId, text: String) {
        if !self.said.iter().any(|f| f.id == id && f.input == FieldInput::Text) { return }
        let Some(t) = self.tool.and_then(|i| self.tools.get_mut(i)) else { return };
        if text.is_empty() { t.now.starts_with.remove(id); } else { t.now.starts_with.insert(id.into(), text); }
    }

    /// What the fields of row `i` show; those that are typed without their text.
    fn say(&self, i: usize, settings: &Settings, look: &Look) -> Option<Vec<FieldView>> {
        let t = self.tools.get(i)?;
        let field = |id, label, value, input, placeholder: String, note| FieldView { id, label, value, input, placeholder: placeholder.into(), error: None, part: Part::What, narrow: false, note };
        let mut fields = Vec::new();
        if let Some(environment) = t.environment {
            let (version, note) = self.say_version(i, environment, settings, look)?;
            fields.push(field(ENVIRONMENT, environment.row, version, FieldInput::Listed, String::new(), note));
        }
        let mut kinds: Vec<Kind> = t.group.frameworks.to_vec();
        if let Some(usual) = usual(t.group, settings, look) {
            let shown = |id: Option<&str>| match id.filter(|id| *id != provider::AUTOMATIC) {
                Some(id) => t.runner_name(id).map_or_else(|id| format!("{id} · {UNKNOWN}"), str::to_owned),
                None => format!("{AUTOMATIC} · {}", usual.map_or(NONE, |k| k.label)),
            };
            let value = match (&t.now.runner, self.runner_around(i, settings, look.root)) {
                (None, Some((name, id))) => format!("As in {name} · {}", shown(id)),
                (own, _) => shown(own.as_deref()),
            };
            fields.push(field(RUNNER, "Test runner", value, FieldInput::Listed, String::new(), None));
            let id = self.runner(i, settings, look.root);
            let known = kinds.iter().copied().find(|k| Some(k.id) == id);
            kinds = known.or(usual.ok()).into_iter().collect();
        }
        for kind in kinds {
            let Some(starts) = kind.tests.and_then(|t| t.starts.as_ref()) else { continue };
            let usual = (starts.shown)(look.dir, look.root);
            if usual.is_none() && !t.now.starts_with.contains_key(kind.id) { continue }
            let around = self.outer(i).find_map(|t| t.now.starts_with.get(kind.id).cloned())
                .or_else(|| settings.starts_with(t.key, kind.id, above(look.root)?.as_path()).map(|(_, text)| text.to_owned()));
            fields.push(field(kind.id, starts.row, String::new(), FieldInput::Text, around.or(usual).unwrap_or_default(), None));
        }
        if let Some((entry, [first, _])) = run_config::both(t.group) {
            let [was, now] = &t.debugger;
            let mut value = debugger_name(t.group, now.as_deref()).map_or_else(|| format!("{AUTOMATIC} · {}", first.adapter.name), str::to_owned);
            // The path of the other one goes on Apply.
            let path = settings.providers.get(entry).and_then(|p| p.debugger.as_ref()).filter(|_| is_gdb(was) == is_gdb(now));
            if let Some(path) = path { value = format!("{value} · {}", shown_path(path)) }
            fields.push(field(DEBUGGER, "Debugger", value, FieldInput::Listed, String::new(), Some(format!("For all {} projects on this computer", t.group.name))));
        }
        Some(fields)
    }

    /// The list of the debuggers of the row in use, and which is chosen.
    fn debuggers(&self) -> Option<(usize, Vec<FieldOption>)> {
        let t = self.tools.get(self.tool?)?;
        let (_, [first, second]) = run_config::both(t.group)?;
        let list = [(AUTOMATIC, first.adapter.name, None), (first.adapter.name, "", Some(run_config::LLDB)), (second.adapter.name, "", Some(run_config::GDB))];
        let at = list.iter().position(|(.., id)| *id == t.debugger[1].as_deref()).unwrap_or(0);
        Some((at, list.map(|(label, note, id)| FieldOption { value: label.into(), label: label.into(), note: note.into(), pick: Pick::Debugger(id.map(Into::into)), ..FieldOption::default() }).to_vec()))
    }

    /// Has `name` debug the language of the row in use, in all its projects.
    pub(super) fn choose_debugger(&mut self, name: Option<String>) {
        let Some(group) = self.tool.and_then(|i| self.tools.get(i)).map(|t| t.group) else { return };
        for t in self.tools.iter_mut().filter(|t| t.is_of(group)) { t.debugger[1].clone_from(&name) }
    }

    /// The list of row `i`'s runners: what is around it, Automatic with the one that takes, and those that run here.
    fn runners(&self, i: usize, settings: &Settings, look: &Look) -> Vec<FieldOption> {
        let Some(t) = self.tools.get(i) else { return Vec::new() };
        // They are found by what they are called.
        let option = |label: String, note: String, id| FieldOption { value: label.clone(), label, note, pick: Pick::Runner(id), ..FieldOption::default() };
        let around = self.runner_around(i, settings, look.root);
        let mut list = Vec::new();
        if let Some((name, id)) = &around {
            let what = id.filter(|id| *id != provider::AUTOMATIC).map_or_else(|| AUTOMATIC.into(), |id| t.runner_name(id).map_or_else(|id| id, str::to_owned));
            list.push(option(format!("As in {name}"), what, None));
        }
        let usual = usual(t.group, settings, look).and_then(Result::ok).map_or(NONE, |k| k.label);
        list.push(option(AUTOMATIC.into(), usual.into(), around.map(|_| provider::AUTOMATIC.into())));
        if let Some(id) = t.now.runner.as_deref().filter(|id| *id != provider::AUTOMATIC && t.runner_name(id).is_err()) { list.push(option(id.into(), UNKNOWN.into(), Some(id.into()))) }
        let here = t.group.runners().filter(|k| k.tests.and_then(|t| t.starts.as_ref()).is_some_and(|starts| (starts.shown)(look.dir, look.root).is_some()));
        list.extend(here.map(|k| option(k.label.into(), String::new(), Some(k.id.into()))));
        list
    }

    /// Has `runner` run the tests of the project of the row in use.
    pub(super) fn choose_runner(&mut self, runner: Option<String>) {
        if let Some(t) = self.tool.and_then(|i| self.tools.get_mut(i)) { t.now.runner = runner }
    }

    /// What the first field of row `i` shows, and what is to know about it.
    fn say_version(&self, i: usize, environment: &Environment, settings: &Settings, look: &Look) -> Option<(String, Option<String>)> {
        let t = self.tools.get(i)?;
        let joined = |v: Installed| if v.from.is_empty() { v.name } else { format!("{} · {}", v.name, v.from) };
        let found = Some(self.chosen(i)).filter(|c| !matches!(c, Some(Chosen::At(_)))).map(|_| automatic(t.group, environment, settings, look));
        let (found, why) = match found { Some(Ok((what, _))) => (format!("{AUTOMATIC} · {what}"), None), Some(Err(why)) => (AUTOMATIC.into(), Some(why)), None => Default::default() };
        let value = match (&t.now.environment, self.follows(i)) {
            (Some(Chosen::At(path)), _) => joined(environment.entry(path, look)),
            (Some(Chosen::Automatic), _) | (None, None) => found,
            (None, Some((name, Some(Chosen::At(path))))) => format!("As in {name} · {}", environment.entry(path, look).name),
            (None, Some((name, _))) => format!("As in {name} · {found}"),
        };
        Some((value, why.or_else(|| self.note(i, environment, settings, look))))
    }

    /// What the user should know about the version of row `i`: it is gone, or its language server does not take it.
    fn note(&self, i: usize, environment: &Environment, settings: &Settings, look: &Look) -> Option<String> {
        let t = self.tools.get(i)?;
        let path = |chosen: Option<&Chosen>| match chosen { Some(Chosen::At(path)) => Some(path.clone()), _ => None };
        let mine = path(self.chosen(i));
        let home = match mine.as_ref().map(|path| environment.at(path).map_err(|why| environment.missing(path, look.root, why))) { Some(Err(why)) => return Some(why), home => home.and_then(Result::ok) };
        let (provider, top) = server(environment, settings, look.root, look.dir)?;
        let real = std::fs::canonicalize(&top).unwrap_or_else(|_| top.clone());
        if real != t.folder {
            let theirs = match self.tools.iter().position(|other| other.is_of(t.group) && other.folder == real) {
                Some(other) => path(self.chosen(other)),
                None => path(settings.environment(environment.key, &real).map(|(_, chosen)| chosen).as_ref()),
            };
            let name = real.file_name().unwrap_or(real.as_os_str()).to_string_lossy();
            if theirs != mine { return Some(format!("{} runs once for {name} and takes that project's {}", provider.name, environment.row)) }
        }
        let home = home?;
        if matches!(environment.server.as_ref()?.takes, Takes::Setting(_)) && let Some(file) = python::names_environment(&top, look.root) {
            return Some(format!("{} keeps the environment that {} names", provider.name, file.file_name()?.to_string_lossy()));
        }
        let of = std::iter::once(t).chain(self.outer(i)).find(|t| t.now.environment.is_some()).unwrap_or(t);
        if settings.withholds(environment, &of.folder, &mine?, &home, &real, look.home) {
            return Some(format!("{} gets it only in a folder you trust: Trust Project Tools in This Folder", provider.name));
        }
        settings.lacks(provider, &home, &Look { root: &top, dir: &top, ..*look })
    }

    /// The list of row `i`: what is around it, Automatic with what that takes, the version in use, those `installed` once
    /// they are known, and any other program.
    fn versions(&self, i: usize, environment: &Environment, look: &Look, automatic: String, installed: Option<Vec<Installed>>) -> Vec<FieldOption> {
        let Some(t) = self.tools.get(i) else { return Vec::new() };
        let option = |label: String, note: String, pick| FieldOption { label, note, pick, ..FieldOption::default() };
        let version = |v: Installed| option(v.name, v.from, Pick::Version(Some(Chosen::At(v.path))));
        let follows = self.follows(i);
        let mut list = Vec::new();
        if let Some((name, chosen)) = follows {
            let what = match chosen { Some(Chosen::At(path)) => environment.entry(path, look).name, _ => AUTOMATIC.into() };
            list.push(option(format!("As in {name}"), what, Pick::Version(None)));
        }
        list.push(option(AUTOMATIC.into(), automatic, Pick::Version(follows.map(|_| Chosen::Automatic))));
        if let Some(Chosen::At(path)) = &t.now.environment && !installed.iter().flatten().any(|v| v.path == *path) { list.push(version(environment.entry(path, look))) }
        let done = installed.is_some();
        list.extend(installed.into_iter().flatten().map(version));
        if done { list.push(option("Choose a program…".into(), String::new(), Pick::Program)) }
        list
    }

    /// Chooses `version` for the project of the row in use.
    pub(super) fn choose_version(&mut self, version: Option<Chosen>) {
        if let Some(t) = self.tool.and_then(|i| self.tools.get_mut(i)) { t.now.environment = version }
    }
}

impl Session {
    /// The rows that the opened folder `root` has now, and the one for the open file, if it is `asked` for.
    pub(super) fn tools_of(&self, root: &Path, asked: bool) -> (Vec<Tool>, Option<usize>) {
        let project = self.state.active().filter(|t| asked && !t.untitled()).and_then(|t| project_of(&t.source, root));
        let tools = list(&self.state.found, self.state.semantics.settings(), root, project.clone());
        let at = project.and_then(|(group, dir)| tools.iter().position(|t| t.is_of(group) && t.dir == dir));
        (tools, at)
    }

    /// Reads anew what the row in use shows.
    pub(super) fn say_tool(&mut self, root: &Path) {
        let Some(d) = self.state.run_dialog.as_mut() else { return };
        let Some((i, t)) = d.tool.and_then(|i| Some((i, d.tools.get(i)?))) else { return };
        let dir = root.join(&t.dir);
        let said = d.say(i, self.state.semantics.settings(), &place(root, &dir, self.home.as_deref().unwrap_or(Path::new(""))));
        d.said = said.unwrap_or_default();
    }

    /// Opens the list of the row in use, and looks for the versions installed.
    pub(super) fn open_versions(&mut self, root: &Path) {
        let Some(d) = self.state.run_dialog.as_mut() else { return };
        let Some((i, t)) = d.tool.and_then(|i| Some((i, d.tools.get(i)?))) else { return };
        let Some(environment) = t.environment else { return };
        let (group, dir) = (t.group, root.join(&t.dir));
        let (settings, home) = (self.state.semantics.settings().clone(), self.home.clone().unwrap_or_default());
        let here = place(root, &dir, &home);
        let options = d.versions(i, environment, &here, automatic(group, environment, &settings, &here).map(|(what, _)| what).unwrap_or_default(), None);
        let at = options.iter().position(|o| o.pick == Pick::Version(t.now.environment.clone())).unwrap_or(0);
        self.tools_request += 1;
        d.picker = Some(Picker { at, versions: Some(environment), waiting: true, ..Picker::of(ENVIRONMENT, options) });
        let (request, tx, root) = (self.tools_request, self.tx.clone(), root.to_owned());
        self.jobs.submit(Priority::Visible, move || {
            let seen = look(group, environment, &settings, &place(&root, &dir, &home));
            let _ = tx.send_blocking(Completion::ToolsSeen { request, seen });
        });
    }

    /// Opens the list of what can run the tests of the row in use.
    pub(super) fn open_runners(&mut self, root: &Path) {
        let Some(d) = self.state.run_dialog.as_mut() else { return };
        let Some((i, t)) = d.tool.and_then(|i| Some((i, d.tools.get(i)?))) else { return };
        let dir = root.join(&t.dir);
        let options = d.runners(i, self.state.semantics.settings(), &place(root, &dir, self.home.as_deref().unwrap_or(Path::new(""))));
        let at = options.iter().position(|o| o.pick == Pick::Runner(t.now.runner.clone())).unwrap_or(0);
        d.picker = Some(Picker { at, ..Picker::of(RUNNER, options) });
    }

    /// Opens the list of the debuggers of the row in use.
    pub(super) fn open_debuggers(&mut self) {
        let Some(d) = self.state.run_dialog.as_mut() else { return };
        if let Some((at, options)) = d.debuggers() { d.picker = Some(Picker { at, ..Picker::of(DEBUGGER, options) }) }
    }

    /// The versions for list `request` were found: they go into it if it is still the open one.
    pub(in crate::session) fn tools_seen(&mut self, request: u64, seen: Seen) -> Effect {
        let Some(root) = self.state.project.as_ref().map(|p| p.root().to_path_buf()) else { return Effect::default() };
        let Some(d) = self.state.run_dialog.as_mut().filter(|d| request == self.tools_request && d.picker.as_ref().is_some_and(|p| p.waiting)) else { return Effect::default() };
        let Some((i, t)) = d.tool.and_then(|i| Some((i, d.tools.get(i)?))) else { return Effect::default() };
        let (dir, home) = (root.join(&t.dir), self.home.clone().unwrap_or_default());
        let Some(environment) = t.environment else { return Effect::default() };
        let options = d.versions(i, environment, &place(&root, &dir, &home), seen.automatic, Some(seen.installed));
        if let Some(p) = d.picker.as_mut() {
            let was = p.shown().into_iter().nth(p.at).map(|o| o.pick);
            (p.options, p.waiting) = (options, false);
            p.at = was.and_then(|was| p.shown().iter().position(|o| o.pick == was)).unwrap_or(0);
        }
        Effect { repaint: true, ..Effect::default() }
    }

    /// Writes what is chosen for the projects, and has their servers use it. What was done, if something was.
    pub(super) fn apply_tools(&mut self) -> Result<Option<String>, String> {
        let Some(d) = self.state.run_dialog.as_mut() else { return Ok(None) };
        for t in &mut d.tools {
            let typed = std::mem::take(&mut t.now.starts_with).into_iter();
            t.now.starts_with = typed.map(|(id, text)| (id, text.trim().to_owned())).filter(|(_, text)| !text.is_empty()).collect();
        }
        if !d.tools_changed() { return Ok(None) }
        if self.state.runtime_saving.is_some() || self.state.provider_saves > 0 { return Err("Language server settings are being saved. Try again in a moment".into()) }
        let edits: Vec<_> = d.tools.iter().filter(|t| t.now != t.saved).map(|t| (t.folder.clone(), t.key, t.saved.clone(), t.now.clone())).collect();
        if !edits.is_empty() { save_tools(self.state.semantics.settings_file(), &edits)? }
        let mut debugged: Vec<&str> = Vec::new();
        for t in d.tools.iter().filter(|t| t.debugger[0] != t.debugger[1]) {
            let Some((entry, _)) = run_config::both(t.group).filter(|(entry, _)| !debugged.contains(entry)) else { continue };
            debugged.push(entry);
            let [was, now] = &t.debugger;
            provider::save_debugger(self.state.semantics.settings_file(), entry, now.as_deref(), is_gdb(was) != is_gdb(now))?;
        }
        let mut names: Vec<String> = Vec::new();
        for t in d.tools.iter_mut().filter(|t| t.changed()) {
            t.saved = t.now.clone();
            t.debugger[0] = t.debugger[1].clone();
            let name = if t.dir.is_empty() { &t.name } else { &t.dir };
            if !names.contains(name) { names.push(name.clone()) }
        }
        self.state.semantics.tools_changed();
        self.state.asking = None;
        self.cancel_semantic_analysis();
        self.synced = 0;
        self.find_run_configurations();
        let said = format!("Saved the tools of {}", names.join(", "));
        self.state.messages.push(said.clone());
        Ok(Some(said))
    }
}

#[cfg(test)]
mod tests {
    use super::{Chosen, Look, Settings, automatic, look, number};
    use crate::run_config::{GROUPS, environment::tests::Scratch};

    /// What the closed field says of Automatic, and then its list.
    #[cfg(unix)]
    fn says(s: &Scratch, group: &str, settings: &Settings, var: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> (String, String) {
        let group = GROUPS.iter().find(|g| g.name == group).unwrap();
        s.look("shop/api", |here| {
            let here = Look { var, ..*here };
            (automatic(group, group.environment.unwrap(), settings, &here).unwrap().0, look(group, group.environment.unwrap(), settings, &here).automatic)
        })
    }

    #[cfg(unix)]
    #[test]
    fn automatic_names_what_runs_while_nothing_is_chosen() {
        use std::os::unix::fs::PermissionsExt;
        let s = Scratch::new();
        let program = |rel: &str, answer: &str| {
            let path = s.write(rel, &format!("#!/bin/sh\ntouch '{}.ran'\necho '{answer}'\n", s.path(rel).display()));
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let var = |path: &str, java: Option<&str>| { let (path, java) = (s.path(path), java.map(|j| s.path(j))); move |name: &str| match name { "PATH" => Some(path.clone().into()), "JAVA_HOME" => java.clone().map(Into::into), _ => None } };
        let both = |said: &str, more: &str| (said.to_owned(), format!("{said}{more}"));
        let none = Settings::default();
        // The project's own environment, whatever is chosen now; its files say the version and it is not run.
        let own = program("shop/.venv/bin/python", "Python 3.9.9");
        s.write("shop/.venv/pyvenv.cfg", "version = 3.13.12\n");
        s.write("shop/api/requirements.txt", "");
        program("conda/bin/python3", "");
        let mut chosen = Settings::default();
        chosen.tools[s.path("shop").to_str().unwrap()]["python"]["environment"] = s.path("conda").to_str().into();
        assert!(matches!(chosen.environment("python", &s.path("shop/api")), Some((_, Chosen::At(_)))));
        for settings in [&none, &chosen] { assert_eq!(says(&s, "Python", settings, &var("sys", None)), both(".venv", " · 3.13.12")) }
        assert!(!own.with_file_name("python.ran").exists());
        // On the PATH: by its path and answer, or by the version manager's folder; one of the project is not asked.
        let go = program("sys/go", "go version go1.26.0 linux/amd64");
        assert_eq!(says(&s, "Go", &none, &var("sys", None)), both(&go.display().to_string(), " · 1.26.0"));
        program("home/.rbenv/versions/3.4.1/bin/ruby", "");
        assert_eq!(says(&s, "Ruby", &none, &var("home/.rbenv/versions/3.4.1/bin", None)), both("3.4.1 · rbenv", ""));
        let node = program("shop/bin/node", "v1.2.3");
        assert_eq!(says(&s, "JavaScript, TypeScript", &none, &var("shop/bin", None)), both(&node.display().to_string(), ""));
        assert!(!node.with_file_name("node.ran").exists());
        // A stand-in's version depends on the folder it runs in.
        program("home/.local/share/mise/shims/node", "v9.9.9");
        assert_eq!(says(&s, "JavaScript, TypeScript", &none, &var("home/.local/share/mise/shims", None)), both("mise", ""));
        assert_eq!(says(&s, "Rust", &none, &var("sys", None)), both("there is no cargo on the PATH", ""));
        // Maven and Gradle take the JDK of JAVA_HOME before the one on the PATH.
        let (java, jdk) = (program("sys/java", "openjdk version \"26\" 2026-03-17"), program("jdk/bin/java", "openjdk version \"21.0.5\""));
        assert_eq!(says(&s, "Java, Kotlin", &none, &var("sys", None)), both(&java.display().to_string(), " · 26"));
        assert_eq!(says(&s, "Java, Kotlin", &none, &var("sys", Some("jdk"))), both(&jdk.display().to_string(), " · 21.0.5"));
        assert_eq!(says(&s, "Java, Kotlin", &none, &var("sys", Some("nothing"))), both(&java.display().to_string(), " · 26"));
    }

    #[test]
    fn a_programs_answer_names_its_version() {
        for (said, version) in [("v26.10.0\n", "26.10.0"), ("ruby 3.4.13 (2026-06-01 revision 1a2b) +PRISM", "3.4.13"), ("go version go1.26.0 linux/amd64", "1.26.0"), ("cargo 1.100.0 (abc 2026-11-20)", "1.100.0"),
            ("Picked up JAVA_TOOL_OPTIONS: -Xmx512m\nopenjdk version \"26\" 2026-03-17", "26"), ("Python 3.13.12.", "3.13.12")] {
            assert_eq!(number(said), Some(version), "{said}");
        }
        assert_eq!(number("no such command"), None);
    }
}
