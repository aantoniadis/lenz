//! What the command of a test runner begins with: the user may have it begin otherwise (`uv run pytest`), and what Lenz adds
//! to it stays as it is.

use std::{ffi::OsString, path::Path};

use super::{Kind, frameworks::group_of, split_args};
use crate::{semantics::provider::{Settings, find_executable}, test_run::Plan};

/// The beginning of a runner's command.
pub struct Starts {
    /// The field's name.
    pub row: &'static str,
    /// The beginning by itself for the project in a folder of the opened one, as it is typed; `None` where it has none.
    pub shown: fn(&Path, &Path) -> Option<String>,
    /// Whether a bare name means first what stands beside the program it replaces.
    pub beside: bool,
}

/// What the user has the command of `kind`'s tests begin with in the folder `dir`, and the folder that was said for.
pub fn beginning<'a>(kind: Kind, dir: &Path, settings: &'a Settings) -> Option<(&'static Starts, &'a Path, &'a str)> {
    let starts = kind.tests?.starts.as_ref()?;
    let (of, text) = settings.starts_with(group_of(kind)?.environment?.key, kind.id, dir)?;
    Some((starts, of, text))
}

/// Puts `text`, typed for the folder `of`, in place of the beginning of `plan`; a plan without one stays as it is.
pub fn begin_with(plan: &mut Plan, starts: &Starts, of: &Path, text: &str) -> Result<(), String> {
    let Some(start) = plan.start else { return Ok(()) };
    let mut words = split_args(text).map_err(|why| format!("Starts with: {why}"))?.into_iter();
    let first = words.next().filter(|w| !w.is_empty()).ok_or("Starts with: it names no program")?;
    let program = if first.contains(std::path::is_separator) {
        let file = super::normal(&of.join(&first));
        if !file.is_file() { return Err(format!("Starts with: {} does not exist", file.display())) }
        file
    } else {
        let beside = Path::new(&plan.program).parent().filter(|dir| starts.beside && dir.is_absolute()).map(|dir| dir.join(&first)).filter(|p| p.is_file());
        let path = plan.env.iter().rev().find(|(name, _)| name == "PATH").map(|(_, v)| v.as_os_str());
        beside.or_else(|| find_executable(Path::new(&first), path)).ok_or_else(|| format!("Starts with: there is no {first} on the PATH"))?
    };
    let words: Vec<OsString> = words.map(OsString::from).collect();
    plan.program = program.into();
    // What is of the replaced interpreter goes with it; what follows the beginning keeps its place.
    plan.own = plan.own.checked_sub(start).map_or(0, |after| words.len() + after);
    plan.start = Some(words.len());
    plan.args.splice(..start.min(plan.args.len()), words);
    plan.from = Some(text.to_owned());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Configuration, Env, Kind, go, javascript, plan as planned, python, ruby, rust};
    use crate::test_run::{Report, Selector, Target};
    use crate::run_config::javascript::fixture::{programs, put};

    /// A project of every runner's, and folders of programs: that of the project's Python, and the `PATH`.
    struct Shop { d: tempfile::TempDir, path: tempfile::TempDir }

    impl Shop {
        fn new() -> Self {
            let shop = Self { d: tempfile::tempdir().unwrap(), path: programs(&["uv", "pnpm", "tsx", "node", "bun", "go", "gotip", "cargo", "bundle", "rspec", "pytest", "python", "vitest", "make", "blood"]) };
            for (file, text) in [("tests/test_a.py", ""), ("manage.py", ""), ("a.test.ts", ""), ("package.json", "{}"), ("go.mod", "module shop\n"), ("a_test.go", "package shop\nfunc TestA(t *testing.T) {}\n"),
                ("Cargo.toml", "[package]\nname = \"shop\"\n"), ("src/lib.rs", "#[test]\nfn adds() {}\n"), ("spec/a_spec.rb", ""), ("test/a_test.rb", ""), ("Gemfile", ""), ("api/a.test.ts", "")] { put(shop.d.path(), file, text) }
            for program in ["bin/rails", "bin/test", ".venv/bin/python", ".venv/bin/pytest", "node_modules/.bin/vitest", "node_modules/.bin/jest"] { shop.program(program) }
            shop
        }

        fn program(&self, file: &str) {
            use std::os::unix::fs::PermissionsExt;
            put(self.d.path(), file, "#!/bin/sh\n");
            std::fs::set_permissions(self.d.path().join(file), std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn env(&self, kind: Kind) -> Env {
            let python = [&python::PYTEST as Kind, &python::UNITTEST, &python::DJANGO_TEST].contains(&kind);
            let vars = vec![("PATH".into(), self.path.path().to_string_lossy().into_owned())];
            if python { Env { vars, ..python::tests::own(&self.d.path().join(".venv/bin/python").to_string_lossy()) } } else { Env { vars, ..Env::default() } }
        }

        /// The run of one test in `file` as its button starts it.
        fn button(&self, kind: Kind, file: &str) -> Plan {
            let target = Target { line: Some(1), selector: Some(Selector::Method(if kind == &go::GO_TEST { "TestA" } else { "adds" }.into())), ..Target::whole(self.d.path().join(file), kind) };
            (kind.tests.unwrap().plan)(&[target], self.d.path(), &self.env(kind)).unwrap()
        }

        fn configured(&self, kind: Kind, fields: &[(&'static str, crate::run_config::Value)]) -> Plan {
            let c = fields.iter().fold(Configuration::new("x", kind), |c, (k, v)| c.with(k, v.clone()));
            planned(&c, self.d.path(), &self.env(kind), Path::new("")).unwrap()
        }

        /// The command, with the paths of the project and of the `PATH` left out.
        fn words(&self, plan: &Plan) -> String {
            let text = std::iter::once(&plan.program).chain(&plan.args).map(|a| a.to_string_lossy().into_owned()).collect::<Vec<_>>().join(" ");
            text.replace(&format!("{}/", self.d.path().display()), "").replace(&format!("{}/", self.path.path().display()), "PATH/")
        }

        fn with(&self, text: &str, mut plan: Plan, kind: Kind) -> String {
            begin_with(&mut plan, kind.tests.unwrap().starts.as_ref().unwrap(), self.d.path(), text).unwrap();
            assert_eq!(plan.from.as_deref(), Some(text));
            self.words(&plan)
        }
    }

    /// Every runner whose command has a beginning, with a file of its tests and the beginning.
    const ALL: [(Kind, &str, &str); 12] = [(&ruby::RSPEC, "spec/a_spec.rb", "bundle exec rspec"), (&ruby::MINITEST, "test/a_test.rb", "bin/rails test"), (&go::GO_TEST, "a_test.go", "go test"),
        (&python::PYTEST, "tests/test_a.py", "python -m pytest"), (&python::UNITTEST, "tests/test_a.py", "python -m unittest"), (&python::DJANGO_TEST, "tests/test_a.py", "python manage.py test"),
        (&javascript::tests::VITEST, "a.test.ts", "vitest"), (&javascript::tests::JEST, "a.test.ts", "jest"), (&javascript::tests::NODE_TEST, "a.test.ts", "node --test"), (&javascript::tests::BUN_TEST, "a.test.ts", "bun test"),
        (&rust::tests::CARGO_TEST, "src/lib.rs", "cargo test"), (&crate::run_config::blood::BLOOD_TEST, "a.blood", "blood test")];

    #[test]
    fn another_beginning_keeps_what_lenz_adds() {
        let shop = Shop::new();
        let now = |kind: Kind, text: &str| { let (_, file, _) = ALL.iter().find(|(k, ..)| *k == kind).unwrap(); shop.with(text, shop.button(kind, file), kind) };
        assert_eq!(now(&python::PYTEST, "uv run pytest"), "PATH/uv run pytest tests/test_a.py::adds");
        assert_eq!(now(&python::UNITTEST, "uv run python -m unittest"), "PATH/uv run python -m unittest test_a.adds");
        assert_eq!(now(&python::DJANGO_TEST, "uv run manage.py test --keepdb"), "PATH/uv run manage.py test --keepdb test_a.adds");
        assert_eq!(now(&javascript::tests::VITEST, "pnpm vitest"), "PATH/pnpm vitest run a.test.ts -t ^ ?adds$");
        assert_eq!(now(&javascript::tests::JEST, "pnpm exec jest"), "PATH/pnpm exec jest --runTestsByPath a.test.ts -t ^ ?adds$");
        assert_eq!(now(&javascript::tests::NODE_TEST, "tsx --test"), "PATH/tsx --test --test-name-pattern=^ ?adds$ ./a.test.ts");
        assert_eq!(now(&javascript::tests::BUN_TEST, "bun --smol test"), "PATH/bun --smol test ./a.test.ts -t ^ ?adds$");
        assert_eq!(now(&go::GO_TEST, "gotip test -race"), "PATH/gotip test -race -v=test2json -count=1 -run ^adds$ .".replace("adds", "TestA"));
        assert_eq!(now(&rust::tests::CARGO_TEST, "cargo +nightly test --release"), "PATH/cargo +nightly test --release -p shop --lib --no-fail-fast -- --exact adds");
        assert_eq!(now(&ruby::RSPEC, "bin/test --format doc"), "bin/test --format doc spec/a_spec.rb:1");
        assert_eq!(now(&ruby::MINITEST, "bundle exec rails test"), "PATH/bundle exec rails test test/a_test.rb:1");
        // A configuration's, and the options it gives Python go with Python.
        let list = |words: &[&str]| crate::run_config::Value::List(words.iter().map(|w| (*w).to_owned()).collect());
        let pytest = shop.configured(&python::PYTEST, &[("python_args", list(&["-X", "dev"]))]);
        assert_eq!((shop.words(&pytest), pytest.own, pytest.start), (".venv/bin/python -X dev -m pytest".into(), 2, Some(4)));
        assert_eq!(shop.with("uv run pytest", pytest, &python::PYTEST), "PATH/uv run pytest");
    }

    #[test]
    fn a_path_is_read_from_the_folder_it_was_typed_for() {
        let shop = Shop::new();
        let inner = Plan { cwd: shop.d.path().join("api"), ..shop.button(&javascript::tests::VITEST, "api/a.test.ts") };
        assert_eq!(shop.with("bin/test", inner.clone(), &javascript::tests::VITEST), "bin/test run api/a.test.ts -t ^ ?adds$");
        assert_eq!(shop.with("./bin/test", inner, &javascript::tests::VITEST), "bin/test run api/a.test.ts -t ^ ?adds$");
    }

    #[test]
    fn a_bare_name_is_first_the_one_beside_the_replaced_program() {
        let shop = Shop::new();
        assert_eq!(shop.with("pytest", shop.button(&python::PYTEST, "tests/test_a.py"), &python::PYTEST), ".venv/bin/pytest tests/test_a.py::adds");
        assert_eq!(shop.with("vitest", shop.button(&javascript::tests::VITEST, "a.test.ts"), &javascript::tests::VITEST), "node_modules/.bin/vitest run a.test.ts -t ^ ?adds$");
        // Beside Rails' own is the project's `bin`, which nobody means by a bare name.
        shop.program("bin/make");
        assert_eq!(shop.with("make test", shop.button(&ruby::MINITEST, "test/a_test.rb"), &ruby::MINITEST), "PATH/make test test/a_test.rb:1");
    }

    #[test]
    fn a_beginning_that_cannot_run_says_why() {
        let shop = Shop::new();
        let mut plan = shop.button(&python::PYTEST, "tests/test_a.py");
        let before = plan.clone();
        let mut why = |text: &str| begin_with(&mut plan, python::PYTEST.tests.unwrap().starts.as_ref().unwrap(), shop.d.path(), text).unwrap_err();
        assert_eq!(why("uvx pytest"), "Starts with: there is no uvx on the PATH");
        assert_eq!(why("bin/tests"), format!("Starts with: {}/bin/tests does not exist", shop.d.path().display()));
        assert_eq!(why("uv run 'pytest"), "Starts with: A quote is not closed");
        assert_eq!(why("''"), "Starts with: it names no program");
        assert_eq!(plan, before);
    }

    #[test]
    fn results_are_asked_for_behind_any_beginning() {
        let shop = Shop::new();
        let to = Report { cache: shop.d.path().join("cache"), file: shop.d.path().join("run.jsonl") };
        let run = |kind: Kind, file: &str, text: &str| {
            let mut plan = shop.button(kind, file);
            let tests = kind.tests.unwrap();
            begin_with(&mut plan, tests.starts.as_ref().unwrap(), shop.d.path(), text).unwrap();
            (tests.report)(&mut plan, &to).unwrap();
            plan.args.iter().map(|a| a.to_string_lossy().split_once("reporter").map_or_else(|| a.to_string_lossy().into_owned(), |(before, _)| format!("{before}reporter"))).collect::<Vec<_>>()
        };
        assert_eq!(run(&javascript::tests::NODE_TEST, "a.test.ts", "pnpm exec tsx --test"), ["exec", "tsx", "--test", "--test-name-pattern=^ ?adds$", "--test-reporter", "--test-reporter", "--test-reporter", "--test-reporter", "--enable-source-maps", "./a.test.ts"]);
        assert_eq!(run(&javascript::tests::VITEST, "a.test.ts", "pnpm vitest"), ["vitest", "run", "a.test.ts", "-t", "^ ?adds$", "--reporter", "--includeTaskLocation", "--reporter"]);
        assert_eq!(run(&javascript::tests::JEST, "a.test.ts", "pnpm jest")[3..], ["-t", "^ ?adds$", "--reporter", "--testLocationInResults", "--reporter"].map(str::to_owned)[..]);
        assert_eq!(run(&javascript::tests::BUN_TEST, "a.test.ts", "bun --smol test")[2..], ["./a.test.ts", "-t", "^ ?adds$", "--reporter", "--reporter"].map(str::to_owned)[..]);
        // Python's own options went with Python.
        let list = |words: &[&str]| crate::run_config::Value::List(words.iter().map(|w| (*w).to_owned()).collect());
        for kind in [&python::PYTEST as Kind, &python::UNITTEST] {
            let mut plan = shop.configured(kind, &[("python_args", list(&["-E"]))]);
            let tests = kind.tests.unwrap();
            assert!((tests.report)(&mut plan.clone(), &to).is_err());
            begin_with(&mut plan, tests.starts.as_ref().unwrap(), shop.d.path(), "uv run -E pytest").unwrap();
            assert_eq!((tests.report)(&mut plan, &to), Ok(()));
        }
    }

    #[test]
    fn cargo_with_a_toolchain_is_still_a_test_run() {
        let shop = Shop::new();
        put(shop.d.path(), "tests/more.rs", "#[test]\nfn more() {}\n");
        for text in ["cargo test", "cargo +nightly test --release"] {
            let mut plan = shop.configured(&rust::tests::CARGO_TEST, &[]);
            begin_with(&mut plan, rust::tests::CARGO_TEST.tests.unwrap().starts.as_ref().unwrap(), shop.d.path(), text).unwrap();
            assert_eq!(rust::tests::tested(&plan).unwrap().1.len(), 2, "{text}");
            assert_eq!(rust::debug::one_program(&plan), Err("Several test programs would run: choose one as Target to debug it".into()), "{text}");
        }
        // `cargo run -- test` is none.
        assert_eq!(rust::debug::one_program(&shop.configured(&rust::CARGO, &[])), Ok(()));
    }

    #[test]
    fn every_runner_shows_the_beginning_that_it_runs() {
        let shop = Shop::new();
        for (kind, file, beginning) in ALL {
            let starts = kind.tests.unwrap().starts.as_ref().unwrap();
            assert_eq!((starts.shown)(shop.d.path(), shop.d.path()).as_deref(), Some(beginning));
            for plan in [shop.button(kind, file), shop.configured(kind, &[])] {
                assert!(plan.start.is_some(), "{}", kind.id);
                let mut same = plan.clone();
                begin_with(&mut same, starts, shop.d.path(), beginning).unwrap();
                // A program known by its name alone is now known by its path.
                let name = |p: &Plan| Path::new(&p.program).file_name().unwrap().to_owned();
                assert_eq!((name(&same), &same.args, same.start), (name(&plan), &plan.args, plan.start), "{}", kind.id);
            }
        }
        let runners: Vec<&str> = crate::run_config::frameworks().filter(|k| k.tests.is_some_and(|t| t.starts.is_some())).map(|k| k.id).collect();
        assert_eq!(runners.len(), ALL.len());
        // Outside its kind of project there is none.
        let plain = tempfile::tempdir().unwrap();
        for kind in [&ruby::RSPEC as Kind, &ruby::MINITEST, &python::DJANGO_TEST] { assert_eq!((kind.tests.unwrap().starts.as_ref().unwrap().shown)(plain.path(), plain.path()), None, "{}", kind.id) }
    }
}
