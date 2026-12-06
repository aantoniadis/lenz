//! The command that runs Ruby tests: which program, with which arguments and environment, in which folder. Pure
//! apart from checking which runner files a project has; the caller starts it in a terminal tab.
//!
//! RSpec and Rails' runner select tests by `path:line`; plain Minitest selects by method name, so its files are
//! loaded by a small `-e` loader and filtered with `--name`. The reporter is required through `RUBYOPT`, which every
//! runner's Ruby process reads, and writes to `LENZ_TEST_REPORT`.
//!
//! The run's Ruby is the one `providers.ruby-lsp` selects ([`crate::semantics::provider::ruby_provider_env`]): that environment
//! is laid over Lenz's own, `bundle`, `ruby` and `rspec` are looked up on its `PATH`, and a runner's
//! `#!/usr/bin/env ruby` finds the same Ruby. Without one, the run has Lenz's environment as it is.

use crate::test_items::Framework;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// One thing to run: a whole file, or a test in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// Absolute path of the test file.
    pub file: PathBuf,
    /// The test's first line (1-based, as runners count), or `None` for the whole file.
    pub line: Option<u32>,
    pub framework: Framework,
    /// What plain Minitest filters by: a unit test's method (`test_saves`), or a spec example's own description.
    pub selector: Option<Selector>,
    /// For a group, the first lines (1-based) of the tests it holds. Rails' runner selects a test by a line inside
    /// its own method, so a class's or `describe`'s line selects nothing; it gets these lines instead.
    pub lines: Vec<u32>,
}

impl Target {
    /// All of `file`'s tests.
    pub fn whole(file: PathBuf, framework: Framework) -> Target {
        Target { file, line: None, framework, selector: None, lines: Vec::new() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selector {
    /// `def test_saves` or Rails' `test "saves"` (as `test_saves`).
    Method(String),
    /// A Minitest spec `it "saves"`: its method is `test_0001_saves`.
    Example(String),
    /// Every test of a test class or `describe` block (`Calc::Adding` for nested `describe`s).
    Class(String),
}

/// A run, ready to start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub cwd: PathBuf,
    pub program: OsString,
    pub args: Vec<OsString>,
    pub env: Vec<(OsString, OsString)>,
    /// What runs, for the terminal tab and status: `RSpec: spec/post_spec.rb:12`.
    pub label: String,
    /// The `ruby` the provider's environment selects, when it sets a `PATH` holding one: said when the run starts.
    pub ruby: Option<PathBuf>,
}

/// What a Ruby project has for running tests, read from disk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Runners {
    pub root: PathBuf,
    pub gemfile: bool,
    pub bin_rspec: bool,
    pub bin_rails: bool,
}

impl Runners {
    /// The project a test file belongs to: the nearest folder above it holding a `Gemfile` (not above `stop`, the
    /// open folder), else the folder holding its `spec`/`test` folder, else its own folder.
    pub fn of(file: &Path, stop: Option<&Path>) -> Runners {
        let within = |dir: &Path| stop.is_none_or(|s| dir.starts_with(s));
        let gemfile = file.ancestors().skip(1).take_while(|d| within(d)).find(|d| crate::semantics::provider::gemfile_in(d).is_some());
        let root = gemfile.map(Path::to_path_buf).or_else(|| {
            file.ancestors().skip(1).find(|d| d.file_name().is_some_and(|n| n == "spec" || n == "test")).and_then(Path::parent).map(Path::to_path_buf)
        }).or_else(|| file.parent().map(Path::to_path_buf)).unwrap_or_default();
        let executable = |rel: &str| crate::preferences::runnable(&root.join(rel));
        Runners { gemfile: gemfile.is_some(), bin_rspec: executable("bin/rspec"), bin_rails: executable("bin/rails"), root }
    }

    fn relative(&self, file: &Path) -> String {
        file.strip_prefix(&self.root).unwrap_or(file).to_string_lossy().into_owned()
    }
}

/// The reporter to require and the file it writes; `None` runs without one (no results, no Show Difference).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub reporter: PathBuf,
    pub file: PathBuf,
}

/// The run of `targets`, which must share one framework and project. `ruby` is the Ruby provider's environment
/// ([`crate::semantics::provider::ruby_provider_env`]): it comes first, so the run's own variables apply on top of it, and a
/// program named without a folder is looked up on its `PATH`. `Err` says why there is nothing to run.
pub fn plan(runners: &Runners, targets: &[Target], report: Option<&Report>, ruby: &[(String, String)]) -> Result<Plan, String> {
    let Some(first) = targets.first() else { return Err("No tests to run".into()) };
    let framework = first.framework;
    if targets.iter().any(|t| t.framework != framework) { return Err("RSpec and Minitest tests run separately".into()); }
    let located = |t: &Target| match t.line {
        Some(line) => format!("{}:{line}", runners.relative(&t.file)),
        None => runners.relative(&t.file),
    };
    let mut args: Vec<OsString> = Vec::new();
    let mut program: OsString;
    let mut env: Vec<(OsString, OsString)> = ruby.iter().map(|(k, v)| (k.into(), v.into())).collect();
    let bundled = |args: &mut Vec<OsString>, tool: &str| -> OsString {
        if runners.gemfile { args.extend(["exec".into(), tool.into()]); "bundle".into() } else { tool.into() }
    };
    match framework {
        Framework::RSpec => {
            program = if runners.bin_rspec { runners.root.join("bin/rspec").into() } else { bundled(&mut args, "rspec") };
            args.extend(targets.iter().map(|t| located(t).into()));
        }
        Framework::Minitest if runners.bin_rails => {
            program = runners.root.join("bin/rails").into();
            args.push("test".into());
            args.extend(targets.iter().map(|t| if t.lines.is_empty() { located(t) } else {
                let lines: Vec<String> = t.lines.iter().map(u32::to_string).collect();
                format!("{}:{}", runners.relative(&t.file), lines.join(":"))
            }.into()));
            // Spring's preloaded server would run the tests without this process's environment (and reporter).
            env.push(("DISABLE_SPRING".into(), "1".into()));
        }
        Framework::Minitest => {
            program = bundled(&mut args, "ruby");
            let mut files: Vec<String> = Vec::new();
            for t in targets { let f = runners.relative(&t.file); if !files.contains(&f) { files.push(f); } }
            // Each file is required; then Minitest's autorun reads the options after `--`.
            args.extend(["-Itest".into(), "-Ilib".into(), "-e".into(), LOADER.into()]);
            args.extend(files.iter().map(OsString::from));
            args.push("--".into());
            let whole = targets.iter().any(|t| t.selector.is_none());
            if !whole {
                let names: Vec<String> = targets.iter().filter_map(|t| t.selector.as_ref()).map(|s| match s {
                    Selector::Method(m) => regex_escape(m),
                    Selector::Example(d) => format!("test_\\d{{4}}_{}", regex_escape(d)),
                    // Minitest also matches `Class#method` against the filter.
                    Selector::Class(c) => format!("{}#.+", regex_escape(c)),
                }).collect();
                args.extend(["--name".into(), format!("/^(?:{})$/", names.join("|")).into()]);
            }
        }
    }
    if let Some(report) = report {
        // After the options already set (the provider's, else Lenz's own): the reporter never replaces them.
        let set = env.iter().position(|(k, _)| k == "RUBYOPT").map(|at| env.remove(at).1);
        let mut rubyopt = set.or_else(|| std::env::var_os("RUBYOPT")).unwrap_or_default();
        if !rubyopt.is_empty() { rubyopt.push(" "); }
        rubyopt.push("-r");
        rubyopt.push(&report.reporter);
        env.push(("RUBYOPT".into(), rubyopt));
        env.push(("LENZ_TEST_REPORT".into(), report.file.clone().into()));
    }
    // On the provider's `PATH`, not Lenz's own: the terminal starts the program found there.
    let path = crate::semantics::provider::path_in(ruby);
    let on_path = |name: &Path| path.and_then(|path| crate::semantics::provider::find_executable(name, Some(path)));
    if Path::new(&program).components().count() == 1
        && let Some(found) = on_path(Path::new(&program)) { program = found.into(); }
    let ruby = on_path(Path::new("ruby"));
    let what = match targets {
        [one] => located(one),
        many => format!("{} tests", many.len()),
    };
    Ok(Plan { cwd: runners.root.clone(), program, args, env, label: format!("{}: {what}", framework.label()), ruby })
}

/// Requires the files named before `--` and leaves the rest for Minitest's options.
const LOADER: &str = "files = ARGV.take_while { |a| a != '--' }; ARGV.shift(files.size + 1); files.each { |f| require File.expand_path(f) }";

/// `text` as a literal in a Ruby regular expression.
fn regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '.' | '*' | '?' | '+' | '^' | '$' | '|' | '(' | ')' | '[' | ']' | '{' | '}' | '\\' | '/' | '-' | '#' => { out.push('\\'); out.push(c); }
            ' ' => out.push_str("\\ "),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

/// A stand-in `bin/rspec` under `root`, for tests: it appends its arguments (with `cwd`, also `cwd=` its folder) to
/// `root/args`, writes the `report` lines where Lenz's reporter would, prints `output` and exits failing.
#[cfg(all(unix, any(test, feature = "test-support")))]
pub fn fake_rspec(root: &Path, report: &[String], cwd: bool, output: &str) {
    use std::os::unix::fs::PermissionsExt;
    let mut script = String::from("#!/bin/sh\nprintf '%s\\n' \"$@\" >> \"$(dirname \"$0\")/../args\"\n");
    if cwd { script.push_str("printf 'cwd=%s\\n' \"$PWD\" >> \"$(dirname \"$0\")/../args\"\n"); }
    for line in report {
        script.push_str(&format!("printf '%s\\n' '{}' >> \"$LENZ_TEST_REPORT\"\n", line.replace('\'', "'\\''")));
    }
    if !output.is_empty() { script.push_str(&format!("echo '{output}'\n")); }
    script.push_str("exit 1\n");
    std::fs::create_dir_all(root.join("bin")).unwrap();
    std::fs::write(root.join("bin/rspec"), script).unwrap();
    std::fs::set_permissions(root.join("bin/rspec"), std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runners(root: &str, gemfile: bool, bin_rspec: bool, bin_rails: bool) -> Runners {
        Runners { root: root.into(), gemfile, bin_rspec, bin_rails }
    }
    fn target(file: &str, line: Option<u32>, framework: Framework, selector: Option<Selector>) -> Target {
        Target { file: file.into(), line, framework, selector, lines: Vec::new() }
    }
    fn strs(v: &[OsString]) -> Vec<String> { v.iter().map(|s| s.to_string_lossy().into_owned()).collect() }

    #[test]
    fn rspec_runs_by_path_and_line_with_the_projects_runner() {
        let t = [target("/p/spec/models/post_spec.rb", Some(12), Framework::RSpec, None)];
        let p = plan(&runners("/p", true, true, false), &t, None, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().as_ref(), strs(&p.args), p.label.as_str()), ("/p/bin/rspec", vec!["spec/models/post_spec.rb:12".into()], "RSpec: spec/models/post_spec.rb:12"));
        let p = plan(&runners("/p", true, false, false), &t, None, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().as_ref(), strs(&p.args)), ("bundle", vec!["exec".into(), "rspec".into(), "spec/models/post_spec.rb:12".into()]));
        let both = [t[0].clone(), target("/p/spec/a b_spec.rb", None, Framework::RSpec, None)];
        let p = plan(&runners("/p", false, false, false), &both, None, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().as_ref(), strs(&p.args), p.label.as_str()), ("rspec", vec!["spec/models/post_spec.rb:12".into(), "spec/a b_spec.rb".into()], "RSpec: 2 tests"));
    }

    #[test]
    fn a_rails_group_passes_the_lines_of_its_tests() {
        let mut t = target("/app/test/models/post_test.rb", Some(3), Framework::Minitest, Some(Selector::Class("PostTest".into())));
        t.lines = vec![4, 8];
        let p = plan(&runners("/app", true, false, true), &[t], None, &[]).unwrap();
        assert_eq!(strs(&p.args), ["test", "test/models/post_test.rb:4:8"]);
    }

    #[test]
    fn rails_minitest_uses_bin_rails_without_spring() {
        let t = [target("/app/test/models/post_test.rb", Some(7), Framework::Minitest, Some(Selector::Method("test_saves".into())))];
        let p = plan(&runners("/app", true, false, true), &t, None, &[]).unwrap();
        assert_eq!((p.program.to_string_lossy().as_ref(), strs(&p.args)), ("/app/bin/rails", vec!["test".into(), "test/models/post_test.rb:7".into()]));
        assert!(p.env.contains(&("DISABLE_SPRING".into(), "1".into())));
    }

    #[test]
    fn plain_minitest_loads_files_and_filters_by_name() {
        let r = runners("/gem", true, false, false);
        let one = [target("/gem/test/calc_test.rb", Some(3), Framework::Minitest, Some(Selector::Method("test_add?".into())))];
        let p = plan(&r, &one, None, &[]).unwrap();
        assert_eq!(p.program, OsString::from("bundle"));
        let args = strs(&p.args);
        assert_eq!(&args[..6], ["exec", "ruby", "-Itest", "-Ilib", "-e", LOADER]);
        assert_eq!(&args[6..], ["test/calc_test.rb", "--", "--name", "/^(?:test_add\\?)$/"]);
        let spec = [target("/gem/test/calc_test.rb", Some(9), Framework::Minitest, Some(Selector::Example("adds two (big) numbers".into())))];
        assert_eq!(strs(&plan(&r, &spec, None, &[]).unwrap().args).last().map(String::as_str), Some("/^(?:test_\\d{4}_adds\\ two\\ \\(big\\)\\ numbers)$/"));
        let class = [target("/gem/test/calc_test.rb", Some(1), Framework::Minitest, Some(Selector::Class("Calc::Big".into())))];
        assert_eq!(strs(&plan(&r, &class, None, &[]).unwrap().args).last().map(String::as_str), Some("/^(?:Calc::Big#.+)$/"));
        let whole = [target("/gem/test/calc_test.rb", None, Framework::Minitest, None)];
        assert_eq!(strs(&plan(&r, &whole, None, &[]).unwrap().args).last().map(String::as_str), Some("--"), "a whole file has no filter");
    }

    #[test]
    fn the_reporter_rides_on_rubyopt() {
        let report = Report { reporter: "/cache/lenz-test-reporter.rb".into(), file: "/run/report.jsonl".into() };
        let p = plan(&runners("/p", false, false, false), &[target("/p/spec/a_spec.rb", None, Framework::RSpec, None)], Some(&report), &[]).unwrap();
        let rubyopt = p.env.iter().find(|(k, _)| k == "RUBYOPT").map(|(_, v)| v.to_string_lossy().into_owned()).unwrap();
        assert!(rubyopt.ends_with("-r/cache/lenz-test-reporter.rb"), "{rubyopt}");
        assert!(p.env.contains(&("LENZ_TEST_REPORT".into(), "/run/report.jsonl".into())));
    }

    #[test]
    fn the_ruby_providers_environment_selects_the_runs_ruby() {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("ruby-3.3/bin");
        std::fs::create_dir_all(&bin).unwrap();
        for tool in ["ruby", "bundle"] { std::fs::write(bin.join(tool), "#!/bin/sh\n").unwrap(); }
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let provider: Vec<(String, String)> = [("GEM_HOME", "/gems/ruby-3.3"), ("PATH", path.as_str()), ("RUBYOPT", "-W0")].map(|(k, v)| (k.to_owned(), v.to_owned())).into();
        let report = Report { reporter: "/cache/lenz-test-reporter.rb".into(), file: "/run/report.jsonl".into() };
        let of = |p: &Plan, key: &str| p.env.iter().filter(|(k, _)| k == key).map(|(_, v)| v.to_string_lossy().into_owned()).collect::<Vec<_>>();
        // `bundle` and `ruby` come from the provider's PATH, with its gem environment; the reporter joins its RUBYOPT
        let gem = [target("/gem/test/calc_test.rb", None, Framework::Minitest, None)];
        let p = plan(&runners("/gem", true, false, false), &gem, Some(&report), &provider).unwrap();
        assert_eq!((PathBuf::from(&p.program), p.ruby.clone()), (bin.join("bundle"), Some(bin.join("ruby"))));
        assert_eq!((of(&p, "GEM_HOME"), of(&p, "PATH")), (vec!["/gems/ruby-3.3".to_owned()], vec![path.clone()]));
        assert_eq!(of(&p, "RUBYOPT"), ["-W0 -r/cache/lenz-test-reporter.rb"], "appended to the provider's, set once");
        let plain = plan(&runners("/gem", false, false, false), &gem, None, &provider).unwrap();
        assert_eq!((PathBuf::from(&plain.program), of(&plain, "RUBYOPT")), (bin.join("ruby"), vec!["-W0".to_owned()]));
        // a project's own runner keeps its path (its `#!/usr/bin/env ruby` reads the PATH given), with the run's
        // own variables after the provider's
        let rails = plan(&runners("/app", true, false, true), &[target("/app/test/a_test.rb", None, Framework::Minitest, None)], None, &provider).unwrap();
        assert_eq!((PathBuf::from(&rails.program), of(&rails, "PATH"), of(&rails, "DISABLE_SPRING")), (PathBuf::from("/app/bin/rails"), vec![path.clone()], vec!["1".to_owned()]));
        // a tool the provider's PATH does not hold is left for the terminal to look up there
        let spec = plan(&runners("/p", false, false, false), &[target("/p/spec/a_spec.rb", None, Framework::RSpec, None)], None, &provider).unwrap();
        assert_eq!(spec.program, OsString::from("rspec"));
        // no provider environment: Lenz's own, as before
        let bare = plan(&runners("/gem", true, false, false), &gem, None, &[]).unwrap();
        assert_eq!((bare.program.clone(), bare.ruby.clone(), bare.env.len()), (OsString::from("bundle"), None, 0));
    }

    #[test]
    fn mixed_or_empty_targets_are_refused() {
        let r = runners("/p", false, false, false);
        assert_eq!(plan(&r, &[], None, &[]), Err("No tests to run".into()));
        let mixed = [target("/p/spec/a_spec.rb", None, Framework::RSpec, None), target("/p/test/b_test.rb", None, Framework::Minitest, None)];
        assert!(plan(&r, &mixed, None, &[]).is_err());
    }

    #[cfg(unix)] // Unix file semantics (permission bits, symlinks, shell scripts or raw path bytes)
    #[test]
    fn the_project_is_the_nearest_gemfile_and_runners_must_be_executable() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("app");
        std::fs::create_dir_all(root.join("spec/models")).unwrap();
        std::fs::create_dir_all(root.join("bin")).unwrap();
        std::fs::write(root.join("Gemfile"), "").unwrap();
        std::fs::write(root.join("bin/rspec"), "#!/bin/sh\n").unwrap();
        std::fs::write(root.join("bin/rails"), "#!/bin/sh\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(root.join("bin/rails"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let r = Runners::of(&root.join("spec/models/post_spec.rb"), Some(d.path()));
        assert_eq!(r, Runners { root: root.clone(), gemfile: true, bin_rspec: false, bin_rails: true });
        let loose = d.path().join("scripts/test/x_test.rb");
        assert_eq!(Runners::of(&loose, Some(d.path())).root, d.path().join("scripts"), "without a Gemfile: the folder holding test/");
    }
}
