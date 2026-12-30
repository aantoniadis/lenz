//! What a Run Configuration runs with: the table of frameworks, by language. Each entry says how its form looks, what
//! it writes in the project's file and what command it becomes; the dialog, the choosers and both editors read it
//! here. A new framework is a new entry with its own code.

use std::{collections::HashMap, path::{Path, PathBuf}, sync::Arc};

use super::{Configuration, Debugger, environment::Environment};
use crate::{semantics::provider::{Settings, find_executable, path_in, provider_env}, test_items::{TabTests, Test}, test_scaffold::NewTest, test_run::{Plan, Report, Selector, Target}};

use lenz_content::highlight::TestStyle;

/// A configuration's framework: its entry in the table.
pub type Kind = &'static Framework;

/// One entry of the table; entries are the same when their ids are.
pub struct Framework {
    /// Its name in the project's file (`kind = "rails-server"`).
    pub id: &'static str,
    /// Its name in menus and messages.
    pub label: &'static str,
    /// The heading of its configurations in the dialog's tree.
    pub heading: &'static str,
    pub icon: Icon,
    /// Its whole form, in order; [`NAME`], arguments, [`ENV`] and [`CWD`] are in every one but [`COMPOUND`]'s.
    pub fields: &'static [Field],
    /// The command `c` starts as a row shows it, without `c`'s arguments.
    pub line: fn(c: &Configuration) -> String,
    /// The command `c` starts at `place`, without `c`'s variables, which every kind takes alike.
    pub plan: fn(c: &Configuration, place: &Place) -> Result<Plan, String>,
    /// How its tests are found, run from the editor and read, for a test framework.
    pub tests: Option<&'static Tests>,
}

/// What a program is given besides its configuration: by the settings of its language's server, and by the project it runs in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Env {
    /// The variables the settings give, laid under the configuration's own.
    pub vars: Vec<(String, String)>,
    /// The interpreter the project names for itself (Python's environment), or why it cannot be used; `None`: it names none.
    pub own: Option<Result<Own, String>>,
    /// What the user chose for the project, said when a run starts: `Node: 26.10.0 (mise)`.
    pub said: Option<String>,
}

/// A project's own interpreter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub program: PathBuf,
    /// As a message names it: from the opened folder, when it is inside.
    pub shown: String,
}

/// What a configuration runs, as [`Tests::covers`] has it: a path, whether the folders in it are meant too, and the test it
/// names there.
pub type Covered = (String, bool, Option<String>);

/// A test framework's side of running tests from the editor.
pub struct Tests {
    /// Whether a file, by its path, holds this framework's tests.
    pub file: fn(&str) -> bool,
    /// Whether a run of a folder leaves out such a file, by its path in the project: it runs only when it is asked for.
    pub left_out: fn(&str) -> bool,
    /// The folder of the project a test file belongs to, not above the opened folder.
    pub home: fn(&Path, Option<&Path>) -> PathBuf,
    /// What selects a test in this framework's command, besides its line.
    pub select: fn(&TabTests, &Test) -> Option<Selector>,
    /// What selects the test a result names, as far as the name alone says.
    pub named: fn(&str) -> Option<Selector>,
    /// The command that runs these tests from their project's folder, in its language's environment.
    pub plan: fn(&[Target], &Path, &Env) -> Result<Plan, String>,
    /// The file or folder, from its own folder, whose tests a configuration runs; `None` when that is not said by a path.
    pub covers: fn(&Configuration) -> Option<Covered>,
    /// Whether the first name is the second or that of a test in it, as results and the file's tests name them.
    pub within: fn(&str, &str) -> bool,
    /// A result names its test as the file does; else the test on the result's line is the one, whatever it is called.
    pub exact: bool,
    /// Has a command write each test's result to the report's file, or says why it cannot.
    pub report: fn(&mut Plan, &Report) -> Result<(), String>,
    /// What its command begins with, where the user may put another beginning in its place.
    pub starts: Option<super::Starts>,
}

impl PartialEq for Framework {
    fn eq(&self, other: &Self) -> bool { self.id == other.id }
}

impl Eq for Framework {}

impl std::fmt::Debug for Framework {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.id) }
}

/// What a framework's icon stands for; each editor draws its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Server,
    Terminal,
    Task,
    File,
    Tests,
    Several,
}

/// A field of a framework's form.
#[derive(Clone, Copy, Debug)]
pub struct Field {
    /// Its key in the project's file.
    pub key: &'static str,
    pub label: &'static str,
    /// Shown greyed in an empty field.
    pub placeholder: &'static str,
    pub input: Input,
    /// What is said when it is empty, for a field that must be filled.
    pub missing: Option<&'static str>,
    /// The field that may be filled in place of it, and what is said when neither is, and when both are.
    pub instead: Option<(&'static str, &'static str, &'static str)>,
    pub part: Part,
}

impl Field {
    pub(super) const fn new(key: &'static str, label: &'static str, placeholder: &'static str, input: Input, part: Part) -> Self {
        Self { key, label, placeholder, input, missing: None, instead: None, part }
    }

    /// The field, which must be filled: `missing` says so.
    pub(super) const fn needed(self, missing: &'static str) -> Self {
        Self { missing: Some(missing), ..self }
    }

    /// The field, of which either it or the field `other` must be filled: what is said of neither, and of both.
    pub(super) const fn or(self, other: &'static str, neither: &'static str, both: &'static str) -> Self {
        Self { instead: Some((other, neither, both)), ..self }
    }

    /// What is wrong with this field beside the one that may stand in its place; `filled` says which fields are.
    pub(crate) fn instead_error(&self, filled: impl Fn(&'static str) -> bool) -> Option<&'static str> {
        let (other, neither, both) = self.instead?;
        match (filled(self.key), filled(other)) { (false, false) => Some(neither), (true, true) => Some(both), _ => None }
    }

    /// What is wrong with `text` as this field's path, read from the configuration's folder `cwd`. A program may also
    /// be a name looked up on `PATH`, or an absolute path.
    pub(crate) fn path_error(&self, cwd: Option<&str>, text: &str) -> Option<&'static str> {
        let checked = match self.input {
            Input::Path => true,
            Input::Program => text.contains('/') && !Path::new(text).has_root(),
            _ => false,
        };
        (checked && !super::inside(cwd, text)).then_some("The path must stay inside the project")
    }
}

/// What a field holds, and how it is typed.
#[derive(Clone, Copy, Debug)]
pub enum Input {
    Text,
    /// A number up to 65535.
    Port,
    /// Arguments, typed as in a shell.
    Args,
    /// Variables, typed as `NAME=value` pairs.
    Env,
    /// A file or folder of the project.
    Path,
    /// A program: a name looked up on `PATH`, or a path.
    Program,
    /// A folder of the project, chosen from its folders.
    Folder,
    /// Text, with the usual values to choose from and more that the project has.
    Choice { usual: &'static [&'static str], more: fn(&Place) -> Vec<String> },
    /// Other configurations of the file, by name.
    Members,
}

/// The parts of a form, drawn a little apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Name,
    /// What runs.
    What,
    /// How it runs.
    How,
}

pub const NAME: Field = Field::new("name", "Name", "", Input::Text, Part::Name).needed("It needs a name");
pub const ENV: Field = Field::new("env", "Environment variables", "NAME=value OTHER='with spaces'", Input::Env, Part::How);
pub const CWD: Field = Field::new("cwd", "Working directory", "the project folder", Input::Folder, Part::How);

/// The arguments field, under the name its framework gives it.
pub(super) const fn args(label: &'static str) -> Field {
    Field::new("args", label, "as in a shell: -p 4000 --name 'my app'", Input::Args, Part::What)
}

/// Where a configuration runs: the opened folder, the configuration's own, what its language gives there, and where Lenz keeps
/// files of its own.
pub struct Place {
    pub root: PathBuf,
    pub cwd: PathBuf,
    pub env: Env,
    pub cache: PathBuf,
}

/// The frameworks of one language, under its name in the list of them, and how its projects are found.
pub struct Group {
    pub name: &'static str,
    pub frameworks: &'static [Kind],
    /// The files that make their folder a project of its own (`bin/rails`: the folder of its `bin`).
    pub manifests: &'static [&'static str],
    /// Whether a file, by its name, means that the project has this language.
    pub file: fn(&str) -> bool,
    /// Whether a file of this language, by its path, holds tests or helps them: run controls are looked for in it, and no
    /// test is made for it.
    pub test_path: fn(&str) -> bool,
    /// What Create Test makes for a file of this language that is no test.
    pub new_test: Option<Made>,
    /// What the project in a folder, inside the opened one, offers without a file of configurations: its tests with the
    /// framework that the settings choose for them.
    pub offers: fn(&Path, &Path, &Settings) -> Vec<Configuration>,
    /// The configuration that runs a file (Run Current File), or why it does not run by itself; `None` for a file that is
    /// not this language's.
    pub open_file: fn(&OpenFile) -> Option<Result<Configuration, &'static str>>,
    /// The framework of a test written in this style in the file at this path; for a language with a `runner`, the first of them.
    pub test: fn(TestStyle, &str) -> Option<Kind>,
    /// Which of its frameworks runs a file's tests, or why none does, for a language whose files do not say it by their paths:
    /// [`Tests::file`] is then the same for all of them, and the user can choose one.
    pub runner: Option<FindRunner>,
    /// The program its frameworks run on, and whose environment they take.
    pub tool: Option<Tool>,
    /// How the user chooses the version of it.
    pub environment: Option<&'static Environment>,
    /// The debugger its programs run under, once Lenz knows one.
    pub debugger: Option<&'static Debugger>,
}

/// What Create Test does for one language's source files.
#[derive(Clone, Copy)]
pub enum Made {
    /// A test file of its own.
    File(&'static NewTests),
    /// Tests in the open file itself.
    Here(&'static Here),
}

impl Made {
    pub fn file(self) -> Option<&'static NewTests> {
        match self { Self::File(tests) => Some(tests), Self::Here(_) => None }
    }
}

/// The tests that go into the file they are about.
pub struct Here {
    /// Why they do not go into this file of the opened folder, the second path.
    pub refusal: fn(&Path, &Path) -> Option<&'static str>,
    /// What they are called, for what is said of them.
    pub name: &'static str,
    /// What goes after the file's last line, with `\n` for its line ends, and where the caret goes in it.
    pub text: &'static str,
    pub caret: usize,
}

/// What Create Test makes for one language's source files.
pub struct NewTests {
    /// Whether a file at this path can be such a test, and what is said of another.
    pub named: fn(&str) -> bool,
    pub refusal: &'static str,
    pub propose: fn(&Source) -> Option<NewTest>,
    /// What of a proposed test follows from its path, once that path is another than this one.
    pub placed: Option<fn(NewTest, &str) -> NewTest>,
}

/// The file a test is made for: its path and its project's files from the opened folder `root`, and the start of its text.
pub struct Source<'a> {
    pub root: &'a Path,
    pub rel: &'a str,
    pub text: &'a str,
    pub files: &'a [Arc<str>],
    pub settings: &'a Settings,
}

/// The file open in the editor, as Run Current File asks about it.
pub struct OpenFile<'a> {
    /// Its path from its project's folder.
    pub path: &'a str,
    /// The start of its text.
    pub text: &'a str,
    /// Whether that folder has one of the language's manifests, or is only the opened one.
    pub manifest: bool,
    /// That folder and the opened one; `None` where the answer must not read the disk.
    pub folder: Option<(&'a Path, &'a Path)>,
}

/// A language's own program, and the language server (its id) whose settings give the environment to run it in.
#[derive(Clone, Copy)]
pub struct Tool {
    pub program: &'static str,
    pub provider: &'static str,
    pub own: Option<FindOwn>,
}

/// The tests that a framework is looked for.
pub struct Asked<'a> {
    pub file: &'a Path,
    /// The opened folder.
    pub root: &'a Path,
    /// One test of the file, by its name; else all of them.
    pub test: Option<&'a str>,
    /// The framework the user chose for the file's project. It runs what several can run.
    pub chosen: Option<Kind>,
    pub settings: &'a Settings,
}

/// The framework that runs these tests. One of many files comes with what was found in the folders of those before it.
pub type FindRunner = fn(&Asked, Option<&mut Folders>) -> Result<Kind, &'static str>;

/// The frameworks that run the tests in a folder, and whether a file's text may name another.
pub type Folders = HashMap<PathBuf, (Vec<Kind>, bool)>;

/// The interpreter that the project of a folder, inside the opened one, names for itself. It adds that one's variables.
pub type FindOwn = fn(&Path, &Path, &Settings, &mut Vec<(String, String)>) -> Result<Option<Own>, String>;

impl Group {
    /// Whether the user can choose what its projects run on.
    pub fn has_tools(&self) -> bool { self.environment.is_some() || super::both(self).is_some() }

    /// The frameworks that the user can choose from for its tests.
    pub fn runners(&self) -> impl Iterator<Item = Kind> {
        self.frameworks.iter().copied().filter(|k| self.runner.is_some() && k.tests.is_some())
    }

    /// The one chosen for the project in `dir`. One that this Lenz does not know is none.
    pub fn chosen_runner(&self, settings: &Settings, dir: &Path) -> Option<Kind> {
        let (_, id) = settings.runner(self.environment?.key, dir)?;
        self.runners().find(|k| k.id == id)
    }

    /// The environment its language server's settings give, which its programs run in too, in the folder `dir` of `root`.
    pub(crate) fn env(&self, settings: &Settings, root: &Path, dir: &Path) -> Env {
        let Some(tool) = &self.tool else { return Env::default() };
        let mut vars = provider_env(settings, tool.provider);
        let own = tool.own.and_then(|own| own(dir, root, settings, &mut vars).transpose());
        Env { vars, own, said: None }
    }

    /// Where its program comes from, when the project has its own or `env` ([`Group::env`]) sets a `PATH` that holds it: said
    /// when a run starts.
    pub(crate) fn from(&self, env: &Env) -> Option<String> {
        let tool = self.tool.as_ref()?;
        match &env.own {
            // The environment is another language's.
            Some(_) if tool.own.is_none() => return None,
            Some(Ok(own)) => return Some(format!("{}: {}", self.name, own.shown)),
            _ => {}
        }
        let found = find_executable(Path::new(tool.program), Some(path_in(&env.vars)?))?;
        Some(format!("{} from providers.{}: {}", self.name, tool.provider, found.display()))
    }
}

impl std::fmt::Debug for Group {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.name) }
}

pub static GROUPS: &[&Group] = &[&super::ruby::GROUP, &super::go::GROUP, &super::python::GROUP, &super::java::GROUP, &super::javascript::GROUP, &super::rust::GROUP, &super::cpp::GROUP, &super::blood::GROUP, &super::rattle::GROUP, &super::shell::GROUP, &super::dbt::GROUP, &OTHER, #[cfg(test)] &UNDEBUGGED_GROUP];

/// Every framework, in the order they are listed.
pub fn frameworks() -> impl Iterator<Item = Kind> {
    GROUPS.iter().flat_map(|g| g.frameworks.iter().copied())
}

/// The framework named `id` in a project's file.
pub fn framework(id: &str) -> Option<Kind> {
    frameworks().find(|k| k.id == id)
}

/// The framework whose tests the file at project-relative `rel` holds, by its name and place.
pub fn test_framework(rel: &str) -> Option<Kind> {
    frameworks().find(|k| k.tests.is_some_and(|t| (t.file)(rel)))
}

/// The same for a run of a folder that holds it, or of what changed.
pub fn swept_framework(rel: &str) -> Option<Kind> {
    test_framework(rel).filter(|k| k.tests.is_some_and(|t| !(t.left_out)(rel)))
}

/// The framework that runs the tests of `file`, or the one called `test` there: its path or text says that it holds some of
/// `kind`'s language.
pub fn runner(kind: Kind, file: &Path, root: Option<&Path>, test: Option<&str>, settings: &Settings) -> Result<Kind, &'static str> {
    let Some((group, find)) = group_of(kind).and_then(|g| Some((g, g.runner?))) else { return Ok(kind) };
    let root = root.or_else(|| file.ancestors().last()).unwrap_or(file);
    find(&Asked { file, root, test, chosen: group.chosen_runner(settings, file.parent().unwrap_or(file)), settings }, None)
}

/// The same for each of `files` of the folder `root`, and why there is none for those left out. The framework `of` a
/// configuration counts in place of the chosen one.
pub fn runners(root: &Path, files: Vec<(String, Kind)>, settings: &Settings, of: Option<Kind>) -> (Vec<(String, Kind)>, Option<&'static str>) {
    let (mut folders, mut choices, mut why) = (Folders::new(), HashMap::<(PathBuf, &str), Option<Kind>>::new(), None);
    let found = files.into_iter().filter_map(|(rel, kind)| {
        let Some((group, find)) = group_of(kind).and_then(|g| Some((g, g.runner?))) else { return Some((rel, kind)) };
        let file = root.join(&rel);
        let dir = file.parent().unwrap_or(root);
        let chosen = of.or_else(|| *choices.entry((dir.to_path_buf(), group.name)).or_insert_with(|| group.chosen_runner(settings, dir)));
        find(&Asked { file: &file, root, test: None, chosen, settings }, Some(&mut folders)).map_err(|e| why = Some(e)).ok().map(|kind| (rel, kind))
    }).collect();
    (found, why)
}

/// Whether the file at `rel` holds tests or helps them, in any language ([`Group::test_path`]).
pub fn test_path(rel: &str) -> bool {
    GROUPS.iter().any(|g| (g.test_path)(rel))
}

/// How a test is made for the file at `rel`, by its language.
pub(crate) fn made(rel: &str) -> Option<Made> {
    GROUPS.iter().find(|g| (g.file)(rel))?.new_test
}

/// The same, for a language whose tests have files of their own.
pub(crate) fn new_tests(rel: &str) -> Option<&'static NewTests> {
    made(rel)?.file()
}

/// Whether Lenz runs tests of `path`'s language.
pub fn runs_tests(path: &Path) -> bool {
    let path = path.to_string_lossy();
    GROUPS.iter().any(|g| (g.file)(&path) && g.frameworks.iter().any(|k| k.tests.is_some()))
}

/// Whether the file at `path` is of the language `kind` is for.
pub fn same_language(kind: Kind, path: &Path) -> bool {
    group_of(kind).is_some_and(|g| (g.file)(&path.to_string_lossy()))
}

/// Whether both are of one language.
pub(crate) fn same_group(a: Kind, b: Kind) -> bool {
    group_of(a).zip(group_of(b)).is_some_and(|(a, b)| std::ptr::eq(a, b))
}

/// The group `kind` is in.
pub(crate) fn group_of(kind: Kind) -> Option<&'static Group> {
    GROUPS.iter().copied().find(|g| g.frameworks.contains(&kind))
}

/// What belongs to no language.
static OTHER: Group = Group {
    name: "Other",
    frameworks: &[&COMMAND, &COMPOUND],
    manifests: &[],
    file: |_| false,
    test_path: |_| false,
    new_test: None,
    offers: |_, _, _| Vec::new(),
    open_file: |_| None,
    test: |_, _| None,
    runner: None,
    tool: None,
    environment: None,
    debugger: None,
};

/// Any program.
pub static COMMAND: Framework = Framework {
    id: "command",
    label: "Command",
    heading: "Command",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("program", "Program", "bin/dev, or a command on PATH", Input::Program, Part::What).needed("A command needs its program"), args("Arguments"), ENV, CWD],
    line: |c| c.text("program").unwrap_or_default().to_owned(),
    plan: |c, place| {
        let program = c.text("program").unwrap_or_default();
        // A path (`bin/dev`) is the folder's; a bare name is looked up on the run's PATH.
        Ok(place.starts(c, if program.contains('/') { place.file(program).into() } else { program.into() }, Vec::new()))
    },
    tests: None,
};

/// Several configurations started together: it runs nothing itself.
pub static COMPOUND: Framework = Framework {
    id: "compound",
    label: "Compound",
    heading: "Compound",
    icon: Icon::Several,
    fields: &[NAME, Field::new("configurations", "Configurations", "", Input::Members, Part::What).needed("Choose the configurations it starts")],
    line: |c| c.members().join(", "),
    plan: |_, _| Err("A compound starts other configurations".into()),
    tests: None,
};

/// A language Lenz does not debug, as each new one starts.
#[cfg(test)]
static UNDEBUGGED_GROUP: Group = Group { name: "Undebugged", frameworks: &[&UNDEBUGGED], manifests: &["undebugged.toml"], ..OTHER };

#[cfg(test)]
pub(super) static UNDEBUGGED: Framework = Framework { id: "undebugged", label: "Undebugged", heading: "Undebugged", ..COMMAND };
