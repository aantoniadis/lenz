//! Rattle's tests: what `bazel test` runs, and the command that runs those of a file. A `rattle_test` runs all the tests of
//! its crate: it takes no name of one.

use std::{ffi::OsString, path::Path};

use super::{NONE, TEST, bazel, bazel::{label, package, rules}, targets, words};
use crate::{run_config::{Configuration, Env, Tests, frameworks::{CWD, ENV, Field, Framework, Icon, Input, NAME, Part, args}}, test_report::{RattleTap, Tap}, test_run::{Plan, Report, Selector, Target}};

pub static RATTLE_TEST: Framework = Framework {
    id: "rattle-test",
    label: "Rattle tests",
    heading: "Rattle tests",
    icon: Icon::Tests,
    fields: &[NAME, Field::new("target", "Target", "//shop:shop_test, or everything when empty", Input::Choice { usual: &["//..."], more: |place| targets(&place.cwd, TEST) }, Part::What), args("Bazel options"), ENV, CWD],
    line: |c| format!("bazel{}", words(&test_args(c))),
    plan: |c, place| {
        let program = bazel(&c.env.iter().chain(&place.env.vars).cloned().collect::<Vec<_>>()).ok_or(NONE)?;
        Ok(place.starts(c, program.into(), test_args(c).into_iter().map(OsString::from).collect()))
    },
    tests: Some(&TESTS),
};

fn test_args(c: &Configuration) -> Vec<String> {
    ["test", c.text("target").unwrap_or("//...")].map(str::to_owned).to_vec()
}

static TESTS: Tests = Tests {
    file: |rel| rel.ends_with(".rt"),
    left_out: |_| false,
    home: |file, stop| {
        let own = file.parent().unwrap_or(file);
        package(own).map(|(dir, _)| dir).filter(|d| stop.is_none_or(|s| d.starts_with(s))).unwrap_or_else(|| own.to_path_buf())
    },
    select: |_, test| Some(Selector::Method(test.item.name.clone())),
    named: |name| Some(Selector::Method(name.to_owned())),
    plan: test_plan,
    // A target is no path.
    covers: |_| None,
    within: |name, of| name == of || name.strip_prefix(of).is_some_and(|rest| rest.starts_with("::")),
    exact: true,
    report,
    starts: None,
};

/// The command that runs the tests of the package in `home`, which `targets` are some of.
// shortcut: a package's every rattle_test runs, also one of another crate than the file's; choose by the crates' files when
// packages with several are usual.
fn test_plan(_: &[Target], home: &Path, env: &Env) -> Result<Plan, String> {
    let (dir, file) = package(home).ok_or("There is no BUILD.bazel for this file")?;
    let rules: Vec<_> = rules(&super::text(&file)).into_iter().filter(|r| r.kind == TEST).collect();
    if rules.is_empty() { return Err("The Bazel package of this file has no rattle_test".into()) }
    let labels = rules.iter().map(|r| label(&dir, &r.name)).collect::<Option<Vec<_>>>().ok_or("There is no MODULE.bazel above this file")?;
    let what = match labels.as_slice() { [one] => one.clone(), all => format!("{} targets", all.len()) };
    let args = std::iter::once("test".into()).chain(labels.into_iter().map(OsString::from)).collect();
    Ok(Plan { cwd: home.to_path_buf(), program: bazel(&env.vars).ok_or(NONE)?.into(), args, env: env.vars.iter().map(|(k, v)| (k.into(), v.into())).collect(), label: format!("{}: {what}", RATTLE_TEST.label), from: None, tap: None, build: None, start: None, own: 0, jvm: None, debugged: Vec::new(),
        imports: Vec::new(), under: None })
}

/// Has Bazel show what each target printed, which names its tests.
fn report(plan: &mut Plan, report: &Report) -> Result<(), String> {
    if !plan.args.iter().any(|a| a.to_string_lossy().starts_with("--test_output")) { plan.args.insert(1.min(plan.args.len()), "--test_output=all".into()) }
    plan.tap = Some(Tap::Rattle(RattleTap { file: report.file.clone(), cwd: plan.cwd.clone() }));
    Ok(())
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::run_config::javascript::fixture::{programs, put};

    #[test]
    fn a_files_tests_are_those_of_its_package() {
        let (d, tools) = (tempfile::tempdir().unwrap(), programs(&["bazel"]));
        let root = d.path();
        for (file, text) in [("MODULE.bazel", ""), ("cart/BUILD.bazel", "rattle_test(name = \"cart_test\", crate = \":cart\")\n"), ("lib/BUILD.bazel", "rattle_library(name = \"lib\")\n"),
            ("two/BUILD.bazel", "rattle_test(name = \"a_test\", crate = \":a\")\nrattle_test(name = \"b_test\", crate = \":b\")\n")] { put(root, file, text) }
        let env = Env { vars: vec![("PATH".into(), tools.path().to_string_lossy().into_owned())], ..Env::default() };
        let of = |file: &str, env: &Env| {
            let target = Target { line: Some(4), selector: Some(Selector::Method("tests::adds".into())), ..Target::whole(root.join(file), &RATTLE_TEST) };
            let home = (TESTS.home)(&target.file, Some(root));
            test_plan(&[target], &home, env)
        };
        let words = |plan: &Plan| plan.args.iter().map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
        let mut plan = of("cart/src/deep/total.rt", &env).unwrap();
        assert_eq!((words(&plan), plan.label.as_str(), &plan.cwd), ("test //cart:cart_test".into(), "Rattle tests: //cart:cart_test", &root.join("cart")));
        let to = Report { cache: "/c".into(), file: "/r".into() };
        report(&mut plan, &to).unwrap();
        assert_eq!(words(&plan), "test --test_output=all //cart:cart_test");
        report(&mut plan, &to).unwrap();
        assert_eq!(words(&plan), "test --test_output=all //cart:cart_test", "one that is there stays");
        let two = of("two/src/a.rt", &env).unwrap();
        assert_eq!((words(&two), two.label.as_str()), ("test //two:a_test //two:b_test".into(), "Rattle tests: 2 targets"));
        assert_eq!(of("lib/src/lib.rt", &env), Err("The Bazel package of this file has no rattle_test".into()));
        assert_eq!(of("a.rt", &env), Err("There is no BUILD.bazel for this file".into()));
        assert_eq!(of("cart/src/lib.rt", &Env { vars: vec![("PATH".into(), "/none".into())], ..Env::default() }), Err(NONE.into()));
        std::fs::remove_file(root.join("MODULE.bazel")).unwrap();
        assert_eq!(of("cart/src/lib.rt", &env), Err("There is no MODULE.bazel above this file".into()));
    }
}
