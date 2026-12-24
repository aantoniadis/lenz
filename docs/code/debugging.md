# Running and debugging Ruby

Lenz Code runs a Rails app (or a Rake task, a Ruby script, any command) from **Run Configurations**, and debugs it
with breakpoints, stepping, the call stack, variables, watches and an evaluation console, in both the desktop and the
terminal editor. Debugging uses Ruby's own [`debug` gem](https://github.com/ruby/debug) (`rdbg`), which Rails 7 and
later put in every new app's Gemfile: Lenz starts your program under it and talks to it over the Debug Adapter
Protocol. Nothing of this runs, or takes memory, until you first choose Run or Debug.

Linux and macOS (the program runs in a terminal tab); native macOS is unverified.

## Run Configurations

**Run → Run…** (Alt+Shift+F10) and **Run → Debug…** (Alt+Shift+F9) list the project's configurations; type to filter,
Enter to start one. A Rails app (an executable `bin/rails`) offers **Rails server** and **Rails console** with no
setup, and the list ends with the open Ruby file as a script (also **Run Current File** / **Debug Current File**).

The top bar holds a **run widget**, as RubyMine's: the chosen configuration's name (a click lists the project's
configurations to choose another, then **Edit Run Configurations…**), **▶ Run**, **Debug**, and **■ Stop** while
something runs. The first configuration is chosen when a project opens, and whatever is started from anywhere becomes
the choice; **Choose Run Configuration…**, **Run Selected Configuration** and **Debug Selected Configuration** are the
same in the Run menu. It gives way first in a narrow window or terminal.

**Run → Edit Run Configurations…** opens the Run/Debug Configurations dialog, laid out as RubyMine's: the project's
configurations in a tree by kind (Rails, IRB / Rails console, Rake, Ruby, RSpec, Test::Unit / Minitest, Command) on
the left, with **+** (a menu of the kinds; Insert or Ctrl+N), **−** (Delete in the tree) and **Copy** (Ctrl+D) above
it, and the selected configuration's fields on the right, each labelled and in RubyMine's order for its kind. A Rails
server has IP address, Port, Server arguments, Environment (development, test, production and the app's own
`config/environments` to choose from in a list under the field, opened by its ▾ or Alt+Down (F4 in a terminal), or any
name typed), Environment variables, Ruby arguments and Working directory; a Rake task its
task and task arguments; RSpec and Minitest a spec or test file or folder (all of them when empty) and one example or
test by name. Arguments are typed as in a shell (`--pid 'tmp/my pid'`), environment variables as `NAME=value` pairs,
and Ruby arguments go to Ruby through `RUBYOPT`. Working directory's folder button (`…` in a terminal) lists the
project's folders as a tree, the project folder first; typing in the list narrows it to the folders whose path holds
what is typed. The fields edit as the app's others: a double-click takes a word, a triple-click all of it, and the
platform's shortcuts copy, cut and paste. A Rails server's IP address, port or environment is not passed a second time
when its Server arguments set it (`-b 'ssl://…'`). A field that cannot take what is typed turns red and says why, and
the dialog then cannot apply. Below the fields, **Command** shows the command line as typed. Tab moves between the tree
and the fields.

Nothing is written until **Apply**, **OK** (Enter), **Run** or **Debug**, which write every changed, added and removed
configuration at once (each one's table rewritten in place, the rest of `.lenz/run.toml` and its comments kept) and,
for Run and Debug, start the selected one. **Cancel** (Esc) drops them. A tab with unsaved changes to the file is never
written over (save or revert it first), and a tab showing it without changes shows the saved file. Configurations Lenz
finds in a Rails app show as *detected* until changed, which writes them to the file. **Import from
RubyMine…** at the dialog's foot adds the project's RubyMine configurations to the list, to apply with the rest, and
**Open .lenz/run.toml** opens the file itself. In a terminal the dialog is the same, its buttons also on Alt+R (Run),
Alt+D (Debug), Alt+A (Apply), Alt+I (import) and Alt+O (the file).

**Import RubyMine Run Configurations** (also in the dialog) reads RubyMine's `.run/*.run.xml`,
`.idea/runConfigurations/*.xml` and the shared ones in `.idea/workspace.xml`, and adds them to the file: Rails server
(its port, IP address and environment as those fields), Rails console and IRB, Rake (its task arguments as
`task[a,b]`, Trace, Dry Run and Prerequisites as flags), Ruby scripts, RSpec and Test::Unit/Minitest runs (their file
or folder and example or test name), and shell scripts, with their environment variables, Ruby arguments and working
folder. `$PROJECT_DIR$`, `$MODULE_DIR$` and `$USER_HOME$` are expanded and paths in the project become relative.
Templates and temporary configurations are left out; the status bar names each one left out and why (remote debugging:
use Attach to Debugger…; a type with no Lenz counterpart; a working folder outside the project; a name the file has
already). Importing again adds only new names.

**Open .lenz/run.toml** opens the file itself, creating it with the detected configurations as an example. Each
configuration is a `[[configuration]]` table:

```toml
[[configuration]]
name = "Rails server on 4000"
kind = "rails-server"            # rails-server, rails-console, rake, ruby, rspec, minitest, command
port = 4000                      # also host = "127.0.0.1", environment = "development", ruby_args = ["-W0"]
env = { RAILS_ENV = "development" }

[[configuration]]
name = "Seed"
kind = "rake"
task = "db:seed"                 # rake: task; ruby: script = "bin/x.rb"; command: program = "bin/dev"
cwd = "engines/billing"          # optional, inside the project
```

A configuration in the file with a detected one's name replaces it. A mistake in the file is said when you open
Run… or Debug…, and the detected configurations stay available. Lenz writes the file only to create it and when
you save, delete or import in the form.

The program runs in the **Run** terminal tab, with the Ruby the project's Ruby LSP uses (`providers.ruby-lsp`, as for
[test runs](testing.md)), Bundler's executables through the bundle, and Spring disabled. One configuration runs at a
time: **Stop Run or Debug** (Ctrl+Shift+F2) stops it, the tab's own Stop does too, and **Rerun Last Configuration**
(Ctrl+F5) starts it again, run or debugged as before.

## Breakpoints

A Ruby file has a narrow **breakpoint column** at the left of its gutter (any other file gets one once it has a
breakpoint). As in RubyMine, click a **line number** (or the column beside it), or press **Toggle Breakpoint** (Ctrl+F8)
on the caret's line, to add or remove a breakpoint. With the pointer on a line number, a faint breakpoint shows where a
click adds one. On a changed line, the change bar at the numbers' left edge still shows the change. No program needs to
be running: breakpoints are kept with the project and sent to the debugger when Debug starts.

| Mark | Meaning |
| --- | --- |
| ● (red) | A breakpoint |
| ● (faded) | Not set yet: its file is not loaded (Rails loads files on first use), or the line has no code |
| ◆ | A breakpoint with a condition, or a logpoint |
| ○ | A disabled breakpoint |
| ➤ (accent) | Where the program is stopped (over the breakpoint's dot when it is on one) |

Breakpoints follow their lines as you edit, and find their lines again by their text when the file changes on
disk. Set them before Debug or while it runs: they are sent at once. They are saved for the project (beside its
bookmarks, in Lenz's state folder) and come back when it opens again. **Remove All Breakpoints** clears them.

On the caret's line, **Set Breakpoint Condition…** (Ctrl+Shift+F8) asks for a Ruby condition: the debugger stops
there only when it is true. **Set Logpoint…** asks for a message, `{expressions}` in braces, that the debugger prints
to the console instead of stopping. Both add the breakpoint when the line has none, offer the current text again,
and have a row that removes it. **Set Hit Count…** stops only on some of the line's hits: `5` the fifth only, `>= 5` from the fifth on, `> 5` after
five, `% 5` every fifth (`==`, `!=`, `<`, `<=` too); the chooser says what the typed count means and refuses one it
cannot read. An older debug gem without hit counts (the one Ruby 3.3 bundles, 1.9) gets no such breakpoint: it
shows as not set and says why. **Enable / Disable Breakpoint** keeps a breakpoint in place without sending it.
**Show Debugger** lists every breakpoint (with no debug session too); Enter on one opens its line.

**Stop on Exceptions** (a remembered toggle) stops wherever any exception is raised. `binding.break` and
`debugger` in your code stop too.

## Debugging

![Lenz Code in a dark theme, paused at a breakpoint in a Rails controller: the tool window bar at the left edge, the stopped line tinted blue with the values of the lines above after their text, and below it the Debug window with its heading and icon toolbar, the tabs Threads & Variables, Console, Breakpoints and Output, the thread and its whole stack beside the evaluate line and the local variables](../images/code-debugger.png)

Choose **Debug…** and a configuration (or **Debug Current File**, or **Debug Test at Caret**, which runs the test
runner's own command under the debugger and still records the test's result). The program starts in the **Run**
panel, apart from your own terminals; Lenz connects and the program runs until a breakpoint. Then:

- the editor opens the stopped line, its whole width tinted blue (a breakpoint's line is tinted red), and the
  **Debug window** opens at the bottom, laid out as RubyMine's debugger: one window, its parts in tabs instead of
  panels stacked on each other. Its heading says what happened in plain
  words and where: *Paused at a breakpoint · PostsController#index · posts_controller.rb:10* (or *Paused after a
  step*, *Paused on an exception: …*, *Running*, *Ended (exit code 0)*). On the left the thread shown (Enter or a
  click lists the others, to choose one; the steps then act on it) and its whole stack, each frame's method first and
  its place dimmed after it (a gem's name before its file: `actionpack · rendering.rb:199`; Ruby's own `ruby · …`),
  frames outside the project dimmed whole (Enter or a click on one shows its variables and opens its line), and beside
  them the variables. A row of tabs under the heading switches the window: **Threads & Variables** (the frames and the
  variables), **Console**, **Breakpoints** and **Output**, the program's own terminal (the Rails log, and the place
  to type into a Rails console) (Alt+1…Alt+4, or a click). Console, Breakpoints and Output take the whole window;
- at the top of the variables, the **evaluate line**: type an expression and Enter evaluates it in the selected frame,
  its answer the first row, a tree to open (`= user {User} #<User id: 3>`); Shift+Enter (Alt+Enter in a terminal) adds
  it as a watch instead. Below it the watches (◉), each a tree to open too, then the frame's scopes (locals with their
  `{Type}`, instance variables under `self`, a finished method's `return value`, globals): Enter, a click on ▸, or Right and Left open and close them; the wheel scrolls them,
  and Delete removes a selected watch. Tab moves the keys between the frames, the evaluate line and the variables;
  **Show Debugger** gives them to the evaluate line, ready to type. **Breakpoints** lists each one's place, its line's
  code and what it does besides stopping (its condition, log message, hit count). The
  debug gem reads another thread's stack only while that thread is paused in Ruby code, not while it waits in a
  blocking call (a queue, IO, `sleep`); debug 1.9 and older read only the thread that stopped. Lenz says so instead of
  showing frames. In a narrow panel the frames are a tab of their own (Alt+1);
- the keys go to the stopped line, also from a focused terminal tab;
- the lines above the stop show the values of the variables they name after their text (`count = 1  @user = #<User
  id: 3>`), in italics in a muted blue, as RubyMine's inline debugger does (up to 40 lines above, four values a line), and so does the caret's
  line anywhere in the stopped frame's file, like inline blame (eight values). The values are the frame's now, not
  when that line ran. **Show Values Inline** (Debug menu, remembered) turns them off and on;
- Lenz comes forward, as RubyMine does, so a stop is seen while the browser that sent the request has the screen: the
  desktop window comes to the front; a terminal, which cannot raise its window, rings its bell and sends a desktop
  notification (OSC 9 and 777: iTerm2, kitty, WezTerm, foot, Ghostty and others). **Bring Lenz Forward on Breakpoint**
  (Debug menu, remembered) turns it off;
- resting the pointer on a variable shows its value and type in a popup, also with Documentation on Hover off, and
  **Quick Documentation** (Ctrl+Q in the desktop app, the command menu in a terminal) does the same at the caret.
  Locals, `@instance`, `@@class` and `$global` variables and `self` are read without running the program's code; a
  method name keeps its documentation (use Evaluate Expression… to call one). A value shows as its `inspect`, as in
  the variables view: an ActiveRecord relation runs its query to show its records;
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
(Alt+Enter or Ctrl+O in a terminal) starts a new line, a paste keeps its lines, Tab moves between the code and the answer, and
Escape closes it. It can change state (`user.name = "x"`), and the debug view's variables and watches are read again
after it. A line starting with `,` is one of the debug gem's own commands (`,info`, `,help`). **Add Watch…** adds an
expression the debugger evaluates at every stop (as the evaluate line's Shift+Enter does); **Remove Watch** (Delete)
removes the one selected. Step Out stops on the method's return, showing its value (the debug gem's `finish`); Step
Over from there returns to the caller.

**Run to Cursor** (Alt+F9) continues to the caret's line, through a breakpoint there that lasts until the next stop.

**Attach to Debugger…** (Debug menu) lists the Ruby programs on this machine that serve the debug gem, by process and
command line, and attaches to the one you choose; the program keeps running until a breakpoint. Start a program for
it with `rdbg --open` (`bundle exec rdbg --open -n -c -- bin/rails server`), or with `RUBY_DEBUG_OPEN=true` in its
environment, which is how a server started by `bin/dev` (Foreman) is debugged: put `RUBY_DEBUG_OPEN=true` before
`bin/rails server` in `Procfile.dev`. **Stop** detaches; the program goes on.

**Stop** ends a debugged program through the debugger (no question asked). The debug view stays after the program
ends, with its console, until the next Debug; **Show Debugger** brings it back after another list replaced it.

## Tool windows

As in RubyMine, the windows at the bottom take turns there instead of stacking: the **Terminal** (your shells, as
many tabs as you open, each its own), **Run** (the programs Lenz starts: Run configurations and test runs) and
**Debug**. Showing one hides the others; the Debug window shows its program's output on its Output tab, so a debugged
program's log is never a second panel. The **tool window bar** at the window's left edge has a button for each, the
Explorer at its top: a click shows that window, a second click hides it, the one showing is filled, and the pointer
on one names it and its keys. **Show / Hide Run** and **Show / Hide Debug** do the same from the menus and Find
Action, and **Tool Window Bar** (View menu, remembered) turns the bar off. A terminal draws the bar as a column of
signs from 100 columns on and names the one under the pointer beside it.

## Requirements and limits

- The bundle must include the `debug` gem (Rails 7+ apps do): Debug says so when `Gemfile.lock` lacks it. Without a
  Gemfile, the `rdbg` on the Ruby's PATH is used. Ruby 3.1 or later is tested; the gem supports 2.7.
- Puma in cluster mode (`workers` above 0) is not supported: breakpoint changes do not reach every worker. Rails'
  development `puma.rb` runs single mode.
- Not yet: attaching to a container or another machine (TCP with path mapping). Breakpoints moved by typing are saved with the next breakpoint change (their line's text
  finds them again either way); two windows on one project save over each other's breakpoints.
- The protocol findings behind this, with measurements, are in
  [the research note](../research/ruby-debugger-dap.md); startup, input, idle and memory against the release before
  this work are in [the performance comparison](../research/ruby-debugger-performance.md) (no measurable change).
