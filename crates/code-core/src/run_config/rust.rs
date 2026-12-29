//! Rust's frameworks: a program (`cargo run`) and tests (`cargo test`), found from a workspace's `Cargo.toml`.

use std::{ffi::OsString, path::{Path, PathBuf}};

use super::{Configuration, Origin, Value, environment::{Environment, Home, Look, Server, Takes, set_var, stand_in}, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Made, NAME, OpenFile, Part, Place, Tool, args}, quote_arg};
use crate::semantics::provider::{Launch, Settings, find_executable, path_in};
use lenz_content::highlight::TestStyle;
use manifest::{MANIFEST, Package, Program, ProgramKind, Workspace, workspace};

pub mod debug;
pub mod manifest;
pub mod tests;

pub use tests::CARGO_TEST;

pub static GROUP: Group = Group {
    name: "Rust",
    frameworks: &[&CARGO, &CARGO_TEST],
    manifests: &[MANIFEST],
    file: |path| path.ends_with(".rs"),
    // Any file may hold tests.
    test_path: |path| path.ends_with(".rs"),
    offers,
    open_file,
    test: |style, _| (style == TestStyle::Rust).then_some(&CARGO_TEST),
    runner: None,
    new_test: Some(Made::Here(&tests::MODULE)),
    tool: Some(Tool { program: "cargo", provider: "rust-analyzer", own: None }),
    environment: Some(&ENVIRONMENT),
    debugger: Some(&debug::LLDB),
};

pub static ENVIRONMENT: Environment = Environment {
    row: "Toolchain",
    key: "rust",
    file: "a.rs",
    programs: &["cargo"],
    version: &["--version"],
    home: None,
    home_first: false,
    managed: &[],
    of_project: None,
    installed: |look| look.versions(look.folder("RUSTUP_HOME", ".rustup").join("toolchains")),
    // For the programs that rustup starts instead of the chosen ones.
    adds: |home, _, vars| {
        let name = home.folder.file_name().filter(|_| home.folder.parent().is_some_and(|p| p.ends_with("toolchains")));
        if let Some(name) = name { set_var(vars, "RUSTUP_TOOLCHAIN", name.to_string_lossy()) }
        None
    },
    server: Some(Server { provider: "rust-analyzer", takes: Takes::Program(analyzer) }),
};

/// The rust-analyzer on the `PATH` of `launch`. rustup's stand-in is one only when a toolchain has the component.
pub(crate) fn analyzer_on_path(launch: &Launch) -> Result<Option<PathBuf>, String> {
    let var = |name: &str| launch.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| OsString::from(v)).or_else(|| std::env::var_os(name)).filter(|v| !v.is_empty());
    let rustup = var("RUSTUP_HOME").map(PathBuf::from).or_else(|| Some(Path::new(&lenz_content::dirs::home()?).join(".rustup")));
    let has = || rustup.and_then(|home| std::fs::read_dir(home.join("toolchains")).ok()).is_some_and(|mut all| all.any(|t| t.is_ok_and(|t| t.path().join("bin").join(&launch.executable).is_file())));
    let path = var("PATH").unwrap_or_default();
    let mut found = std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(&launch.executable)).filter(|p| p.is_file());
    let Some(first) = found.next() else { return Ok(None) };
    if stand_in(&first) != Some("rustup") || has() { return Ok(Some(first)) }
    found.find(|p| stand_in(p) != Some("rustup")).map(Some).ok_or_else(|| "`rust-analyzer` on PATH is rustup's, and no toolchain has it: run rustup component add rust-analyzer".into())
}

/// rust-analyzer for the toolchain `home`: the user's own that `launch` names, else the toolchain's, the copy that Lenz
/// installed, or another on `PATH`. rustup's stand-in starts only the toolchain's own.
fn analyzer(home: &Home, look: &Look, launch: &Launch) -> Result<PathBuf, String> {
    const NAME: &str = "rust-analyzer";
    let kept = crate::semantics::installer::kept(NAME, &launch.executable);
    if launch.executable != Path::new(NAME) && !kept { return Ok(launch.executable.clone()) }
    let path = launch.path().map(ToOwned::to_owned).or_else(|| (look.var)("PATH")).unwrap_or_default();
    let found = std::env::split_paths(&path).filter(|d| d.is_absolute()).map(|d| d.join(NAME)).find(|p| p.is_file() && stand_in(p) != Some("rustup"));
    let toolchain = home.folder.file_name().filter(|_| home.folder.parent().is_some_and(|p| p.ends_with("toolchains")));
    let copy = Some(&launch.executable).filter(|copy| kept && copy.is_file()).cloned();
    found.clone().filter(|p| p.starts_with(&home.folder)).or(copy).or(found).ok_or_else(|| toolchain.map_or_else(|| "This toolchain has no rust-analyzer, and there is none on the PATH".into(),
        |name| format!("This toolchain has no rust-analyzer: run rustup component add rust-analyzer --toolchain {}", name.to_string_lossy())))
}

const PACKAGE: Field = Field::new("package", "Package", "the whole workspace when empty", Input::Choice { usual: &[], more: |place| packages(place) }, Part::What);
/// Arguments for the `cargo` command itself.
const CARGO_ARGS: Field = Field::new("cargo_args", "Cargo arguments", "--release --features tls", Input::Args, Part::How);

pub static CARGO: Framework = Framework {
    id: "cargo",
    label: "Cargo",
    heading: "Cargo",
    icon: Icon::Terminal,
    fields: &[NAME, Field::new("bin", "Binary", "the package's own when empty", Input::Choice { usual: &[], more: |place| programs(place, ProgramKind::Bin) }, Part::What),
        Field::new("example", "Example", "", Input::Choice { usual: &[], more: |place| programs(place, ProgramKind::Example) }, Part::What),
        Field { placeholder: "", ..PACKAGE }, args("Program arguments"), ENV, CARGO_ARGS, CWD],
    line: |c| format!("cargo run{}{}", words(&run_args(c)), if c.args.is_empty() { "" } else { " --" }),
    plan: |c, place| {
        if c.text("bin").is_some() && c.text("example").is_some() { return Err("A configuration runs a binary or an example, not both".into()) }
        let mut args: Vec<OsString> = vec!["run".into()];
        args.extend(run_args(c).into_iter().map(OsString::from));
        // What follows goes to the program, not to Cargo.
        if !c.args.is_empty() { args.push("--".into()) }
        Ok(place.starts(c, cargo(c, place)?.into(), args))
    },
    tests: None,
};

/// What `cargo run` is told, without what goes to the program.
fn run_args(c: &Configuration) -> Vec<String> {
    let mut args = Vec::new();
    for (key, option) in [("package", "-p"), ("bin", "--bin"), ("example", "--example")] {
        if let Some(name) = c.text(key) { args.extend([option.to_owned(), name.to_owned()]) }
    }
    args.extend(c.list("cargo_args").iter().cloned());
    args
}

fn words(args: &[String]) -> String {
    args.iter().map(|a| format!(" {}", quote_arg(a))).collect()
}

/// The `cargo` on the `PATH` that `c` runs with.
fn cargo(c: &Configuration, place: &Place) -> Result<PathBuf, String> {
    cargo_in(&c.env.iter().chain(&place.env.vars).cloned().collect::<Vec<_>>())
}

/// The `cargo` of `env` (the first of two alike counts): on its `PATH`, else where rustup puts it.
fn cargo_in(env: &[(String, String)]) -> Result<PathBuf, String> {
    let var = |name: &str| env.iter().find(|(k, _)| k == name).map(|(_, v)| OsString::from(v)).or_else(|| std::env::var_os(name)).filter(|v| !v.is_empty()).map(PathBuf::from);
    let rustup = || var("CARGO_HOME").or_else(|| Some(var("HOME")?.join(".cargo"))).map(|home| home.join("bin/cargo")).filter(|p| p.is_absolute() && p.is_file());
    find_executable(Path::new("cargo"), path_in(env)).or_else(rustup).ok_or_else(|| "Cargo is not on PATH. Install Rust, or set PATH in the environment of providers.rust-analyzer".to_owned())
}

fn packages(place: &Place) -> Vec<String> {
    workspace(&place.cwd, &place.root).into_iter().flat_map(|ws| ws.packages).map(|p| p.name).collect()
}

/// The names of all programs of `kind`, each once.
fn programs(place: &Place, kind: ProgramKind) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for package in workspace(&place.cwd, &place.root).into_iter().flat_map(|ws| ws.packages) {
        for p in package.of_kind(kind) { if !names.contains(&p.name) { names.push(p.name.clone()) } }
    }
    names
}

/// What a workspace offers: its packages' binaries, and all its tests. A package of one above it offers nothing by itself.
fn offers(dir: &Path, root: &Path, _: &Settings) -> Vec<Configuration> {
    if !dir.join(MANIFEST).is_file() || manifest::member(dir, root) { return Vec::new() }
    let Some(ws) = workspace(dir, root).filter(|ws| !ws.packages.is_empty()) else { return Vec::new() };
    let binaries: Vec<(&Package, &Program)> = ws.packages.iter().flat_map(|p| p.of_kind(ProgramKind::Bin).map(move |b| (p, b))).collect();
    let mut list: Vec<Configuration> = binaries.iter().map(|(package, bin)| {
        let shared = binaries.iter().filter(|(_, b)| b.name == bin.name).count() > 1;
        let name = if shared { format!("{} ({})", bin.name, package.name) } else { bin.name.clone() };
        let c = runs(Configuration { origin: Origin::Detected, ..Configuration::new(name, &CARGO) }, bin);
        in_package(c, &ws, package)
    }).collect();
    list.push(Configuration { origin: Origin::Detected, ..Configuration::new("cargo test", &CARGO_TEST) });
    list
}

/// `c`, which runs `program` with the features it needs.
fn runs(c: Configuration, program: &Program) -> Configuration {
    let c = c.with(if program.kind == ProgramKind::Example { "example" } else { "bin" }, Value::Text(program.name.clone()));
    if program.features.is_empty() { c } else { c.with("cargo_args", Value::List(vec![format!("--features={}", program.features.join(","))])) }
}

fn in_package(c: Configuration, ws: &Workspace, package: &Package) -> Configuration {
    if ws.several { c.with("package", Value::Text(package.name.clone())) } else { c }
}

/// A program's file runs it, from its package's folder.
fn open_file(file: &OpenFile) -> Option<Result<Configuration, &'static str>> {
    if !file.path.ends_with(".rs") { return None }
    let c = Configuration::new("", &CARGO);
    let Some((home, root)) = file.folder else { return Some(Ok(c)) };
    let Some(ws) = workspace(home, root).filter(|_| file.manifest) else { return Some(Err(NO_MANIFEST)) };
    let at = ws.home(&home.join(file.path));
    Some(match at.and_then(|at| at.program) {
        Some(p) if matches!(p.kind, ProgramKind::Bin | ProgramKind::Example) => Ok(runs(c, p)),
        Some(p) if p.kind == ProgramKind::Test => Err("This file holds tests: Run Tests in File runs them"),
        Some(_) => Err("This file belongs to a library: run a binary, an example or its tests"),
        None => Err("This file is no program's own: run a binary, an example or a test"),
    })
}

pub(crate) const NO_MANIFEST: &str = "There is no Cargo.toml for this file";

#[cfg(test)]
mod unit {
    use super::*;
    use super::super::{Env, Kind, find, javascript::fixture::{programs, put}, open_file, parse, plan};

    fn strings(v: &[OsString]) -> Vec<String> {
        v.iter().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn path(dir: &Path) -> Env {
        Env { vars: vec![("PATH".into(), dir.to_string_lossy().into_owned())], own: None, ..Env::default() }
    }

    /// Each found configuration: its name, folder, and command.
    fn found(root: &Path, files: &[&str]) -> Vec<(String, Option<String>, String)> {
        find(root, files.iter().copied(), &Settings::default()).configurations.iter().map(|c| (c.name.clone(), c.cwd.clone(), c.detail())).collect()
    }

    fn shown(list: &[(&str, Option<&str>, &str)]) -> Vec<(String, Option<String>, String)> {
        list.iter().map(|(n, d, l)| ((*n).to_owned(), d.map(str::to_owned), (*l).to_owned())).collect()
    }

    #[test]
    fn a_cargo_project_offers_its_binaries() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "one/Cargo.toml", "[package]\nname = \"one\"\n[[bin]]\nname = \"seed\"\nrequired-features = [\"db\", \"cli\"]\n");
        for file in ["one/src/main.rs", "one/src/bin/seed.rs", "one/examples/demo.rs"] { put(root, file, "fn main() {}") }
        assert_eq!(found(&root.join("one"), &["Cargo.toml"]), shown(&[("seed", None, "cargo run --bin seed --features=db,cli"), ("one", None, "cargo run --bin one"), ("cargo test", None, "cargo test")]));
        // One workspace is one project; its packages are not.
        put(root, "api/Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n");
        for name in ["api", "worker", "lib"] {
            put(root, &format!("api/crates/{name}/Cargo.toml"), &format!("[package]\nname = \"{name}\"\n"));
            put(root, &format!("api/crates/{name}/src/{}.rs", if name == "lib" { "lib" } else { "main" }), "");
        }
        put(root, "api/crates/worker/src/bin/api.rs", "");
        let files = ["api/Cargo.toml", "api/crates/api/Cargo.toml", "api/crates/worker/Cargo.toml", "api/crates/lib/Cargo.toml", "one/Cargo.toml"];
        assert_eq!(found(root, &files), shown(&[
            ("api: api (api)", Some("api"), "cargo run -p api --bin api"), ("api: worker", Some("api"), "cargo run -p worker --bin worker"), ("api: api (worker)", Some("api"), "cargo run -p worker --bin api"), ("api: cargo test", Some("api"), "cargo test"),
            ("one: seed", Some("one"), "cargo run --bin seed --features=db,cli"), ("one", Some("one"), "cargo run --bin one"), ("one: cargo test", Some("one"), "cargo test")]));
        // A package opened by itself.
        assert_eq!(found(&root.join("api/crates/lib"), &["Cargo.toml"]), shown(&[("cargo test", None, "cargo test")]));
        assert_eq!(found(&root.join("api/crates"), &["none.rs"]), []);
    }

    #[test]
    fn a_large_workspace_hides_no_other_project() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\nexclude = [\"crates/deep\"]\n");
        let mut files = vec!["Cargo.toml".to_owned()];
        for i in 0..40 {
            put(d.path(), &format!("crates/c{i:02}/Cargo.toml"), &format!("[package]\nname = \"c{i:02}\"\n"));
            put(d.path(), &format!("crates/c{i:02}/src/main.rs"), "");
            files.push(format!("crates/c{i:02}/Cargo.toml"));
        }
        put(d.path(), "crates/deep/other/Cargo.toml", "[package]\nname = \"other\"\n");
        files.push("crates/deep/other/Cargo.toml".into());
        let all = found(d.path(), &files.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!((all.len(), all[0].2.as_str()), (42, "cargo run -p c00 --bin c00"));
        assert_eq!(all[41].0, "crates/deep/other: cargo test");
    }

    #[test]
    fn cargo_commands_are_as_written() {
        let d = tempfile::tempdir().unwrap();
        let tools = programs(&["cargo"]);
        let env = path(tools.path());
        put(d.path(), "api/Cargo.toml", "[workspace]\nmembers = []\n[package]\nname = \"api\"\n");
        put(d.path(), "one/Cargo.toml", "[package]\nname = \"one\"\n");
        let of = |cwd: &str, kind: &str, more: &str| {
            let c = parse(&format!("[[configuration]]\nname = \"x\"\nkind = \"{kind}\"\ncwd = \"{cwd}\"\n{more}")).unwrap().configurations.remove(0);
            let p = plan(&c, d.path(), &env, Path::new("")).map(|p| { assert_eq!((p.program.clone(), p.cwd.clone()), (tools.path().join("cargo").into(), d.path().join(cwd))); strings(&p.args) });
            (p, c.detail())
        };
        let ok = |args: &[&str], line: &str| (Ok(args.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>()), line.to_owned());
        let more = "args = [\"--port\", \"80 80\", \"it's\"]\ncargo_args = [\"--release\", \"--features\", \"a b\"]\n";
        assert_eq!(of("one", "cargo", ""), ok(&["run"], "cargo run"));
        assert_eq!(of("api", "cargo", &format!("package = \"api\"\nbin = \"report\"\n{more}")), ok(&["run", "-p", "api", "--bin", "report", "--release", "--features", "a b", "--", "--port", "80 80", "it's"],
            "cargo run -p api --bin report --release --features 'a b' -- --port '80 80' 'it'\\''s'"));
        assert_eq!(of("one", "cargo", "example = \"demo\"\n"), ok(&["run", "--example", "demo"], "cargo run --example demo"));
        assert_eq!(of("one", "cargo", "example = \"demo\"\nbin = \"x\"\n").0, Err("A configuration runs a binary or an example, not both".into()));

        assert_eq!(of("one", "cargo-test", ""), ok(&["test", "--no-fail-fast"], "cargo test"));
        assert_eq!(of("api", "cargo-test", ""), ok(&["test", "--workspace", "--no-fail-fast"], "cargo test"));
        assert_eq!(of("api", "cargo-test", &format!("package = \"api\"\ntarget = \"lib\"\ntest = \"cart::tests\"\n{more}")), ok(&["test", "-p", "api", "--lib", "--no-fail-fast", "--release", "--features", "a b", "--", "cart::tests", "--port", "80 80", "it's"],
            "cargo test -p api --lib --release --features 'a b' -- cart::tests --port '80 80' 'it'\\''s'"));
        for (target, options) in [("bin seed", ["--bin", "seed"]), ("test  api", ["--test", "api"]), ("example demo", ["--example", "demo"])] {
            assert_eq!(of("one", "cargo-test", &format!("target = \"{target}\"\ntest = \"a\"\n")).0.unwrap(), ["test", options[0], options[1], "--no-fail-fast", "--", "a"]);
        }
        for target in ["library", "bin", "test a b"] { assert_eq!(of("one", "cargo-test", &format!("target = \"{target}\"\n")).0, Err("Target is lib, bin NAME, test NAME or example NAME".into()), "{target}") }
        // What the arguments say already is not said twice.
        assert_eq!(of("api", "cargo-test", "cargo_args = [\"--no-fail-fast\", \"-p\", \"api\"]\n").0.unwrap(), ["test", "--no-fail-fast", "-p", "api"]);
        for own in ["--all", "--package=x", "--workspace"] { assert_eq!(of("api", "cargo-test", &format!("cargo_args = [\"{own}\"]\n")).0.unwrap(), ["test", "--no-fail-fast", own]) }
    }

    #[test]
    fn cargo_is_found_where_rustup_puts_it() {
        let (d, none) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut env = path(none.path());
        env.vars.extend(["HOME", "CARGO_HOME"].map(|k| (k.to_owned(), none.path().to_string_lossy().into_owned())));
        let run = |env: &Env| plan(&Configuration::new("x", &CARGO), d.path(), env, Path::new("")).map(|p| p.program);
        assert_eq!(run(&env).unwrap_err(), "Cargo is not on PATH. Install Rust, or set PATH in the environment of providers.rust-analyzer");
        put(none.path(), "bin/cargo", "");
        assert_eq!(run(&env), Ok(none.path().join("bin/cargo").into()));
    }

    #[test]
    fn run_current_file_runs_a_rust_program() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "Cargo.toml", "[workspace]\nmembers = [\"*\"]\n");
        put(d.path(), "app/Cargo.toml", "[package]\nname = \"app\"\n[[example]]\nname = \"demo\"\nrequired-features = [\"x\"]\n");
        put(d.path(), "solo/Cargo.toml", "[package]\nname = \"solo\"\n");
        for file in ["app/src/lib.rs", "app/src/main.rs", "app/src/bin/x/util.rs", "app/src/bin/x/main.rs", "app/examples/demo.rs", "app/tests/api.rs", "app/build.rs", "solo/src/main.rs", "solo/src/cart.rs"] { put(d.path(), file, "") }
        put(d.path(), "app/src/lib.rs", "mod cart;");
        let open = |file: &str| open_file(d.path(), &d.path().join(file), "").map(|c| (c.name.clone(), c.cwd.clone(), c.detail()));
        let is = |file: &str, dir: &str, line: &str| Ok((format!("Rust: {file}"), Some(dir.to_owned()), line.to_owned()));
        for (file, line) in [("app/src/main.rs", "cargo run --bin app"), ("app/src/bin/x/main.rs", "cargo run --bin x"), ("app/src/bin/x/util.rs", "cargo run --bin x"), ("app/examples/demo.rs", "cargo run --example demo --features=x")] { assert_eq!(open(file), is(file, "app", line)) }
        for file in ["solo/src/main.rs", "solo/src/cart.rs"] { assert_eq!(open(file), is(file, "solo", "cargo run --bin solo")) }
        for file in ["app/src/lib.rs", "app/src/cart.rs"] { assert_eq!(open(file), Err("This file belongs to a library: run a binary, an example or its tests")) }
        assert_eq!(open("app/tests/api.rs"), Err("This file holds tests: Run Tests in File runs them"));
        assert_eq!(open("app/build.rs"), Err("This file is no program's own: run a binary, an example or a test"));
        let e = tempfile::tempdir().unwrap();
        assert_eq!(open_file(e.path(), &e.path().join("a.rs"), ""), Err(NO_MANIFEST));
    }

    #[test]
    fn the_forms_offer_what_the_workspace_has() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "Cargo.toml", "[workspace]\nmembers = [\"a\", \"b\"]\n");
        for (file, text) in [("a/Cargo.toml", "[package]\nname = \"a\"\n"), ("b/Cargo.toml", "[package]\nname = \"b\"\n[lib]\ntest = false\n"), ("a/src/lib.rs", ""), ("a/src/main.rs", ""), ("a/tests/api.rs", ""), ("a/examples/demo.rs", ""), ("b/src/bin/a.rs", ""), ("b/src/bin/c.rs", "")] { put(d.path(), file, text) }
        let place = Place { root: d.path().into(), cwd: d.path().join("a"), env: Env::default(), cache: PathBuf::new() };
        let more = |kind: Kind, key: &str| { let field = kind.fields.iter().find(|f| f.key == key).unwrap(); let Input::Choice { usual, more } = field.input else { panic!() }; usual.iter().map(|u| (*u).to_owned()).chain(more(&place)).collect::<Vec<_>>() };
        assert_eq!((more(&CARGO, "bin"), more(&CARGO, "example"), more(&CARGO, "package")), (vec!["a".to_owned(), "c".into()], vec!["demo".to_owned()], vec!["a".to_owned(), "b".into()]));
        assert_eq!(more(&CARGO_TEST, "target"), ["lib", "bin a", "test api", "bin c"]);
    }

    /// `LENZ_RUST_TESTS=1` with `cargo` on `PATH`.
    #[test]
    fn real_cargo_takes_the_commands() {
        if std::env::var_os("LENZ_RUST_TESTS").is_none() { return }
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\nresolver = \"3\"\n");
        put(d.path(), "crates/shop/Cargo.toml", "[package]\nname = \"shop\"\nedition = \"2024\"\n[features]\ntea = []\n[[bin]]\nname = \"seed\"\nrequired-features = [\"tea\"]\n");
        let says = "fn main() { println!(\"said {:?}\", std::env::args().skip(1).collect::<Vec<_>>()) }\n";
        for file in ["src/main.rs", "src/bin/seed.rs", "examples/demo.rs"] { put(d.path(), &format!("crates/shop/{file}"), says) }
        put(d.path(), "crates/shop/src/lib.rs", "#[test] fn adds() {}\n#[test] fn adds_two() {}\n");
        put(d.path(), "crates/shop/tests/api.rs", "#[test] fn api() {}\n");
        let run = |c: Configuration| {
            let plan = plan(&c, d.path(), &Env::default(), Path::new("")).unwrap();
            let out = std::process::Command::new(&plan.program).args(&plan.args).envs(plan.env.clone()).env("CARGO_TARGET_DIR", d.path().join("target")).current_dir(&plan.cwd).output().unwrap();
            assert!(out.status.success(), "{plan:?}\n{}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let offered = find(d.path(), ["Cargo.toml", "crates/shop/Cargo.toml"], &Settings::default()).configurations;
        assert_eq!(offered.len(), 3);
        for c in offered {
            let tests = c.kind == &CARGO_TEST;
            let said = run(if tests { c } else { Configuration { args: vec!["--x".into(), "y z".into()], ..c } });
            if tests { assert!(said.contains("adds_two ... ok") && said.contains("api ... ok"), "{said}") } else { assert_eq!(said, "said [\"--x\", \"y z\"]\n") }
        }
        let demo = open_file(d.path(), &d.path().join("crates/shop/examples/demo.rs"), "").unwrap();
        assert_eq!(run(demo), "said []\n");
        let exact = Configuration { args: vec!["--exact".into()], ..Configuration::new("x", &CARGO_TEST).with("target", Value::Text("lib".into())).with("package", Value::Text("shop".into())).with("test", Value::Text("adds".into())) };
        assert!(run(exact).contains("1 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out"));
    }
}
