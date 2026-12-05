# Running Ruby tests

Lenz Code runs RSpec and Minitest tests from the editor, in both the desktop and the terminal editor. A run
control sits in the gutter next to every test, the run happens in its own terminal tab, and when a test fails
because two values differ, **Show Test Difference** opens them side by side in Lenz Diff.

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

Right-clicking inside a test offers **Run Test at Caret**, **Run Tests in File** and **Run Tests in Directory** at the
top of the text menu (the tab menu offers the last two for a project file). The explorer's row menu has **Run Tests**:
a test file runs whole, a Ruby source file runs its test, as Go to Test finds it, and a folder runs every test file in
it and in the folders inside it, as IntelliJ's Run 'Tests in folder' does.

Lenz recognises:

- **RSpec:** `describe` / `context` / `feature` / `RSpec.describe` groups (nested), and `it` / `specify` /
  `example` / `scenario` / `its` examples, with their `x` and `f` forms. `shared_examples` bodies get no control.
- **Minitest:** classes that inherit from `Minitest::Test`, `ActiveSupport::TestCase`,
  `ActionDispatch::IntegrationTest` (anything ending `Test`, `TestCase` or `Spec`), their public `test_*` methods
  and Rails `test "…" do` blocks, and Minitest's spec syntax (`describe` / `it` in a `test/` folder).

Controls follow edits at once. While a half-typed block makes the file fail to parse, the controls stay where they
were until it parses again.

## Commands

Everything is in the **Run** menu and the command menu (F10 in the terminal editor, Find Action in the desktop).

| Command | IntelliJ preset | What it does |
| --- | --- | --- |
| Run Test at Caret | Ctrl+Shift+F10 | Runs the innermost test around the caret |
| Run Tests in File | | Runs the whole file; in a Ruby source file, its test (as Go to Test finds it) |
| Run Tests in Directory | | Every test file in the open file's folder and the folders inside it |
| Run Tests (explorer) | | The same for the file or folder highlighted in the explorer |
| Rerun Last Test Run | Shift+F10 | Runs the same targets again |
| Rerun Failed Tests | | Runs exactly the tests that failed in the last run |
| Stop Test Run… | Ctrl+F2 | Stops the run, with the terminal's usual confirmation |
| Show Test Difference | | Lenz Diff on the failed comparison at the caret (else the run's first one) |
| Show Test Results | | Lists every result, with failures' messages and backtrace frames to open |
| Next / Previous Test Failure | | Opens the failing line of the next or previous failure |
| Run Tests for Local Changes | | Runs the changed tests, and the tests of changed Ruby files |
| Run Tests for Branch Changes | | The same, including what the branch changed since its base branch |
| Open Lenz Diff on Test Value Mismatch | | Setting, on by default: opens Lenz Diff once per run, for its first mismatch |

Tests run from the saved file. A file with unsaved edits is refused with “Save the file first” rather than being
saved for you. One run happens at a time.

A folder's run takes the test files Lenz's file list has under it (`_spec.rb`, `_test.rb`, `test_*.rb`, test support
skipped) and passes them to one command, named `RSpec: spec/models (12 files)` in the Tests tab; Rerun Last Test Run
runs the same files again. Files of another runner or of another project (a nested `Gemfile`, an engine) cannot share
that command: the largest group runs and the status says how many were left to run separately. A folder with no tests
says so, an unsaved test file in it is refused like a file's, and so is a folder whose paths would pass 256 KiB of
arguments.

A whole file runs by its name when no open tab has parsed it: `_spec.rb` is RSpec (Minitest's spec syntax under
`test/`), `_test.rb` and `test_*.rb` are Minitest. Test support such as `spec_helper.rb`, `rails_helper.rb` and
`test_helper.rb` is not a test: Run Tests refuses it, and the changes commands skip it. Changed file names may hold
any characters.

## How a run starts

The run's folder is the nearest folder above the test holding a `Gemfile` or `gems.rb` (inside the open folder); without one,
the folder holding `spec/` or `test/`. Lenz starts the program directly in a terminal tab named **Tests** (no
shell, so nothing is quoted or expanded), and the keyboard stays in the editor.

The run uses the Ruby that `providers.ruby-lsp` selects, as Ruby LSP, haml-lint and erb_lint do: its `env` (`PATH`,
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

Running several files (Rerun Failed, changed tests) passes them all to one command; RSpec and Minitest tests run
separately, and the status says which were left for a second run.

## Results and Show Difference

Lenz adds a small reporter to the run through `RUBYOPT` (`-r<Lenz's cache>/lenz-test-reporter-<hash>.rb`, appended
to a `RUBYOPT` the provider or Lenz's environment already sets, never replacing it) and
`LENZ_TEST_REPORT=<private file>`. It never changes what the run prints, which formatter prints it, or its exit
status; it loads no gem or library into the tests; and it does nothing in processes the tests start themselves.
It records each test's outcome, message, the project frames of its backtrace (at most 50), and, when an RSpec
matcher or `assert_equal` compared two values, both values. A project helper that replaces Minitest's `diff` on its
test class (one that opens an external diff tool through `DIFF_COMMAND`, say) still runs; the values come from the
failed `assert_equal` itself. Lenz Diff opens by itself once per run, for its first mismatch (turn **Open Lenz Diff on
Test Value Mismatch** off to stop that), and whenever you choose **Show Test Difference**; an external tool such a
helper starts opens as well.

**Show Test Difference** writes the expected and actual values to a private folder (removed when Lenz exits) and
opens Lenz Diff on them, the window app from the desktop editor and the terminal app from the terminal editor.
JSON values (hashes, arrays, or strings that parse as JSON) are pretty-printed with two-space indentation in their
own key order, so the diff is per line. When the expected value was read from a project file during the test
(`file_fixture`, `File.read`, `JSON.load_file`, …) and exactly one such file holds equal JSON, Lenz Diff opens that
file itself against the actual value, so you can take the actual value into the fixture there.

Values are bounded at 8 MiB each and a run's report at 64 MiB; a cut value is said to be cut.

Results last until Lenz exits; closing a file keeps them. Running one test replaces only that test's result.

## Limits

- Ruby code lenses from `ruby-lsp` are not shown; controls come from Lenz's own syntax tree, so they work without
  a language server.
- Parallel runners that start several separate Ruby processes (`parallel_tests`) interleave their reports; Rails'
  own `parallelize` is supported.
- Debugging a test, coverage in the gutter and running on save are not offered.
- Verified with Ruby 3.3, RSpec 3.13, Minitest 5.20 and Rails 8.1 on Linux. Other versions and native macOS are
  unverified.
