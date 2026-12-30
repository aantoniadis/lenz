//! dbt projects: their models, tests, seeds and snapshots, run by the project's own dbt, version 1 or 2. dbt keeps its text
//! for the terminal and writes a log of events beside it, which the results are read from.

use std::{ffi::OsString, path::{Path, PathBuf}};

use super::{Configuration, Env, Place, Tests, Value, frameworks::{CWD, ENV, Field, Framework, Group, Icon, Input, Kind, NAME, Part, args}, quote_arg};
use crate::{dbt::{self, PROJECT_FILE, items::selector, profile::Profile}, semantics::provider::{find_executable, path_in}, test_report::{DbtTap, Tap}, test_run::{Plan, Report, Selector}};
use lenz_content::highlight::TestStyle;

pub static GROUP: Group = Group {
    name: "dbt",
    frameworks: &[&DBT],
    manifests: &[PROJECT_FILE],
    file: |path| path.rsplit('/').next() == Some(PROJECT_FILE),
    test_path: |_| false,
    offers: |dir, root, settings| if dir.join(PROJECT_FILE).is_file() { vec![whole(dir, &super::python::GROUP.env(settings, root, dir))] } else { Vec::new() },
    open_file: |file| (file.path.rsplit('/').next() == Some(PROJECT_FILE)).then(|| Ok(match file.folder { Some((dir, _)) => whole(dir, &Env::default()), None => new("dbt build", "build", &[], None) })),
    test: |style, _| (style == TestStyle::Dbt).then_some(&DBT),
    runner: None,
    new_test: None,
    // It runs in the environment of the project's Python.
    tool: None,
    environment: None,
    debugger: None,
};

/// Why Debug does not start one.
pub(super) const NO_DEBUGGER: &str = "dbt's models run in the warehouse, where nothing can stop in them";

pub(crate) const COMMANDS: &[&str] = &["build", "run", "test", "seed", "snapshot", "compile"];

pub static DBT: Framework = Framework {
    id: "dbt",
    label: "dbt",
    heading: "dbt",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("command", "Command", "build", Input::Choice { usual: COMMANDS, more: |_| Vec::new() }, Part::What).needed("It needs a command: build, run, test, seed, snapshot or compile"),
        Field::new("select", "Select", "stg_orders+ tag:nightly (the whole project when empty)", Input::Args, Part::What), Field::new("exclude", "Exclude", "tag:slow", Input::Args, Part::What),
        Field::new("target", "Target", "what the profile says", Input::Choice { usual: &[], more: targets }, Part::What), args("dbt arguments"), ENV, CWD],
    line: |c| std::iter::once("dbt".to_owned()).chain(words(c)).map(|a| quote_arg(&a)).collect::<Vec<_>>().join(" "),
    plan: |c, place| {
        if !place.cwd.join(PROJECT_FILE).is_file() { return Err(format!("“{}”: there is no {PROJECT_FILE} in {}", c.name, place.cwd.display())) }
        let program = program(&place.env, path_in(&c.env))?;
        let from = Some(format!("dbt: {}", program.strip_prefix(&place.root).unwrap_or(&program).display()));
        Ok(Plan { from, ..place.starts(c, program.into(), words(c).into_iter().map(OsString::from).collect()) })
    },
    tests: Some(&TESTS),
};

/// A configuration of `command` for what `select` names, on `target`.
pub(crate) fn new(name: &str, command: &str, select: &[String], target: Option<&str>) -> Configuration {
    let c = Configuration::new(name, &DBT).with("command", Value::Text(command.into()));
    let c = if select.is_empty() { c } else { c.with("select", Value::List(select.to_vec())) };
    match target { Some(target) => c.with("target", Value::Text(target.into())), None => c }
}

/// The build of the whole project in `dir`, on the target it has when none is asked for: said, so that it is seen.
fn whole(dir: &Path, env: &Env) -> Configuration {
    let profile = Profile::read(dir, &variables(env)).ok();
    new("dbt build", "build", &[], profile.as_ref().and_then(|p| p.default.as_deref()))
}

/// The targets of the profile of the project at `place`.
fn targets(place: &Place) -> Vec<String> {
    Profile::read(&place.cwd, &variables(&place.env)).map(|p| p.outputs.into_iter().map(|o| o.name).collect()).unwrap_or_default()
}

/// The variables a dbt started in `env` has.
pub(crate) fn variables(env: &Env) -> impl Fn(&str) -> Option<String> + use<'_> {
    |name| env.vars.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone()).or_else(|| std::env::var(name).ok())
}

/// The command without its own arguments.
fn words(c: &Configuration) -> Vec<String> {
    let mut out = vec![c.text("command").unwrap_or("build").to_owned()];
    for (option, all) in [("--select", c.list("select")), ("--exclude", c.list("exclude"))] {
        if !all.is_empty() { out.push(option.to_owned()); out.extend(all.iter().cloned()); }
    }
    if let Some(target) = c.text("target") { out.extend(["--target".to_owned(), target.to_owned()]); }
    out
}

/// The dbt of the project's own Python, else the one on the `PATH`, or where dbt's installer puts it.
pub(crate) fn program(env: &Env, path: Option<&std::ffi::OsStr>) -> Result<PathBuf, String> {
    let name = if cfg!(windows) { "dbt.exe" } else { "dbt" };
    let own = env.own.as_ref().and_then(|own| own.as_ref().ok()).and_then(|own| own.program.parent()).map(|dir| dir.join(name)).filter(|p| p.is_file());
    let installed = || lenz_content::dirs::home().map(|home| PathBuf::from(home).join(".local/bin").join(name)).filter(|p| p.is_file());
    own.or_else(|| find_executable(Path::new(name), path.or_else(|| path_in(&env.vars)))).or_else(installed)
        .ok_or_else(|| "There is no dbt in the project's Python environment or on PATH. Install it there: python -m pip install dbt-duckdb (or dbt-postgres, dbt-redshift, …)".to_owned())
}

/// The version of the dbt at `program`, from the files beside it: it is not run.
fn version_of(program: &Path) -> Option<String> {
    let program = std::fs::canonicalize(program).ok()?;
    let env = program.parent()?.parent()?;
    let mut places = vec![env.join("Lib/site-packages")];
    places.extend(std::fs::read_dir(env.join("lib")).into_iter().flatten().flatten().map(|e| e.path().join("site-packages")));
    let installed = places.iter().flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten()).filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        let name = name.strip_suffix(".dist-info")?;
        ["dbt-", "dbt_core-"].iter().find_map(|p| name.strip_prefix(p)).map(str::to_owned)
    });
    // dbt 2 alone is a program and no Python script.
    installed.max().or_else(|| {
        let mut first = [0u8; 2];
        std::io::Read::read_exact(&mut std::fs::File::open(&program).ok()?, &mut first).ok()?;
        (&first != b"#!").then(|| "2".to_owned())
    })
}

/// The dbt 2 that would run for a file in `root`: of the nearest Python environment from there up to `bound`, else of `path`.
pub(crate) fn second(root: &Path, bound: Option<&Path>, path: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    let name = if cfg!(windows) { "Scripts/dbt.exe" } else { "bin/dbt" };
    let own = root.ancestors().take_while(|d| *d == root || bound.is_some_and(|b| d.starts_with(b))).flat_map(|d| [".venv", "venv", "env"].map(|e| d.join(e).join(name))).find(|p| p.is_file());
    let program = match own { Some(own) => own, None => program(&Env::default(), path).ok()? };
    version_of(&program).filter(|v| v.split('.').next().and_then(|n| n.parse::<u32>().ok()).is_some_and(|n| n >= 2)).map(|_| program)
}

/// The dbt project that holds `file`, looked for up to `bound`.
pub(crate) fn root_of(file: &Path, bound: Option<&Path>) -> Option<PathBuf> {
    // An installed package's file is the project's that installed it.
    file.ancestors().skip(1).take_while(|d| bound.is_some_and(|b| d.starts_with(b))).filter(|d| d.join(PROJECT_FILE).is_file()).find(|d| !d.components().any(|c| c.as_os_str() == "dbt_packages")).map(Path::to_owned)
}

static TESTS: Tests = Tests {
    file: |rel| rel.rsplit_once('.').is_some_and(|(_, e)| matches!(e, "sql" | "yml" | "yaml" | "csv")),
    // What of a folder dbt runs is asked for by dbt's own names.
    left_out: |_| true,
    home: |file, stop| file.ancestors().skip(1).take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| d.join(PROJECT_FILE).is_file()).or(stop).or(file.parent()).unwrap_or(file).to_path_buf(),
    select: |_, test| Some(Selector::Method(selector(&test.item.name))),
    named: |name| Some(Selector::Method(selector(name))),
    // Every run is a configuration, which says its target.
    plan: |_, _, _| Err("Run it from dbt Actions…, which shows the target".into()),
    covers: |_| None,
    within: |name, of| crate::dbt::items::within(name, of),
    exact: true,
    report,
    starts: None,
};

/// Options that say where dbt's log goes, or what it is like.
const LOGS: &[&str] = &["--log-path", "--log-format-file", "--log-level-file"];

fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    let text = |a: &OsString| a.to_string_lossy().into_owned();
    if let Some(own) = plan.args.iter().map(text).find(|a| LOGS.iter().any(|l| a == l || a.strip_prefix(l).is_some_and(|rest| rest.starts_with('=')))) { return Err(format!("its arguments say where dbt's log goes ({own})")) }
    let logs = report.file.with_extension("dbt");
    let _ = std::fs::remove_dir_all(&logs);
    std::fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
    let more: [OsString; 6] = ["--log-format-file".into(), "json".into(), "--log-level-file".into(), "info".into(), "--log-path".into(), logs.clone().into()];
    // After the command's own options, which come first.
    plan.args.extend(more);
    let env: Vec<(String, String)> = plan.env.iter().map(|(k, v)| (text(k), text(v))).collect();
    let args: Vec<String> = plan.args.iter().map(text).collect();
    let target = dbt::target_folder(&plan.cwd, &args, &variables(&Env { vars: env, ..Env::default() }));
    plan.tap = Some(Tap::Dbt(DbtTap { file: report.file.clone(), log: logs.join("dbt.log"), home: plan.cwd.clone(), target }));
    Ok(())
}

/// Whether configurations of `kind` are of this group.
pub(crate) fn is(kind: Kind) -> bool { kind == &DBT }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_config::{self, Found, javascript::fixture::{programs, put}, plan as planned};

    fn strings(plan: &Plan) -> Vec<String> { plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect() }

    fn words_of(text: &str) -> Vec<String> { text.split(' ').map(str::to_owned).collect() }

    #[test]
    fn dbt_runs_the_projects_own_program_with_its_selection_and_target() {
        let d = tempfile::tempdir().unwrap();
        let tools = programs(&["dbt"]);
        put(d.path(), "shop/dbt_project.yml", "name: shop\n");
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
        let c = Configuration::new("Nightly", &DBT).with("command", Value::Text("build".into())).with("select", Value::List(words_of("stg_orders+ tag:nightly"))).with("exclude", Value::List(words_of("tag:slow"))).with("target", Value::Text("dev".into()));
        let c = Configuration { cwd: Some("shop".into()), args: vec!["--full-refresh".into()], ..c };
        assert_eq!((DBT.line)(&c), "dbt build --select stg_orders+ tag:nightly --exclude tag:slow --target dev");
        let mut plan = planned(&c, d.path(), &env, Path::new("")).unwrap();
        assert_eq!((PathBuf::from(&plan.program), plan.cwd.clone()), (tools.path().join("dbt"), d.path().join("shop")));
        assert_eq!(strings(&plan), words_of("build --select stg_orders+ tag:nightly --exclude tag:slow --target dev --full-refresh"));
        // The one beside the project's Python counts first.
        let own = Env { own: Some(Ok(run_config::Own { program: d.path().join(".venv/bin/python"), shown: ".venv/bin/python".into() })), ..env.clone() };
        assert_eq!(PathBuf::from(planned(&c, d.path(), &own, Path::new("")).unwrap().program), tools.path().join("dbt"), "an environment without dbt");
        put(d.path(), ".venv/bin/dbt", "");
        let plan_own = planned(&c, d.path(), &own, Path::new("")).unwrap();
        assert_eq!((PathBuf::from(plan_own.program), plan_own.from), (d.path().join(".venv/bin/dbt"), Some("dbt: .venv/bin/dbt".into())));
        // Its results come from a log of the run's own.
        let to = Report { cache: PathBuf::new(), file: d.path().join("runs/run-1.jsonl") };
        report(&mut plan, &to).unwrap();
        assert_eq!(strings(&plan).split_off(9), ["--log-format-file", "json", "--log-level-file", "info", "--log-path", d.path().join("runs/run-1.dbt").to_str().unwrap()]);
        assert_eq!(plan.tap, Some(Tap::Dbt(DbtTap { file: to.file.clone(), log: d.path().join("runs/run-1.dbt/dbt.log"), home: d.path().join("shop"), target: d.path().join("shop/target") })));
        for own in ["--log-path", "--log-format-file=text"] {
            let mut plan = planned(&Configuration { args: vec![own.into()], ..c.clone() }, d.path(), &env, Path::new("")).unwrap();
            assert_eq!(report(&mut plan, &to), Err(format!("its arguments say where dbt's log goes ({own})")));
        }
        assert!(planned(&Configuration { cwd: None, ..c }, d.path(), &env, Path::new("")).unwrap_err().contains("there is no dbt_project.yml"));
    }

    #[test]
    fn a_project_offers_a_build_and_says_why_it_is_not_debugged() {
        let d = tempfile::tempdir().unwrap();
        put(d.path(), "dbt_project.yml", "name: shop\n");
        let found = run_config::find(d.path(), ["dbt_project.yml"], &crate::semantics::provider::Settings::default());
        assert_eq!(found.configurations.iter().map(|c| (c.name.as_str(), c.kind.id)).collect::<Vec<_>>(), [("dbt build", "dbt")]);
        assert_eq!(run_config::for_kind(&DBT, &Found::default()).err(), Some(NO_DEBUGGER));
    }
}
