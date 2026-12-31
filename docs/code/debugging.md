# Running and debugging

Lenz Code runs a project's programs and tests from **Run Configurations**, and debugs them with breakpoints,
stepping, the call stack, variables, watches and an evaluation console, in both the desktop and the terminal editor.
A configuration names the framework it runs with, so projects in several languages sit side by side in one opened
folder. Nothing of this runs, or takes memory, until you first choose Run or Debug.

| Language | Configurations | Tests from the editor | Debugger |
| --- | --- | --- | --- |
| [Ruby](#ruby) | Rails server and console, Rake, Ruby scripts, RSpec, Minitest | [RSpec, Minitest](testing.md) | the `debug` gem |
| [Go](#go) | Programs (`go run`), tests (`go test`) | [`go test`](testing.md#go) | Delve |
| [Python](#python) | Scripts and modules, Django's server, tests (pytest, unittest, Django's) | [pytest, unittest, Django's](testing.md#python) | debugpy |
| [Java](#java) | Main classes and Spring Boot applications, single files, Maven goals, Gradle tasks, tests (JUnit, TestNG) | [Maven's and Gradle's](testing.md#java) | java-debug, in Eclipse JDT LS |
| [Kotlin](#kotlin) | Main functions and Spring Boot applications, with Java's Maven, Gradle and JUnit | [Maven's and Gradle's](testing.md#kotlin) | java-debug, as Java |
| [JavaScript, TypeScript](#javascript-and-typescript) | Scripts of `package.json`, files with Node or Bun, tests (Vitest, Jest, Node's, Bun's) | [Vitest, Jest, Node's and Bun's](testing.md#javascript-and-typescript) | js-debug; Bun's own |
| [Rust](#rust) | Binaries and examples (`cargo run`), tests (`cargo test`) | [`cargo test`](testing.md#rust) | LLDB; [GDB](#lldb-or-gdb) on Linux |
| [C, C++](#c-and-c) | CMake targets, tests (GoogleTest, Catch2, CTest), one file, any program with its build command | [GoogleTest, Catch2](testing.md#c-and-c) | LLDB; [GDB](#lldb-or-gdb) on Linux |
| [Blood](#blood) | Programs (`blood run`), tests (`blood test`) | [`blood test`](testing.md#blood) | LLDB, for programs |
| [Shell scripts](#shell-scripts) | Scripts for bash, sh, zsh, dash and ksh, tests (Bats) | [Bats](testing.md#shell-scripts) | none |
| [Rattle](#rattle) | Programs (`bazel run`), tests (`bazel test`) | [`rattle_test`](testing.md#rattle) | none ([why](#rattle)) |
| [dbt](#dbt) | `dbt build`, `run`, `test`, `seed`, `snapshot`, `compile` | [Models and tests](testing.md#dbt) | none |
| Any other | **Command**: any program with its arguments | not yet | not yet |

Linux and macOS (the program runs in a terminal tab); native macOS is unverified.

## Run Configurations

**Run → Run…** (Alt+Shift+F10) and **Run → Debug…** (Alt+Shift+F9) list the project's configurations; type to filter,
Enter to start one. What Lenz finds by itself needs no setup (a Rails app's server and console, a Go module's programs
and tests, a Django project's server, a Spring Boot application, a package's `dev` script, a Cargo workspace's binaries, a CMake project's programs), and the list ends with the open file, when Lenz can
run its kind (also **Run Current File** / **Debug Current File**).

The top bar holds a **run widget**, as RubyMine's: the chosen configuration's name (a click lists the project's
configurations to choose another, each with its kind's icon, then **Edit Run Configurations…**), **▶ Run** and
**Debug**. While the chosen one's own program runs, a mark before the name says so, and the buttons are **Rerun**,
**Debug** and **■ Stop**. The first configuration is chosen when a project opens, and whatever is started from anywhere
becomes the choice; the last run of tests is in the list too, marked `last test run`; **Choose Run Configuration…**, **Run Selected Configuration** and **Debug Selected Configuration**
are the same in the Run menu. It gives way first in a narrow window or terminal.

**Run → Edit Run Configurations…** opens the Run/Debug Configurations dialog, laid out as RubyMine's: the project's
configurations in a tree by framework on the left, with **+**, **−** (Delete in the tree) and **Copy** (Ctrl+D) above
it, and the selected configuration's fields on the right, each labelled and in the order of its framework.

**+** (Insert or Ctrl+N) opens a menu of the frameworks: **In this project** first, with what Lenz found and the folder
it found it in (`Rails server · backend`), then each language's, and **Command** and [**Compound**](#compound) under
Other. Up, Down, Home and End choose one,
Enter or a click adds it, with its working folder filled in when it was found in one.

Arguments are typed as in a shell (`--pid 'tmp/my pid'`) and environment variables as `NAME=value` pairs. A field with
usual values lists them under it (its ▾ or Alt+Down, F4 in a terminal) and takes any other typed. Working directory's
folder button (`…` in a terminal) lists the project's folders as a tree, the project folder first; typing in the list
narrows it to the folders whose path holds what is typed. The fields edit as the app's others: a double-click takes a
word, a triple-click all of it, and the platform's shortcuts copy, cut and paste. A field that cannot take what is
typed turns red and says why, and the dialog then cannot apply. Below the fields, a strip shows the command line they
make (**Command** in a terminal). Tab moves between the tree and the fields.

Nothing is written until **Apply**, **OK** (Enter), **Run** or **Debug**, which write every changed, added and removed
configuration at once (each one's table rewritten in place, the rest of `.lenz/run.toml` and its comments kept) and,
for Run and Debug, start the selected one. **Cancel** (Esc) drops them. A tab with unsaved changes to the file is never
written over (save or revert it first), and a tab showing it without changes shows the saved file. Configurations Lenz
finds show as *detected* until changed, which writes them to the file. **Open run.toml** at the dialog's foot opens the
file itself. In a terminal the dialog is the same, its buttons also on Alt+R (Run), Alt+D (Debug), Alt+A (Apply) and
Alt+O (the file).

The tree ends with the project's [**Tools**](#choosing-the-tools): which Ruby, Node or other version it uses.

### Several projects in one folder

Lenz looks for projects in the opened folder and in its subfolders, by the files a language's projects have (a
`Gemfile`, `gems.rb` or `bin/rails` for Ruby, a `go.mod` for Go, a `pyproject.toml`, `manage.py`, `requirements.txt` or
the like for Python, a `pom.xml`, `build.gradle` or `settings.gradle` for Java and Kotlin, a `package.json` for JavaScript, a `Cargo.toml` for Rust, a `CMakeLists.txt` for C and C++,
a `package.blood` or `workspace.blood` for Blood, a `src/main.rt` or `src/lib.rt` for Rattle), in the project's file list, so ignored
folders are left out. What one in a subfolder offers carries the folder's name, `backend: Rails server`, and runs from
there; at most 20 subfolders of a language are offered, the nearest first. The list follows the files: a project added,
renamed or deleted while Lenz is open appears or goes. Run Current File runs a file from the nearest project above it.

### Compound

A **Compound** starts several of the project's configurations together: a Rails server and the front end's dev server,
or a Go service, say. It has no program of its own. In the dialog its field **Configurations** lists the project's programs, those Lenz
found included: a click or Space ticks one, Up and Down go through them. A found one is written to the file when it is
ticked, since a compound names configurations of the file. Renaming a configuration renames it in the compounds that
list it; deleting one leaves its name there, marked as missing.

Run starts them all at once, each in its own tab, and says what became of each (`running web · api was already
running`); one that cannot start does not keep the others from starting. Debug debugs those whose language has
a debugger and runs the rest. Stop and Rerun act on all of them, and each can still be stopped or run again alone. A
compound starts programs only: not tests, and not another compound.

### .lenz/run.toml

**Open .lenz/run.toml** opens the file, creating it with the detected configurations as an example. It can be committed
for the whole team. Each configuration is a `[[configuration]]` table:

```toml
[[configuration]]
name = "API"
kind = "command"                 # what it runs with
program = "bin/api"              # a path in the project, or a program on PATH
args = ["--port", "8080"]        # args, env and cwd are optional for every kind
env = { LOG = "debug" }

[[configuration]]
name = "Billing specs"
kind = "rspec"
cwd = "engines/billing"          # inside the project
path = "spec/models"             # read from cwd, as every path here
test = "is valid"                # one test by its name; every one when left out

[[configuration]]
name = "All"
kind = "compound"                # starts others of this file together
configurations = ["API", "web"]
```

| `kind` | Its own fields |
| --- | --- |
| `command` | `program` |
| `rails-server` | `host`, `port`, `environment`, `ruby_args` |
| `rails-console` | `environment`, `ruby_args` |
| `rake` | `task`, `environment`, `ruby_args` |
| `ruby` | `script`, `ruby_args` |
| `rspec`, `minitest` | `path`, `test`, `environment`, `ruby_args` |
| `go` | `package`, `build_args` |
| `go-test` | `package`, `test`, `build_args` |
| `python` | `script` or `module`, `python_args` |
| `django` | `host`, `port`, `python_args` |
| `pytest`, `unittest`, `django-test` | `path`, `test`, `python_args` |
| `java` | `main_class`, `vm_args` |
| `maven` | `goals` |
| `gradle` | `tasks` |
| `junit` | `test` |
| `package-script` | `script` |
| `node`, `bun` | `file`, and `node_args` or `bun_args` |
| `vitest`, `jest`, `node-test`, `bun-test` | `path`, `test` |
| `cargo` | `bin` or `example`, `package`, `cargo_args` |
| `cargo-test` | `package`, `target`, `test`, `cargo_args` |
| `cmake` | `target` or `file`, `cmake_args`, `build_dir` |
| `cpp-test` | `target`, `test`, `cmake_args`, `build_dir` |
| `ctest` | `cmake_args`, `build_dir` |
| `c-file` | `file`, `compiler_args` |
| `c-program` | `program`, `build` |
| `blood` | `entry`, `blood_args` |
| `blood-test` | `target`, `test`, `blood_args` |
| `rattle` | `target`, `bazel_args` |
| `rattle-test` | `target` |
| `compound` | `configurations` (names; it takes no `args`, `env` or `cwd`) |

A configuration in the file with a detected one's name replaces it. An entry Lenz cannot use, such as a `kind` a newer
Lenz added, spoils only itself: the dialog lists it under **Not understood** with its reason, Run says the same, and
Lenz keeps its text as written; the rest work. A mistake that makes the whole file unreadable is said when you open
Run… or Debug…, and the detected configurations stay available. Lenz writes the file only to create it and when you
save, delete or import in the dialog.

### Choosing the tools

Which Ruby, Go, Python, JDK, Node or Rust toolchain a project uses is shown, and chosen, at the end of the dialog's
tree: under **Tools** each project has a row for each of its languages (`shop · Ruby`). **Run → Choose Tools for This
Project…** opens the dialog on the open file's row. The row's first field lists the versions installed on your computer
with who installed them. Choose one, then Apply or OK. Runs, tests, Debug, the language server, formatters and linters
of that project use it from then on. The dialog can be used for this in a project without any configuration. The fields below
it are for the project's tests: [which runner they have and what its command starts with](testing.md#choosing-the-runner).

- **Automatic** is what Lenz does when nothing is chosen: the version that the language's part below describes. The
  field names what that is.
- **Choose a program…** takes any other: type the path of the program (`/opt/node/bin/node`) or of its folder.
- Projects inside another one are folded under it (▸, or Right and Left in the tree). They follow its choice (**As in
  shop**) until they have one of their own.
- Lenz looks for versions only when you open the list, and installs none.

| Language | Where Lenz looks |
| --- | --- |
| Ruby | mise, asdf, rbenv, `~/.rubies` and `/opt/rubies` (ruby-install, chruby) |
| Go | mise, asdf, `~/sdk` (`go install golang.org/dl/…`), `/usr/local/go` |
| Python | The project's `.venv` or `venv`, its environments of Poetry and Pipenv, all of conda's |
| Java, Kotlin | SDKMAN, mise, asdf, `/usr/lib/jvm`, `~/.jdks`, macOS's `Library/Java/JavaVirtualMachines`; only JDKs that have a compiler |
| JavaScript, TypeScript | mise, nvm, fnm, Volta, asdf |
| Rust | rustup's toolchains |
| Blood | `~/.blood/toolchains`, where Blood's installer and `blood toolchain` put them |

The variables that move those folders (`NVM_DIR`, `ASDF_DATA_DIR`, `RUSTUP_HOME` and the like) are followed when Lenz
was started with them. What a choice does:

- Its programs come first on the `PATH`, and it sets what else the language needs (`GOROOT`, `JAVA_HOME`,
  `VIRTUAL_ENV`, `RUSTUP_TOOLCHAIN`, or Ruby's gem folders in place of another Ruby's). Programs that mise or asdf start,
  such as `pnpm` or `mvn`, get it too.
- It holds for every language of a run: `rails server` with a `package.json` beside it finds the Node chosen there.
- A chosen version that is gone stops the run and says so, and its language server does not start. No other version runs
  in its place. Only formatters still work: ruff and black from the `PATH`, erb_lint and haml-lint as without a choice.
- A configuration whose own variables set `PATH` finds its programs there, and the choice is not used, except
  a chosen Python, which still runs. One that sets `JAVA_HOME` or `GOROOT` chooses that language itself.
- A chosen Ruby needs `ruby-lsp` among its own gems. Without it the row gives the command that installs it.
- One language server can serve several projects. When it goes by another project's choice, the row says so.
- The server uses a version inside the project, such as a `.venv`, or a Python environment in a folder around it (your
  home folder aside), only in [a folder you trust](providers.md#project-tools-and-folder-trust). Until then the row says
  so.

#### LLDB or GDB

The rows of Rust and of C and C++ have a **Debugger** on Linux: **LLDB** or **GDB**. It is one choice for all your projects in that
language. **Automatic** is LLDB, and Lenz never takes GDB by itself. On macOS there is LLDB alone. What differs is said
[for Rust](#gdb-for-rust) and [for C and C++](#lldb-and-gdb). The path of a debugger that is not on the `PATH` is
[written by hand](providers.md#debugging-rust); choosing the other one here takes that path away.

A version or a runner that you choose is yours alone. It is saved [in `providers.json`](providers.md#the-tools-chosen-for-a-project), never in the
project, and for the project's folder: another worktree or clone has its own. An open window of Lenz Code takes over
what another one saves.

**What it does not change:**

- `pnpm` and `yarn` installed by Volta keep the Node that `package.json` pins.
- A `go.mod` that asks for a newer Go than the chosen one gets it from Go itself (`GOTOOLCHAIN`), and a Gradle build with
  a Java toolchain of its own compiles with that.
- The terminal keeps your shell's versions, and Eclipse JDT LS and the TypeScript servers keep the ones they run on.

Tried on Linux with mise, asdf, fnm, Volta, SDKMAN, rustup, Poetry, Pipenv and micromamba; nvm, rbenv, chruby and macOS
are not tried yet.

### Where a program runs

The program runs in a tab of the **Run** window, in its working folder, with the tools [chosen](#choosing-the-tools) for
its project. When none are, it runs with the environment its language server's settings give (Ruby's: `providers.ruby-lsp`; Go's: `providers.gopls`; Python's: `providers.pyright`; JavaScript's and
TypeScript's: `providers.typescript-language-server`; Rust's: `providers.rust-analyzer`; C's and C++'s: `providers.cpp`; Blood's: `providers.blood`; [Java's](#java) is your own). Each configuration has its own tab, which its next run takes again.

A configuration of a test framework is a [test run](testing.md): it runs in the tests' own terminal tab, its results
show [in that tab](testing.md#test-results) and beside the tests, and Show Test Difference, Rerun Last Test Run and Rerun Failed Tests work on it. It can run
beside programs.

### Several programs at once

Any number of configurations run or are debugged side by side, each once: starting one that runs says so. The run
widget's list shows what each does (`running`, `debugging`, `paused`) with a **■** that stops it and keeps the list open.

**Stop Run or Debug** (Ctrl+Shift+F2) and **Rerun Program** (Ctrl+F5) act where you are:

| Where | What they stop or run again |
| --- | --- |
| The run widget's buttons | The chosen configuration's program |
| The Run window: its **↻** and **■**, or the keys while it has the focus | The front tab's program |
| The Debug window: its toolbar, or the keys while it has the focus | The program it shows |
| The widget's open list | Stop only: the highlighted configuration's program |
| The keys anywhere else | Stop: the chosen configuration's program, or the only one that runs. Rerun: the configuration or debugged test started last (tests run without the debugger have Rerun Last Test Run) |

Neither asks a question: Rerun stops the program and starts it again, run or debugged as before. A second Stop ends a
debugged program whose debugger does not react. Closing a tab whose program runs, or the window, still asks.

## Breakpoints

As in RubyMine, click a **line number** of a file in a language Lenz debugs, or press **Toggle Breakpoint** (Ctrl+F8)
on the caret's line, to add or remove a breakpoint. In a template (`.erb`, `.haml`, `.jbuilder`, `.slim` and the like)
a click on a line number still selects the line until the file has a breakpoint; Toggle Breakpoint sets the first. In
other files Toggle Breakpoint says that Lenz has no debugger for them yet, and a breakpoint kept there from before
stays, faded, until removed. In the desktop app the breakpoint takes the number's place; a terminal keeps a narrow
column for it beside the numbers, which a click works on too. With the pointer on a line number, a faint breakpoint
shows where a click adds one. On a changed line, the change bar at the numbers' left edge still shows the change. No
program needs to be running: breakpoints are kept with the project and sent to the debugger when Debug starts.

| Mark | Meaning |
| --- | --- |
| ● (red) | A breakpoint |
| ● (faded) | Not set yet: its file is not loaded (Rails loads files on first use), or the line has no code; or no debugger reads the file |
| ◆ | A breakpoint with a condition, or a logpoint |
| ○ | A disabled breakpoint |
| ➤ (accent) | Where the program is stopped: a pointer in the desktop app, with the breakpoint's dot inside when it is on one |

Breakpoints follow their lines as you edit, and find their lines again by their text when the file changes on
disk. Set them before Debug or while it runs: they are sent at once. They are saved for the project (beside its
bookmarks, in Lenz's state folder) and come back when it opens again. **Remove All Breakpoints** clears them.

On the caret's line, **Set Breakpoint Condition…** (Ctrl+Shift+F8) asks for a condition, in the program's language: the
debugger stops there only when it is true. **Set Logpoint…** asks for a message, `{expressions}` in braces, that the
debugger prints to the console instead of stopping. Both add the breakpoint when the line has none, offer the current
text again, and have a row that removes it. **Set Hit Count…** stops only on some of the line's hits: `5` the fifth
only, `>= 5` from the fifth on, `> 5` after five, `% 5` every fifth (`==`, `!=`, `<`, `<=` too); the chooser says what
the typed count means and refuses one it cannot read. A debugger that is too old for a hit count, a condition or a log
message gets no such breakpoint: it shows as not set and says why. **Enable / Disable Breakpoint** keeps a breakpoint
in place without sending it. **Show Debugger** lists every breakpoint (with no debug session too); Enter on one opens
its line.

**Stop on Exceptions** (a remembered toggle) stops wherever any exception is raised in Ruby, and where one [leaves the
project's code](#debugpy) in Python and [nothing catches it](#java-debug) in Java, Kotlin, JavaScript and TypeScript, at every [panic](#lldb) in Rust, every [trap](#debugging-blood) in Blood, and every `throw` in C++. Go has no such choice: it always
stops at a [panic that ends the program](#delve).

## Debugging

![Lenz Code in a dark theme, paused in a Ruby program: the tool window bar at the left edge, the stopped line tinted with the accent and the values its lines name after their text, and below it the Debug window with its heading and icon toolbar, the tabs Threads & Variables, Console, Breakpoints and Output, the thread and its whole stack beside the evaluate line and the local variables](../images/code-debugger.png)

Choose **Debug…** and a configuration (or **Debug Current File**, or **Debug Test at Caret**, which runs the test
runner's own command under the debugger and still records the test's result). A **Command** is debugged as a Ruby
program in a project with Ruby; elsewhere Debug is off for it and says why. A command of another language (`make`
beside a Rails app) runs all the same, but its session stays at *Starting…* until Lenz gives up after two minutes: Run
it instead. The program starts in the **Run**
panel, apart from your own terminals; Lenz connects and the program runs until a breakpoint. Then:

- the editor opens the stopped line, its whole width tinted with the accent (a breakpoint's line faintly red), and the
  **Debug window** opens at the bottom, laid out as RubyMine's debugger: one window, its parts in tabs instead of panels
  stacked on each other. Its heading says what happened in plain words and where: *Paused at a breakpoint ·
  PostsController#index · posts_controller.rb:10* (or *Paused after a step*, *Paused on an exception: …*, *Running*,
  *Ended (exit code 0)*), after a dot in the desktop app that says the same by its colour. On the left the thread shown
  (Enter or a click lists the others, to choose one; the steps then act on it) and its whole stack, each frame's method
  first and its place dimmed after it (a library's name before its file: `actionpack · rendering.rb:199`,
  `chi · mux.go:71`, `django · base.py:199`, `spring-web-6.2.7 · X.java:12`, `express · router.js:47`), frames outside the project dimmed whole
  (Enter or a click on one shows its variables and opens its line), and beside them the variables. A row of tabs under
  the heading switches the window: **Threads & Variables** (the frames and the variables), **Console**, **Breakpoints**
  and **Output**, the program's own terminal (the Rails log, and the place to type into a Rails console) (Alt+1…Alt+4,
  or a click). Console, Breakpoints and Output take the whole window;
- at the top of the variables, the **evaluate line**: type an expression and Enter evaluates it in the selected frame,
  its answer the first row, a tree to open (`= user #<User id: 3>`); Shift+Enter (Alt+Enter in a terminal) adds it as a
  watch instead. Below it the watches (◉), each a tree to open too, then the frame's scopes (locals, with their
  `{Type}` where the value does not say it, instance variables under `self`, a finished method's `return value`,
  globals): Enter, a click on ▸, or Right and Left open and close them; the wheel scrolls them, and Delete removes a
  selected watch. Tab moves the keys between the frames, the evaluate line and the variables; **Show Debugger** gives
  them to the evaluate line, ready to type. **Breakpoints** lists each one's place, its line's code and what it does
  besides stopping (its condition, log message, hit count). When the debugger cannot read another thread's stack, Lenz
  says so instead of showing frames. In a narrow panel the frames are a tab of their own (Alt+1);
- with more than one program debugged, the heading starts with the name of the one it shows, and says how many others
  wait (`web ▾ · 1 more paused`): a click, or **Choose Debugged Program…** in the Debug menu, lists them, each with
  what it does and where it stopped. Frames, variables, console and steps are those of the program shown. A program that
  stops comes to the window by itself, unless another one is paused there: then it waits in the list, and a message
  names it and its line;
- the keys go to the stopped line, also from a focused terminal tab;
- the lines above the stop show the values of the variables they name after their text (`count = 1  @user = #<User id:
  3>`), in italics in a muted accent, as RubyMine's inline debugger does (up to 40 lines above, four values a line),
  and so does the caret's line anywhere in the stopped frame's file, like inline blame (eight values). The values are
  the frame's now, not when that line ran. **Show Values Inline** (Debug menu, remembered) turns them off and on;
- Lenz comes forward, as RubyMine does, so a stop is seen while the browser that sent the request has the screen: the
  desktop window comes to the front; a terminal, which cannot raise its window, rings its bell and sends a desktop
  notification (OSC 9 and 777: iTerm2, kitty, WezTerm, foot, Ghostty and others). **Bring Lenz Forward on Breakpoint**
  (Debug menu, remembered) turns it off;
- resting the pointer on a variable shows its value and type in a popup, also with Documentation on Hover off, and
  **Quick Documentation** (Ctrl+Q in the desktop app, the command menu in a terminal) does the same at the caret.
  Locals, `@instance`, `@@class` and `$global` variables and `self` are read without running the program's code; a
  method name keeps its documentation (use Evaluate Expression… to call one). A value shows as in the variables view: a
  Ruby one as its `inspect` (an ActiveRecord relation runs its query to show its records), a Go one as Go writes it, a
  Python one as its `repr`, a Java or Kotlin one as its `toString`, a JavaScript one by its class and fields (`Cart {items: Array(2)}`), a Rust one by its
  fields (`{id:1, items:size=2}`);
- the panel's heading is a toolbar of icons, as RubyMine's: **Rerun** and **Stop** (Ctrl+Shift+F2); **Resume** (F9)
  and **Pause**; **Step Over** (F6), **Step Into** (F7) and **Step Out** (Shift+F7); **Evaluate…** (Alt+F8) and
  **Watch…**; **View Breakpoints** and **Mute Breakpoints**. Resting the pointer on one names it and its key, or why it
  cannot run now, and those that cannot are dimmed (stepping while the program runs). A terminal draws them as `↻ ■
  ▶ ‖ ↷ ↓ ↑ = ◎ ● ⊘` and names the one under the pointer in the heading;
- **Mute Breakpoints** (the toolbar's ⊘, or the Debug menu) lets the program run past every breakpoint and exception
  stop, to go on using the app without removing them: they stay, dimmed in the gutter, and come back when it is
  turned off. It holds for the next debug session too, until Lenz quits; **Run to Cursor** still stops at the caret's
  line;
- a variable's row, in the variables view or the Evaluate window, is selected with a click; Ctrl+C (Cmd+C on macOS),
  Copy in the Edit menu or **Copy Value** copies its whole value, which the row cuts to its width. A right-click on a
  row opens its menu, as RubyMine's: **Copy Value**, **Copy Name**, **Evaluate Variable…** (the Evaluate window with
  the expression that reads it, such as `custom_reports[0]["group"]`, evaluated), **Add to Watches** and **Remove
  Watch**; over the Evaluate window the menu leaves the window as it was. The Evaluate window's answer scrolls
  with the wheel.

| Command | IntelliJ preset | VS Code preset |
| --- | --- | --- |
| Resume Program | F9 | Ctrl+F9 |
| Step Over | F6 | F6 |
| Step Into | F7 | F7 |
| Step Out | Shift+F7 | Shift+F7 |
| Run to Cursor | Alt+F9 | menu |
| Toggle Breakpoint | Ctrl+F8 | F9 |
| Evaluate Expression… | Alt+F8 | Alt+F8 |
| Pause Program, Add Watch…, Show Debugger | menu | menu |

RubyMine's F8 and Shift+F8 (Step Over, Step Out) are Next and Previous Problem in Lenz, so stepping uses F6, F7 and
Shift+F7; rebind them in **Keymap…** if you like. The step and resume keys also work while the terminal has the keys
(a debugged server's log is there).

**Evaluate Expression…** (Alt+F8, or the panel's Evaluate…) opens the **Evaluate** window, as RubyMine's: the code
fragment above (starting from the selection, or the name at the caret, or what it held last) and its answer below, a
tree to open (an object's instance variables, an Array's elements, a Hash's pairs). The code can be an expression or
many lines, such as a method pasted, defined and called: Enter evaluates it in the selected frame, Shift+Enter
(Alt+Enter or Ctrl+O in a terminal) starts a new line, a paste keeps its lines, Tab moves between the code and the
answer, and Escape closes it. It can change state (`user.name = "x"`), and the debug view's variables and watches are
read again after it. **Add Watch…** adds an expression the debugger evaluates at every stop (as the evaluate line's
Shift+Enter does); **Remove Watch** (Delete) removes the one selected.

**Run to Cursor** (Alt+F9) continues to the caret's line, through a breakpoint there that lasts until the next stop.

**Stop** ends a debugged program through the debugger (no question asked). The debug view stays after the program
ends, with its console, until another program is debugged; **Show Debugger** brings it back after another list replaced
it.

## Tool windows

As in RubyMine, the windows at the bottom take turns there instead of stacking: the **Terminal** (your shells, as
many tabs as you open, each its own), **Run** (the programs Lenz starts: Run configurations and test runs) and
**Debug**. Showing one hides the others; the Debug window shows its program's output on its Output tab, so a debugged
program's log is never a second panel. The **tool window bar** at the window's left edge has a button for each, the
Explorer at its top: a click shows that window, a second click hides it, the one showing is filled, and the pointer
on one names it and its keys. **Show / Hide Run** and **Show / Hide Debug** do the same from the menus and Find
Action, and **Tool Window Bar** (View menu, remembered) turns the bar off. A terminal draws the bar as a column of
signs from 100 columns on and names the one under the pointer beside it.

## Ruby

Ruby's configurations are a **Rails server** (IP address, Port, Server arguments, Environment, Environment variables,
Ruby arguments, Working directory), a **Rails console**, a **Rake task** with its arguments, a **Ruby script**, and
**RSpec** and **Minitest** with a file or folder (all of them when empty; one file for Minitest outside a Rails app)
and one example or test by name. A Rails app (an executable `bin/rails`) offers its server and console with no setup.
Environment lists development, test, production and the app's own `config/environments`. Ruby arguments go to Ruby
through `RUBYOPT`. A Rails server's IP address, port or environment is not passed a second time when its Server
arguments set it (`-b 'ssl://…'`).

Programs run with the [chosen](#choosing-the-tools) Ruby, else the one the project's Ruby LSP uses
(`providers.ruby-lsp`, as for [test runs](testing.md)),
Bundler's executables through the bundle, and Spring disabled.

Attach to Debugger… and the RubyMine import are offered only in a project with Ruby: one Ruby file or a `Gemfile` is
enough.

### The debug gem

Debugging uses Ruby's own [`debug` gem](https://github.com/ruby/debug) (`rdbg`), which Rails 7 and later put in every
new app's Gemfile: Lenz starts your program under it and talks to it over the Debug Adapter Protocol.

- The bundle must include the gem: Debug says so when `Gemfile.lock` lacks it. Without a Gemfile, the `rdbg` on the
  Ruby's `PATH` is used, and Debug says how to install it when there is none. Ruby 3.1 or later is tested; the gem
  supports 2.7.
- `binding.break` and `debugger` in your code stop too.
- In the Evaluate window and the evaluate line, a line starting with `,` is one of the gem's own commands (`,info`,
  `,help`).
- Step Out stops on the method's return, showing its value (the gem's `finish`); Step Over from there returns to the
  caller.
- The gem Ruby 3.3 bundles (1.9) has no hit counts.
- The gem reads another thread's stack only while that thread is paused in Ruby code, not while it waits in a blocking
  call (a queue, IO, `sleep`); debug 1.9 and older read only the thread that stopped.
- Puma in cluster mode (`workers` above 0) is not supported: breakpoint changes do not reach every worker. Rails'
  development `puma.rb` runs single mode.

**Attach to Debugger…** (Debug menu) lists the Ruby programs on this machine that serve the debug gem, by process and
command line, and attaches to the one you choose; the program keeps running until a breakpoint. Start a program for
it with `rdbg --open` (`bundle exec rdbg --open -n -c -- bin/rails server`), or with `RUBY_DEBUG_OPEN=true` in its
environment, which is how a server started by `bin/dev` (Foreman) is debugged: put `RUBY_DEBUG_OPEN=true` before
`bin/rails server` in `Procfile.dev`. **Stop** detaches; the program goes on.

### Import from RubyMine

**Import RubyMine Run Configurations** (also **Import from RubyMine…** at the dialog's foot, Alt+I in a terminal,
which adds them to its list, to apply with the rest) reads RubyMine's `.run/*.run.xml`,
`.idea/runConfigurations/*.xml` and the shared ones in `.idea/workspace.xml`, and adds them to the file: Rails server
(its port, IP address and environment as those fields), Rails console and IRB, Rake (its task arguments as
`task[a,b]`, Trace, Dry Run and Prerequisites as flags), Ruby scripts, RSpec and Test::Unit/Minitest runs (their file
or folder and example or test name), and shell scripts, with their environment variables, Ruby arguments and working
folder. `$PROJECT_DIR$`, `$MODULE_DIR$` and `$USER_HOME$` are expanded and paths in the project become relative.
Templates and temporary configurations are left out; the status bar names each one left out and why (remote debugging:
use Attach to Debugger…; a type with no Lenz counterpart; a working folder outside the project; a name the file has
already). Importing again adds only new names.

## Go

A folder with a `go.mod` offers its programs (the `main.go` beside it, and each in `cmd/`) and **go test** for all its
tests. A **Go program** has a Package (its list holds the programs in `cmd/`), Program arguments, Environment variables,
Go arguments (for `go` itself: `-race`, `-tags=e2e`) and a Working directory; **go test** has a Package (every one when
empty), a Test name (`TestTotal`, or a pattern as `-run` takes it) and Test arguments, which go to the tests after
`-args`:

```toml
[[configuration]]
name = "API"
kind = "go"
cwd = "api"                      # the module's folder, or one inside it
package = "./cmd/api"
args = ["--port", "8080"]
build_args = ["-race"]

[[configuration]]
name = "Store tests"
kind = "go-test"
cwd = "api"
package = "./store"              # "./..." (all of them) when left out
test = "TestTotal"
```

**Run Current File** runs the package of the open file, since a program may need the others in its folder; a file with
`//go:build ignore`, or in no module, runs alone. Only a file of `package main` can be run; a test file's tests have
[their own buttons](testing.md#go).

Programs run with the [chosen](#choosing-the-tools) Go, else the `go` that gopls uses (`PATH` in the environment of
`providers.gopls`), so an editor opened from the Dock or a desktop launcher finds it too; the message at the start
names it.

### Delve

Debugging uses [Delve](https://github.com/go-delve/delve) (`dlv`), Go's own debugger. [Language Tools](providers.md#language-tools)
installs it, 12 MB from its GitHub release; or install it yourself with `go install github.com/go-delve/delve/cmd/dlv@latest`.

Lenz takes the one it installed (`debugger` under `providers.gopls`), else looks on that `PATH`, then where `go install` puts programs
(`GOBIN`, `GOPATH/bin`, `~/go/bin`). When there is none, Debug says so and offers **Install Delve…**. Delve builds the program without optimizations, into Lenz's private folder,
starts it and waits for Lenz; the build's messages and the program's output are in the Output tab. A first build can
take minutes, and Stop ends it.

- A program stops by itself at a **panic** that ends it and at a fatal error, with the stack that led there. A panic the
  program recovers from does not stop it: set a breakpoint in the deferred function for that. Mute Breakpoints lets it
  run past these stops too.
- The list of threads shows **goroutines**, those of Go's own runtime left out.
- **Evaluate** reads variables, fields, indexes and `len(x)`; `call f(x)` runs a function of the program, and Delve says
  what it cannot call.
- **Tests** are debugged one package at a time: a configuration of `./...` runs, and Debug says to name a package. The
  time limit of `go test` does not count while debugging.
- Each release of Delve supports some Go versions; with another it says so in the Output tab. Tested: Go 1.27 with
  Delve 1.28.
- A project opened through a linked folder works: Lenz gives Go the folder's real name.
- Not yet: attaching to a running Go program, and debugging a Command in a project without Ruby.

## Limits

- Not yet: attaching to a container or another machine (TCP with path mapping). Breakpoints moved by typing are saved
  with the next breakpoint change (their line's text finds them again either way); two windows on one project save over
  each other's breakpoints.
- The protocol findings behind this, with measurements, are in
  [the research note](../research/ruby-debugger-dap.md); startup, input, idle and memory against the release before
  this work are in [the performance comparison](../research/ruby-debugger-performance.md) (no measurable change).

## Python

A folder with a `manage.py` offers its **Django server**, and one with pytest's settings, a `conftest.py` or test files
offers **pytest** for all its tests. A **Python script or module** has a Script (a file) or a Module (as after
`python -m`), Program arguments, Environment variables, Python arguments (for Python itself: `-X dev`) and a Working
directory; a Django server has an IP address, a Port and Server arguments; **pytest** has a Test file or folder, a Test
name (`TestCart::test_total` in a file, else a part of a name) and Pytest arguments:

```toml
[[configuration]]
name = "Import"
kind = "python"
cwd = "backend"
script = "scripts/import.py"     # or module = "shop.worker"
args = ["--all"]

[[configuration]]
name = "Web"
kind = "django"
cwd = "backend"
port = 8001

[[configuration]]
name = "Cart tests"
kind = "pytest"
cwd = "backend"
path = "tests/test_cart.py"
test = "TestCart::test_total"
```

**Run Current File** runs the open file as a script, and a package's `__main__.py` as its package (`python -m shop`). A
test file's tests have [their own buttons](testing.md#python).

Programs run with the [chosen](#choosing-the-tools) Python, else the project's own: the environment set for Pyright (`venv` in `pyrightconfig.json` or
`[tool.pyright]`, or `pythonPath` in Lenz's provider settings), else the nearest `.venv` or `venv` folder from the
working directory up to the opened folder, else `python3` on the `PATH` in the environment of `providers.pyright`. The
message at the start names it (`Python: backend/.venv/bin/python`). An environment that the project names and that is
gone is said, and no other Python runs in its place.

### debugpy

Debugging uses [debugpy](https://github.com/microsoft/debugpy), which must be installed in the project's environment;
Debug says how when it is not there:

```sh
uv add --dev debugpy                        # in a project of uv's
.venv/bin/python -m pip install debugpy     # in any other
```

The program starts once debugpy is ready, in about half a second: the Debug window says *Starting…* until then, and the
program's tab opens with it.

- **Stop on Exceptions** stops where an exception leaves the project's code: a test or a Django view that fails, an
  error that ends the program or a thread. One that the project catches with `except` does not stop, nor do `sys.exit`, a
  skipped test, `pytest.xfail` and a cancelled task; a failure in a test marked `xfail` does. The stop shows the project's
  own line, also when a library raised. An error that a test expects is one debugpy cannot always tell: up to Python 3.11
  it stops at each `with pytest.raises(…)`, `with self.assertRaises(…)` and `with suppress(…)`, and in every version at
  `assertRaises(Error, function)`.
- **Step Into** goes into libraries, as in Ruby and Go; their frames are dimmed.
- **Evaluate** runs any Python in the selected frame, and `x = 1` changes a variable. Breakpoint conditions are Python
  too.
- A debugged **Django server** runs with `--noreload`, since its reloader runs the server in another process, where no
  breakpoint stops: Rerun (Ctrl+F5) after a change.
- While **tests** are debugged, pytest-xdist's workers and pytest-cov's coverage are off, also when the project's
  settings turn them on: a breakpoint does not stop in a worker, and coverage takes the debugger's place on Python 3.11
  and older.
- A project file named like one of Python's own modules (`queue.py`, `json.py`) does not disturb the debugger, unless
  `PYTHONPATH` holds its folder: then debugpy itself loads it, and does not start. In a debugged program `import queue`
  gives Python's own, which debugpy has loaded before.
- Not yet: programs that the debugged one starts, breakpoints in templates (Django's, Jinja's), and attaching to a
  running program.

debugpy opens ports on this computer (`127.0.0.1`), which other users of it can reach. Usually one of them lets any program
control the debugged one without a password; Lenz starts debugpy with that port closed, and does not start a debugpy
where it cannot be closed. Two others open during a session. One is between debugpy's own parts and asks for a password, which other users of this
computer can read from the list of its programs; with it a program can pose as a part of yours, but not control yours.
The other is open for a moment at the start and takes one connection: a program that got there before debugpy would read
the command line of yours, but not its environment variables. Do not put a password in Program arguments; use
Environment variables.

Tested: debugpy 1.8 with Python 3.8 and 3.11 to 3.14 on Linux.

## Java

A folder with a `pom.xml`, `build.gradle(.kts)` or `settings.gradle(.kts)` offers **JUnit** for all the tests of the
build, and each module with a class marked `@SpringBootApplication` that class (`Spring Boot: ShopApplication`). A
**Java application** has a Main class (its full name, or a `.java` file), Program arguments, Environment variables, JVM
arguments and a Working directory; **Maven** has Goals and Maven arguments, **Gradle** has Tasks and Gradle arguments,
and **JUnit** has a Test (`shop.CartTest`, `shop.CartTest#total`, several with commas, every one when empty) and Build
arguments, which go to Maven or Gradle:

```toml
[[configuration]]
name = "Shop"
kind = "java"
cwd = "backend/app"              # the module's folder
main_class = "shop.Main"         # or a file: "scripts/Import.java"
vm_args = ["-Xmx1g"]

[[configuration]]
name = "Web"
kind = "maven"
cwd = "backend"
goals = ["spring-boot:run"]      # for Gradle: kind = "gradle", tasks = ["bootRun"]

[[configuration]]
name = "Cart tests"
kind = "junit"
cwd = "backend"
test = "shop.CartTest"
```

**Run Current File** runs a class of a build by its name, and any other file by itself (`java Hello.java`). A test class
has [its own buttons](testing.md#java).

The project's own Maven or Gradle does all the building, before every run: Lenz uses the wrapper (`mvnw`, `gradlew`)
where there is one, else `mvn` or `gradle` on the `PATH`. Programs run with the [chosen](#choosing-the-tools) JDK, else your own Java, as in a terminal:
`JAVA_HOME`, else `java` on the `PATH`, each from the configuration's variables first. The Java that Eclipse JDT LS runs
on can be another one: its newest versions need a newer Java than many projects.

- A module is built together with the modules it needs. The program runs in the working directory of the form, also with
  Maven.
- Gradle gets a script of Lenz's on its command line, and its configuration cache is off for these runs. Gradle's
  background process stays after a run, as after one in a terminal.
- Nothing is written into the project but what its build writes.

### java-debug

Debugging uses Microsoft's [java-debug](https://github.com/microsoft/java-debug) inside [Eclipse JDT
LS](providers.md#eclipse-jdt-ls-java), Java's language server. [Language Tools](providers.md#language-tools)
installs it, 3 MB from Maven Central, and starts JDT LS again with it; it installs JDT LS too. Running
and testing need neither.

JDT LS starts when a Java file of the project is open, or with the first Debug; until it is ready, Debug says what is
missing. The first Debug after that takes some seconds longer than the next.

- **A stop holds one thread**, and the others run on: while one request of a web server waits at a breakpoint, the
  others are answered. The thread's row says how many more are stopped, and its list which; Resume lets the shown one
  go and shows the next that waits. **Pause** holds them all. A step waits for ever where another stopped thread has
  what it needs: the panel says that one is stopped, and Pause shows it.
- **Stop** ends a program that is stopped, at a breakpoint or by Pause, where it is, without its shutdown hooks. One
  that runs ends as in a terminal.
- **Stop on Exceptions** stops at an exception that nothing catches. A failing test does not stop, since JUnit catches
  its exception: set a breakpoint in the test. What Spring Boot's developer tools throw to start again does not stop
  either.
- **Step Into** goes into libraries, but not into Java's own classes.
- **Frames of libraries**, and of Java itself, open their source, read-only, or what JDT LS reads from the class file
  where they come without sources. They take no breakpoints yet: step in, or set one in the project's code.
- **Evaluate** takes Java, `x = 1` changes a variable, and breakpoint conditions are Java too: one that cannot be
  evaluated stops, and the console says why. An object shows what its `toString` says, which runs at each stop; a
  `double` shows six digits.
- A **Spring Boot** application is debugged as its class, or through `spring-boot:run` and `bootRun`. With
  `jvmArguments` in the `pom.xml`, `spring-boot:run` ignores the debugger: debug the class instead.
- **Tests** are debugged in one process, also when the build starts several. Each module has a process of its own, and a
  `pom.xml` can set its own forks: then the first is debugged, and the others run without the debugger.
- Not yet: attaching to a running Java program, changing code while it is debugged, choosing a JDK in the form, Ant and
  Bazel.

java-debug's own way to start a session opens a port to the whole network, without a password. Lenz does not use it: a
small plugin of Lenz's inside JDT LS talks to Lenz over a socket that only you can open. One port remains, on this
computer only (`127.0.0.1`), for the debugged program to connect to. Another user who connects there controls nothing;
one who passes for the program before it comes makes the session fail. If Lenz ends before the program starts and
another user has taken that port by then, the program connects to them, and they control it.

Tested: java-debug 0.53.1 in JDT LS 1.64, Maven 3.10, Gradle 8.5 and 9.2, and Spring Boot 3.5, with programs on Java 21,
on Linux.

## Kotlin

Kotlin runs through the project's own Maven or Gradle, as [Java](#java) does, with the same JDK and in the same modules:
one can have both languages. A **Kotlin application** has the same fields as a Java one. Its Main class is the class that
Kotlin makes of the file: `shop.MainKt` for a `fun main` in `Main.kt`, the name of `@file:JvmName`, or an object with a
`@JvmStatic` main:

```toml
[[configuration]]
name = "Shop"
kind = "kotlin"
cwd = "backend/app"
main_class = "shop.MainKt"
```

**Run Current File** finds that name by itself. A file outside a build and a script (`.kts`) do not run: a Command
configuration with `kotlinc` or `kotlin` runs those. Maven, Gradle and JUnit configurations are Java's.

Debugging is Java's too, with [java-debug](#java-debug) in Eclipse JDT LS; install it from a Java file (F2, **Install
Language Server…**). Breakpoints, conditions, log messages, steps, variables, tests and the frames of `.kt` files work
as there. What is Kotlin's own:

- **Evaluate** and conditions take **Java**, not Kotlin: `prices.size()`, `cart.getTotal()`, `new Cart(prices)`. Kotlin's
  extension functions, `?.` and templates do not work there.
- The code of an inline function (`forEach`, `let`) counts as the line with the call: steps stay in your file, and the
  function's own lines take no breakpoint.
- A variable that the compiler renamed or dropped shows that way (`element$iv`), and a suspended coroutine has no
  frames.
- Not yet: Android, and running the other targets of a multiplatform build.

Tested: Kotlin 2.4 with Maven 3.10 and Gradle 9.2, on Java 21, on Linux.

## JavaScript and TypeScript

Each folder with a `package.json` offers its scripts `dev`, `start` and `serve`, and the tests of the runners it has. A
**Package script** has a Script (▾ lists all of them) and Arguments; a **Node file** and a **Bun file** have a File, Program
arguments and arguments for Node or Bun itself (`--env-file=.env`); **Vitest**, **Jest**, **Node tests** and **Bun
tests** have a Test file or folder, a Test name (`Cart › adds prices`) and arguments for the runner. All have
Environment variables and a Working directory:

```toml
[[configuration]]
name = "Web"
kind = "package-script"
cwd = "web"
script = "dev"

[[configuration]]
name = "API"
kind = "node"                    # or "bun", with bun_args
cwd = "api"
file = "src/server.ts"
node_args = ["--env-file=.env"]

[[configuration]]
name = "Cart tests"
kind = "vitest"                  # or "jest", "node-test", "bun-test"
cwd = "web"
path = "src/cart.test.ts"
test = "Cart › adds prices"
```

- **Scripts** run with the package manager whose lockfile is nearest, from the package's folder up to the opened one
  (npm, pnpm, Yarn, Bun), else the one that `packageManager` names, else npm.
- **Run Current File** runs a file with Bun where the lockfile is Bun's or the file's first line names it
  (`#!/usr/bin/env bun`), else with Node. A test file has [its own buttons](testing.md#javascript-and-typescript).
- **TypeScript** in Node runs through the project's own `tsx` when it is installed, else Node reads it by itself, from
  version 22.18 on. Older versions say in the tab that they cannot.
- `node` is the [chosen](#choosing-the-tools) one. Without a choice it is, as `bun` and the package managers always are, the
  one on the `PATH` of `providers.typescript-language-server`, or of the configuration's own variables. Lenz does not
  choose a version from `.nvmrc`.

### js-debug

Programs in Node are debugged with Microsoft's [js-debug](https://github.com/microsoft/vscode-js-debug), the debugger of
VS Code. [Language Tools](providers.md#language-tools) installs it, 1.3 MB
from its GitHub release. A copy you have can be [named by
hand](providers.md#debugging-javascript-and-typescript). It needs Node 20 or newer. Running and testing do not need it.

- **Every process** that the program starts with Node is debugged with it, and so are its worker threads: `npm run dev`
  shows `npm-cli.js [4711]` and `server.ts [4712]` in the list of threads. A stop holds one of them, and the others run
  on. A server that starts its process again after a change (`node --watch`, `tsx watch`) keeps its breakpoints.
- **Stop on Exceptions** stops at an error that nothing catches. One thrown while a module loads ends the program with
  its message instead, and a failing test does not stop, since its runner catches the error: set a breakpoint in the test.
- **Step Into** goes into libraries, but not into Node's own code. With `tsx`, which writes a file's code on one line, a
  step can pass several statements, and a breakpoint can move to the line after.
- **Evaluate** takes JavaScript, `x = 1` changes a variable, and breakpoint conditions are JavaScript too. While the
  program runs, the process that began last answers. A log point's message is printed by the program itself, so it is in
  its tab and not in the console.
- `debugger;` in your code stops too.
- Code that is compiled before it runs (`node dist/app.js`) stops in its TypeScript source where the project holds the
  source maps beside it (`dist/app.js.map`).
- **Stop** ends the program as closing its tab does, so that a server can still close what it has open.
- The tab shows two lines more for each process, which are Node's own (`Debugger listening on …`).

### Bun's debugger

A Bun file, Bun's tests and a script that begins with `bun` are debugged with Bun's own debugger, which comes with Lenz.
It needs Bun 1.3.14 or newer. Conditions, log points, steps, Pause, `debugger;` and Stop on Exceptions work as above. It
does less:

- It cannot change a variable.
- It debugs one process: others that the program starts run without it. A **script** (`bun run dev`) that starts a second
  Bun ends that one with an error while it is debugged; debug the file instead of the script then.
- In a file that comes late (`await import(…)`) and begins with a function, a breakpoint outside of functions can be
  passed by.
- With Bun 1.4.2 and older a program that is done does not end while it is debugged: Stop ends it. Tests do end.

### What it does not do yet

Debugging in a browser, so also the browser's half of a Vite or Next.js app; Deno; Mocha, Cypress and Playwright;
attaching to a running program.

A program that is debugged in Node listens on a port of this computer (`127.0.0.1`). Who connects there controls the
program, but only with the secret address that Node makes for it. js-debug has Node tell that address to anyone who asks
the port; Lenz takes that away, so that it stands only in the program's tab. The rest, and Bun's debugger, goes through
sockets that only you can open.

Tested on Linux: js-debug 1.151.0 with Node 26, npm, Yarn 1, tsx, Vitest 5 and Jest 30, on servers of Express 5, Vite 8 (its
configuration and plugins) and Next.js 16 (a page's server component); and Bun 1.3.14 to 1.4.5. pnpm and newer versions of
Yarn are written for, not tried.

## Rust

Each folder with a `Cargo.toml` offers the binaries of its workspace and its tests. Lenz reads the `Cargo.toml` files for
that and runs nothing. A **Cargo** configuration has a Binary or an Example (▾ lists them), a Package, Program arguments
and Cargo arguments (`--release --features tls`); **cargo test** has a Package, a Target (one test program: `lib`,
`bin shop`, `test api`), a Test name, Test arguments and Cargo arguments. Both have Environment variables and a Working
directory:

```toml
[[configuration]]
name = "API"
kind = "cargo"
package = "api"
bin = "api"                      # or example = "demo"
args = ["--port", "8080"]
cargo_args = ["--features=tls"]

[[configuration]]
name = "Cart tests"
kind = "cargo-test"
package = "store"
target = "lib"                   # or "bin api", "test orders", "example demo"
test = "cart::tests::adds"
```

- A binary that needs features (`required-features`) is offered with them in Cargo arguments.
- **Run Current File** runs the file of a binary or an example. A file with tests has [its own buttons](testing.md#rust).
- `cargo` is the [chosen](#choosing-the-tools) toolchain's, else the one on the `PATH` of `providers.rust-analyzer`, or of the configuration's own variables, else rustup's in
  `~/.cargo/bin`.

### LLDB

Rust is debugged with [LLDB](https://lldb.llvm.org), **version 18 or newer**, which you install: the package `lldb` on Linux,
Xcode's command line tools on macOS. Lenz takes `lldb-dap` on the `PATH`, else the newest with a version in its name
(`lldb-dap-20`), or the one you [name by hand](providers.md#debugging-rust). Running and testing do not need it.

- **Cargo builds and starts the program**, as without the debugger, and the tab shows the build and its errors. LLDB comes
  when the build is done. A `runner` in the project's Cargo settings is not used while debugging.
- **Values** read as Rust writes them: `String`, `Vec`, slices, `Option`, `Result`, enums, `HashMap`, `Arc`. A `BTreeMap` shows
  its inner nodes. LLDB has one name for `usize` and `u64`, so a `Vec<usize>` says `Vec<u64>`.
- **Evaluate**, watches and breakpoint conditions know names, fields and numbers: `total * 2.0`, `cart.total > 3`. An item of a
  list can be read (`cart.items[0].price`) but not used in a calculation or a condition: a breakpoint with such a condition
  stops every time. LLDB cannot call functions, so `items.len()` has no answer. `total = 10.5` changes a number, and only
  numbers can be changed.
- **Stop on Exceptions** stops at every panic, also one that is caught, at the project's own line. A failing `assert!` in a
  test is a panic too.
- **Step Into** passes by the standard library, and not by other crates.
- **A test** is debugged by a right-click on its button, or by Debug Test at Caret (Ctrl+Shift+F9). A configuration that would start several test programs asks
  you to choose a Target first: one is debugged at a time. Tests in documentation are not debugged.
- With `--release`, or `debug = "line-tables-only"` in the profile, breakpoints stop but values are missing.
- After you move or copy a project together with its `target` folder, run `cargo clean`: the built program still names the
  old folder, and its breakpoints stay faded.
- A breakpoint on the line of a `for` stops once, before the loop: for a condition on its variable or a hit count, set it in
  the loop's body.
- A breakpoint on the last line of a `#[tokio::test]` stops once before the test begins.
- Lenz has LLDB ask no server on the internet for symbols, and opens no port: LLDB finds the program through a file that only
  you can open.
- Not yet: attaching to a running program, programs for another kind of computer, a `.rs` file without a `Cargo.toml`.

#### GDB for Rust

**GDB 14 or newer** can be chosen [under Tools](#lldb-or-gdb). It is told apart from LLDB by this:

- It shows `String`, `Vec` and `HashMap` with the help of the printers that `rustc` brings.
- Evaluate, watches and conditions know names, fields and numbers, and no item of a list by its index (`cart.items[0]`).
- GDB starts the program itself, in the same tab. Ctrl+C there ends it, and the program is not told when the tab changes its size.

Tested on Linux with Rust 1.100 and LLDB 18, 20, 21, 22 and 23, on an axum service, tokio's tests and a workspace of ten
packages. Native macOS and older versions of Rust are unverified. GDB: 18.1.

## C and C++

Lenz builds and runs **CMake** projects by itself. Each folder with a `CMakeLists.txt` that belongs to no project around it
offers its programs and its tests, read from the text of those files; nothing runs for that. A target that a macro makes is
not in the list: type its name.

```toml
[[configuration]]
name = "Shop"
kind = "cmake"
target = "shop"                  # or file = "src/main.cpp": the program built from it
args = ["--port", "8080"]
cmake_args = ["-DWITH_TLS=ON"]
build_dir = "build"

[[configuration]]
name = "Cart tests"
kind = "cpp-test"                # GoogleTest or Catch2
target = "cart_test"             # all test programs when it is left out
test = "Cart.*"

[[configuration]]
name = "Tool"
kind = "c-program"               # for Make, Meson, Ninja, Bazel and others
build = "make tool"
program = "out/tool"
```

- **The build folder** is the one that CMake was already run in: `build`, or another folder with `build` in its name, one for
  debugging before others. Where there is none, Lenz makes `build` with `CMAKE_BUILD_TYPE=Debug` and keeps it out of Git by a
  `.gitignore` inside it. Lenz puts one empty file into the folder (`.cmake/api/v1/query/client-lenz`), by which CMake says
  what it builds. The generator, the compiler and the kind of build stay as they are.
- **Run Current File** runs the program that the open file is built into. A file with a `main` outside a CMake project
  is compiled by itself (`cc` or `c++`, or your `CC` and `CXX`) and run: **C/C++ File**, with Compiler arguments such as
  `-std=c++23 -lm`.
- **CTest** runs `ctest` in the build folder. Its results are in the tab only.
- Programs start in the project's folder. CTest starts tests in the build folder, so a test that reads files by a relative
  path may need a Working directory.
- `cmake` and the compiler are those on the `PATH`, or on that of `providers.cpp` ([settings](providers.md#c-and-c)).
- Not read: `CMakePresets.json` (its options can be typed as CMake arguments). CMake 3.20 or newer is needed.

### LLDB and GDB

C and C++ are debugged with [LLDB](https://lldb.llvm.org) 18 or newer, found as [for Rust](#lldb), or on Linux with GDB 14 or
newer when you [choose it](#lldb-or-gdb).

- **Lenz builds the program first**, as without the debugger, and the tab shows the build and its errors.
- **A build without debug information** (`Release`, or no kind at all) is said in the tab: breakpoints do not stop there.
  Add `-DCMAKE_BUILD_TYPE=Debug` to the CMake arguments, best with a Build folder of its own.
- **Evaluate**, watches and conditions take C++ expressions, with calls (`cart.items.size()`, `name == "tea"`), and `x = 1`
  changes a value.
- **Stop on Exceptions** stops at every `throw`, also of one that is caught, at the project's own line.
- **A test** is debugged by a right-click on its button, or by Debug Test at Caret (Ctrl+Shift+F9). Of several test programs the debugger takes the first, and the
  tab says so: choose a Target. CTest configurations are not debugged, since CTest starts the programs itself.
- With GDB, Ctrl+C in the tab ends the program, and the program is not told when the tab changes its size.
  It cannot open `/dev/tty`, which some password prompts need.
- Not yet: attaching to a running program, core files, programs for another kind of computer.

Tested on Linux with CMake 4, GCC 16, GoogleTest 1.18, Catch2 3, LLDB 23 and GDB 18.1. Native macOS is unverified.

## Blood

A folder with a `workspace.blood` or a `package.blood` offers its programs, each `pub fn main` (at most 20, the package's own
`entry` first), and its tests. A package inside a workspace is part of the workspace's. Lenz reads the `.blood` files for that
and runs nothing. A **Blood** configuration has an Entry (▾ lists the programs), Program arguments, Environment variables,
Blood arguments (`--release`) and a Working directory; **blood test** has a File or folder, a Test name, Test arguments and
the same others:

```toml
[[configuration]]
name = "Seed"
kind = "blood"
entry = "shop.tools.seed.main"   # or a file; the package's own entry when empty
args = ["--count", "10"]
blood_args = ["--release"]

[[configuration]]
name = "Cart tests"
kind = "blood-test"
target = "src/cart.blood"
test = "adds"                    # a part of names
```

- **Run Current File** runs the first `pub fn main` of the file. A file outside a package runs by itself.
- `blood` is the [chosen](#choosing-the-tools) toolchain's, else the one on the `PATH` of `providers.blood`, or of the
  configuration's own variables, else the installer's in `~/.blood/bin`. That one may start another version, which the project's
  own file names. A chosen toolchain runs as it is (Lenz sets `BLOOD_TOOLCHAIN=local`).

### Debugging Blood

![Lenz Code debugging a Blood program: stopped at a breakpoint inside a loop, with the values its lines name after their text, and below it the call stack and the local variables](../images/code-blood.png)

Blood is debugged with LLDB, which you install [as for Rust](#lldb); `debugger` under `providers.blood` names one by hand.
Lenz builds the program with `blood build --dev --symbols` into a private folder, then starts it. `--release` among the Blood
arguments is left out, since a release build has little to step through.

- **Values**: numbers, `bool`, and the fields and items of structs and arrays. Blood does not describe a `str`, an enum
  (`Option` and `Result` too), a tuple or a `Box` to a debugger yet, so these have no value, and some variables are not in the
  list. A slice or a `Vec` shows its inner fields. In the program, `dbg("$x")` prints any of them.
- **Evaluate**, watches and conditions know names, fields, items and numbers (`items[0].price`, `total * 2`), and no calls.
- **Stop on Exceptions** stops at every trap (an index out of bounds, an overflow, a failed `requires`), at the line that
  caused it.
- **Step Into** passes by the standard library.
- **Tests are not debugged**: Blood builds and starts their program itself. `blood test --trace NAME` prints the last steps of
  one.
- A program is debugged as a part of its package. A file outside a package only runs.

Tested on Linux with Blood 0.0.25 and LLDB 23. Native macOS is unverified. On Windows Blood writes no lines for a debugger.

## Shell scripts

Lenz runs shell scripts and does not debug them. **Run Current File** runs a script: a file that ends with `.sh`, `.bash`, `.zsh` or `.ksh`,
or any whose first line names a shell (`#!/usr/bin/env bash`). Lenz does not list a project's scripts by itself; a **Shell script**
configuration keeps one, with its Script, Arguments, Environment variables, Shell, Shell options and Working directory:

```toml
[[configuration]]
name = "Deploy"
kind = "shell"
script = "bin/deploy.sh"
args = ["staging"]
shell_args = ["-x"]              # after what the script's first line says
shell = "bash"                   # instead of that line

[[configuration]]
name = "Cart tests"
kind = "bats"
path = "test"                    # a file or a folder
test = "adds two prices"         # every test when it is left out
```

- Without a Shell, the script's `#!` line decides, with its own options. A script without one runs with `bash`, and `.zsh` and `.ksh`
  files with their shells. The script need not be executable.
- It runs in the opened folder, with the tools [chosen](#choosing-the-tools) for the project's first language: a script of a Node
  project gets its Node.
- [Bats tests](testing.md#shell-scripts) have their own buttons.
- A script that starts a Ruby server can be debugged as a **Command**, as before.

## dbt

A project with a `dbt_project.yml` offers **dbt build**, on its profile's own target. Its models are run one by one from
[dbt Actions…](README.md#running-dbt); a configuration keeps a run that you repeat:

```toml
[[configuration]]
name = "Nightly models"
kind = "dbt"
command = "build"                # run, test, seed, snapshot, compile
select = ["tag:nightly", "stg_orders+"]
exclude = ["tag:slow"]
target = "dev"                   # the profile's own when it is left out
args = ["--full-refresh"]
cwd = "analytics"                # the folder of dbt_project.yml
```

- It runs with the dbt in the project's Python [environment](#choosing-the-tools), else the one on the `PATH`, and only in a folder you trust.
- Options for dbt's log (`--log-path`, `--log-format-file`, `--log-level-file`) are refused: the results are read from it.
- Nothing can stop inside a model, so there is no Debug.

## Rattle

[Rattle](https://github.com/anthropics/rattle) is built by Bazel, so Lenz runs its programs and tests with Bazel. A folder with a
`src/main.rt` or `src/lib.rt` and a `BUILD.bazel` offers each `rattle_binary` and `rattle_test` of that file; Lenz reads the file and
runs nothing. A **Rattle** configuration has a Target (▾ lists the package's programs), Program arguments, Environment
variables, Bazel options and a Working directory; **Rattle tests** has a Target (everything when empty), Bazel options and
the same others:

```toml
[[configuration]]
name = "Shop"
kind = "rattle"
target = "//shop:shop"
args = ["--count", "10"]
bazel_args = ["--jobs=4"]

[[configuration]]
name = "Shop tests"
kind = "rattle-test"
target = "//shop:shop_test"      # or //...
args = ["--nocache_test_results"]
```

- **Run Current File** runs the first `rattle_binary` of the file's Bazel package.
- `bazel`, else `bazelisk`, is the one on the `PATH` of the configuration's own variables, else on Lenz's.
- Bazel builds a program, and so checks its proofs, before it runs. The target `//shop:shop.dev` only checks again what changed.
- A program or test that your own macro writes, or whose crate has its root elsewhere, is not found by itself. Write its target
  into a configuration.
- **Nothing is debugged.** Rattle's compiler writes the names of functions into a program, but no line numbers, so a debugger has
  no line to stop at.

Tested on Linux with Rattle at commit `3237c14` (2026-12-17) and Bazel 9.3.1: a program, tests that pass, fail and are ignored, and
a proof that does not hold. Rattle has no official release; that compiler was a community build. Rattle runs on x86-64 Linux only. A
crate needs what Rattle asks of it: a program that prints has `#[unconfined]` on its `main`, for example.
