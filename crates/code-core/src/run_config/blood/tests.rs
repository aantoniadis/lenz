//! Blood's tests: what `blood test` runs, and the command that runs some of them.

use std::{ffi::OsString, path::Path};

use lenz_content::highlight::{Language, TestItem, Want, parse_with};

use super::{BLOOD_ARGS, GROUP, PACKAGE, WORKSPACE, blood, blood_of, holds, text, words};
use crate::{run_config::{Starts, Configuration, Env, Here, Tests, quote_arg, frameworks::{CWD, ENV, Field, Framework, Icon, Input, NAME, Part, args}}, test_report::{BloodTap, Tap}, test_run::{Plan, Report, Selector, Target}};

pub static BLOOD_TEST: Framework = Framework {
    id: "blood-test",
    label: "blood test",
    heading: "blood test",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("target", "File or folder", "everything when empty", Input::Path, Part::What), Field::new("test", "Test name", "adds prices, or a part of names", Input::Text, Part::What),
        args("Test arguments"), ENV, BLOOD_ARGS, CWD],
    line: |c| format!("blood{}", words(&test_args(c))),
    plan: |c, place| Ok(Plan { start: Some(1), ..place.starts(c, blood_of(c, place)?.into(), test_args(c).into_iter().map(OsString::from).collect()) }),
    tests: Some(&TESTS),
};

fn test_args(c: &Configuration) -> Vec<String> {
    let name = c.text("test").into_iter().flat_map(|name| ["-k", name]);
    std::iter::once("test").chain(c.list("blood_args").iter().map(String::as_str)).chain(c.text("target")).chain(name).map(str::to_owned).collect()
}

static TESTS: Tests = Tests {
    file: |rel| rel.ends_with(".blood"),
    // `blood test` takes neither.
    left_out: |rel| [PACKAGE, WORKSPACE].contains(&rel.rsplit('/').next().unwrap_or(rel)),
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        own.ancestors().take_while(|d| stop.is_none_or(|s| d.starts_with(s))).find(|d| holds(d)).unwrap_or(own).to_path_buf()
    },
    select: |_, test| Some(Selector::Method(test.item.name.clone())),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    // A part of names does not say in which files.
    covers: |c| c.text("test").is_none().then(|| (c.text("target").unwrap_or(".").to_owned(), true, None)),
    within: |name, of| name == of,
    exact: true,
    report,
    starts: Some(Starts { row: "blood test starts with", shown: |_, _| Some("blood test".to_owned()), beside: false }),
};

/// The tests in the Blood file `file`.
pub(crate) fn tests_in(text: String) -> Vec<TestItem> {
    parse_with(Language::Blood, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).map(|t| t.items).unwrap_or_default()
}

/// Whether the Blood file `file` has a test, or a mistake that may hide one.
fn may_hold_tests(file: &Path) -> bool {
    let text = text(file);
    (text.contains("test") || text.contains("prop")) && parse_with(Language::Blood, text.into(), Want { tests: true, ..Want::default() }, || true).and_then(|s| s.tests).is_some_and(|t| t.syntax_errors || !t.items.is_empty())
}

/// What Create Test adds to a file: the caret goes where the test's name is written.
pub(super) static ITEM: Here = Here {
    refusal: |file, _| file.file_name().is_some_and(|n| n == PACKAGE || n == WORKSPACE).then_some("Tests stand in the package's sources, not in this file"),
    name: "a test", text: "test \"\" {\n}\n", caret: 6,
};

/// The command that runs `targets`, tests of the package in `home`.
fn test_plan(targets: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let mut files: Vec<OsString> = Vec::new();
    // One that holds no test fails there: of several, those are left out.
    let several = targets.len() > 1;
    for t in targets.iter().filter(|t| !several || t.selector.is_some() || may_hold_tests(&t.file)) {
        let file = t.file.strip_prefix(home).unwrap_or(&t.file).as_os_str();
        if !files.iter().any(|f| f == file) { files.push(file.to_owned()) }
    }
    if files.is_empty() { return Err("These files hold no tests".into()) }
    let single = |t: &Target| match &t.selector { Some(Selector::Method(name)) => Some(name.clone()), _ => None };
    let mut names: Vec<String> = targets.iter().filter_map(single).collect();
    // Beside single tests, a whole file's are named one by one.
    if !names.is_empty() { names.extend(targets.iter().filter(|t| single(t).is_none()).flat_map(|t| tests_in(text(&t.file))).map(|t| t.name)) }
    let mut args: Vec<OsString> = vec!["test".into()];
    args.extend(files.iter().cloned());
    for name in &names { args.extend(["-k".into(), name.into()]) }
    if !names.is_empty() { args.push("--exact".into()) }
    let what = match (targets, files.as_slice()) {
        ([t], [file]) => single(t).unwrap_or_else(|| file.to_string_lossy().into_owned()),
        (_, [file]) if names.is_empty() => file.to_string_lossy().into_owned(),
        _ if names.is_empty() => format!("{} files", files.len()),
        _ => format!("{} tests", names.len()),
    };
    let label = format!("{}: {what}", BLOOD_TEST.label);
    Ok(Plan { cwd: home.to_path_buf(), program: blood(&env.vars)?.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label, from: GROUP.from(env), tap: None, build: None, start: Some(1), own: 0, jvm: None, debugged: Vec::new(),
        imports: Vec::new(), under: None })
}

/// Blood tells all results as JSON when the run is over, in place of its own words: these are asked for afterwards.
fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    if cfg!(windows) { return Err("on Windows Lenz does not read the results of blood test".into()) }
    let word = |a: &OsString| a.to_str().map(quote_arg).ok_or("the command has a name that is not text");
    let program = word(&plan.program)?;
    let all = plan.args.iter().map(word).collect::<Result<Vec<_>, _>>()?;
    let json = report.file.with_extension("json");
    let to = json.to_str().map(quote_arg).ok_or("the folder for results has a name that is not text")?;
    let begin = all.get(..plan.start.unwrap_or(1)).unwrap_or_default().join(" ");
    let files = plan.args.iter().map(Path::new).filter(|a| a.extension().is_some_and(|e| e == "blood")).map(|a| plan.cwd.join(a)).collect();
    // A run that wrote nothing is not the last one that Blood remembers.
    let script = format!("echo 'Blood shows the results when all tests have run.'\n{program} {} --json > {to}\ns=$?\n[ -s {to} ] && {program} {begin} --last\nexit $s", all.join(" "));
    plan.program = "/bin/sh".into();
    plan.args = vec!["-c".into(), script.into()];
    plan.tap = Some(Tap::Blood(BloodTap { file: report.file.clone(), json, cwd: plan.cwd.clone(), files }));
    Ok(())
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::{programs, put};

    fn whole(root: &Path, file: &str) -> Target { Target::whole(root.join(file), &BLOOD_TEST) }

    fn one(root: &Path, file: &str, name: &str) -> Target { Target { line: Some(4), selector: Some(Selector::Method(name.into())), ..whole(root, file) } }

    #[test]
    fn a_name_picks_exactly_its_test() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["blood"]));
        let root = d.path();
        put(root, "workspace.blood", "");
        put(root, "app/package.blood", "");
        for file in ["app/a.blood", "app/b.blood"] { put(root, file, "test \"x\" {}\n") }
        put(root, "app/none.blood", "// A test is elsewhere\nfn a() {}\n");
        put(root, "app/src/cart.blood", "namespace app.cart\n\ntest \"adds\" {}\ntest \"takes \\\"one\\\"\" {}\n");
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
        let args = |targets: &[Target]| {
            let home = (TESTS.home)(&targets[0].file, Some(root));
            let plan = test_plan(targets, &home, &env).unwrap();
            (home.strip_prefix(root).unwrap().to_str().unwrap().to_owned(), plan.args.iter().map(|a| a.to_str().unwrap().to_owned()).collect::<Vec<_>>().join("|"), plan.label)
        };
        let is = |home: &str, args: &str, label: &str| (home.to_owned(), args.to_owned(), format!("blood test: {label}"));
        assert_eq!(args(&[whole(root, "app/src/cart.blood")]), is("app", "test|src/cart.blood", "src/cart.blood"));
        assert_eq!(args(&[one(root, "app/src/cart.blood", "app.cart.adds")]), is("app", "test|src/cart.blood|-k|app.cart.adds|--exact", "app.cart.adds"));
        assert_eq!(args(&[whole(root, "app/a.blood"), whole(root, "app/b.blood")]), is("app", "test|a.blood|b.blood", "2 files"));
        assert_eq!(args(&[whole(root, "app/a.blood"), whole(root, "app/none.blood")]), is("app", "test|a.blood", "a.blood"));
        assert_eq!(args(&[whole(root, "app/none.blood")]), is("app", "test|none.blood", "none.blood"), "the one that was asked for");
        assert_eq!(test_plan(&[whole(root, "app/none.blood"), whole(root, "app/gone.blood")], root, &env).unwrap_err(), "These files hold no tests");
        for (path, out) in [("app/package.blood", true), ("package.blood", true), ("workspace.blood", true), ("app/a.blood", false), ("app/my_package.blood", false)] { assert_eq!((TESTS.left_out)(path), out, "{path}") }
        assert_eq!(args(&[one(root, "app/a.blood", "app.x"), whole(root, "app/src/cart.blood")]), is("app", "test|a.blood|src/cart.blood|-k|app.x|-k|app.cart.adds|-k|app.cart.takes \"one\"|--exact", "3 tests"));
        assert_eq!(args(&[whole(root, "b.blood")]), is("", "test|b.blood", "b.blood"));
    }

    #[cfg(unix)]
    #[test]
    fn the_run_keeps_the_results_and_then_says_them() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        put(root, "bin/it's blood", "#!/bin/sh\nfor a in \"$@\"; do echo \"[$a]\" >> \"$0.args\"; done\ncase $* in *--last*) echo 'FAIL one';; *none*) exit 2;; *) echo '{\"choices\":[]}'; exit 1;; esac\n");
        let program = root.join("bin/it's blood");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let file = root.join("the report.jsonl");
        let run = |args: &[&str]| {
            let mut plan = Plan { program: program.clone().into(), args: args.iter().map(OsString::from).collect(), ..plan_of(root) };
            report(&mut plan, &Report { cache: root.join("cache"), file: file.clone() }).unwrap();
            let Some(Tap::Blood(tap)) = &plan.tap else { panic!("{:?}", plan.tap) };
            assert_eq!((&tap.json, &tap.cwd), (&root.join("the report.json"), &root.to_path_buf()));
            let out = std::process::Command::new(&plan.program).args(&plan.args).current_dir(root).output().unwrap();
            (out.status.code(), String::from_utf8(out.stdout).unwrap(), std::fs::read_to_string(&tap.json).unwrap(), tap.files.clone())
        };
        assert_eq!(run(&["test", "a.blood", "-k", "it's $HOME"]), (Some(1), "Blood shows the results when all tests have run.\nFAIL one\n".into(), "{\"choices\":[]}\n".into(), vec![root.join("a.blood")]));
        assert_eq!(std::fs::read_to_string(root.join("bin/it's blood.args")).unwrap(), "[test]\n[a.blood]\n[-k]\n[it's $HOME]\n[--json]\n[test]\n[--last]\n");
        assert_eq!(run(&["test", "none"]), (Some(2), "Blood shows the results when all tests have run.\n".into(), String::new(), vec![]), "an older run is not shown for it");
    }

    fn plan_of(cwd: &Path) -> Plan {
        Plan { cwd: cwd.to_path_buf(), program: OsString::new(), args: Vec::new(), env: Vec::new(), label: String::new(), from: None, tap: None, build: None, start: Some(1), own: 0, jvm: None, debugged: Vec::new(), imports: Vec::new(), under: None }
    }
}
