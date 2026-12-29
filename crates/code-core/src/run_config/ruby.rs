//! Ruby's frameworks (a Rails app's server and console, Rake, scripts, RSpec, Minitest) and its debugger: the `debug`
//! gem, which starts the program under `rdbg --open` and serves the Debug Adapter Protocol on a socket.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

use lenz_content::highlight::{Language, TestStyle};
use serde_json::json;

use super::{Starts, Configuration, Debugger, Kind, Origin, Value, Way, environment::{Environment, Home, Look, Server, Takes, Vars, set_var, title}, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Made, NAME, NewTests, Part, Place, Source, Tests, Tool, args}, quote_arg};
use crate::{semantics::provider::Launch, session::{PaneRow, VarSource}, test_items::ruby_test_file, test_scaffold::{self, NewTest}, test_run::{self, Plan, Selector}};

pub static GROUP: Group = Group {
    name: "Ruby",
    frameworks: &[&RAILS_SERVER, &RAILS_CONSOLE, &RAKE, &RUBY, &RSPEC, &MINITEST],
    manifests: &["Gemfile", "gems.rb", "bin/rails"],
    file: |path| path.ends_with(".rb"),
    test_path: |path| path.ends_with(".rb") && test_scaffold::is_test_path(path),
    new_test: Some(Made::File(&NewTests { named: |path| path.ends_with(".rb"), refusal: "A Ruby test's name ends with .rb", propose: new_test, placed: None })),
    // A Rails app's server and console.
    offers: |dir, _, _| {
        if !crate::preferences::runnable(&dir.join("bin/rails")) { return Vec::new() }
        [&RAILS_SERVER, &RAILS_CONSOLE].map(|kind| Configuration { origin: Origin::Detected, ..Configuration::new(kind.label, kind) }).into()
    },
    open_file: |file| file.path.ends_with(".rb").then(|| Ok(Configuration::new("", &RUBY).with("script", Value::Text(file.path.to_owned())))),
    test: |style, rel| match style {
        TestStyle::Unit => Some(&MINITEST),
        TestStyle::Spec => Some(spec(rel)),
        _ => None,
    },
    runner: None,
    tool: Some(Tool { program: "ruby", provider: "ruby-lsp", own: None }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&RDBG),
};

/// The framework of `describe` and `it` blocks in the file at `rel`: RSpec, unless it sits in a `test` folder or is named
/// `_test.rb` (Minitest's spec syntax).
fn spec(rel: &str) -> Kind {
    let (dirs, file) = rel.rsplit_once('/').unwrap_or(("", rel));
    let minitest = file.ends_with("_test.rb") || file.starts_with("test_") || dirs.split('/').any(|d| d == "test");
    if minitest && !dirs.split('/').any(|d| d == "spec") { &MINITEST } else { &RSPEC }
}

pub static ENVIRONMENT: Environment = Environment {
    row: "Ruby",
    key: "ruby",
    file: "a.rb",
    programs: &["ruby"],
    version: &["--version"],
    home: None,
    home_first: false,
    managed: &["MISE_RUBY_VERSION", "ASDF_RUBY_VERSION"],
    of_project: None,
    installed: |look| [look.mise("ruby"), look.asdf("ruby"), look.versions(rbenv(look)), look.versions(look.home.join(".rubies")), look.versions(look.system.join("opt/rubies"))].concat(),
    adds: gems,
    server: Some(Server { provider: "ruby-lsp", takes: Takes::Program(ruby_lsp) }),
};

/// The `ruby-lsp` that the Ruby `home` installed, among its gems, beside it or for the user alone: another Ruby's does not run in it.
fn ruby_lsp(home: &Home, look: &Look, launch: &Launch) -> Result<PathBuf, String> {
    let gems = launch.env.iter().find(|(k, _)| k == "GEM_HOME").map(|(_, folder)| Path::new(folder).join("bin"));
    let user = own_gems(home, look).and_then(|own| user_gems(&own, look)).map(|d| d.join("bin"));
    gems.into_iter().chain([home.bin.clone()]).chain(user).map(|d| d.join("ruby-lsp")).find(|p| p.is_file())
        .ok_or_else(|| format!("Ruby {} has no ruby-lsp: run {} install ruby-lsp", title(&home.folder).0, home.bin.join("gem").display()))
}

/// Where the Ruby `home` keeps the gems installed with it.
fn own_gems(home: &Home, look: &Look) -> Option<PathBuf> { look.versions(home.folder.join("lib/ruby/gems")).pop() }

/// Where a Ruby with the gems `own` keeps those that the user installs for themselves alone.
fn user_gems(own: &Path, look: &Look) -> Option<PathBuf> {
    let usual = look.home.join(".gem");
    let kept = if usual.exists() { usual } else { look.data("gem") };
    Some(kept.join("ruby").join(own.file_name()?))
}

/// The gems of the chosen Ruby instead of those that `vars` or Lenz's own variables name for another one. A Ruby in a folder of
/// chruby's keeps its gems in the home folder: these are its own, and their programs go first.
fn gems(home: &Home, look: &Look, vars: &mut Vars) -> Option<PathBuf> {
    vars.retain(|(k, _)| k != "GEM_HOME" && k != "GEM_PATH");
    let (parent, name) = (home.folder.parent()?, home.folder.file_name()?.to_string_lossy());
    if parent == rbenv(look) { set_var(vars, "RBENV_VERSION", &*name) }
    let own = own_gems(home, look);
    let chruby = name.strip_prefix("ruby-").filter(|_| parent.ends_with(".rubies") || parent.ends_with("rubies")).map(|v| look.home.join(".gem/ruby").join(v)).filter(|d| d.is_dir());
    let other = (look.var)("GEM_HOME").is_some() || (look.var)("GEM_PATH").is_some();
    let first = if chruby.is_some() { chruby.clone() } else if other { own.as_deref().and_then(|own| user_gems(own, look)) } else { None };
    if let (Some(first), Some(own)) = (&first, &own) {
        set_var(vars, "GEM_HOME", chruby.as_ref().unwrap_or(own).to_string_lossy());
        set_var(vars, "GEM_PATH", format!("{}:{}", first.display(), own.display()));
    }
    chruby.map(|d| d.join("bin"))
}

/// Where rbenv keeps its Rubies.
fn rbenv(look: &Look) -> PathBuf {
    look.folder("RBENV_ROOT", ".rbenv").join("versions")
}

/// The test Rails' or RSpec's generators would write, where they would put it in the source's project: the nearest folder
/// above it holding a `Gemfile`, else the opened one.
fn new_test(source: &Source) -> Option<NewTest> {
    let gemfiles: std::collections::HashSet<&str> = source.files.iter().filter_map(|p| {
        let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
        crate::semantics::provider::GEMFILES.contains(&name).then_some(dir)
    }).collect();
    // A relative path's ancestors end at "", the opened folder.
    let prefix = Path::new(source.rel).ancestors().skip(1).filter_map(Path::to_str).find(|d| gemfiles.contains(d)).unwrap_or("");
    let inner = |p| if prefix.is_empty() { Some(p) } else { str::strip_prefix(p, prefix).and_then(|r| r.strip_prefix('/')) };
    let layout = test_scaffold::Layout::of(source.files.iter().filter_map(|p| inner(p)));
    let new = test_scaffold::new_test(inner(source.rel)?, layout)?;
    Some(if prefix.is_empty() { new } else { NewTest { path: format!("{prefix}/{}", new.path), ..new } })
}

/// The `debug` gem.
pub static RDBG: Debugger = Debugger {
    adapter: debug_core::Adapter {
        id: "rdbg",
        // Lenz starts the program itself: `launch` runs it without stopping at its first line.
        begin: "launch",
        launch: |_| json!({}),
        lingers: false,
        attach: || json!({"nonstop": true}),
        name: "debug gem",
        update: "update it (gem \"debug\")",
        threads: "the debug gem reads a thread's stack only while it is paused in Ruby code, not while it waits in a blocking call (a queue, IO, sleep); debug 1.9 and older read only the thread that stopped",
        terminal: false,
        no_errors: None, one_thread: false, exit_code: true, settle: None, exceptions: None, library: None, old_threads: false, evaluates: None, context: "repl", names: true, quiet: &[], written: None,
    },
    languages: &[Language::Ruby],
    templates: &["erb", "haml", "slim", "jbuilder", "builder", "arb", "rabl"],
    exceptions: Ok(&["any"]),
    always: &[],
    scripts: true,
    any_command: false,
    names,
    asked: |name| name.starts_with(['@', '$']) || name == "self",
    fence: "ruby",
    expression,
    tidy: true,
    library,
    hint: " (`,info` runs a debugger command)",
    way: Way::Server { wait: WAIT, start: |plan, root, socket, _| debug(plan, root, socket) },
};

/// The bundle and the gem load before the socket opens.
pub const WAIT: Duration = Duration::from_secs(120);

/// The Rails environment: `-e` for the server and console, `RAILS_ENV` for the rest.
const RAILS_ENV: Field = Field::new("environment", "Environment", "development", Input::Choice { usual: &["development", "test", "production"], more: environments }, Part::How);
/// Options for Ruby itself.
const RUBY_ARGS: Field = Field::new("ruby_args", "Ruby arguments", "-W0 -rprofile (through RUBYOPT)", Input::Args, Part::How);

pub static RAILS_SERVER: Framework = Framework {
    id: "rails-server",
    label: "Rails server",
    heading: "Rails",
    icon: Icon::Server,
    fields: &[NAME, Field::new("host", "IP address", "localhost", Input::Text, Part::What), Field::new("port", "Port", "3000", Input::Port, Part::What), args("Server arguments"), RAILS_ENV, ENV, RUBY_ARGS, CWD],
    line: |c| {
        let mut line = "bin/rails server".to_owned();
        if let Some(h) = c.text("host") { line.push_str(&format!(" -b {h}")) }
        if let Some(p) = c.number("port") { line.push_str(&format!(" -p {p}")) }
        if let Some(e) = c.text("environment") { line.push_str(&format!(" -e {e}")) }
        line
    },
    plan: |c, place| rails(c, place, "server"),
    tests: None,
};

pub static RAILS_CONSOLE: Framework = Framework {
    id: "rails-console",
    label: "Rails console",
    heading: "IRB / Rails console",
    icon: Icon::Terminal,
    fields: &[NAME, args("Console arguments"), RAILS_ENV, ENV, RUBY_ARGS, CWD],
    line: |c| format!("bin/rails console{}", c.text("environment").map(|e| format!(" -e {e}")).unwrap_or_default()),
    plan: |c, place| rails(c, place, "console"),
    tests: None,
};

pub static RAKE: Framework = Framework {
    id: "rake",
    label: "Rake task",
    heading: "Rake",
    icon: Icon::Task,
    fields: &[NAME, Field::new("task", "Task", "db:seed, or task[arg1,arg2]", Input::Text, Part::What).needed("A Rake task needs its task"), args("Task arguments"), RAILS_ENV, ENV, RUBY_ARGS, CWD],
    line: |c| format!("rake{}", spaced(c.text("task"))),
    plan: |c, place| Ok(tool(c, place, "rake", vec![c.text("task").unwrap_or_default().into()])),
    tests: None,
};

pub static RUBY: Framework = Framework {
    id: "ruby",
    label: "Ruby script",
    heading: "Ruby",
    icon: Icon::File,
    fields: &[NAME, Field::new("script", "Script", "bin/script.rb", Input::Path, Part::What).needed("A Ruby script needs its script"), args("Script arguments"), ENV, RUBY_ARGS, CWD],
    line: |c| format!("ruby{}", spaced(c.text("script"))),
    plan: |c, place| {
        let script = c.text("script").unwrap_or_default();
        let file = place.file(script);
        if !file.is_file() { return Err(format!("“{}”: {script} does not exist", c.name)) }
        Ok(bundle(c, place, "ruby", vec![file.into()]))
    },
    tests: None,
};

/// Both run by the same rules ([`crate::test_run`]); a file is one's or the other's.
pub(crate) static RSPEC_TESTS: Tests = Tests {
    file: |rel| ruby_test_file(rel) == Some(&RSPEC),
    left_out: |_| false,
    home: test_run::home,
    // Its line does.
    select: |_, _| None,
    named: |_| None,
    plan: |targets, home, env| test_run::plan(targets, home, &env.vars),
    covers: |c| {
        let mut path = c.text("path").unwrap_or_default();
        while let Some((file, line)) = path.rsplit_once(':') && line.parse::<u32>().is_ok() { path = file; }
        Some((path.to_owned(), true, c.text("test").map(str::to_owned)))
    },
    within: |name, of| crate::test_results::within(name, of, &[' ', '#', ':', '.']),
    exact: false,
    report: |plan, report| {
        // RUBYOPT is split at whitespace.
        let reporter = crate::test_report::install(&report.cache, crate::test_report::RUBY, u8::is_ascii_whitespace).map_err(|e| e.to_string())?;
        test_run::report(plan, &reporter, &report.file);
        Ok(())
    },
    starts: Some(Starts { row: "RSpec starts with", shown: |dir, _| dir.join("spec").is_dir().then(|| test_run::rspec(dir).to_owned()), beside: false }),
};
static MINITEST_TESTS: Tests = Tests {
    file: |rel| ruby_test_file(rel) == Some(&MINITEST),
    select: crate::test_items::minitest_selector,
    named: |name| name.rsplit_once('#').map(|(_, method)| Selector::Method(method.to_owned())),
    starts: Some(Starts { row: "Rails tests start with", shown: |dir, _| (dir.join("test").is_dir() && crate::preferences::runnable(&dir.join("bin/rails"))).then(|| "bin/rails test".to_owned()), beside: false }),
    ..RSPEC_TESTS
};

pub static RSPEC: Framework = Framework {
    id: "rspec",
    label: "RSpec",
    heading: "RSpec",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("path", "Spec file or folder", "spec (all specs when empty)", Input::Path, Part::What), test_name("Example name"), args("RSpec arguments"), RAILS_ENV, ENV, RUBY_ARGS, CWD],
    line: |c| format!("rspec{}{}", spaced(c.text("path")), named(c, "-e")),
    plan: |c, place| {
        let mut args: Vec<OsString> = c.text("path").map(Into::into).into_iter().collect();
        if let Some(x) = c.text("test") { args.extend(["-e".into(), x.into()]) }
        let plan = tool(c, place, "rspec", args);
        Ok(Plan { start: Some(if plan.program == "bundle" { 2 } else { 0 }), ..plan })
    },
    tests: Some(&RSPEC_TESTS),
};

pub static MINITEST: Framework = Framework {
    id: "minitest",
    label: "Minitest",
    heading: "Test::Unit / Minitest",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("path", "Test file or folder", "test (all tests when empty)", Input::Path, Part::What), test_name("Test name"), args("Arguments"), RAILS_ENV, ENV, RUBY_ARGS, CWD],
    line: |c| format!("rails test{}{}", spaced(c.text("path")), named(c, "-n")),
    plan: |c, place| {
        let path = c.text("path");
        let mut args: Vec<OsString> = path.map(Into::into).into_iter().collect();
        if let Some(x) = c.text("test") { args.extend(["-n".into(), x.into()]) }
        if let Some(rails) = binstub(place, "rails") {
            // `bin/rails test` takes files, folders and `-n`; without a path it runs them all.
            args.insert(0, "test".into());
            return Ok(Plan { start: Some(1), ..with_ruby(c, place, place.starts(c, rails.into(), args)) });
        }
        if !path.is_some_and(|p| place.file(p).is_file()) { return Err(format!("“{}”: outside a Rails app, a Minitest configuration runs one test file", c.name)) }
        args.insert(0, "-Itest".into());
        Ok(bundle(c, place, "ruby", args))
    },
    tests: Some(&MINITEST_TESTS),
};

const fn test_name(label: &'static str) -> Field {
    Field::new("test", label, "every one when empty", Input::Text, Part::What)
}

fn spaced(text: Option<&str>) -> String {
    text.map(|t| format!(" {t}")).unwrap_or_default()
}

/// The flag that runs one test by its name, as a row shows it.
fn named(c: &Configuration, flag: &str) -> String {
    c.text("test").map(|x| format!(" {flag} {}", quote_arg(x))).unwrap_or_default()
}

/// The app's own environments (`config/environments/staging.rb`).
fn environments(place: &Place) -> Vec<String> {
    let Some(app) = place.nearest(|d| d.join("config/environments").is_dir()) else { return Vec::new() };
    let mut names: Vec<String> = std::fs::read_dir(app.join("config/environments")).into_iter().flatten().flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".rb").map(str::to_owned)).collect();
    names.sort();
    names
}

/// `bin/rails server` or `console`, with the fields that are its flags.
fn rails(c: &Configuration, place: &Place, command: &str) -> Result<Plan, String> {
    let Some(app) = place.nearest(|d| crate::preferences::runnable(&d.join("bin/rails"))) else {
        let place = c.cwd.as_ref().map_or_else(|| place.root.display().to_string(), |cwd| format!("{cwd} or above it"));
        return Err(format!("“{}” needs an executable bin/rails in {place}", c.name));
    };
    let program = app.join("bin/rails");
    let mut args: Vec<OsString> = vec![command.into()];
    // A field the arguments set themselves (`-b 'ssl://…'`) is not passed a second time.
    let given = |short: &str, long: &str| c.args.iter().any(|a| a == short || a == long || a.starts_with(&format!("{long}=")) || a.len() > 2 && a.starts_with(short) && !a.starts_with("--"));
    if let Some(h) = c.text("host").filter(|_| !given("-b", "--binding")) { args.extend(["-b".into(), h.into()]) }
    if let Some(p) = c.number("port").filter(|_| !given("-p", "--port")) { args.extend(["-p".into(), p.to_string().into()]) }
    if let Some(e) = c.text("environment").filter(|_| !given("-e", "--environment")) { args.extend(["-e".into(), e.into()]) }
    Ok(ruby_options(c, place, place.starts(c, program.into(), args)))
}

/// The executable `bin/name` of the nearest folder with a bundle or that program: one above a nearer bundle would run
/// with the wrong gems.
fn binstub(place: &Place, name: &str) -> Option<PathBuf> {
    let own = |d: &Path| d.join("bin").join(name);
    let home = place.nearest(|d| has_bundle(d) || crate::preferences::runnable(&own(d)))?;
    Some(own(&home)).filter(|p| crate::preferences::runnable(p))
}

/// `name` with `args`: its binstub, else the bundle's, else the one on the run's PATH.
fn tool(c: &Configuration, place: &Place, name: &str, args: Vec<OsString>) -> Plan {
    match binstub(place, name) {
        Some(own) => with_ruby(c, place, place.starts(c, own.into(), args)),
        None => bundle(c, place, name, args),
    }
}

/// `name` with `args`, through the bundle when there is one.
fn bundle(c: &Configuration, place: &Place, name: &str, mut args: Vec<OsString>) -> Plan {
    let program = if place.nearest(has_bundle).is_some() { args.splice(0..0, ["exec".into(), name.into()]); "bundle" } else { name };
    with_ruby(c, place, place.starts(c, program.into(), args))
}

/// `plan` with what it takes through variables: the Rails environment and Ruby's options.
fn with_ruby(c: &Configuration, place: &Place, mut plan: Plan) -> Plan {
    if let Some(e) = c.text("environment") { plan.env.push(("RAILS_ENV".into(), e.into())) }
    ruby_options(c, place, plan)
}

fn ruby_options(c: &Configuration, place: &Place, mut plan: Plan) -> Plan {
    // Spring's preloaded server would not run under this process's environment (or its reporter or debugger).
    plan.env.push(("DISABLE_SPRING".into(), "1".into()));
    let own = c.list("ruby_args");
    if !own.is_empty() {
        let given = place.env.vars.iter().rev().find(|(k, _)| k == "RUBYOPT").map(|(_, v)| format!("{v} ")).unwrap_or_default();
        plan.env.push(("RUBYOPT".into(), format!("{given}{}", own.join(" ")).into()));
    }
    plan
}

fn has_bundle(dir: &Path) -> bool {
    crate::semantics::provider::gemfile_in(dir).is_some()
}

/// A Ruby program serving the debug gem on a socket (started with `rdbg --open` or `RUBY_DEBUG_OPEN=true`), for
/// Attach to Debugger.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Debuggable {
    pub socket: PathBuf,
    pub pid: u32,
    /// Its command line where the system says it (Linux), else its process id.
    pub what: String,
}

/// The folders the debug gem puts its sockets in, the first that exists being the gem's own choice:
/// `RUBY_DEBUG_SOCK_DIR`, `XDG_RUNTIME_DIR`, `<tmp>/rdbg-<uid>`, `~/.rdbg-sock`.
fn socket_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = ["RUBY_DEBUG_SOCK_DIR", "XDG_RUNTIME_DIR"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    dirs.push(std::env::temp_dir().join(format!("rdbg-{}", rustix::process::getuid().as_raw())));
    if let Some(home) = std::env::var_os("HOME") { dirs.push(PathBuf::from(home).join(".rdbg-sock")) }
    dirs
}

/// The programs waiting for (or serving) a debugger on this machine, newest first.
pub fn debuggable() -> Vec<Debuggable> {
    debuggable_in(&socket_dirs())
}

pub(crate) fn debuggable_in(dirs: &[PathBuf]) -> Vec<Debuggable> {
    let mut found: Vec<Debuggable> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(pid) = name.strip_prefix("rdbg-").and_then(|r| r.split('-').next()).and_then(|p| p.parse::<u32>().ok()) else { continue };
            #[cfg(unix)]
            {
                use std::os::unix::fs::FileTypeExt;
                if !e.file_type().is_ok_and(|t| t.is_socket()) { continue }
            }
            let proc_dir = PathBuf::from(format!("/proc/{pid}"));
            // A socket left by a program that ended.
            if cfg!(target_os = "linux") && !proc_dir.exists() { continue }
            let what = std::fs::read(proc_dir.join("cmdline")).ok()
                .map(|b| String::from_utf8_lossy(&b).replace('\0', " ").trim().chars().take(120).collect::<String>())
                .filter(|w| !w.is_empty()).unwrap_or_else(|| format!("process {pid}"));
            let socket = e.path();
            if !found.iter().any(|f| f.socket == socket) { found.push(Debuggable { socket, pid, what }) }
        }
    }
    found.sort_by_key(|d| std::cmp::Reverse(d.pid));
    found
}

/// Whether the bundle a program in `cwd` runs with can be debugged: its lockfile lists the `debug` gem. `Ok` without a
/// bundle from there up to the opened folder `root` (the `rdbg` on PATH is used).
pub fn debug_gem(cwd: &Path, root: &Path) -> Result<(), String> {
    let Some((dir, gemfile)) = super::nearest(cwd, root, has_bundle).and_then(|d| crate::semantics::provider::gemfile_in(&d).map(|g| (d, g))) else { return Ok(()) };
    let lock = PathBuf::from(format!("{}.lock", gemfile.display()));
    let text = std::fs::read_to_string(&lock).map_err(|_| format!("Debugging needs the bundle installed: run `bundle install` in {}", dir.display()))?;
    let listed = text.lines().any(|l| {
        let t = l.trim_start();
        l.starts_with("    debug (") || (l.starts_with("  debug") && (t == "debug" || t.starts_with("debug ") || t.starts_with("debug!")))
    });
    if listed { Ok(()) } else {
        Err("Debugging needs Ruby's debug gem in the bundle: add `gem \"debug\"` to the Gemfile's development group, then run `bundle install`".into())
    }
}

/// `plan` under the debug gem, listening on `socket`: the program waits for Lenz to connect, then runs until a
/// breakpoint. In a bundle `rdbg` is the bundle's (`bundle exec rdbg`), else the one on the run's PATH.
pub fn debug(plan: Plan, root: &Path, socket: &Path) -> Result<Plan, String> {
    debug_gem(&plan.cwd, root)?;
    let mut args: Vec<OsString> = Vec::new();
    let program: OsString = if super::nearest(&plan.cwd, root, has_bundle).is_some() { args.extend(["exec".into(), "rdbg".into()]); "bundle".into() } else {
        let path = plan.env.iter().rev().find(|(k, _)| k == "PATH").map(|(_, v)| v.as_os_str());
        if crate::semantics::provider::find_executable(Path::new("rdbg"), path).is_none() { return Err("Debugging needs Ruby's debug gem: run `gem install debug`".into()) }
        "rdbg".into()
    };
    let mut sock = OsString::from("--sock-path=");
    sock.push(socket);
    args.extend(["--open".into(), sock, "-c".into(), "--".into(), plan.program]);
    args.extend(plan.args);
    let mut env = plan.env;
    // The program's own output stays in the terminal tab; the debugger's goes over the socket without colours.
    env.push(("RUBY_DEBUG_NO_COLOR".into(), "1".into()));
    Ok(Plan { program, args, env, label: format!("Debug {}", plan.label), ..plan })
}
/// The names a line of Ruby reads, in order, with their byte ranges: locals and methods (`count`), and `@ivar`,
/// `@@cvar` and `$global`. Not a method called on something (`.count`), a constant or `Scope::Name`, a symbol
/// (`:count`), a keyword argument's label (`count:`), words inside strings (but inside `#{…}`) or a comment.
fn names(text: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut names = Vec::new();
    let bytes = text.as_bytes();
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    // The open quote, while in a string; whether in a `#{…}` of a double-quoted one.
    let (mut quote, mut interpolating) = (None::<u8>, false);
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote && !interpolating {
            if b == b'\\' { i += 2; continue }
            if b == q { quote = None } else if q == b'"' && b == b'#' && bytes.get(i + 1) == Some(&b'{') { interpolating = true; i += 1 }
            i += 1;
            continue;
        }
        if interpolating && b == b'}' { interpolating = false; i += 1; continue }
        if !interpolating && (b == b'"' || b == b'\'') { quote = Some(b); i += 1; continue }
        if b == b'#' { break }
        let start = i;
        let mut j = i;
        if b == b'$' { j += 1 } else { while j < bytes.len() && bytes[j] == b'@' && j - i < 2 { j += 1 } }
        let Some(first) = text.get(j..).and_then(|t| t.chars().next()) else { break };
        if !(first.is_alphabetic() || first == '_') {
            i = start + text.get(start..).and_then(|t| t.chars().next()).map_or(1, char::len_utf8);
            continue;
        }
        let end = j + text.get(j..).unwrap_or_default().find(|c: char| !ident(c)).unwrap_or(text.len() - j);
        i = end;
        let before = text.get(..start).and_then(|t| t.chars().next_back());
        let after = text.get(end..).unwrap_or_default();
        let plain = j == start;
        let called = before.is_some_and(|c| c == '.' || c == ':' || ident(c));
        let label = plain && after.starts_with(':') && !after.starts_with("::");
        let constant = plain && first.is_uppercase();
        let predicate = plain && (after.starts_with('?') || after.starts_with('!')) ;
        if !(called || label || constant || predicate) {
            names.push((start..end, text.get(start..end).unwrap_or_default()));
        }
    }
    names
}

/// The Ruby expression that reads the variable of row `at`: its parents' expression and how a child is reached from
/// it (`custom_reports[0]["group"]`, `user.instance_variable_get(:@name)`, `name.length` for the gem's `#length`).
/// None where Ruby cannot name it (a method's return value, a raised exception).
fn expression(rows: &[PaneRow], at: usize) -> Option<String> {
    let (depth, name, source) = match rows.get(at)? {
        PaneRow::Variable { depth, name, source, .. } => (*depth, name.as_str(), source),
        _ => return None,
    };
    // A scope's variables (under their scope's heading at depth 0) are named by themselves; an evaluation's or a
    // watch's top row by its expression.
    let base = if matches!(source, VarSource::Scope) { 1 } else { 0 };
    if depth == base {
        return match name { "return value" | "raised exception" => None, _ => Some(name.to_owned()) };
    }
    if depth < base { return None }
    let parent = rows[..at].iter().rposition(|r| matches!(r, PaneRow::Variable { depth: d, .. } if *d == depth - 1))?;
    let parent = expression(rows, parent)?;
    let quoted = name.len() >= 2 && name.starts_with('"') && name.ends_with('"');
    Some(if name.starts_with('@') {
        format!("{parent}.instance_variable_get(:{name})")
    } else if let Some(method) = name.strip_prefix('#').filter(|m| !m.is_empty() && m.chars().all(|c| c.is_alphanumeric() || c == '_')) {
        format!("{parent}.{method}")
    } else if name.parse::<i64>().is_ok() || quoted || name.starts_with(':') {
        format!("{parent}[{name}]")
    } else {
        return None;
    })
}

/// A gem's name (`actionpack-8.1.4.1` is `actionpack`), or `ruby` for its own files.
fn library(path: &str) -> Option<String> {
    if let Some((_, rest)) = path.rsplit_once("/gems/") {
        let dir = rest.split('/').next().unwrap_or_default();
        return Some(match dir.rsplit_once('-') { Some((name, version)) if version.starts_with(|c: char| c.is_ascii_digit()) => name, _ => dir }.to_owned());
    }
    (path.contains("/lib/ruby/") || path.starts_with("<internal:")).then(|| "ruby".to_owned())
}
