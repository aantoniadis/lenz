//! Blood's frameworks: a program (`blood run`) and tests (`blood test`), found from the sources of a package or a workspace.

use std::{ffi::OsString, path::{Path, PathBuf}};

use super::{Configuration, Origin, Value, environment::{Environment, Server, Takes, set_var}, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Made, NAME, OpenFile, Part, Place, Tool, args}, nearest, quote_arg};
use crate::semantics::provider::{Settings, find_executable, path_in};
use lenz_content::highlight::{TestStyle, blood_namespace};

pub mod debug;
pub mod tests;

pub use tests::BLOOD_TEST;

/// Why no debugger is offered for its tests.
pub const UNDEBUGGED_TESTS: &str = "Lenz does not debug Blood's tests: Blood builds and starts their program itself";

pub const PACKAGE: &str = "package.blood";
pub const WORKSPACE: &str = "workspace.blood";

pub static GROUP: Group = Group {
    name: "Blood",
    frameworks: &[&BLOOD, &BLOOD_TEST],
    manifests: &[PACKAGE, WORKSPACE],
    file: |path| path.ends_with(".blood"),
    // Any file may hold tests.
    test_path: |path| path.ends_with(".blood"),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Blood).then_some(&BLOOD_TEST),
    runner: None,
    new_test: Some(Made::Here(&tests::ITEM)),
    tool: Some(Tool { program: "blood", provider: "blood", own: None }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&debug::LLDB),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "Toolchain",
    key: "blood",
    file: "a.blood",
    programs: &["blood"],
    version: &["--version"],
    home: None,
    home_first: false,
    managed: &[],
    of_project: None,
    installed: |look| look.versions(look.home.join(".blood/toolchains")),
    // Else it hands over to the version that the project's own file names.
    adds: |_, _, vars| { set_var(vars, "BLOOD_TOOLCHAIN", "local"); None },
    server: Some(Server { provider: "blood", takes: Takes::Variables }),
};

/// Arguments for the `blood` command itself.
const BLOOD_ARGS: Field = Field::new("blood_args", "Blood arguments", "--release", Input::Args, Part::How);

pub static BLOOD: Framework = Framework {
    id: "blood",
    label: "Blood",
    heading: "Blood",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("entry", "Entry", "shop.main or script.blood; the package's own when empty", Input::Choice { usual: &[], more: |place| programs(&place.cwd) }, Part::What),
        args("Program arguments"), ENV, BLOOD_ARGS, CWD],
    line: |c| format!("blood{}{}", words(&run_args(c)), if c.args.is_empty() { "" } else { " --" }),
    plan: |c, place| {
        let mut args: Vec<OsString> = run_args(c).into_iter().map(OsString::from).collect();
        // What follows goes to the program, not to Blood.
        if !c.args.is_empty() { args.push("--".into()) }
        Ok(place.starts(c, blood_of(c, place)?.into(), args))
    },
    tests: None,
};

/// What `blood` is told, without what goes to the program.
fn run_args(c: &Configuration) -> Vec<String> {
    std::iter::once("run".to_owned()).chain(c.list("blood_args").iter().cloned()).chain(c.text("entry").map(str::to_owned)).collect()
}

fn words(args: &[String]) -> String {
    args.iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

/// The `blood` that `c` runs with.
fn blood_of(c: &Configuration, place: &Place) -> Result<PathBuf, String> {
    blood(&c.env.iter().chain(&place.env.vars).cloned().collect::<Vec<_>>())
}

/// The `blood` of `env` (the first of two alike counts): on its `PATH`, else where its installer puts it.
pub(crate) fn blood(env: &[(String, String)]) -> Result<PathBuf, String> {
    let home = env.iter().find(|(k, _)| k == "HOME").map(|(_, v)| OsString::from(v)).or_else(|| std::env::var_os("HOME"));
    let own = || home.map(|home| Path::new(&home).join(".blood/bin/blood")).filter(|p| p.is_absolute() && p.is_file());
    find_executable(Path::new("blood"), path_in(env)).or_else(own).ok_or_else(|| "Blood is not on PATH. Install it, or set PATH in the environment of providers.blood".to_owned())
}

/// The most source files of one project that are read, and programs that are offered.
const FILES: usize = 5000;
const PROGRAMS: usize = 20;
/// The largest source file read.
const LARGE: u64 = 4 << 20;

/// The Blood files in `dir`, those nearest to it first, without hidden folders and links.
pub(crate) fn sources(dir: &Path) -> Vec<PathBuf> {
    let (mut files, mut folders, mut next) = (Vec::new(), vec![dir.to_path_buf()], 0);
    while let Some(folder) = folders.get(next).cloned() {
        next += 1;
        let mut entries: Vec<_> = std::fs::read_dir(folder).into_iter().flatten().flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            let Ok(kind) = entry.file_type() else { continue };
            if entry.file_name().as_encoded_bytes().starts_with(b".") || entry.file_name() == "node_modules" { continue }
            if kind.is_dir() && folders.len() < FILES { folders.push(entry.path()) }
            if kind.is_file() && entry.path().extension().is_some_and(|e| e == "blood") { files.push(entry.path()) }
            if files.len() == FILES { return files }
        }
    }
    files
}

pub(crate) fn text(file: &Path) -> String {
    if std::fs::metadata(file).is_ok_and(|m| m.len() > LARGE) { return String::new() }
    std::fs::read_to_string(file).unwrap_or_default()
}

/// The programs `text` holds, as `blood run` names them: each `pub fn main` after its namespace.
fn entries(text: &str) -> Vec<String> {
    let (mut space, mut found) = ("", Vec::new());
    for line in text.lines() {
        if let Some(name) = blood_namespace(line) { space = name }
        if line.strip_prefix("pub fn main").is_some_and(|rest| rest.trim_start().starts_with('(')) && !space.is_empty() { found.push(format!("{space}.main")) }
    }
    found
}

/// The programs in `dir`, that of its own `package.blood` first.
fn programs(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = sources(dir).iter().flat_map(|f| entries(&text(f))).collect();
    let own = text(&dir.join(PACKAGE)).lines().find_map(|l| Some(l.trim().strip_prefix("entry:")?.trim().trim_matches(['"', ',']).to_owned()));
    all.sort_by_key(|name| (Some(name) != own.as_ref(), name.clone()));
    all.dedup();
    all
}

/// What a package or a workspace offers: its programs, and all its tests. A package in a workspace offers nothing by itself.
fn offers(dir: &Path, root: &Path, _: &Settings) -> Vec<Configuration> {
    if !holds(dir) || dir != root && dir.parent().is_some_and(|above| nearest(above, root, |d| d.join(WORKSPACE).is_file()).is_some()) { return Vec::new() }
    let mut list: Vec<Configuration> = programs(dir).into_iter().take(PROGRAMS).map(|entry| {
        Configuration { origin: Origin::Detected, ..Configuration::new(entry.trim_end_matches(".main"), &BLOOD).with("entry", Value::Text(entry.clone())) }
    }).collect();
    list.push(Configuration { origin: Origin::Detected, ..Configuration::new("blood test", &BLOOD_TEST) });
    list
}

/// Whether `dir` is a package's or a workspace's folder.
fn holds(dir: &Path) -> bool {
    dir.join(PACKAGE).is_file() || dir.join(WORKSPACE).is_file()
}

/// A file of a package runs with the package, by the name of its program; another by itself.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    if !file.path.ends_with(".blood") { return None }
    let Some(entry) = entries(file.text).into_iter().next() else { return Some(Err("Only a Blood file with a pub fn main can be run")) };
    let entry = if file.manifest { entry } else { file.path.to_owned() };
    Some(Ok(Configuration::new("", &BLOOD).with("entry", Value::Text(entry))))
}

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::{Env, find, javascript::fixture::{programs as tools, put}, parse, plan};

    /// Each found configuration: its name, folder, and command.
    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, String)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.detail())).collect()
    }

    fn shown(list: &[(&str, Option<&str>, &str)]) -> Vec<(String, Option<String>, String)> {
        list.iter().map(|(n, d, l)| ((*n).to_owned(), d.map(str::to_owned), (*l).to_owned())).collect()
    }

    #[test]
    fn a_blood_project_offers_its_programs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "one/package.blood", "Package {\n  name: \"one\"\n  version: \"0.1.0\"\n  entry: \"one.serve.main\"\n}\n");
        put(root, "one/a.blood", "namespace one.admin\n\nfn main2() {}\npub fn main() needs { std.sys.Stdio } {}\n\nnamespace one.lib\nfn main() {}\npub fn mainly() {}\n");
        put(root, "one/src/serve.blood", "namespace one.serve // the server\npub fn main() {}\n");
        put(root, "one/.blood/old.blood", "namespace old\npub fn main() {}\n");
        assert_eq!(found(&root.join("one"), &["package.blood"]), shown(&[("one.serve", None, "blood run one.serve.main"), ("one.admin", None, "blood run one.admin.main"), ("blood test", None, "blood test")]));
        // One workspace is one project; its packages are not.
        put(root, "ws/workspace.blood", "Workspace {\n  members: [\"app\"]\n}\n");
        put(root, "ws/app/package.blood", "Package {\n  name: \"app\"\n}\n");
        put(root, "ws/app/main.blood", "namespace app\npub fn main() {}\n");
        assert_eq!(found(root, &["ws/workspace.blood", "ws/app/package.blood", "one/package.blood"]), shown(&[("one: one.serve", Some("one"), "blood run one.serve.main"), ("one: one.admin", Some("one"), "blood run one.admin.main"), ("one: blood test", Some("one"), "blood test"),
            ("ws: app", Some("ws"), "blood run app.main"), ("ws: blood test", Some("ws"), "blood test")]));
        assert_eq!(found(&root.join("ws/app"), &["package.blood"]).len(), 2, "a package opened by itself");
        assert_eq!(found(&root.join("ws/app"), &["main.blood"]).len(), 2);
        assert_eq!(found(&root.join("none"), &["a.blood"]), []);
    }

    #[test]
    fn blood_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let tools = tools(&["blood"]);
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], own: None, ..Env::default() };
        let of = |kind: &str, more: &str| {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\n{more}")).unwrap().configurations.remove(0);
            let p = plan(&c, d.path(), &env, Path::new("")).unwrap();
            assert_eq!((p.program, p.cwd), (tools.path().join("blood").into(), d.path().to_path_buf()));
            (p.args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>(), c.detail())
        };
        let ok = |args: &[&str], line: &str| (args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>(), line.to_owned());
        assert_eq!(of("blood", ""), ok(&["run"], "blood run"));
        assert_eq!(of("blood", "entry = \"app.main\"\nargs = [\"--port\", \"80 80\"]\nblood_args = [\"--release\"]\n"), ok(&["run", "--release", "app.main", "--", "--port", "80 80"], "blood run --release app.main -- --port '80 80'"));
        assert_eq!(of("blood-test", ""), ok(&["test"], "blood test"));
        assert_eq!(of("blood-test", "target = \"app/cart.blood\"\ntest = \"adds prices\"\nargs = [\"--tag\", \"slow\"]\n"), ok(&["test", "app/cart.blood", "-k", "adds prices", "--tag", "slow"], "blood test app/cart.blood -k 'adds prices' --tag slow"));
        let none = Env { vars: vec![("PATH".into(), "/none".into()), ("HOME".into(), d.path().to_string_lossy().into_owned())], ..Env::default() };
        let run = |env: &Env| plan(&Configuration::new("x", &BLOOD), d.path(), env, Path::new("")).map(|p| p.program);
        assert_eq!(run(&none), Err("Blood is not on PATH. Install it, or set PATH in the environment of providers.blood".into()));
        // Where its installer puts it.
        put(d.path(), ".blood/bin/blood", "");
        assert_eq!(run(&none), Ok(d.path().join(".blood/bin/blood").into()));
    }

    #[test]
    fn a_blood_file_runs_by_its_program() {
        let of = |path: &str, text: &str, manifest: bool| super::open_file(&OpenFile { path, text, manifest, folder: None }).map(|r| r.map(|c| c.detail()));
        let main = "namespace app.tools\n\npub fn main() {}\n";
        assert_eq!(of("tools/seed.blood", main, true), Some(Ok("blood run app.tools.main".into())));
        assert_eq!(of("seed.blood", main, false), Some(Ok("blood run seed.blood".into())));
        assert_eq!(of("cart.blood", "namespace app\nfn main() {}\n", true), Some(Err("Only a Blood file with a pub fn main can be run")));
    }
}
