# Running tests

Lenz Code runs Ruby's RSpec and Minitest tests, [Go's](#go), [Python's](#python), [Java's](#java), [Kotlin's](#kotlin),
[JavaScript's and TypeScript's](#javascript-and-typescript), [Rust's](#rust), [C++'s](#c-and-c), [Blood's](#blood),
[Rattle's](#rattle), [dbt's](#dbt), and shell scripts' with [Bats](#shell-scripts) from the editor, in both the desktop and the terminal
editor. A run control sits in the gutter next to every test, the Run window [lists the tests](#test-results) with their results as
they arrive, and when a test fails because two values differ, **Show Test Difference** opens them side by side in Lenz Diff.

## Run controls

A Ruby test file (`spec/**/*_spec.rb`, `test/**/*_test.rb`, or any Ruby file under `spec/` or `test/`) shows a
control on the first line of each test it finds in its syntax tree:

| Mark | Meaning |
| --- | --- |
| ▶ (green) | Not run since Lenz started |
| ● | Running |
| ✓ | Passed |
| ✗ | Failed or raised |
| ○ | Pending or skipped |

The desktop draws the marks as shapes filling most of a line (a triangle, a dot, a check, a cross, a ring) and in
colour: green to run or passed, orange while running, red on failure; the terminal editor shows them as coloured
characters, one cell each. A dimmed mark is **stale**: the file changed on disk after that result. A group (`describe`, `context`, a
test class) shows what its tests add up to. Clicking a control runs that test, or every test of that group: a group
holding every test of the file runs the whole file, and Rails runs the lines of the group's tests
(`bin/rails test path:4:8`), because Rails selects a test only by a line inside its own method.

A right-click on a control offers **Run Test at Caret** and **Debug Test at Caret** for that test or group. Debug is greyed,
with the reason, for [Blood](#blood), [Rattle](#rattle) and [shell](#shell-scripts) tests, which have no debugger, and on Windows.

Right-clicking inside a test offers **Run Test at Caret**, **Debug Test at Caret**, **Run Tests in File** and **Run Tests in
Directory** at the top of the text menu (the tab menu offers the last two for a project file). The explorer's row menu has **Run Tests**:
a test file runs whole, a source file runs its test, as Go to Test finds it, and a folder runs every test file in
it and in the folders inside it, as IntelliJ's Run 'Tests in folder' does.

Lenz recognises (the other languages' are below: [Go](#go), [Python](#python), [Java](#java), [Kotlin](#kotlin), [JavaScript and
TypeScript](#javascript-and-typescript), [Rust](#rust), [C++](#c-and-c), [Blood](#blood), [Rattle](#rattle), [shell scripts](#shell-scripts)):

- **RSpec:** `describe` / `context` / `feature` / `RSpec.describe` groups (nested), and `it` / `specify` /
  `example` / `scenario` / `its` examples, with their `x` and `f` forms. `shared_examples` bodies get no control.
- **Minitest:** classes that inherit from `Minitest::Test`, `ActiveSupport::TestCase`,
  `ActionDispatch::IntegrationTest` (anything ending `Test`, `TestCase` or `Spec`), their public `test_*` methods
  and Rails `test "…" do` blocks, and Minitest's spec syntax (`describe` / `it` in a `test/` folder).

Controls follow edits at once. While a half-typed block makes the file fail to parse, the controls stay where they
were until it parses again.

## Test results

![A run of tests in Lenz Code: under the code, the test files with their groups, tests, marks and times; beside them the failed test that is selected, with its place, its message, Show Difference and its backtrace](../images/code-test-results.png)

A run of tests opens the **Run** window on **Tests**: the files that run, by their path, and under each its groups and tests in the
order they are written. The keys stay in the editor. **Output**, one tab away, is the runner's own text; what you choose stays for
that run, and a run that ends without any result goes there by itself, since only that text says why. A [debugged](debugging.md#debugging)
run has the same list as the tab **Tests** of the Debug window, which comes to the front when the run ends.

- A file shows open when it is the only one, and one with a failure opens by itself (the first 20 of them). The first
  failure is selected, unless you selected something. Nothing closes or moves because more results arrive.
- A group or file is ✗ as soon as one of its tests failed; it stays ● until its command ends, since no runner says that a file is done.
- The list is of the **last run** only. After Rerun Failed Tests it holds just those, while the marks beside the code keep the
  results of all tests.
- The heading counts the results and the time. **Failed only** leaves the failed tests and those still running, and stays on until
  Lenz exits. **Rerun Failed** runs those that failed.
- The selected test's name, place, time, message and backtrace are beside the list. A long message wraps and scrolls. Where two
  values were compared, **Show Difference** opens them in Lenz Diff.

| To | Do |
| --- | --- |
| Select | A click; Up, Down, Home, End, Page Up, Page Down |
| Open or close a file, a group or a test with cases | A click on its arrow; Right, Left |
| Go to a test, or to the line where it failed | A double click; Enter |
| Run or debug it, copy its failure | A right-click; the same commands are in the Run menu, for the selected test |
| Read the details by keys | Tab, then Page Up and Page Down for the message, Up, Down and Enter for the places |
| Change the tab | A click; Alt+1, Alt+2, Alt+3 |
| Go back to the editor | Esc; **Show Test Results** returns to the list |

**Run Selected Test** and **Debug Selected Test** take the row: a test, a group or a whole file. A case that its runner cannot
choose alone runs its whole test. While Tests is in front, no key reaches the program.

What was asked for and got no result: a file says `no result`, and a test that **Stop** interrupted says `stopped`, counts for nothing
and is not in Rerun Failed Tests. A test that was running when its runner crashed is a failure, `did not finish`.

The last run or debug of tests is also in the [run widget](debugging.md#run-configurations)'s list and first in Run… and Debug…, marked `last
test run`, so that one click runs the same tests again. It is not written to the project and is gone when Lenz exits. A
[test configuration](#test-configurations) has its own entry already.

Limits:

- Each test's own printed text is not told apart: Output has all of it together. A test that waits for typing (`binding.irb`,
  `pdb`) waits there.
- Only pytest, unittest, Vitest, Jest, Node and Bats say when a test begins. For the others a test appears when it ends, a class at
  a time with Maven, and all at the end with Bun and Blood.
- A run whose results Lenz cannot read, such as tests in a container, has its Output only.
- Closing the run's tab closes the list. The marks beside the code stay.

## Commands

Everything is in the **Run** menu and the command menu (F10 in the terminal editor, Find Action in the desktop).

| Command | IntelliJ preset | What it does |
| --- | --- | --- |
| Run Test at Caret | Ctrl+Shift+F10 | Runs the innermost test around the caret |
| Debug Test at Caret | Ctrl+Shift+F9 | Runs it [under the debugger](debugging.md#debugging) |
| Run Tests in File | | Runs the whole file; in a source file, its test (as Go to Test finds it) |
| Run Tests in Directory | | Every test file in the open file's folder and the folders inside it |
| Run Tests (explorer) | | The same for the file or folder highlighted in the explorer |
| Rerun Last Test Run | Shift+F10 | Runs the same targets again |
| Rerun Failed Tests | | Runs exactly the tests that failed in the last run |
| Stop Test Run | Ctrl+F2 | Stops the run |
| Show Test Difference | | Lenz Diff on the failed comparison at the caret (else the run's first one) |
| Show Test Results | | Opens the [list of results](#test-results) of the last run, with the keys in it |
| Run / Debug Selected Test, Go to Selected Test, Go to Failure, Copy Failure | | For the test, group or file selected in that list |
| Show Failed Tests Only | | Leaves the failed tests in that list, and those still running |
| Next / Previous Test Failure | | Opens the failing line of the next or previous failure |
| Run Tests for Local Changes | | Runs the changed tests, and the tests of changed source files |
| Run Tests for Branch Changes | | The same, including what the branch changed since its base branch |
| Open Lenz Diff on Test Value Mismatch | | Setting, off by default: opens Lenz Diff once per run, for its first mismatch |

Tests run from the saved file. A file with unsaved edits is refused with “Save the file first” rather than being
saved for you. One run happens at a time.

A folder's run takes the test files Lenz's file list has under it (`_spec.rb`, `_test.rb`, `test_*.rb`, test support
skipped) and passes them to one command, named `RSpec: spec/models (12 files)` in its tab; Rerun Last Test Run runs the
same files again. A folder with no tests says so, an unsaved test file in it is refused like a file's, and so is a
folder whose paths would pass 256 KiB of arguments.

Files of another runner or of another project (a nested `Gemfile`, `go.mod`, `pyproject.toml`, `package.json`, `Cargo.toml` or Maven or Gradle build, an engine)
cannot share a command: each group runs by its own, one after the other, the largest first, for a folder and for the
changes commands. It is one run: every file shows as running from the start, the results are one list, each group has
its own tab in the Run window with that list and its own Output, and a last message adds them up (`Tests: 12 passed, 1 failed in 2 groups`). A group that
cannot start does not hold the next. Stop ends the whole run; Rerun Last Test Run repeats every group, and Rerun Failed
Tests only those with failures.

A whole file runs by its name when no open tab has parsed it: `_spec.rb` is RSpec (Minitest's spec syntax under
`test/`), `_test.rb` and `test_*.rb` are Minitest. Test support such as `spec_helper.rb`, `rails_helper.rb` and
`test_helper.rb` is not a test: Run Tests refuses it, and the changes commands skip it. Changed file names may hold
any characters.

## Test configurations

A [Run Configuration](debugging.md#run-configurations) of RSpec, Minitest, `go test`, pytest, unittest, Django's tests, JUnit, Vitest, Jest, Node, Bun, `cargo test`, `blood test`, Rattle, C++ Tests, Bats or dbt is a test run too:
started from the top bar, Run… or the dialog, its results show beside the tests, with the same Rerun, Rerun Failed and
Show Test Difference. It keeps its own path, test name, arguments and variables; Rerun Last Test Run and Rerun Program
repeat them, while a test's own button and Rerun Failed Tests run as described here. A test file it covers with unsaved
edits is refused like a file's run.

## Choosing the runner

Lenz finds by itself what runs a project's tests. **Run → Choose Tools for This Project…** shows it beside the
[versions](debugging.md#choosing-the-tools) the project uses, and there you can change it:

- **Test runner** is there for Python (pytest, unittest, Django tests) and for JavaScript and TypeScript (Vitest, Jest, Node
  tests, Bun tests). **Automatic** names the one Lenz takes. Your choice is used by the run controls, by Create Test and by
  the configuration that Lenz offers for the project's tests.
- **Starts with** (`pytest starts with`, `RSpec starts with`, …) is what the test command begins with. Type your own
  where the project has another way to start its tests. The grey text is the usual beginning, and an empty field uses it.

| Field | Usual beginning | For example |
| --- | --- | --- |
| RSpec starts with | `bin/rspec`, `bundle exec rspec` or `rspec` | `bundle exec dotenv rspec` |
| Rails tests start with | `bin/rails test` | `bin/test` |
| go test starts with | `go test` | `gotip test` |
| pytest starts with | `python -m pytest` | `uv run pytest` |
| unittest starts with | `python -m unittest` | `coverage run -m unittest` |
| Django tests start with | `python manage.py test` | `python manage.py test --keepdb` |
| Vitest starts with, Jest starts with | `vitest`, `jest` | `pnpm vitest` |
| Node tests start with, Bun tests start with | `node --test`, `bun test` | `tsx --test` |
| cargo test starts with | `cargo test` | `cargo +nightly test` |
| blood test starts with | `blood test` | `blood test --release` |

Lenz puts the tests to run, and what it needs for their results, after this beginning. The message at the start of a run
shows it (`Running pytest: tests/test_cart.py (uv run pytest)`). Java and Kotlin have no such field: Maven's or Gradle's wrapper starts the tests. Neither has Bats.

**Some tests keep their runner,** whatever is chosen:

- A JavaScript file that imports `vitest`, `@jest/globals`, `node:test` or `bun:test` runs with that one. Only Bun, when it is
  chosen, also runs files that import the first two.
- In Python a test function outside a class, and a class without a base class, run only with pytest. In a file that has both kinds,
  unittest runs its `TestCase` classes and leaves the others out.
- A saved configuration runs with its own `kind`. Its command begins with what you typed for that kind.

**What *Starts with* takes:**

- It is typed as in a shell, with quotes around a word that holds a blank. No shell runs it: there are no `$variables`, no
  `&&`, and no `NAME=value` in front. Those belong in a script.
- A bare name is looked for on the `PATH`; Python's, Vitest's and Jest's first beside the program that it replaces
  (`.venv/bin`, `node_modules/.bin`). A path such as `bin/test` is read from the folder of the project you typed it for, also in
  projects inside that one.
- A program that is not there stops the run and says so.
- `uv run pytest` brings its own Python. The Python arguments of a configuration are then left out, and the message says so.
- The runner's own options, such as unittest's `-v`, belong in the arguments of a configuration. In *Starts with* some of
  them make the run of a folder fail. An option that may have a value needs it here, since the tests come next:
  `python manage.py test --parallel=auto`.
- Tests that it runs somewhere else, such as in a container (`docker compose run app pytest`), print their results in the tab
  and show no marks: Lenz's reporter and its file are on your computer.

[While debugging](debugging.md#debugging), the debuggers of Ruby, Go and Python start the tests themselves, without *Starts
with*, and the message says so. JavaScript's, Bun's and Rust's tests keep it.

A project inside another one follows its choices until it has its own, also where its tests run from the folder above, as with one
`vitest.config.ts` for several packages. A run of several projects' tests goes by the folder that holds them all. The choices are saved with
the versions, [in `providers.json`](providers.md#the-tools-chosen-for-a-project), and never in the project. A runner that Lenz
does not have yet can be [added](adding-a-runner.md) by a contributor.

## How a run starts

In Ruby (below are [Go's](#how-a-go-run-starts), [Python's](#how-a-python-run-starts),
[Java's](#how-a-java-run-starts), [JavaScript's](#how-a-javascript-run-starts) and
[Rust's](#how-a-rust-run-starts)), the run's folder is the nearest folder above the test holding a `Gemfile` or
`gems.rb` (inside the open folder); without one, the folder holding `spec/` or `test/`. Lenz starts the program directly
in a terminal tab named **Tests** (no shell, so nothing is quoted or expanded), and the keyboard stays in the editor.

In every language a run uses the version [chosen for the project](debugging.md#choosing-the-tools). Without a choice, a
Ruby run uses the Ruby that `providers.ruby-lsp` selects, as Ruby LSP, haml-lint and erb_lint do: its `env` (`PATH`,
`GEM_HOME`, `GEM_PATH`, a version manager's variables) is laid over Lenz's own environment, so a Lenz opened from the
Dock or a desktop launcher, without the shell's version manager, runs the project's Ruby rather than the system one.
`bundle`, `ruby` and `rspec` are looked up on that `PATH`, and the status names the Ruby used (`Running RSpec: … (Ruby
from providers.ruby-lsp: ~/.rbenv/versions/3.3.6/bin/ruby)`). Without a provider `env` the run keeps Lenz's own
environment. See [Language servers](providers.md) for setting it.

| Project | Command |
| --- | --- |
| RSpec with an executable `bin/rspec` | `bin/rspec path:line` |
| RSpec with a Gemfile | `bundle exec rspec path:line` |
| RSpec otherwise | `rspec path:line` |
| Rails (executable `bin/rails`) | `bin/rails test path:line` (a group: `path:line:line…`), with `DISABLE_SPRING=1` |
| Plain Minitest | `[bundle exec] ruby -Itest -Ilib -e <loader> path -- --name /^(?:test_name)$/` |

Running several files (Rerun Failed, changed tests) passes them all to one command. RSpec and Minitest tests, and those
of different projects, run separately: changed tests run where most of them are, and the status names the rest (`1 test
file not run with them: engines/billing (RSpec); run it separately`).

## Results and Show Difference

Lenz adds a small reporter to the run through `RUBYOPT` (`-r<Lenz's cache>/lenz-reporter-<hash>/lenz_test_reporter.rb`, appended
to a `RUBYOPT` the provider or Lenz's environment already sets, never replacing it) and
`LENZ_TEST_REPORT=<private file>`. It never changes what the run prints, which formatter prints it, or its exit
status; it loads no gem or library into the tests; and it does nothing in processes the tests start themselves.
It records each test's outcome, message, the project frames of its backtrace (at most 50), and, when an RSpec
matcher or `assert_equal` compared two values, both values. A project helper that replaces Minitest's `diff` on its
test class (one that opens an external diff tool through `DIFF_COMMAND`, say) still runs; the values come from the
failed `assert_equal` itself. Lenz Diff opens when you choose **Show Test Difference**, and with **Open Lenz Diff on Test
Value Mismatch** turned on also by itself, once per run, for its first mismatch; an external tool such a helper starts
opens as well.

**Show Test Difference** writes the expected and actual values to a private folder (removed when Lenz exits) and
opens Lenz Diff on them, the window app from the desktop editor and the terminal app from the terminal editor.
JSON values (hashes, arrays, or strings that parse as JSON) are pretty-printed with two-space indentation in their
own key order, so the diff is per line. When the expected value was read from a project file during the test
(`file_fixture`, `File.read`, `JSON.load_file`, …) and exactly one such file holds equal JSON, Lenz Diff opens that
file itself against the actual value, so you can take the actual value into the fixture there.

Values are bounded at 8 MiB each and a run's report at 64 MiB; a cut value is said to be cut.

Results last until Lenz exits; closing a file keeps them. Running one test replaces only that test's result.

## Go

A `_test.go` file has a control beside every `Test…`, `Fuzz…` and `Example…` function, and beside each `t.Run` whose
name is written out (`t.Run("two prices", …)`), nested ones too. An example without an `// Output:` comment has none: Go
compiles it and never runs it. Subtests whose names the program makes (a table's rows) have no control before a run;
their results are in Show Test Results. That list gives every subtest the line of the test it belongs to.

- **Run Tests in File** runs only that file's tests; a folder, or the changes commands, run whole packages, as Go does.
  Like `./...`, they leave out `testdata` and names that begin with `_` or `.`; a test there runs by its own button.
- A test with subtests counts as its subtests, and the mark beside it is what they add up to.
- A test run by its button always runs (`-count=1`), so a cached result is never shown as a new one. A `go test`
  configuration uses Go's cache; give it `-count=1` in Go arguments to turn that off.
- A package that does not compile is one error at the compiler's line, also when that line is in a package it needs, and
  Rerun Failed Tests runs the package again.
- A panic, `os.Exit` or the time limit ends a package's run. The test that ran then did not finish, which counts as an
  error, and those after it did not run.

[Create Test](README.md) proposes `cart_test.go` beside `cart.go`, in its package, with a first `TestCart`; a name the
package has already gets a number.

### How a Go run starts

The run's folder is the nearest one above the test with a `go.mod`, and `go` is the one gopls uses (`PATH` in the
environment of `providers.gopls`). The commands:

| What runs | Command |
| --- | --- |
| One test | `go test -v=test2json -count=1 -run '^TestTotal$/^two_prices$' ./store` |
| A file | the same, with `-run '^(TestTotal\|TestTax)$'` |
| A folder | `go test -v=test2json -count=1 ./store ./tax` |

Lenz reads the results from the run's own text in its tab, so nothing is added to your tests and the tab shows what `go
test` prints. `-v=test2json` puts a mark before the lines that are Go's own; a line your test prints that only looks like
a result does not count. This needs **Go 1.20 or newer**; an older `go` refuses the flag, and the tab shows its message.

Go says no expected and actual values, so Show Test Difference and Lenz Diff on a mismatch are for the other languages'
tests. What a test logged (`cart_test.go:12: total = 30, want 25`) is its message, with its line to open.

## Python

Lenz runs Python's tests with **pytest**, which runs `unittest` classes too, with Python's own **unittest**, or with
**Django's** `manage.py test`. Without [a choice](#choosing-the-runner) it is pytest, unless pytest is surely not there: the
project's Python is an environment of its own (`.venv`, conda) without pytest, and the project names pytest nowhere
(`pytest.ini`, a `conftest.py`, its part of `pyproject.toml`, `tox.ini` or `setup.cfg`). Then it is Django's in a project with a
`manage.py` that is Django's, else unittest. Of a Python that the whole computer shares, Lenz does not know what it has: choose
unittest there yourself.

A test file (`test_*.py`, `*_test.py`, `tests.py`) has a control beside every test function, every class of tests and
every method in it, with `async` ones and those in `if`, `try` and `with`.

- A test with **cases** (`@pytest.mark.parametrize`) counts as its cases, and the mark beside it is what they add up to.
  One with **subtests** (`subtests`, `self.subTest`) counts as one test, which fails when one of them fails.
- A test marked `xfail` that fails counts as skipped; one that passes is what the project's settings say.
- An inherited test shows its result at the class that inherits it, or in the base class when both are in one file.
- **Show Test Difference** works for a failed `assert a == b` (pytest) and `assertEqual`, with both values whole.
- A `setUpClass` or `setUpModule` that fails is one failed result of its class or file, and Rerun Failed Tests runs that
  again.
- Results are the same with pytest-xdist's workers, which stay as the project's settings have them. [While
  debugging](debugging.md#debugpy) workers and coverage are off.
- A test that ends the whole run (`os._exit`, a crash) counts as an error; those after it did not run.
- A file that cannot be read or imported is one error at its line.

[Create Test](README.md) proposes `tests/shop/test_cart.py` for `shop/cart.py`, where the project keeps its other
tests, with the import and a first `test_cart`. For unittest and Django that is a method of a `TestCase` class.

### How a Python run starts

The run's folder is the nearest one above the test with a `pyproject.toml`, `manage.py`, `setup.py`, `setup.cfg`,
`requirements.txt`, `Pipfile`, `pytest.ini` or `tox.ini`, and Python is [the project's own](debugging.md#python):

| What runs | Command |
| --- | --- |
| One test | `python -m pytest tests/test_cart.py::TestCart::test_total` |
| A file | `python -m pytest tests/test_cart.py` |
| Several | the same, with each after the other |
| One test, with unittest | `python -m unittest tests.test_cart.CartTest.test_total` |
| One test, with Django | `python manage.py test tests.test_cart.CartTest.test_total` |

unittest and Django name a test by its module. Where a folder of tests is no package (it has no `__init__.py`), Lenz adds it
to `PYTHONPATH` and names the module alone (`test_cart.CartTest.test_total`), so that the tests find what stands beside them.
A file there with an import such as `from .base import VALUE` keeps its folder's name, which that import needs.
Django's tests run from the folder of the nearest `manage.py`, and an app keeps its whole name from there (`apps.shop.tests`),
unless its `apps.py` gives it the short one.

In a run whose results Lenz shows, a file that cannot be imported fails as one error and the others still run. Typed in a
terminal, `python -m unittest` with that file's name stops at some of these errors.

For pytest, Lenz adds a small plugin to the run through `PYTHONPATH` and `PYTEST_PLUGINS`, before and after what your environment sets
there, and `LENZ_TEST_REPORT=<private file>`. As Ruby's reporter it changes neither what the run prints nor its exit
status. unittest and Django have no plugins: there `PYTHONPATH` leads to a `sitecustomize.py` of Lenz's, which Python loads as
it starts. It hands over to the project's or the system's own, if there is one, and then follows the results.
A configuration that gives Python itself `-E` or `-I` (for unittest and Django also `-S`) runs without results beside the tests, since Python then
does not read `PYTHONPATH`; the message says so.

With pytest, a `TestCase` of Django's needs pytest-django in the environment. Django's `--parallel` needs the package `tblib`
to say what failed, with Lenz or without it. Doctests have no controls.

## Java

Lenz runs Java's tests with the project's own **Maven or Gradle**: JUnit 5, JUnit 4 and TestNG. A test class has a
control beside every test method and every class that holds tests, `@Nested` ones too. Abstract classes have none: their
tests run with the class that inherits them.

- A test with **cases** (`@ParameterizedTest`, `@RepeatedTest`, `@TestFactory`) counts as its cases, and the mark beside
  it is what they add up to. One case alone cannot be run again: its test runs whole.
- **Gradle's** results come one by one while the tests run; **Maven's** come when a class is done.
- **Show Test Difference** works where a failure says both values, as the comparisons of JUnit, TestNG, AssertJ and
  Hamcrest do.
- A build that fails before its tests is one error at the compiler's line, and no result of an earlier run is shown.
- Tests of several modules run in one build, and those of one module do not stop because another's failed; Maven still
  leaves out the modules that need the failed one, and says so in the tab.

[Create Test](README.md) proposes `src/test/java/shop/CartTest.java` for `src/main/java/shop/Cart.java`, for the
framework that the build names, with the caret in a first, empty test.

### How a Java run starts

The run's folder is the top of the build: the outermost `pom.xml` whose modules lead to the test's, or the folder with
`settings.gradle`. The tool is the project's wrapper, else the one on the `PATH`:

The words that choose the tests are these; Lenz adds a few that keep the output plain:

| What runs | Maven | Gradle |
| --- | --- | --- |
| One test | `mvn -Dtest=shop.CartTest#total test` | `gradle :app:test --tests shop.CartTest.total` |
| A file | `mvn -Dtest=shop.CartTest,shop.CartTest$* test` | `gradle :app:test --tests shop.CartTest --tests shop.CartTest$*` |
| A folder | the same, with each class or the whole package | the same |

Lenz reads Maven's results from the report files it writes to `target/surefire-reports`, and Gradle's from a script it
adds on the command line (`-I`), which changes neither the build nor its exit status.

## Kotlin

Kotlin's tests run as [Java's](#java) do, through Maven or Gradle, also in a module that has both languages: the
annotations of JUnit 5, JUnit 4 and TestNG, and `kotlin.test`. A test class has a control beside every test and every
class that holds tests, in a file of any name.

- A name in backticks shows as it is written: `` fun `an empty cart costs nothing`() `` runs as
  `shop.CartTest.an empty cart costs nothing`. Surefire gives some characters a meaning (`#`, `*`, `,`, `(`, `[` and the
  like): Maven gets `?` for them, which would also run a test whose name differs only there.
- The results' failures lead to the `.kt` file whatever its folder is called.
- A multiplatform build's `commonTest` runs on the JVM (`jvmTest`); its other targets do not run from here. This is not
  tried yet.
- Kotest's and Spek's tests have no controls, and neither have Android's.

[Create Test](README.md) proposes `src/test/kotlin/shop/CartTest.kt` for `src/main/kotlin/shop/Cart.kt`, with
`kotlin.test` where the build names it, else with JUnit or TestNG.

## JavaScript and TypeScript

Lenz runs the tests of **Vitest**, **Jest**, **Node's own runner** (`node --test`) and **Bun**. A test file (`.test.`,
`.spec.`, `-test.`, `_test.` or `_spec.` before its ending, or any file in `__tests__`) has a control beside every
`test`, `it`, `describe` and `suite`, with their `.only`, `.skip`, `.each` and the like, and beside Node's nested
`t.test`. So has a file under `test/` or `tests/` that holds tests.

- **Which runner** a file has, unless you [choose one](#choosing-the-runner), follows what it imports (`vitest`, `@jest/globals`, `node:test`, `bun:test`), then its
  nearest `package.json`. In a monorepo each file runs with its own package's runner, from that package's folder.
- A table of tests (`test.each`) counts as its rows, and the mark beside it is what they add up to. Rerun Failed Tests
  runs the rows that failed.
- **Show Test Difference** works where the failure says both values: `toBe`, `toEqual`, `assert.deepEqual` and the like.
- Vitest's, Jest's and Node's results come one by one while the tests run; **Bun's** come together at the end.
- Results need **Vitest 3, Jest 27, Node 18.15** or newer. With an older Vitest or Jest the tests run all the same, and the
  message says why no marks show; an older Node refuses Lenz's options, and the tab says so.
- A file that does not load is one error at its line; with Bun the tab says why.
- [While debugging](debugging.md#js-debug) no test has a time limit, so that one can wait at a breakpoint. Vitest 3
  still ends with an error of its own (`Timeout calling "onTaskUpdate"`) after a wait of a minute; the results are right.

[Create Test](README.md) proposes `cart.test.ts` for `cart.ts`, where the project keeps its other tests, with the import of
what the file exports and a first test for the package's runner.

### How a JavaScript run starts

The run's folder is that of the nearest `package.json` with the runner, and the runner is the project's own, in
`node_modules` there or above it:

| Runner | One test |
| --- | --- |
| Vitest | `vitest run src/cart.test.ts -t <a pattern of its name>` |
| Jest | `jest --runTestsByPath src/cart.test.ts -t <a pattern of its name>` |
| Node | `node --test --test-name-pattern=<a pattern of its name> ./src/cart.test.ts`, with `--import tsx` where TypeScript needs it |
| Bun | `bun test ./src/cart.test.ts -t <a pattern of its name>` |

A file runs with the same command without the pattern, and a folder with each of its test files.

Lenz adds a small reporter to the command, beside the one that prints in the tab, and for Bun has it write its own report
file. What the run prints stays as it is, but for the line numbers that Vitest and Node then add to their failures.
Nothing is written into the project. Reporters that Vitest's or Jest's **configuration** names do not run beside Lenz's,
so a report file they write (`junit.xml`) stays as it was. Those in the arguments of the run configuration do.

- **Vitest** takes a path as a part of one: `test/cart.test.ts` also runs `more-test/cart.test.ts`.
- Jest, Node and Bun find a group by the beginning of its name: `Cart` also runs a group called `Cart items`. Node does not
  tell two tests of one name in one file apart.
- Not run: Playwright, Cypress and Mocha, Vitest's browser mode and tests inside source files, Create React App's
  `react-scripts test`, and tests in a project with Yarn's Plug'n'Play. A script runs them, without marks.

## Rust

Lenz runs Rust's tests with **`cargo test`**. A `.rs` file has a control beside every function under `#[test]` or an attribute like
it (`#[tokio::test]`, `#[rstest]`, `#[test_case]`), and beside every module that holds tests.

- A test with **cases** (`#[case]`, `#[values]`, `#[test_case]`) counts as its cases, and the mark beside it is what they add up to.
- **Show Test Difference** works for a failed `assert_eq!`, with both values as the failure prints them.
- **A whole run** goes through every test program, also after one failed (`--no-fail-fast`).
- A module or a file is chosen by a part of its tests' names, as Cargo does it: `cart::tests::` also runs the tests of a module
  `old_cart`.
- An `#[ignore]`d test shows as skipped. `--include-ignored` as Test arguments of a configuration runs it.
- **Tests in documentation** run with the configuration "cargo test" and are in the list of results. The run of a folder
  leaves them out.
- A test that ends its whole program (`std::process::abort`, a stack overflow) leaves no result of its own there: the program is
  one failed result, and the tests that had not ended are not counted as passed.
- A build that fails is one error at the compiler's line.
- Tests that a macro writes (inside `proptest!`) have no controls; the list of results has them.

[Create Test](README.md) writes into the open file, as Rust keeps its tests there: a first `#[test]` in the module `tests`, made
where there is none. The file is not saved, and one Undo takes the test back.

### How a Rust run starts

The run's folder is that of the nearest `Cargo.toml` above the test:

| What runs | Command |
| --- | --- |
| One test | `cargo test -p store --lib --no-fail-fast -- --exact cart::tests::adds` |
| A module or a file | the same, with `-- cart::tests::` or `-- cart::` at the end |
| A file in `tests/` | `cargo test -p store --test orders --no-fail-fast` |

Lenz reads the results from the run's own text in its tab, so nothing is added to your tests and the tab shows what
`cargo test` prints. With `--nocapture` a test may print a line that looks like a result; Lenz then waits for each program's end and goes
by the list of failures there. Benchmarks and cargo-nextest are not run.

## C and C++

Lenz runs the tests of **GoogleTest** and **Catch2** in CMake projects. A C++ file whose name says test (`cart_test.cpp`,
`test_cart.cpp`, `CartTest.cpp`) or that is in a folder such as `tests/`, and that includes one of the two, has a control
beside every `TEST`, `TEST_F`, `TEST_P`, `TYPED_TEST`, `TEST_CASE`, `SCENARIO` and the like.

- Lenz builds the test program that the file belongs to, runs it with the tests chosen (`--gtest_filter=Cart.Adds`, or the
  name of a Catch2 test) and reads the results from a file that the program writes.
- A test with parameters or types counts as all of its cases.
- **Show Test Difference** works for a failed `EXPECT_EQ` or `REQUIRE(a == b)`.
- A program that ends in the middle of a test (a crash, `abort`) is a failure of that test. A GoogleTest program writes its
  results at the end, so the tests that failed before the crash are listed without their messages.
- A run of all tests builds each program that names one of the libraries, and starts only those that contain it.
- A run of more than 200 files, or of thousands of tests, runs all tests of the programs that have the files.
- Catch2 2 writes its results for Lenz only, so the tab stays nearly empty.
- A build that fails is one error at the compiler's line.
- [Create Test](README.md) makes `cart_test.cpp` where the project keeps its tests, for the library that the others use. Add the
  file to a program in `CMakeLists.txt` yourself.
- A project that is built by something else than CMake has no controls that run: use a
  [C/C++ Program](debugging.md#c-and-c) configuration. doctest and Boost.Test are not known.

## Blood

Lenz runs Blood's tests with **`blood test`**. Every `.blood` file has a control beside each `test "name" { … }`.

- **The results come when all tests have run**, also in the tab: Blood writes them for a program only at the end. Until then every
  mark shows the run. Stop ends a run without results.
- **Show Test Difference** works for `assert a == b`, with both values as Blood prints them.
- A trap (an index out of bounds, an overflow) and a test that does not compile are errors at their own line. A file that
  Blood cannot read keeps the whole run from starting, and is its one error.
- A test under `@skip` shows as skipped, with its reason.
- For the run of a **file**, Blood itself may add tests of other files that reach the same code. They are in the list of
  results.
- A test whose sources did not change is not run again: Blood remembers that it passed.
- Tests have no debugger ([why](debugging.md#debugging-blood)). On Windows the tests run in the terminal, and Lenz does not
  read their results.

[Create Test](README.md) adds a `test` to the end of the open file, with the caret where its name goes. The file is not
saved, and one Undo takes the test back.

### How a Blood run starts

The run's folder is that of the nearest `package.blood` or `workspace.blood` above the test:

| What runs | Command |
| --- | --- |
| One test | `blood test src/cart.blood -k "shop.cart.adds prices" --exact` |
| A file | `blood test src/cart.blood` |

Lenz adds `--json`, which goes to a file of its own, and then shows Blood's readable report with `blood test --last`. Nothing
is added to your project.

## Shell scripts

Lenz runs shell scripts' tests with **[Bats](https://bats-core.readthedocs.io)**. A `.bats` file has a control beside every
`@test "adds two prices" {`, and beside a function whose line ends with `# @test`.

- **The Bats** that runs is the project's own, from npm (`node_modules/.bin/bats`) or beside its tests (`test/bats/bin/bats`), else the
  one on the `PATH`. It runs from the opened folder.
- **Results** come one by one, from a formatter that Lenz gives to Bats 1.9 or newer; the tab shows what Bats prints. With an
  older Bats the tests run without marks.
- **Show Test Difference** works for the two values that bats-assert prints in one line each.
- The tests of one name in several files run together, since Bats chooses tests by their names. A name with `$`, `"`, `` ` `` or `\` in it
  may also run another that differs only there.
- A folder's run leaves out the folders `test_helper` and `node_modules`, where Bats' libraries are, and the tests of a Bats that is in
  a folder `bats`.
- Tests are not debugged.

| What runs | Command |
| --- | --- |
| One test | `bats --filter '^adds two prices$' -r test/cart.bats` |
| A file, or a folder's | `bats -r test/cart.bats test/tax.bats` |

[Create Test](README.md) proposes `test/cart.bats` for `bin/cart.sh`, or the folder that has the project's other tests. Its first test is
skipped until you write it.

## Rattle

Lenz runs Rattle's tests with **`bazel test`**. Every `.rt` file has a control beside each `#[test]` function and the modules
they stand in.

- **A control runs the whole target.** A `rattle_test` takes no name of a test, so each control of a file starts every `rattle_test` of
  its Bazel package: `bazel test //shop:shop_test`.
- Lenz adds `--test_output=all`, which has Bazel print what `rattle_test` says of each test, and reads the results there. If you
  choose another `--test_output` among a configuration's options, results may be missing.
- A failure says why as Rattle does (`panicked`, `returned an error`, `timed out`), with what the test printed. Rattle does not say
  the two values of an assertion, so there is no Show Test Difference.
- A target that does not build, a failed proof for example, is one error at its rule in `BUILD.bazel`; the tab says why.
- The buttons take `bazel` from the `PATH` that Lenz was started with.
- Tests in a `.rs` file of a Rattle crate have results, but no control that runs them with Bazel. Create Test writes none.
- Tests have no debugger ([why](debugging.md#rattle)).

Tested with [Rattle at commit `3237c14`](debugging.md#rattle).

## dbt

A model, seed, snapshot, singular test, and every name, generic test and unit test in the project's YAML has a run control. It
opens [dbt Actions…](README.md#running-dbt), where each choice names its target, instead of running at once.

- **Results** come one by one from dbt's own log of events, which Lenz asks for beside the text in the terminal tab. A model is
  listed under its SQL file, a generic test under the model in the YAML file that has it.
- **A failure** has dbt's message. Where the warehouse says which line is wrong, the result leads to that line of the model, or
  of its compiled SQL when the model has no such line.
- **Rerun Failed Tests** and **Run Selected Test** run those names again with the last run's command, target and options.
- A warning passes and keeps its message. What dbt skips because something before it failed is marked as skipped, and Rerun
  Failed Tests runs it too.
- Debug is not offered: models run in the warehouse.

## Limits

- Ruby code lenses from `ruby-lsp` are not shown; controls come from Lenz's own syntax tree, so they work without
  a language server.
- Parallel runners that start several separate Ruby processes (`parallel_tests`) interleave their reports; Rails'
  own `parallelize` is supported.
- Coverage in the gutter and running on save are not offered. [Debug Test at Caret](debugging.md#debugging) debugs a test.
- Go benchmarks are not listed with the results; their text is in the tab. So are the got and want of a failed example,
  and what a fuzz test found.
- Two Go files that define one test for different systems are told apart by their names (`_linux`, `_arm64`), not by a
  `//go:build` line.
- Verified with Ruby 3.3, RSpec 3.13, Minitest 5.20, Rails 8.1, Go 1.27, and pytest 7.0 to 9.2 with Python 3.8 and 3.11
  to 3.14 on Linux; unittest with Python 3.8 and 3.14, Django 6.1. The Python plugin needs Python 3.8 and pytest 7.0 or newer. Java's: Maven 3.10 with Surefire 2.22 to
  3.6, Gradle 8.5 and 9.2, JUnit 4 and 5.11, TestNG 7.10, on Java 21; Gradle 7 is written for, not tried. Kotlin's: Kotlin 2.4 with JUnit 5.11, Maven 3.10 and Gradle 9.2. JavaScript's: Vitest 3 to 5,
  Jest 27.5 to 30.5, Node 18 to 26, Bun 1.4.5. Rust's: Rust 1.100. Blood's: Blood 0.0.25. C++'s: GoogleTest 1.18, Catch2 3 and 2.13. Bats 1.9, 1.10, 1.13 and 1.14 with Bash 5.3; the Bash 3.2 of macOS is written for, not tried. Other versions and native macOS are
  unverified.
