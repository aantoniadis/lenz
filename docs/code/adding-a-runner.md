# Adding a test runner

This page is for contributors. It shows what a new test runner needs, with Python's own `unittest` as the example. Every
runner is an entry in a table: the buttons, the Run/Debug Configurations dialog, the list of runners in the
[project's tools](testing.md#choosing-the-runner), Rerun and Debug read the table and know no runner by name. For a language that
the table has already, you write:

1. the runner's entry, in its language's files under `crates/code-core/src/run_config/`;
2. how its results reach Lenz, in `crates/code-core/src/test_report/`;
3. its tests, one of them with the real tool;
4. its lines in the guides.

Before you begin, try the tool by hand and write down: the command for one test, for one file and for a folder; how a test
is named in it; how you learn each result while it runs, and with which exact version that works.

## The entry

`unittest` is in [`run_config/python/unittest.rs`](../../crates/code-core/src/run_config/python/unittest.rs). An entry is a
`Framework` of [`frameworks.rs`](../../crates/code-core/src/run_config/frameworks.rs), where each field has its comment:

| Field | For `unittest` |
| --- | --- |
| `id` | `"unittest"`: its `kind` in `.lenz/run.toml` and its name in the settings. It never changes once released. |
| `label`, `heading`, `icon` | What the dialog and the menus show. |
| `fields` | Its form: a file or folder, a test's name, arguments, variables, Python's arguments, the working directory. The dialog draws it, and the file holds these keys. |
| `line` | The command as the dialog shows it. |
| `plan` | The command that a saved configuration runs. |
| `tests` | A `Tests`: what makes it a test runner. |

`Tests` answers for the buttons and the results:

| Field | For `unittest` |
| --- | --- |
| `file` | Which paths hold its tests. In a language with several runners it is the same function for all of them. |
| `left_out` | Files that the run of a folder leaves out. None here. |
| `home` | The folder a test runs from: the nearest one with a file of a Python project. |
| `select` | What names a test in the command, from the test in the open file. |
| `named` | The same, when only a result's name is known: for Rerun Failed Tests. |
| `plan` | The command for a list of tests. `test_plan` turns `tests/test_cart.py` and `CartTest::test_total` into `tests.test_cart.CartTest.test_total`. |
| `covers` | Which file or folder a saved configuration runs. A file in it with unsaved edits stops the run, and its tests show as running. |
| `within` | Whether one name is that of a test inside another: `CartTest::test_total` in `CartTest`. |
| `exact` | Its results name each test exactly as the file does. Otherwise the line decides. |
| `report` | Prepares the command so that its results arrive ([below](#the-results)). |
| `starts` | What its command begins with ([below](#the-beginning-of-the-command)). |

Then put the entry into its language's `Group`, here `GROUP.frameworks` in `run_config/python.rs`. The order there is the
order in the menus. With that alone a configuration with the new `kind` can be written, edited and run.

## Which tests go to it

A language with one runner names it in `Group.test`. Python and JavaScript have several, and there `Group.runner` decides for each file. It
gets what the user chose (`Asked.chosen`) and keeps two promises:

- A file that only another runner can run stays with that one. For Python, `only_pytest` in `run_config/python/pytest.rs` reads that
  from the file's text.
- Without a choice nothing changes for a project whose tests ran before. `usual` takes `unittest` only when pytest is
  surely not there.

A language that gets its second runner (`cargo nextest` beside `cargo test`, say) needs a `Group.runner` for the first time.
Then **Test runner** appears in its row. `Group.test` stays and names the first of them, and Automatic must go on taking the
runner that was there before. `runner` in `run_config/javascript/tests.rs` is the shorter example of the two.

`Group.offers` gives the configuration that a project gets without a file, with the same runner. If the language's
Create Test should write other code for it (a `TestCase` class here), that is in `Group.new_test`.

If a test of the new runner looks unlike the ones Lenz already finds, `crates/code-core/src/test_items.rs` must learn to find it, or no
button shows.

## The results

Lenz reads one JSON object per line from a file of the run (`Report.file`). `Event` in
[`test_report.rs`](../../crates/code-core/src/test_report.rs) is the format:

```json
{"event": "start", "framework": "unittest"}
{"event": "begin", "file": "/shop/tests/test_cart.py", "line": 8, "name": "CartTest::test_total"}
{"event": "example", "file": "/shop/tests/test_cart.py", "line": 8, "name": "CartTest::test_total", "status": "failed", "message": "AssertionError: 20 != 30", "kind": "text", "expected": "20", "actual": "30"}
{"event": "finish", "examples": 1, "failures": 1}
```

A test that begins and never ends counts as an error, so write `begin` where the tool says it. There are three ways to
get these lines. Take the first one that the tool allows:

1. **A reporter that the run loads.** Best: it has each test's place, both values of a comparison and every line as it
   happens. pytest, RSpec, Minitest, Vitest, Jest, Node and Bats take one from a variable or an option. unittest has no such way, so
   `sitecustomize.py` loads `lenz_unittest.py` as Python starts.
2. **The text it prints.** Go, Rust and Rattle: `Plan.tap` names the reader, which gets the run's own output. Take care that a line which a test
   prints cannot pass for a result.
3. **A file it writes.** Java, Bun and Blood: also a `Tap`, which looks for the file.

A reporter must not change what the run prints, how it ends or how it treats the tests, may load nothing that the project
could lack, and must do nothing in processes that the tests start. It runs on the oldest version of the language that
the guide names.

`report` may refuse with a reason. The tests then run without marks, and the reason is shown.

## The beginning of the command

`starts` gives the field **unittest starts with** and its grey text, `python -m unittest`. In both of the entry's commands, the one of
`Framework.plan` and the one of `Tests.plan`, set `Plan.start` to the number of arguments that belong to the beginning
(2 here: `-m unittest`, after Python itself). When the user types another beginning, `begin_with` in `run_config/starts.rs`
replaces exactly the program and those arguments. What Lenz needs must therefore stand after them, or in variables. Set
`beside: true` if a bare name should first mean the program next to the replaced one (`.venv/bin/pytest`).

Leave `starts` out where the tool's wrapper decides, as with Maven and Gradle. A language with a `Group.runner` needs it for each runner, since
the list shows those whose `shown` answers for the project.

## The debugger

A runner uses its language's debugger (`Group.debugger`) and needs nothing of its own as long as that debugger can start the plan's
program and arguments. `Plan.debugged` holds what must be added then: pytest turns its workers off there. A runner that
builds a program first, as `go test` does, says so in `Plan.build`: the debugger then builds with the
language's own tool and starts the program that comes out. Check there that it finds your runner's tests. `cargo test`
builds and starts them itself, and the debugger takes over each program as Cargo starts it (`run_config/rust/debug.rs`); C's and C++'s script does the same (`run_config/cpp/debug.rs`). A second debugger of a language is a line
in `TWO` in `run_config/debuggers.rs`: the *Tools* then offer both. One that
needs another debugger names it in `Plan.under`, as Bun does.

## The tests

- **The entry:** the commands for one test, a file, several and a folder, in the entry's own file, and a line for it in `ALL` in
  `run_config/starts.rs`. Two tests list every framework on purpose and must be extended: the menu of **+** in
  `session/tests/run_debug.rs` and, where its debugger starts it, `session/tests/python_debug.rs`.
- **The reporter:** `test_report/unittest.rs` compares its results with those of a real run that are kept as a file, and makes the run again
  when the tool is there.
- **A session with the real tool:** one test, a file, a folder, Rerun Failed Tests and Debug, as in
  `the_installed_python_runs_tests_with_unittest_and_django`. Such tests are `#[ignore]`d or return early without their
  variable (`LENZ_PYTHON_TESTS`), since the gate must not need the tool. Name the versions you ran it with in the guide.

Neither editor needs a change. If one does, the table lacks something: add it there, for all runners.

## The guides

- [Running tests](testing.md): its row in *Choosing the runner*, its language's part with the commands, what does not work, and
  the versions at the end.
- [Running and debugging](debugging.md): its `kind` and fields in the table of configurations.
- [Language servers](providers.md#the-tools-chosen-for-a-project): its id, where the user can choose it.
