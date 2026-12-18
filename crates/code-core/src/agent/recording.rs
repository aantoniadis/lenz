//! Recording, the same in both adapters: an opt-in run that replaces a Lineage's example values with values observed
//! in one real run. A language's [`Recipe`] is data and instructions for the Agent: how its driver runs, where the
//! driver goes and what it may touch. The Agent writes the driver; Lenz turns it into a [`Plan`] the user confirms,
//! runs it in a terminal tab, reads the probes' JSON lines ([`Reader`], bounded and redacted) and maps them onto the
//! Lineage's steps ([`observe`]): Recorded (with each hit for loops), Not reached in this run, or Mismatch.
use lenz_agent::result::lineage::Lineage;
use lenz_agent::result::recording::{File, Probes, Recording, Rules};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most probe records one run keeps; later ones are counted and dropped.
pub const MAX_RECORDS: usize = 5_000;
/// The most probe-file bytes one run reads.
pub const MAX_BYTES: u64 = 4 * 1024 * 1024;
/// The longest value shown; longer ones are cut with `…`.
pub const MAX_VALUE: usize = 120;
/// What a redacted secret reads as.
pub const REDACTED: &str = "[redacted]";

/// Where a recipe's driver goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    /// A scratch file Lenz keeps outside the project and removes afterwards, with this extension: `rb`.
    Scratch { extension: &'static str },
    /// A file added to the project (a test the runner needs), at `folder/lenz_recording<suffix>`; the user keeps or
    /// removes it afterwards.
    Project { folder: &'static str, suffix: &'static str },
    /// A scratch file with this extension that is a test module: Lenz adds it as `mod lenz_recording` at the end of
    /// the existing project file the Agent names ([`Recording::module`]), in a throwaway worktree, so it can use that
    /// module's private items while every existing line stays where it is.
    Module { extension: &'static str },
}

/// A way to run a recipe's driver that a project's files select, such as `bin/rails runner` for a Rails app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Variant {
    /// Files under the project's root that must all exist: `bin/rails`.
    pub requires: &'static [&'static str],
    /// The command, as in [`Recipe::command`].
    pub command: &'static [&'static str],
    /// Variables the run sets on top of the runtime's.
    pub env: &'static [(&'static str, &'static str)],
    /// What the Agent must also know about this way of running: the Rails app is loaded already.
    pub note: &'static str,
    /// What builds the project first, as in [`Recipe::build`].
    pub build: &'static str,
}

/// A probe helper Lenz writes beside the driver: the driver loads it from [`HELPER_ENV`], and it reads which steps
/// to watch from [`STEPS_ENV`] and writes their values to the probes' file itself, so the driver needs no probes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Helper {
    /// Its file name in the private folder: `lenz_probe.rb`.
    pub file: &'static str,
    pub source: &'static str,
    /// How it reads the steps file.
    pub steps: Steps,
    /// The command runs the helper, which runs the driver ([`Probes::Run`]); else the driver loads it.
    pub runs_driver: bool,
}

/// The steps file's format, as a helper reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steps {
    /// `[{"file": absolute path, "line", "name"}]`.
    Json,
    /// One step a line: absolute path, line and name, separated by tabs (for a shell without a JSON reader). A step
    /// whose path or name holds a tab or a line break is left out.
    Tabs,
}

/// The environment a recipe's command runs in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runtime {
    /// Lenz's own.
    Plain,
    /// The Ruby `providers.ruby-lsp` selects, as the Tests tab runs Ruby
    /// ([`crate::semantics::provider::ruby_provider_env`]).
    Ruby,
    /// The project's Python: its configured environment, else its `.venv` or `venv`, else `python3` on `PATH`. The
    /// command's `python` is that interpreter.
    Python,
    /// The Node.js the TypeScript language server's settings select (its `node`, else its `PATH`), else `node` on
    /// Lenz's own `PATH`.
    Node,
    /// The JDK that `JAVA_HOME` names in the Java language server's environment or Lenz's own, else `java` on that
    /// environment's `PATH`: the command's `java`.
    Java,
    /// rust-analyzer's environment, so the run finds the same `cargo`.
    Rust,
}

pub use lenz_agent::result::recording::{HELPER_ENV, STEPS_ENV};
/// The folder a helper builds the project in, made by the helper and removed with the Recording: `work-<request>` in
/// the private folder.
pub const WORK_ENV: &str = "LENZ_PROBE_WORK";
/// The file in [`WORK_ENV`]'s folder where a helper that builds writes how long the build took, in seconds.
pub const BUILD_SECONDS: &str = "build-seconds";
/// The project's folder, for a helper running in a throwaway worktree of it: Rust's builds into its target folder.
pub const PROJECT_ENV: &str = "LENZ_PROJECT";

/// How one language records: data and instructions for the Agent, not code in the core.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recipe {
    /// The language as the plan names it: `Ruby`.
    pub language: &'static str,
    /// The source files it records, by extension: `rb`.
    pub extensions: &'static [&'static str],
    pub driver: Driver,
    /// The command, each argument a word; `{driver}` is the driver's path, `{helper}` the probe helper's and
    /// `{module}` the project file a [`Driver::Module`] goes in. A program named with a folder (`bin/rails`) is in the
    /// folder the run happens in.
    pub command: &'static [&'static str],
    /// Other ways to run it, the first whose files a project has replacing [`Recipe::command`] ([`Recipe::for_project`]).
    pub variants: &'static [Variant],
    /// Variables the run sets on top of the runtime's.
    pub env: &'static [(&'static str, &'static str)],
    pub runtime: Runtime,
    pub helper: Option<Helper>,
    /// How to write the driver and its probes, for the Agent.
    pub instructions: &'static str,
    /// The chosen variant's note, for the Agent.
    pub note: &'static str,
    /// The driver may add other files to the project.
    pub create: bool,
    /// The driver may change project files, which then happens in a throwaway worktree.
    pub edit: bool,
    /// Commands the driver must replace with stand-ins.
    pub stand_ins: &'static [&'static str],
    /// What builds the project before the run, for the plan (the helper builds, so its time can be shown): empty when
    /// nothing does.
    pub build: &'static str,
}

impl Recipe {
    /// Whether it records `file` (a project path).
    pub fn records(&self, file: &str) -> bool {
        Path::new(file).extension().and_then(|e| e.to_str()).is_some_and(|e| self.extensions.contains(&e))
    }

    /// The recipe as it runs in the project at `root`: the first variant whose files all exist there, else as it is.
    pub fn for_project(self, root: &Path) -> Recipe {
        match self.variants.iter().find(|v| v.requires.iter().all(|f| root.join(f).exists())) {
            Some(v) => Recipe { command: v.command, env: v.env, note: v.note, build: v.build, variants: &[], ..self },
            None => Recipe { variants: &[], ..self },
        }
    }

    /// What the driver may do, for the Agent's submission check.
    pub fn rules(&self) -> Rules {
        Rules { create: self.create || matches!(self.driver, Driver::Project { .. }), edit: self.edit, stand_ins: self.stand_ins.iter().map(|s| (*s).to_owned()).collect(),
            module: matches!(self.driver, Driver::Module { .. }),
            probes: match self.helper {
                None => Probes::Written,
                Some(h) if h.runs_driver => Probes::Run,
                Some(_) => Probes::Loaded,
            } }
    }

    /// The command as the Agent reads it, with `{driver}` and `{helper}` named plainly.
    pub fn command_text(&self) -> String {
        self.command.join(" ").replace("{driver}", "<driver>").replace("{helper}", "<Lenz's helper>").replace("{module}", "<module>")
    }

    /// The instructions with the variant's note, for the Agent.
    pub fn instructions_text(&self) -> String {
        if self.note.is_empty() { self.instructions.to_owned() } else { format!("{}\n\n{}", self.instructions, self.note) }
    }
}

/// One step the probe helper watches: the line, as an absolute path once the run's folder is known, and the name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    /// A project path.
    pub file: String,
    pub line: u32,
    pub name: String,
}

/// The steps file for a run in `cwd`, in the helper's format.
pub fn steps_text(format: Steps, steps: &[Watch], cwd: &Path) -> String {
    match format {
        Steps::Json => {
            let steps: Vec<serde_json::Value> = steps.iter().map(|w| serde_json::json!({
                "file": cwd.join(&w.file).to_string_lossy(), "line": w.line, "name": w.name,
            })).collect();
            serde_json::Value::Array(steps).to_string()
        }
        Steps::Tabs => steps.iter().filter_map(|w| {
            let file = cwd.join(&w.file).to_string_lossy().into_owned();
            let plain = |s: &str| !s.contains(['\t', '\n', '\r']);
            (plain(&file) && plain(&w.name)).then(|| format!("{file}\t{}\t{}\n", w.line, w.name))
        }).collect(),
    }
}

/// A stand-in program for `name` on `PATH`: it logs its arguments to the terminal and changes nothing. `name` is a
/// plain command name (the submission check's).
pub fn stand_in_script(name: &str) -> String {
    format!("#!/bin/sh\n# Lenz's stand-in for {name} during a Recording: it logs its arguments and changes nothing.\n\
        printf 'lenz stand-in: %s' '{name}' >&2\nfor a in \"$@\"; do printf ' %s' \"$a\" >&2; done\nprintf '\\n' >&2\nexit 0\n")
}

mod bash;
mod java;
mod javascript;
mod python;
mod ruby;
mod rust;

/// The recipes this build has, by language.
pub fn recipes() -> &'static [Recipe] { &[ruby::RECIPE, python::RECIPE, bash::RECIPE, javascript::JAVASCRIPT, javascript::TYPESCRIPT_RECIPE, java::JAVA, java::KOTLIN_RECIPE, rust::RECIPE] }

/// What one Recording runs, shown for confirmation before anything runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub request: u64,
    pub recipe: Recipe,
    /// The Agent that wrote the driver.
    pub agent: String,
    /// What the driver does, in a line.
    pub summary: String,
    /// The asked value's name, for the title.
    pub label: String,
    /// The driver: in the private folder for a scratch driver, else a project path (also in [`Plan::created`]).
    pub driver: PathBuf,
    pub driver_text: String,
    /// The command with the driver's path in place.
    pub command: Vec<String>,
    /// The project folder; with [`Plan::edited`] files the run happens in a throwaway worktree of it instead.
    pub root: PathBuf,
    /// Files the run adds to the project, relative to it.
    pub created: Vec<File>,
    /// Project files the run changes, only in the throwaway worktree.
    pub edited: Vec<File>,
    pub stand_ins: Vec<String>,
    /// The steps the recipe's probe helper watches; empty without one.
    pub steps: Vec<Watch>,
    /// Variables the run sets: the runtime's, then the recipe's.
    pub env: Vec<(String, String)>,
    /// How long the last build of this project took, when the recipe builds and one ran before.
    pub last_build: Option<std::time::Duration>,
}

impl Plan {
    /// Builds the plan for `recording`, numbered `request`: a scratch driver goes in `private` (the session's own
    /// folder), a project driver at its recipe's place, refused when that file exists.
    pub fn new(request: u64, recipe: Recipe, agent: &str, label: &str, recording: Recording, root: &Path, private: &Path) -> Result<Plan, String> {
        let Recording { summary, driver: driver_text, mut created, mut edited, stand_ins, not_recordable, module } = recording;
        if let Some(why) = not_recordable { return Err(format!("not recordable: {why}")); }
        let (driver, shown) = match recipe.driver {
            Driver::Module { extension } => {
                let path = private.join(format!("recording-{request}.{extension}"));
                let module = module.as_deref().ok_or("the Agent named no file for the test module")?;
                let file = lenz_agent::tools::project_path(root, module)?;
                let text = std::fs::read_to_string(&file).map_err(|e| format!("Lenz could not read {module} ({e})"))?;
                // At the end, so every existing line keeps its number; `#[path]` reads the scratch driver.
                let mut content = text;
                if !content.is_empty() && !content.ends_with('\n') { content.push('\n'); }
                content.push_str(&format!("\n#[cfg(test)]\n#[path = {:?}]\nmod lenz_recording;\n", path.to_string_lossy()));
                edited.retain(|f| f.path != module);
                edited.push(File { path: module.to_owned(), content });
                (path.clone(), path.to_string_lossy().into_owned())
            }
            Driver::Scratch { extension } => {
                let path = private.join(format!("recording-{request}.{extension}"));
                (path.clone(), path.to_string_lossy().into_owned())
            }
            Driver::Project { folder, suffix } => {
                let relative = format!("{}lenz_recording{suffix}", if folder.is_empty() { String::new() } else { format!("{folder}/") });
                if root.join(&relative).exists() || created.iter().any(|f| f.path == relative) {
                    return Err(format!("{relative} already exists; remove it before recording"));
                }
                created.insert(0, File { path: relative.clone(), content: driver_text.clone() });
                (root.join(&relative), relative)
            }
        };
        let helper = recipe.helper.map(|h| private.join(h.file).to_string_lossy().into_owned()).unwrap_or_default();
        let module = edited.last().filter(|_| matches!(recipe.driver, Driver::Module { .. })).map(|f| f.path.clone()).unwrap_or_default();
        let command = recipe.command.iter().map(|a| a.replace("{driver}", &shown).replace("{helper}", &helper).replace("{module}", &module)).collect();
        Ok(Plan { request, recipe, agent: agent.to_owned(), summary, label: label.to_owned(), driver, driver_text, command, root: root.to_owned(), created, edited, stand_ins,
            steps: Vec::new(), env: Vec::new(), last_build: None })
    }

    /// Whether the run happens in a throwaway worktree: the driver changes project files.
    pub fn worktree(&self) -> bool { !self.edited.is_empty() }

    /// The driver is a scratch file outside the project.
    pub fn scratch(&self) -> bool { matches!(self.recipe.driver, Driver::Scratch { .. } | Driver::Module { .. }) }

    /// The command as one line, each argument quoted when it needs it.
    pub fn command_line(&self) -> String {
        self.command.iter().map(|a| if a.is_empty() || a.contains(char::is_whitespace) || a.contains(['\'', '"']) { format!("'{}'", a.replace('\'', "'\\''")) } else { a.clone() })
            .collect::<Vec<_>>().join(" ")
    }

    /// The confirmation's text: what runs, where, which files it adds and changes, the stand-ins and the driver.
    pub fn text(&self) -> String {
        let mut text = format!("Record the values of {} in one real run ({}, driver by {}).\n\n", self.label, self.recipe.language, self.agent);
        text.push_str(&format!("The driver: {}\n", self.summary));
        text.push_str(&format!("Runs: {}\n", self.command_line()));
        text.push_str(&match self.worktree() {
            true => "In: a throwaway copy of the project (a Git worktree with your uncommitted changes), removed afterwards\n".to_owned(),
            false => format!("In: {}\n", self.root.display()),
        });
        let names = |files: &[File]| files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>().join(", ");
        text.push_str(&match (self.scratch(), self.created.is_empty()) {
            (true, true) => "Adds to the project: nothing (the driver is a scratch file Lenz removes afterwards)\n".to_owned(),
            (_, false) => format!("Adds to the project: {} (you keep or remove each afterwards)\n", names(&self.created)),
            (false, true) => "Adds to the project: nothing\n".to_owned(),
        });
        text.push_str(&match self.edited.is_empty() {
            true => "Changes: no project files\n".to_owned(),
            false => format!("Changes: {} (only in the throwaway copy)\n", names(&self.edited)),
        });
        if !self.stand_ins.is_empty() { text.push_str(&format!("Stand-ins: {} (programs first on PATH that only log their arguments)\n", self.stand_ins.join(", "))); }
        if !self.recipe.build.is_empty() {
            let last = match self.last_build {
                Some(took) => format!("the last build took {:.1}s", took.as_secs_f64()),
                None => "its time is shown when it ends".to_owned(),
            };
            text.push_str(&format!("Build: {} ({last})\n", self.recipe.build));
        }
        if let Some(helper) = self.recipe.helper {
            let n = self.steps.len();
            text.push_str(&format!("Probes: Lenz's {} reads the values of {n} step{} as the run passes them\n", helper.file, if n == 1 { "" } else { "s" }));
        }
        text.push_str("Values come from the probes' file only; secrets are redacted and long values cut.\n\nDriver:\n");
        text.push_str(&self.driver_text);
        text
    }
}

/// One observed value, as a probe wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    /// A project path.
    pub file: String,
    /// Counted from 1.
    pub line: u32,
    pub name: String,
    /// Redacted and cut.
    pub value: String,
    /// The line's run count: 1 for the first time it ran.
    pub hit: u32,
}

/// Reads a run's probe file as it grows: whole lines only, bounded, every value redacted.
#[derive(Debug)]
pub struct Reader {
    path: PathBuf,
    /// Folders a probe's absolute path is made relative to: the project and any worktree.
    roots: Vec<PathBuf>,
    secrets: Vec<String>,
    offset: u64,
    partial: Vec<u8>,
    pub records: Vec<Probe>,
    /// Lines dropped: past the limits or not a probe.
    pub dropped: usize,
}

impl Reader {
    pub fn new(path: PathBuf, roots: Vec<PathBuf>, secrets: Vec<String>) -> Reader {
        Reader { path, roots, secrets, offset: 0, partial: Vec::new(), records: Vec::new(), dropped: 0 }
    }

    pub fn path(&self) -> &Path { &self.path }

    /// Reads what the probes wrote since the last poll; the number of new records.
    pub fn poll(&mut self) -> usize {
        let before = self.records.len();
        let Ok(mut file) = std::fs::File::open(&self.path) else { return 0 };
        let room = MAX_BYTES.saturating_sub(self.offset);
        if room == 0 || file.seek(SeekFrom::Start(self.offset)).is_err() { return 0; }
        let mut bytes = Vec::new();
        let Ok(read) = file.take(room).read_to_end(&mut bytes) else { return 0 };
        self.offset += read as u64;
        self.partial.extend_from_slice(&bytes);
        let complete = self.partial.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        let lines: Vec<u8> = self.partial.drain(..complete).collect();
        for line in lines.split(|b| *b == b'\n').filter(|l| !l.iter().all(u8::is_ascii_whitespace)) {
            match (self.records.len() < MAX_RECORDS).then(|| self.parse(line)).flatten() {
                Some(probe) => self.records.push(probe),
                None => self.dropped += 1,
            }
        }
        self.records.len() - before
    }

    fn parse(&self, line: &[u8]) -> Option<Probe> {
        let json: serde_json::Value = serde_json::from_slice(line).ok()?;
        let (file, at) = match json.get("anchor")? {
            serde_json::Value::String(anchor) => {
                let (file, at) = anchor.rsplit_once(':')?;
                (file.to_owned(), at.trim().parse::<u32>().ok()?)
            }
            anchor => (anchor.get("file")?.as_str()?.to_owned(), u32::try_from(anchor.get("line")?.as_u64()?).ok()?),
        };
        let file = self.relative(&file)?;
        let name = json.get("name").and_then(|n| n.as_str()).unwrap_or_default().chars().take(80).collect::<String>();
        let value = match json.get("value") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => "nil".to_owned(),
        };
        let hit = json.get("hit").and_then(|h| h.as_u64()).and_then(|h| u32::try_from(h).ok()).unwrap_or(1).max(1);
        Some(Probe { value: cut(&redact(&name, &value, &self.secrets)), file, line: at.max(1), name, hit })
    }

    /// `file` as a project path: relative paths stay, absolute ones under a root lose it, others are dropped.
    fn relative(&self, file: &str) -> Option<String> {
        let path = Path::new(file);
        if path.is_relative() { return Some(file.trim_start_matches("./").replace('\\', "/")); }
        self.roots.iter().find_map(|root| path.strip_prefix(root).ok()).map(|p| p.to_string_lossy().replace('\\', "/"))
    }
}

/// Words in environment variable names that mark their values as secrets.
const SECRET_WORDS: [&str; 9] = ["password", "passwd", "secret", "token", "api_key", "apikey", "credential", "private_key", "auth"];
/// Prefixes of well-known key formats.
const KEY_PREFIXES: [&str; 9] = ["sk-", "ghp_", "gho_", "ghs_", "github_pat_", "xoxb-", "xoxp-", "glpat-", "AKIA"];

/// Whether a name (a variable, a key) says it holds a secret.
pub fn secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|w| name.contains(w)) || name.ends_with("_key") || name == "key"
}

/// The values of `vars` whose names say they are secrets, long enough to be worth hiding: what a run's values
/// must never show.
pub fn secrets_of(vars: impl IntoIterator<Item = (String, String)>) -> Vec<String> {
    let mut secrets: Vec<String> = vars.into_iter().filter(|(n, v)| secret_name(n) && v.chars().count() >= 6).map(|(_, v)| v).collect();
    // The longest first, so a secret that holds another is hidden whole.
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    secrets.dedup();
    secrets
}

/// `value` with secrets hidden: all of it when `name` says it is a secret or it holds a private key; else each
/// known secret, each `Bearer` token and each word in a known key format.
pub fn redact(name: &str, value: &str, secrets: &[String]) -> String {
    if secret_name(name) || value.contains("PRIVATE KEY-----") { return REDACTED.to_owned(); }
    let mut text = value.to_owned();
    for secret in secrets { if text.contains(secret.as_str()) { text = text.replace(secret.as_str(), REDACTED); } }
    let token = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '+');
    let mut out = String::with_capacity(text.len());
    let mut bearer = false;
    let mut rest = text.as_str();
    while let Some(start) = rest.find(token) {
        out.push_str(rest.get(..start).unwrap_or_default());
        let tail = rest.get(start..).unwrap_or_default();
        let end = tail.find(|c: char| !token(c)).unwrap_or(tail.len());
        let word = tail.get(..end).unwrap_or_default();
        let key = KEY_PREFIXES.iter().any(|p| word.starts_with(p) && word.len() >= p.len() + 12);
        if (bearer && word.len() >= 8) || key { out.push_str(REDACTED); } else { out.push_str(word); }
        bearer = word.eq_ignore_ascii_case("bearer");
        rest = tail.get(end..).unwrap_or_default();
    }
    out.push_str(rest);
    out
}

/// `value` on one line and at most [`MAX_VALUE`] characters.
fn cut(value: &str) -> String {
    let one = value.replace(['\n', '\r'], " ");
    if one.chars().count() <= MAX_VALUE { return one; }
    let mut short: String = one.chars().take(MAX_VALUE - 1).collect();
    short.push('…');
    short
}

/// What a Recording observed at one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Observed {
    /// The run's value matches the example, or there was none.
    Recorded,
    /// The step's line did not run.
    NotReached,
    /// The run gave another value than the Lineage's example.
    Mismatch,
}

/// One step's Recording: its values by hit, the hit shown and the Lineage's example.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepRecord {
    pub observed: Observed,
    /// The values in hit order; empty when not reached.
    pub hits: Vec<String>,
    /// The hit shown, from 0.
    pub hit: usize,
    /// The example the Agent gave before the run.
    pub example: Option<String>,
}

impl StepRecord {
    /// The value at the shown hit.
    pub fn value(&self) -> Option<&str> { self.hits.get(self.hit).map(String::as_str) }

    /// What a chip adds after the value: the hit of a loop, or the example the run disagrees with.
    pub fn note(&self) -> Option<String> {
        let mut notes = Vec::new();
        if self.hits.len() > 1 { notes.push(format!("hit {} of {}", self.hit + 1, self.hits.len())); }
        if self.observed == Observed::Mismatch && let Some(example) = &self.example { notes.push(format!("the Agent said {example}")); }
        (!notes.is_empty()).then(|| notes.join("; "))
    }
}

/// A finished Recording on a Lineage: each node's record (by index; `None` for nodes off the steps) and a line saying
/// how it went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    pub steps: Vec<Option<StepRecord>>,
    pub summary: String,
}

/// Maps `probes` onto `graph`'s steps: a probe belongs to the steps whose lines hold its line, and to those named
/// like it when several share the line. `examples` are the steps' values before the run, by node.
pub fn observe(graph: &Lineage, probes: &[Probe], examples: &[Option<String>]) -> Recorded {
    let mut steps: Vec<Option<StepRecord>> = vec![None; graph.nodes.len()];
    for &n in &graph.steps {
        let Some(node) = graph.nodes.get(n) else { continue };
        let a = &node.anchor.anchor;
        let at = |p: &&Probe| p.file == a.file && (a.start..=a.end).contains(&p.line);
        let named = |p: &&Probe| short(&p.name) == short(&node.label);
        let sharing = |p: &Probe| graph.steps.iter().filter_map(|&m| graph.nodes.get(m))
            .filter(|o| { let b = &o.anchor.anchor; b.file == p.file && (b.start..=b.end).contains(&p.line) }).count() > 1;
        let mut mine: Vec<&Probe> = probes.iter().filter(at).filter(|p| !sharing(p) || named(p)).collect();
        mine.sort_by_key(|p| p.hit);
        let hits: Vec<String> = mine.iter().map(|p| p.value.clone()).collect();
        let example = examples.get(n).cloned().flatten();
        let observed = match (hits.first(), &example) {
            (None, _) => Observed::NotReached,
            (Some(first), Some(example)) if plain(first) != plain(example) => Observed::Mismatch,
            _ => Observed::Recorded,
        };
        if let Some(slot) = steps.get_mut(n) { *slot = Some(StepRecord { observed, hits, hit: 0, example }); }
    }
    let records: Vec<&StepRecord> = steps.iter().flatten().collect();
    let count = |o: Observed| records.iter().filter(|r| r.observed == o).count();
    let (missed, differ) = (count(Observed::NotReached), count(Observed::Mismatch));
    let mut summary = format!("Recorded {} of {} steps", records.len() - missed, records.len());
    if missed > 0 { summary.push_str(&format!(" · {missed} not reached in this run")); }
    if differ > 0 { summary.push_str(&if differ == 1 { " · 1 differs from the Agent's example".to_owned() } else { format!(" · {differ} differ from the Agent's examples") }); }
    Recorded { steps, summary }
}

/// A name as written at its use: `@items` and `self.qty` compare as `items` and `qty`.
fn short(name: &str) -> &str {
    let name = name.trim().trim_start_matches(['@', '$', ':', '&', '*']);
    name.rsplit(['.', ':', '#']).next().unwrap_or(name)
}

/// A value without quotes and spacing that only the printing differs in: `"3"` and `3`.
fn plain(value: &str) -> String { value.trim().trim_matches(['"', '\'']).trim().to_owned() }

#[cfg(test)]
mod tests;
