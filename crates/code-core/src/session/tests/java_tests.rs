//! Java's tests run from the editor: which build tool and which command each button starts, and what of it the marks show.

use super::*;
use super::run_debug::wait;

/// A Maven or Gradle that notes its folder and arguments in `ran`, writes what the file `out` holds where Lenz reads that
/// tool's results, goes on while there is a file `wait`, and ends with what the file `code` holds. It prints something
/// before its results and after them, as builds do.
pub(super) fn wrapper(root: &Path, path: &str) {
    use std::os::unix::fs::PermissionsExt;
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, format!("#!/bin/sh\necho building\necho \"${{PWD##*/}}\" >> '{0}/ran'\nfor a in \"$@\"; do echo \"$a\" >> '{0}/ran'; done\nfor a in \"$@\"; do case \"$a\" in -Dlenz.report=*) [ ! -e '{0}/out' ] || cat '{0}/out' > \"${{a#*=}}\";; esac; done\nif [ \"${{0##*/}}\" = mvnw ] && [ -e '{0}/out' ]; then mkdir -p '{0}/api/core/target/surefire-reports'; cat '{0}/out' > '{0}/api/core/target/surefire-reports/TEST-shop.CartTest.xml'; fi\necho .\nwhile [ -e '{0}/wait' ]; do sleep 0.05; done\n[ ! -e '{0}/code' ] || exit $(cat '{0}/code')\n", root.display())).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

pub(super) const CART_TEST: &str = "package shop;

class CartTest {
    @ParameterizedTest
    @ValueSource(ints = {1, 2})
    void prices(int n) {
    }

    @Test
    void total() {
    }

    @Nested
    class Empty {
        @Test
        void costsNothing() {
        }
    }
}
";

/// A Maven build in `api` with the modules `core` and `app`, and a Gradle build in `jobs`; the tests of `core` are open.
pub(super) fn java_project(root: &Path, more: &[(&str, &str)]) -> Session {
    wrapper(root, "api/mvnw");
    wrapper(root, "jobs/gradlew");
    let mut files = vec![("x.rb", "x = 1\n"), ("api/pom.xml", "<project><modules><module>core</module><module>app</module></modules></project>"), ("api/core/pom.xml", "<project/>"), ("api/app/pom.xml", "<project/>"),
        ("api/core/src/main/java/shop/Cart.java", "package shop;\n\nclass Cart {\n    @Test void not() {}\n}\n"), ("api/core/src/test/java/shop/CartTest.java", CART_TEST),
        ("api/core/src/test/java/shop/deep/DeepTest.java", "package shop.deep;\n\nclass DeepTest { @Test void deep() {} }\n"), ("api/core/src/test/java/shop/deep/OtherTest.java", "package shop.deep;\n\nclass OtherTest { @Test void other() {} }\n"),
        ("api/app/src/test/java/web/PageTest.java", "package web;\n\nclass PageTest { @Test void shows() {} }\n"), ("jobs/build.gradle", ""), ("jobs/src/test/java/JobTest.java", "class JobTest { @Test void runs() {} }\n"),
        ("jobs/src/integrationTest/java/db/StoreTest.java", "package db;\n\nclass StoreTest { @Test void stores() {} }\n")];
    files.extend(more);
    let mut s = project_with(root, &files, "x.rb");
    open(&mut s, &root.join("api/core/src/test/java/shop/CartTest.java"));
    s
}

pub(super) fn open(s: &mut Session, path: &Path) {
    s.dispatch(Command::Open(path.to_owned()));
    settle(s, |s| s.state().current_source().is_some_and(|d| d.source() == path) && s.state.active().is_some_and(|t| t.highlights.is_some()));
}

/// The folder and arguments of what `command` started, without those every run has.
fn ran(s: &mut Session, root: &Path, command: Command) -> Vec<String> {
    let _ = std::fs::remove_file(root.join("ran"));
    s.dispatch(command);
    settle(s, |s| !s.state().test_results().running());
    let usual = ["--console=plain", "--continue", "-fae", "-B", "-Dsurefire.failIfNoSpecifiedTests=false", "-DfailIfNoTests=false", "-DtrimStackTrace=false"];
    let mut words: Vec<String> = std::fs::read_to_string(root.join("ran")).unwrap_or_default().lines().filter(|l| !usual.contains(l) && !l.starts_with("-Dorg.gradle.")).map(str::to_owned).collect();
    // The script that reports, and where.
    if let Some(at) = words.iter().position(|w| w == "-I") { words.drain(at..at + 2); }
    words.retain(|w| !w.starts_with("-Dlenz."));
    words
}

fn explorer(s: &mut Session, path: &str) {
    s.dispatch(Command::SetExplorer(crate::workspace::Explorer { visible: true, selected: Some(path.into()), top: None }));
}

fn labels(s: &Session) -> Vec<String> {
    s.state().terminal().view(crate::terminal::Panel::Run).tabs().map(|t| t.label().to_owned()).collect()
}

#[test]
fn run_buttons_run_java_tests() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = java_project(&root, &[]);
    let run = |s: &mut Session, scope| ran(s, &root, Command::RunTests(scope));
    let core = |test: &str| ["api", "-pl", "core", "-am", "test", &format!("-Dtest={test}")].map(str::to_owned).to_vec();
    assert_eq!(run(&mut s, RunScope::Line(5)), core("shop.CartTest#prices"), "beside the method, below its annotations");
    assert_eq!(run(&mut s, RunScope::Line(15)), core("shop.CartTest$Empty#costsNothing"));
    assert_eq!(labels(&s), ["JUnit: CartTest.Empty.costsNothing"]);
    assert_eq!(run(&mut s, RunScope::Line(13)), core("shop.CartTest$Empty,shop.CartTest$Empty$*"));
    assert_eq!(run(&mut s, RunScope::File), core("shop.CartTest,shop.CartTest$*"));
    assert_eq!(labels(&s), ["JUnit: CartTest"]);
    explorer(&mut s, "api/core/src/test/java/shop/deep");
    assert_eq!(run(&mut s, RunScope::Explorer), core("shop.deep.**"), "a package with all it holds");
    explorer(&mut s, "api/core");
    assert_eq!(run(&mut s, RunScope::Explorer), core("shop.**"), "not those of the modules it needs");
    assert_eq!(labels(&s), ["JUnit: api/core (3 files)"]);
    explorer(&mut s, "api");
    assert_eq!(run(&mut s, RunScope::Explorer), ["api", "test", "-Dtest=web.**,shop.**"], "all modules in one build");

    open(&mut s, &root.join("jobs/src/integrationTest/java/db/StoreTest.java"));
    let jobs = |words: &[&str]| std::iter::once("jobs").chain(words.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(run(&mut s, RunScope::Line(2)), jobs(&["integrationTest", "--tests", "db.StoreTest", "--tests", "db.StoreTest$*"]));
    assert_eq!(run(&mut s, RunScope::File), jobs(&["integrationTest", "--tests", "db.StoreTest", "--tests", "db.StoreTest$*"]));
    explorer(&mut s, "jobs/src/integrationTest");
    assert_eq!(run(&mut s, RunScope::Explorer), jobs(&["integrationTest", "--tests", "db.StoreTest", "--tests", "db.StoreTest$*"]));
    explorer(&mut s, "jobs");
    assert_eq!(run(&mut s, RunScope::Explorer), jobs(&["test", "--tests", "JobTest", "--tests", "JobTest$*", "integrationTest", "--tests", "db.StoreTest", "--tests", "db.StoreTest$*"]));
}

#[test]
fn a_java_source_file_runs_its_test() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = java_project(&root, &[("lone/ATest.java", "class ATest { @Test void a() {} }\n")]);
    open(&mut s, &root.join("api/core/src/main/java/shop/Cart.java"));
    assert!(s.state().tests().is_none(), "an ordinary Java file pays for no search of tests");
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)).last().unwrap(), "-Dtest=shop.CartTest,shop.CartTest$*");
    // Without a build there is nothing that runs them, and it is said.
    open(&mut s, &root.join("lone/ATest.java"));
    let tabs = labels(&s).len();
    assert_eq!(ran(&mut s, &root, Command::RunTests(RunScope::File)), Vec::<String>::new());
    assert_eq!((s.state().messages.last().unwrap().as_str(), labels(&s).len()), ("Run Tests: Java's and Kotlin's tests run through Maven or Gradle, and there is no pom.xml or build.gradle here", tabs));
}

#[test]
fn a_junit_configuration_runs_and_marks_what_it_covers() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let entry = |name: &str, more: &str| format!("[[configuration]]\nname = \"{name}\"\nkind = \"junit\"\ncwd = \"api/core\"\n{more}");
    let text = [("all", "args = [\"-Pdev\"]\n"), ("package", "test = \"shop.deep.*\"\n"), ("class", "test = \"shop.CartTest$Empty\"\n"), ("one", "test = \"shop.CartTest#total\"\n")].map(|(n, p)| entry(n, p)).concat();
    let mut s = java_project(&root, &[(crate::run_config::FILE, &text)]);
    let shown = |s: &Session| {
        let tab = s.state().active().unwrap().id();
        s.state().test_controls(tab, 0..100).iter().filter(|c| c.mark.glyph() == '●').count()
    };
    for (name, cart, deep, words) in [("all", 5, 1, "-Pdev"), ("package", 0, 1, "-Dtest=shop.deep.**"), ("class", 3, 0, "-Dtest=shop.CartTest$Empty,shop.CartTest$Empty$*"), ("one", 2, 0, "-Dtest=shop.CartTest#total")] {
        for (file, running) in [("CartTest.java", cart), ("deep/DeepTest.java", deep)] {
            open(&mut s, &root.join("api/core/src/test/java/shop").join(file));
            let _ = std::fs::remove_file(root.join("ran"));
            s.dispatch(Command::Launch { name: name.into(), debug: false });
            assert_eq!(shown(&s), running, "{name} {file} {:?}", s.state().messages);
            wait(&mut s, "the run", |s| !s.state().test_results().running());
            let ran = std::fs::read_to_string(root.join("ran")).unwrap();
            assert!(ran.starts_with(&format!("core\n-f\n{}/api/pom.xml\n-pl\ncore\n-am\n", root.display())) && ran.ends_with(&format!("{words}\n")), "{ran}");
        }
    }
}

#[test]
fn four_languages_run_their_tests_in_turn() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    super::python_tests::venv(&root, "py/.venv");
    for (tool, name) in [("bin/rspec", "rspec"), ("tools/go", "go")] {
        std::fs::create_dir_all(root.join(tool).parent().unwrap()).unwrap();
        std::fs::write(root.join(tool), format!("#!/bin/sh\necho {name} >> '{}/ran'\n", root.display())).unwrap();
        std::fs::set_permissions(root.join(tool), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut s = java_project(&root, &[(".gitignore", ".venv\n"), ("Gemfile", "\n"), ("spec/a_spec.rb", "describe 'a' do\n  it 'b' do; end\nend\n"), ("go/go.mod", "module x\n"), ("go/x_test.go", "package x\n\nfunc TestX(t *testing.T) {}\n"), ("py/pyproject.toml", "\n"), ("py/test_a.py", "def test_a(): pass\n")]);
    test_runs::provider_env(&mut s, &root, "gopls", serde_json::json!({"PATH": format!("{}:{}", root.join("tools").display(), std::env::var("PATH").unwrap_or_default())}));
    explorer(&mut s, "");
    let mut lines = ran(&mut s, &root, Command::RunTests(RunScope::Explorer));
    lines.retain(|l| ["rspec", "go", "pytest", "test", "integrationTest"].contains(&l.as_str()));
    lines.sort();
    assert_eq!(lines, ["go", "integrationTest", "pytest", "rspec", "test", "test"]);
    let mut shown = labels(&s);
    shown.sort();
    assert_eq!(shown, ["JUnit: api (4 files)", "JUnit: jobs (2 files)", "RSpec: . (1 file)", "go test: go (1 file)", "pytest: py (1 file)"]);
}

fn marks(s: &Session) -> Vec<(usize, char)> {
    let tab = s.state().active().unwrap().id();
    s.state().test_controls(tab, 0..100).iter().map(|c| (c.line, c.mark.glyph())).collect()
}

#[test]
fn java_results_mark_their_tests_and_lead_to_the_failure() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = java_project(&root, &[]);
    let case = |class: &str, name: &str, inner: &str| format!("<testcase name=\"{name}\" classname=\"shop.{class}\" time=\"0.1\">{inner}</testcase>");
    let failure = "<failure message=\"expected: &lt;[1, 3]&gt; but was: &lt;[1, 2]&gt;\" type=\"org.opentest4j.AssertionFailedError\">org.opentest4j.AssertionFailedError: x\n\tat shop.CartTest.prices(CartTest.java:7)\n</failure>";
    std::fs::write(root.join("out"), format!("<testsuite>{}</testsuite>", [case("CartTest", "prices(int)[1]", ""), case("CartTest", "prices(int)[2]", failure), case("CartTest", "total", ""), case("CartTest$Empty", "costsNothing", "<skipped/>")].concat())).unwrap();
    // Shown while the build still goes on.
    std::fs::write(root.join("wait"), "").unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| s.state().test_results().entries(&root.join("api/core/src/test/java/shop/CartTest.java")).len() == 4);
    assert!(s.state().test_results().running());
    std::fs::remove_file(root.join("wait")).unwrap();
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!(marks(&s), [(2, '✗'), (5, '✗'), (9, '✓'), (13, '○'), (15, '○')]);
    assert!(s.state().messages.iter().any(|m| m == "JUnit: CartTest: 2 passed, 1 failed, 1 skipped"), "{:?}", s.state().messages);
    s.dispatch(Command::StepTestFailure { forward: true });
    assert_eq!(s.caret_line(s.state().active().unwrap()), Some(6));
    assert_eq!(s.disabled(CommandId::ShowTestDifference), None);
    // A case has no name of its own for Maven: its method runs.
    assert_eq!(ran(&mut s, &root, Command::RerunTests { failed: true }).last().unwrap(), "-Dtest=shop.CartTest#prices");
}

#[test]
fn a_java_test_that_ends_the_program_is_not_passed() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    let mut s = java_project(&root, &[]);
    open(&mut s, &root.join("jobs/src/test/java/JobTest.java"));
    let event = |e: &str, more: &str| format!("{{\"event\":\"{e}\",\"task\":\":test\",\"class\":\"JobTest\",\"name\":\"runs()\"{more}}}\n");
    let task = format!("{{\"event\":\"task\",\"task\":\":test\",\"home\":\"{0}/jobs\",\"dirs\":[\"{0}/jobs/src/test/java\"]}}\n", root.display());
    std::fs::write(root.join("out"), task.clone() + &event("begin", "")).unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    let shown = |s: &Session| s.state().test_results().failures().map(|(_, e)| (e.name.clone(), e.message.clone())).collect::<Vec<_>>();
    assert_eq!(shown(&s), [("JobTest.runs".to_owned(), Some("It did not finish".to_owned()))]);
    std::fs::write(root.join("out"), task + &event("begin", "") + &event("end", ",\"status\":\"SUCCESS\",\"seconds\":0.1")).unwrap();
    s.dispatch(Command::RunTests(RunScope::File));
    settle(&mut s, |s| !s.state().test_results().running());
    assert_eq!((shown(&s).len(), marks(&s)), (0, vec![(0, '✓')]));
}
