# Lenz Code

Previously called Lenz Reader. Launch with `lenz` (desktop), `lenz --tui` (terminal),
or `lenz-code` / `lenz-code-tui` directly. Settings, recent projects, scratch files, recovery data and
caches now live in `lenz-code` folders (under `$XDG_CONFIG_HOME`, `$XDG_STATE_HOME` and `$XDG_CACHE_HOME`).
The first launch moves each existing `lenz-reader` folder there; a folder that cannot be moved keeps
being used, and an existing `lenz-code` folder is never overwritten.

The Linux [integrated terminal](terminal.md) runs multiple shell sessions in tabs.
Paste selected draft text with Ctrl+Alt+Enter, or drop a file to paste its quoted
path. Ctrl+Alt+T shows the panel and Ctrl+Alt+0 returns focus to the editor.

A code editor with project navigation, language assistance and safe saving, with draft editing in the GUI on Linux X11/Wayland and
macOS and in the terminal on Linux and macOS. Decoding, syntax highlighting,
themes and single-pane text presentation are shared with Lenz Diff through local workspace crates
`lenz-content` and `lenz-gpui`.

Wayland editing is enabled by default. Basic Unicode typing, clipboard, Undo/Redo, Save and modal input capture
are checked in an isolated Sway session. Live IME composition and input behavior specific to other compositors
remain unverified.

Lenz Code is the editor in the Lenz command family; [the launcher guide](../launcher-trial.md)
explains how to launch it as `lenz [file-or-folder]`.

## What it does

- **Explore code** with a project tree, file finder, tabs, independent split panes,
  breadcrumbs, outline, folding and sticky declarations.
- **Edit archive members** by opening a ZIP or tarball, including nested archives. Open a member,
  edit it normally and Save to update the archive while preserving its other members.
- **Navigate** with bookmarks, recent files and locations, and back/forward history.
  Installed language servers add definitions, usages, documentation, call/type
  hierarchies, semantic colours and inlay hints; availability depends on the provider.
  Dependency definitions reveal a lazy **Libraries** section for browsing their source files.
  F2 offers [project-scoped LSP settings](providers.md#project-language-server-settings),
  including a reversible Ruby tooling-gem exclusion toggle and a reset to inherited settings.
- **Run and debug** from [Run Configurations](debugging.md), in both the desktop and the terminal editor: any
  command, and the programs and tests of Ruby, Go, Python, Java and Kotlin (Maven, Gradle), JavaScript and TypeScript
  (Node, Bun), Rust, C and C++ (CMake), Blood, Rattle and shell scripts. Each project in the opened folder has its own: a
  Rails server, a Go module's programs, a package's `dev` script or a CMake target is found by itself. All but Rattle and
  shell scripts debug: breakpoints with conditions, log messages and hit counts, stepping, threads, the call stack,
  variables, watches, evaluation, and values on hover and beside the lines. For Ruby the debugger also attaches to a
  server started elsewhere (`bin/dev`).
- **Choose the tools** of each project: [the installed version](debugging.md#choosing-the-tools) of its language
  (from mise, asdf, rbenv, nvm, SDKMAN, rustup, conda, Poetry and more), which its programs, tests, debugger and language
  server then use; [what runs its tests](testing.md#choosing-the-runner) (pytest, unittest or Django; Vitest, Jest,
  Node or Bun) and what that command starts with (`uv run pytest`); and for Rust, C and C++ on Linux,
  [LLDB or GDB](debugging.md#lldb-or-gdb).
- **Replace across a project** with a preview of each affected file, inclusion controls and undoable draft edits.
  **Rename Symbol…** uses the language server and the same preview before applying changes. See the
  [replacement and rename guide](#project-replacement-and-symbol-rename) and
  [Linux validation results](../research/project-replace-rename-validation.md).
- **Find and replace** within a file — the replace row takes the next match or every match, each replace one undo
  step on the draft — or search across the project, with case, whole-word and regular-expression
  options. Go straight to a file and line with `Ctrl+P`, or a line with `Ctrl+G`.
- **Edit structure** with the file's conventions: Tab / Shift+Tab indent and outdent selected lines (EditorConfig,
  then the project's choice), Ctrl+/ toggles comments, Ctrl+Shift+Down/Up move lines (VS Code keymap: Alt+Down/Up)
  and Alt+Shift+Down/Up duplicate them—each action one Undo step, with line endings kept exactly. Typing a bracket or
  quote wraps a selection or opens the pair, and the closer already there is stepped over.
- **Complete and expand snippets**: the language server's completion popup opens as you type or on Ctrl+Space, Tab
  or Enter accepts and Esc dismisses. A snippet suggestion expands with the file's indentation, and Tab then visits
  its placeholders (`$1`, `$2`, …, `$0` last; a placeholder written twice is selected in both places at once) until
  Escape, a caret move, another tab or Undo ends it; the status bar names the placeholder and the keys. Bodies with
  snippet variables, transforms or nested placeholders are refused with their reason instead of inserting half.
- **Keep your keys** with IntelliJ chords by default, a **VS Code** preset and per-command overrides in
  **Keymap…**; menus, palette labels and dispatch come from one keymap in both the window and the
  terminal. A shortcut a terminal cannot deliver leaves its command in the command menu.
- **Declare an SQL dialect** per project or file in the **SQL** menu: PostgreSQL, DuckDB and SQLite are distinct, an
  unset dialect stays visibly unset (Lenz never assumes PostgreSQL), and the status bar shows which one applies.
  Choosing one writes only Lenz Code settings, never a document or a database connection.
- **Work on a [dbt project](#dbt-projects)**, v1 or v2: Jinja highlighted in the SQL, definitions, usages, documentation and
  completion of models, sources and macros, and lineage, read from the project's files; and with your own dbt
  [run and test models](#running-dbt), see their rows and compiled SQL, and what a change does to that SQL.
- **Reconcile an external change**: when a file changes on disk while you have unsaved text, the status bar says so
  at once and Save opens **Resolve External Change…** (also in the File menu) instead of overwriting it. It reads
  the file and shows the version on
  disk, your draft and the confirmed baseline it was edited from, then offers **Compare Disk, Draft and Baseline…**,
  **Take Disk Version** (one undoable edit), **Save Draft over Disk** (written only after one more identity and
  content check) or **Keep Draft**, which changes nothing and adopts no new baseline. Each choice is the same command
  with the same label and disabled reason in the window and the terminal.
- **Read** syntax-highlighted text, images and rendered Markdown. Toggle source/preview
  with `Ctrl+Shift+V`, soft wrap with `Alt+Z`, and search with `Ctrl+F`.
- **See how code works, shown by Claude Code or pi**, off until you turn on **AI Features** in the application menu: run your own
  Claude Code or pi in a panel at the left, the right or the bottom of the window, ask "how does checkout work? show me", and the steps appear in your files, with a note beside
  each, or as a canvas in a tab of its own, which you can save as a file and open again. Ask for a plan before a change, and the canvas switches between the code now and after it. Where several things travel through the code, such as an order and its money, the canvas is a map with a line for each. A way between two steps is solid where Lenz finds it in the code, thin where it
  stays in one function, and hollow where no call is found. Values stand at the end of their lines; a press opens a long list or map with a line for each entry. The agent hears what you select, the errors and which files have unsaved edits. See the
  [AI features guide](../ai.md) to turn them on and start, and the [reference](../tui.md#ai-features), which covers both apps.
- **Share appearance** with Diff: theme selection, custom themes and desktop font
  preferences. Each app keeps its own documents and navigation state.

Lenz Code edits stay in shared drafts until Save or Save As writes the file. Checkouts and branch operations
change repository state explicitly. Both apps browse archives; Code also saves member edits back into them.
See the [Lenz Code guide](#editing-archives) for controls and limits,
and [language-server compatibility](providers.md) for setup and provider side effects.

## Editing archives

Open an archive with `lenz sources.zip`, Open File…, or the explorer. The explorer shows its
folders and members; Enter or double-click opens a member in an ordinary editor tab. Typing,
clipboard commands, Find/Replace, editor motions and Undo/Redo work on that member's draft.
Save (Ctrl+S) writes its captured version back into the outer archive. Save As exports it to
a regular file. Saving one member keeps other unsaved member drafts untouched.

Supported formats match Diff: ZIP, TAR, gzip TAR (`.tar.gz`, `.tgz`), bzip2 TAR
(`.tar.bz2`, `.tbz2`, `.tbz`), XZ TAR (`.tar.xz`, `.txz`) and Zstandard TAR
(`.tar.zst`, `.tzst`). Nested archives work through four layers. Use the Up / close row
to return from a nested archive or close its browser; open tabs remain available. Empty
and damaged archives keep an exit, and a failed listing offers Retry. See the
[terminal controls](tui.md) for keyboard navigation in a narrow terminal.

Member names are virtual paths: nothing is extracted into the project. Tabs, breadcrumbs
and status show paths such as `sources.zip!/nested.tgz!/src/main.rs`. Links are readable
but cannot be edited. Encrypted, ambiguous or unsupported archive layouts stay read-only
when their metadata cannot be preserved; Status details explains the reason. Rename,
Move, Delete, external tools and language servers require physical files; export a member
with Save As when one of those operations is needed.

Save preserves untouched members, order, comments and supported metadata, and replaces the
container atomically after checking its exact identity and bytes. Concurrent member saves
are serialized per container. External changes are checked through the same recovery and
comparison controls as ordinary files; failed or unconfirmed saves retain the draft.
Unsaved member drafts also participate in restart recovery.

Stored archives are limited to 512 MiB, unpacked streams to 2 GiB, members to 1 GiB and indexes
to 100,000 records. Browsing keeps a bounded cache and loads member text on demand. Large
members still inherit the editor's normal limits. Unsupported RAR and 7z files remain binary files.

## Architecture

- `crates/code-core` (`code-core`): documents, commands and the session. No GPUI.
- `crates/code-gui` (`code-gui`, binary `lenz-code`): the window.
- `crates/code-tui` (`code-tui`, binary `lenz-code-tui`): the [terminal editor](tui.md).

```sh
cargo run --release -p code-gui -- path/to/file.rs   # or a folder; with no argument, the folder it starts in (not ~ or /)
cargo test -p code-core
cargo test -p code-gui --features test-support     # real input on GPUI's test platform, no display
cargo test --release -p code-core -- --ignored --nocapture open_perf
cargo test --release -p code-core --test semantics -- --ignored --nocapture   # real rust-analyzer, if installed
```

Started with nothing to open (from home or `/`, as a desktop launcher does), and in every new project tab, a window
shows the **welcome screen**: **Open Folder…**, **Open Folder in New Project Tab…**, **Open File…** and **New File**
with their shortcuts, then **Recent
projects** and **Recent files**, each with a coloured badge of its initials, its name and where it lives (`~` for
your home folder, shortened from the left when narrow), and a tip. A click, or ↑/↓ and Enter, runs the command or
opens the project or file ([terminal](tui.md)). A terminal too short for all of it leaves out the name and tagline so the
commands stay on screen.

**Open Recent Folder…** shows **Open Recent Project**: each project's name, then its path after a folder icon and,
for a git repository, its checked-out branch after a branch icon (`detached` and the commit when no branch is checked
out). The branches are read from each repository's `HEAD` file off the UI thread when the window opens, when the recent
list changes and each time the dialog opens; git itself is not run. Typing filters by name, path or branch. Enter opens
the project in this project tab (asking first, This Tab or New Project Tab, when it already has another project open);
**Ctrl+Enter** (Cmd+Enter on macOS) opens it in a new [project tab](#project-tabs) at once.
The terminal shows the same on one line per project (`name  ⌂ ~/code/app  ⎇ main`, or Nerd Font folder and branch icons with File Icons on).
In the terminal, **Open Folder…** and **Open Folder in New Project Tab…** list the recent projects until you type, then
the folders the typed path names (`~/` and relative paths work; hidden folders once a `.` is typed): ↑/↓ choose, Tab
completes the chosen folder into the path, Enter opens the chosen folder, and Ctrl+Enter opens it in a new project tab.
The desktop's Open Folder… uses the system's folder chooser.

If the desktop file dialog cannot open, **Open File…** and **Open Folder…** offer an in-window path prompt with the error and an Open button. Type or paste an existing path (relative to the project, or `~/` for home); Ctrl/Cmd+A replaces it, arrows move the caret, Enter opens and Escape cancels. A bad path keeps the prompt open without changing documents. Long search and path inputs scroll to keep the caret visible, including after Home and word movement.

Keys (the default IntelliJ keymap; see [Keymaps](#keymaps); in the macOS desktop app every Ctrl chord is pressed and
shown with Cmd, and Alt with Option, as IntelliJ's macOS keymap does, so Format Document is ⌘⌥L): Ctrl+O open, Ctrl+R/F5 reload, Ctrl+F4 close, Ctrl+A select
all, Ctrl+C copy (with only a caret: its whole line), Ctrl+X cut (with only a caret: its whole line; a line copied or
cut this way pastes back as a whole line above the caret's line), Shift+arrows/Home/End select, Ctrl+Left/Right move by word (word ends and starts; Shift selects),
Ctrl+Shift+Home/End select to the file's start/end, Home goes to the first non-blank character and then the line start
while editing, Ctrl+Up/Down scroll a row (macOS: Cmd+Left/Right go to the line's ends and Cmd+Up/Down to the file's;
Option+Left/Right are Back/Forward unless **macOS Word Motion** is on, below), Ctrl+Backspace / Ctrl+Delete delete to the word
stop (also Alt+Backspace / Alt+Delete, macOS's Option), Ctrl+W / Ctrl+Shift+W extend / shrink the selection, Ctrl+- / Ctrl+= collapse /
expand, Ctrl+Shift+- / Ctrl+Shift+= collapse / expand all, arrows move the cursor, PageUp/PageDown/Home/End scroll,
Ctrl+P find file (`name:line`), Ctrl+G go to line, Ctrl+F find (Tab: replace, Enter replaces, Alt+A replaces all), Ctrl+Alt+R find with replace (Ctrl+H in the VS Code keymap), F3 / Shift+F3 next / previous match, Ctrl+Alt+Shift+J select all matches (Alt+Enter in VS Code's find box), Ctrl+Shift+F search,
Alt+Z soft wrap, Ctrl+Shift+. breadcrumbs, Ctrl+Shift+O outline, Ctrl+T declarations, F12 / Ctrl-click definition,
Alt+F12 peek, Ctrl+Shift+B type definition, Ctrl+Alt+B implementations, Ctrl+U go to super (IntelliJ keymap), Shift+F12 usages, Ctrl+Alt+H call hierarchy,
Ctrl+H or Alt+H type hierarchy, Ctrl+Q documentation, Alt+Left/Right (or the mouse's side buttons; macOS: also Cmd+[ / Cmd+]) back/forward
(every jump is a step, a definition in the same file too: Back returns to each place you Ctrl-clicked, in turn),
F11 toggle bookmark, Ctrl+F11 bookmark key, Shift+F11 bookmarks, Ctrl+Shift+0–9 / Alt+0–9 set / go to a numbered
bookmark, Ctrl+E recent files, Ctrl+Alt+E recent locations, Ctrl+Shift+V Markdown source/preview, F10 command menu,
Ctrl+Shift+A find action; Escape closes a menu or cancels a pending definition. Ctrl+Alt+Down / Up add a cursor on the next / previous line in both keymaps (also **Add Cursor Below / Above** in the Edit menu), Alt+J selects the word under the caret and then its next occurrence, and Escape, a click or a caret move returns to one cursor; several selections are edited and undone together ([limits](tui.md)). Tab / Shift+Tab indent and outdent the selected lines with the file's EditorConfig or project step, Ctrl+/ (or Alt+/) comments, Ctrl+Shift+Down / Up move lines (VS Code keymap: Alt+Down / Up) and Alt+Shift+Down / Up duplicate them ([structural edits](tui.md)). In the GUI, Close Window
is available through the command menu or native window control; Ctrl+Shift+Q requests Quit All.

The **☰** button (GUI and terminal) opens File, Edit, View, Navigate, Find, Git, Language Servers and SQL menus with task submenus, then All commands… and, below a line, Change theme, About, Keyboard Shortcuts and the window controls. They expose the
existing commands and setting values. The selected action's disabled reason appears separately below the list;
unavailable actions keep the menu open. Scroll long menus with the wheel or arrow keys. Click **‹ All menus**, or press Left/Escape, to go
back to the groups. **All commands…** and the bottom-right **Commands** button open searchable Actions.
F10 keeps the full command menu: every command under its menu's heading (File, File › New, View › Terminal…), settings with a check mark when on. Narrow windows shorten the button label; below 240 px it gives way to the LSP status, with ☰ and F10
still available. Menus consume input before the document beneath them.

With the explorer focused (Ctrl+Shift+E), typing searches visible file and folder names without opening them.
Matches are highlighted; Up/Down cycle, Backspace edits, Enter opens/toggles the candidate, and Escape clears
the search and restores the earlier selection. Collapsed descendants are not searched; Find File searches the project.

### Keymaps

**Keymap: IntelliJ (Default)** and **Keymap: VS Code** choose the keyboard language; VS Code's chords are used where
VS Code has the same action (Ctrl+P find file, Ctrl+Shift+O symbols, Ctrl+Shift+P actions, Ctrl+T search everywhere,
Ctrl+W close, Alt+Shift+Left/Right shrink/extend, Ctrl+F12 implementations, Alt+Shift+H call hierarchy, Ctrl+Shift+[ / ]
fold/unfold, F5 reload), and actions VS Code leaves unbound keep no chord there (outline, quick documentation,
language-server status, collapse/expand all) instead of reusing a key VS Code gives another action. The choice and
every override are remembered outside the project in Lenz Code's settings file.

On macOS the IntelliJ preset follows IntelliJ's macOS keymap where it differs: Cmd+Shift+N is New Scratch File there,
so Find File is Cmd+P (and double Shift). Elsewhere it keeps IntelliJ's Linux and Windows keys (Ctrl+Shift+N finds a
file).

Both presets bind Ctrl+Alt+Down / Up to Add Cursor Below / Above and Alt+J to Select Next Occurrence; Alt+J stays
because VS Code's Ctrl+D (select the next occurrence) is Compare Selected here. Tab and Shift+Tab are fixed editing
keys, like Delete, and the structural edits take chords: Ctrl+/ and Alt+/ for Toggle Comment, Ctrl+Shift+Down / Up for
Move Lines (Alt+Down / Up in the VS Code preset, which is VS Code's own chord), and Alt+Shift+Down / Up for Duplicate
Lines in both presets—IntelliJ's own Alt+Shift+arrows move a line and its Ctrl+D duplicates one, so Move Lines takes
IntelliJ's Move Statement arrows and Duplicate takes the chord VS Code uses for it. **Delete Line** removes every line
the selections touch (one Undo step; each caret keeps its column on the line below): Ctrl+Y in the IntelliJ preset,
and Cmd+Backspace on macOS in both presets, in the GUI and in terminals that report Cmd (the kitty keyboard protocol);
it has no VS Code chord because Ctrl+Shift+K is Keep Tab Open here. **Copy Reference** (Ctrl+Alt+Shift+C in the
IntelliJ preset, Cmd+Option+Shift+C on macOS; also in the text's right-click menu) copies the qualified name of the
declaration holding the caret: `Foo::Bar::Baz#foo_method` and `Foo::Baz.make` in Ruby (`#` for instance methods, `.`
for `def self.` and `class << self` ones), `pkg.module.Class.method` in Python, `com.acme.Box#open` in Java,
`crate::module::Type::method` in Rust; outside a declaration (and in Markdown, HTML and CSS) it copies `path:line`. It
names the declaration the caret is in, not a name the caret is on: a call is not resolved to what it calls.
**Go to Test or Subject** (Ctrl+Shift+T in the IntelliJ preset, Cmd+Shift+T on macOS; also in Navigate) opens the
active file's test, or from a test the file it tests, found by name in the project: `user.rb` ↔ `user_spec.rb` or
`user_test.rb`, `mod.py` ↔ `test_mod.py` or `mod_test.py`, `Box.java` ↔ `BoxTest.java` (Kotlin, Scala, PHP, C#, Swift,
Groovy alike, also `Tests` and `Spec`), `a.ts` ↔ `a.test.ts` or `a.spec.ts` (any of the JavaScript and TypeScript
extensions), `x.go` ↔ `x_test.go`, `a.sh` ↔ `a.bats`, `lib.ex` ↔ `lib_test.exs`. Among several, the one whose folders match best wins, with
`app`, `lib`, `src`, `spec`, `test`, `tests`, `__tests__`, `main` and `java` left out of the comparison
(`app/models/user.rb` ↔ `spec/models/user_spec.rb`, not `spec/requests/user_spec.rb`). A Rails controller also finds
its request or integration test, which is named for the resource (`app/controllers/admin/users_controller.rb` ↔
`spec/requests/admin/users_spec.rb`, in the same namespace only), and Minitest's gem-style `test/test_parser.rb` counts.
When several match equally well, the first by path opens and the status names the others; without one it says what it
looked for. It needs the file's project folder open; files the project's ignore rules leave out are not found.
**Create Test** (Navigate, or the command menu) asks where to write a Ruby, Go, Python, Java, Kotlin, JavaScript, TypeScript, C, C++ or shell file's missing test ([Rust's](testing.md#rust) and [Blood's](testing.md#blood) go into the file), proposing for Ruby
the path Rails' and RSpec's generators would use; Enter writes it there and opens it, Escape writes nothing. The proposal is
RSpec when the project has `spec/` (`spec/models/admin/user_profile_spec.rb` with `require "rails_helper"` and
`RSpec.describe Admin::UserProfile`; a controller gets a request spec), otherwise Minitest
(`test/models/post_test.rb`, `class PostTest < ActiveSupport::TestCase` in Rails, `Minitest::Test` elsewhere). The
project is the nearest folder holding a `Gemfile`, so a gem inside a larger folder gets its own `test/`. Folders under
`app/` and `lib/` name the constant's modules (acronyms are not known: `api/` is `Api::`). It never replaces a file:
when the test exists, or a file is already at the edited path, the dialog says so and nothing is written; the path
must stay inside the project and end in `.rb`. For Go it is `cart_test.go` beside `cart.go`, with a first `TestCart`; for Python `tests/shop/test_cart.py` for
`shop/cart.py`, or beside it where the project keeps its tests there, with a first `test_cart`; for Java `src/test/java/shop/CartTest.java` for
`src/main/java/shop/Cart.java`, and for Kotlin the same with `kotlin` and `.kt`; for JavaScript and TypeScript `cart.test.ts` beside `cart.ts`, or in the folder and with
the ending that the project's other tests have; for C and C++ `cart_test.cpp`, where the project's other tests are. For a shell script it is `test/cart.bats`. Rust keeps its tests in the file itself: Create Test asks for no path and writes a first
`#[test]` into the open file's module `tests`, unsaved, and one Undo takes it back. For Blood it is a `test` at the end of the file.

**Keymap…** lists each command with its chords, the preset origin of each override and any binding an override
displaced. Enter takes the next key as the selected command's shortcut, Delete restores the preset's chord, Esc
leaves or closes. A chord another command already runs is refused with that command named, so no action silently
loses its key; the command palette and menus list every action regardless, including ones whose shortcut a
terminal cannot deliver. Reload, Type Hierarchy (Ctrl+H is Backspace in terminals, so Alt+H is the terminal route)
and the language status (F2, with Shift+F2 for the full details) keep separate chords in both presets. A dialog's
own answers are not chords: the recovered-draft dialog keeps `r`, `d` and Esc in both presets, and its
**Recover Unsaved Draft…** command stays in the File menu without a preset chord, like Close Window.

### Running tests

In the GUI, a Ruby, Go or Python test file's gutter gains a narrow column left of the line numbers (and of the blame column) with
one run control per line that starts a test or group: `▶` not run, `●` running, `✓` passed (green), `✗` failed or
errored (the error colour), `○` skipped, dimmed once the file changed on disk after its result. Only the visible rows
are drawn, in either split pane and beside sticky lines. Other files get no column, so their text never moves; a
pane too narrow to keep 40 px of text drops it. A click runs that test or group (focusing its pane first), a right-click offers Run and Debug; the
pointer shows the control's tooltip (`Run “saves” (failed)`); an open dialog takes the click instead. The **Run**
commands (Run Test at Caret, Debug Test at Caret, Run Tests in File, Rerun, Rerun Failed, Stop, Show Test Difference, Show Test Results and those of its selected test,
Next/Previous Test Failure) are in the command menu and Find Action, with Ctrl+Shift+F10, Ctrl+Shift+F9, Shift+F10 and Ctrl+F2 in
the IntelliJ preset. Runners, results and limits are described in [Running tests](testing.md).

### Running and debugging

**Run → Run…** and **Debug…** start a Run Configuration: a command, a program or tests with their framework, in the
opened folder or a project inside it. A Rails app's server and console, a Go module's programs and a Django project's server are found by themselves; more are edited in Edit
Run Configurations…, or written in the project's `.lenz/run.toml`. **Run → Choose Tools for This Project…** [chooses the
version](debugging.md#choosing-the-tools) of Ruby, Go, Python, Java and Kotlin, Node, Rust or Blood that a project uses, and [what runs its
tests](testing.md#choosing-the-runner). Debug, for each of these languages, stops at breakpoints on a file's
line numbers (Ctrl+F8 on the caret's line), the stopped line opened, and the frames, variables, watches and console in the results
panel, with Resume (F9), Step Over (F6), Step Into (F7), Step Out (Shift+F7) and Evaluate Expression (Alt+F8). Both
editors offer all of it; see [Running and debugging](debugging.md).

### Vim editing and relative line numbers

**Save When Leaving a File** (Edit → Editing Preferences, or Find Action; off by default, remembered) saves an edited
file as soon as another tab, file or pane becomes active: switching tabs, opening another file, Back/Forward or a
definition. Its exact text is written (format on save applies to Save itself); untitled documents and read-only files
are left as they are, and closing a tab still asks, so Discard never writes.

**macOS Word Motion** (Edit → Editing Preferences, or Find Action) makes Option+Left/Right move by word on macOS,
Shift selecting, with Back/Forward on Cmd+[ / Cmd+] (and the mouse's side buttons). Word stops then cross the spaces
between words, for Ctrl+arrows and word deletion too: from the end of `width: 80` the stops are `80`, `:` and
`width`. It is off by default and remembered; off, every key behaves as before.

**Vim Editing** (Edit → Editing Preferences, or F10) enables built-in Normal, Insert, Visual and linewise Visual modes;
the status bar shows the current mode and pending command. It is off by default and remembered independently
of the IntelliJ/VS Code shortcut preset. Escape returns to Normal; `i/a/I/A` insert, `o/O` open a line,
`h/j/k/l`, `w/b/e`, `0/^/$`, `gg/G` move, and counts prefix motions and `d/c/y` operators.
`dd/cc/yy`, `diw/ciw/yiw`, `x/s`, `D/C/Y`, `r`, `p/P`, `v/V`, `u` and Ctrl+R cover routine editing.
An Insert/change session undoes as one group, including typing, deletion, indentation and paste; Save,
caret navigation and switching tabs end the group. `:w`, `:q`, `:wq`/`:x` and `:q!` use Lenz's existing
save/close protections; `:q` asks about a dirty draft, `:q!` explicitly discards it. `/text` uses the existing
find engine and `n/N` step matches. This is a built-in subset: macros, named registers, plugins, mappings and
a Neovim process are not included. Dialogs, explorer search and completion keep their own input contexts.

**Relative Line Numbers** (View → Editor Appearance, or F10) shows distance from each pane's caret, with the caret's own
absolute line number. Wrapped continuation rows stay blank; clicking numbers and diagnostic positions still
use the actual source line. The setting is independent of Vim and persists. Vim also accepts `:set rnu`
and `:set nornu`.

### Project tabs

One window (or terminal) can hold several projects, each in its own **project tab** with its own folder, tabs,
explorer, language servers, terminal sessions and drafts. Projects never share or synchronize documents.

- **File → Project Tabs → New Project Tab** opens one on the start screen; **Open Folder in New Project Tab…** (also
  on the welcome screen) asks for a folder (the GUI's folder chooser, a typed path in the terminal) and opens it there.
- Choosing a project in **Open Recent Project** while this tab has another one open asks **Open Project: This Tab /
  New Project Tab / Cancel** (`t` or Enter, `n`, Esc); in an empty tab, or for the project already open, it just
  opens. Ctrl+Enter there goes straight to a new project tab.
- Once there are two, a strip above the toolbar shows a tab per project: in the desktop app the tabs share the
  width, each reading `project – ~/path/to/the/shown/file` (the folder when no file is shown), as IntelliJ's project
  windows do; in the terminal each shows its number and folder name. `●` marks unsaved work and `×` closes it.
  Click a tab to switch; `+` opens a new project tab.
- **Next / Previous Project Tab** (Ctrl+Alt+] / Ctrl+Alt+[ in both keymaps, IntelliJ's project-window chords) step
  through them; the terminal's F8 / Shift+F8 do the same.
- **Projects Side by Side** (the strip's right-hand button, or the menu toggle) shows 2, 3, 4… projects as equal
  columns. The active project has the keys; clicking in a column (or stepping) moves them. Each column lays itself
  out as a window of that width would, so narrow columns use the narrow layouts. As many projects as fit at
  least 36 character cells each are shown, keeping the active one in view; the others stay on the strip.
- **Close Project Tab** (or `×`) asks about that project's unsaved work only (Save, Discard or Cancel) and closes it;
  the last project closes the window. **Close Window** asks about every project in the window.

With one project there is no strip and the window looks and behaves exactly as before. The open project tabs are not
restored after a restart; each project restores its own tabs and places as a single-project window does.

### Formatting JSON and XML

**Format Document** (Ctrl+Alt+L, **Cmd+Opt+L** on macOS; VS Code keymap Alt+Shift+F) formats JSON and XML offline using the file's resolved
indentation, without a server or external tool:

- **JSON** changes only whitespace: key order, duplicate keys, numeric spellings, string escapes, line-ending choices
  and the presence of a final newline remain intact. Invalid JSON stays unchanged.
- **XML** re-indents element-only content and changes nothing else: tags (attributes and their own line breaks),
  text, comments, CDATA, processing instructions and the doctype keep their bytes. An element holding text or CDATA
  (mixed or text-only content) or marked `xml:space="preserve"` keeps everything between its tags as written.
  Malformed XML stays unchanged; a document declaring entities is left alone (the bounded validator cannot check it).
- **A plain-text document** (an untitled document, a `.txt`) whose text starts like JSON or XML formats as that when
  asked. Format on Save never guesses: it formats only JSON and XML files.

**Format Selection** formats only the selected text, as JSON or XML: the file's own format for a JSON or XML file,
otherwise what the selection starts with (`{` or `[`, or `<`). Ctrl+Alt+L runs it whenever the selection holds
well-formed JSON or XML, as IntelliJ's Reformat Code formats a selection, so pasting a one-line JSON value anywhere
(a Markdown note, a Ruby file, a scratch file), selecting it and pressing Ctrl+Alt+L expands it in place. Surrounding
blanks stay outside, and each new line is indented like the line the selection starts on. With any other selection
(several selections, or text that is not well-formed JSON or XML) Ctrl+Alt+L formats the document as before, and the
**Format Selection** menu entry or Find Action says why it cannot run or what is malformed.

Formatting is one Undo operation; project **Format on Save** uses the same formatters before writing.
Object keys, string values, escapes, numbers, literals and structural punctuation have distinct syntax captures.

### SQL dialect

**Project SQL Dialect: PostgreSQL / DuckDB / SQLite / Not Set** in the SQL menu sets the open project's default;
**SQL Dialect for This File: PostgreSQL / DuckDB / SQLite / Follow Project Default** overrides it for one file, and is
the only source for a file outside the open folder. Both adapters show the active choice in the status bar
for SQL files — `SQL: PostgreSQL (this file)`, `SQL: DuckDB (project)` or `SQL: not set` — and
**SQL Dialect…** (or clicking that label) shows the effective choice, its source, the project default and
the offline assistance this build provides. An unset dialect stays visibly unset; Lenz never assumes
PostgreSQL. Choices persist in Lenz Code settings file outside the checkout, and opening a file or choosing
a dialect writes no document, starts no process and connects to no database, DuckDB file or metadata source.
A selected dialect enables its available editing assistance; SQL Dialect details lists the active provider
and offered capabilities. Metadata access is configured and connected explicitly.

For table and column suggestions, open **SQL dialect** from the status label, then **SQL menu** (or press `M`).
Choose **Configure SQL Metadata…**: the GUI offers a file chooser for an existing DuckDB database; the terminal
asks for its absolute path. PostgreSQL asks for an existing libpq service name. Then choose **Connect SQL Metadata**
from the SQL menu. Choosing a source alone never connects or executes your SQL.

### YAML read through ERB

Rails reads several YAML files through ERB first (`config/database.yml`, `cable.yml`, `storage.yml` and others), so
they hold tags such as `<% if ENV["CI"] %>`, `<%= ENV.fetch("DB_HOST") %>` and `<% end %>` that are not YAML. In any
`.yml`/`.yaml` file holding ERB tags, Lenz reads the YAML around them and paints the tags as ERB: their delimiters as
tags and their code as Ruby (all of a file's tags read together, so an `if` and the `end` in a later tag are one
statement). The tags are not reported as YAML errors, and the structure, highlighting and folds after them stay.

For that, the YAML grammar and yaml-language-server read a masked copy of the file: a tag alone on its line becomes a
comment, a tag inside a line (`pool: <%= … %>`) a plain value of the same length, and every other character stays
where it is, so problems, completion and hover land on the right lines and columns. A language-server edit that
would change a tag (formatting, a quick fix, a completion) is refused whole, with the reason. Format on Save leaves
such files as typed; Format Document still formats them where no tag is touched. `<%%` stays ERB's literal `<%`,
and an unclosed `<%` is left as text, so its YAML error shows. Files named `*.yml.erb` are ERB templates (see Ruby
and Rails assistance) and are not affected.

### dbt projects

A file is dbt's when a folder above it, inside the opened one, holds `dbt_project.yml`. Lenz reads the project's own files,
so what is listed first works the same for dbt v1 and v2, needs neither dbt, Python nor a warehouse, and starts no process. In
the project's SQL, in both apps:

- **Highlighting.** Jinja (`{{ … }}`, `{% … %}`, `{# … #}`) is painted as code inside the SQL, and the SQL around it stays
  highlighted. This holds for any SQL file with Jinja in it, in a dbt project or not.
- **Go to Definition** and **Peek** (F12, or a click with Ctrl held) on a `ref`, a `source` or a macro's name: the model, seed or
  snapshot, the source's place in its YAML, or the macro. A `ref` with a version leads to that version's file, one without to
  the latest. Installed packages (`dbt_packages`, or the project's `packages-install-path`) are read too, and dbt's own macros:
  those of the dbt 1 in the project's Python environment lead to their text; dbt 2 keeps them inside its program, so there
  they have only their names. `adapter.dispatch('name')` leads to each warehouse's macro, `doc('name')` to its block.
- **Find Usages** (Shift+F12) lists what names the same model, source or macro in the project's SQL and YAML.
- **Quick Documentation** (Ctrl+Q, in the terminal F10 and its name, or the pointer resting on the name): the description and
  columns its YAML gives, with the text of `doc(…)` blocks, or a macro's arguments.
- **Completion** of models, sources, tables, macros and doc blocks. The quote in `ref('` or `source('` opens it.
- **Columns.** Lenz works out what columns each model has from its SQL, through CTEs, joins, unions and `select *`, up to seeds'
  headers and what YAML says of sources. So definition, usages, documentation and completion work on columns, CTEs and table
  aliases too, with no SQL dialect chosen. See [what it can know](#dbt-columns).
- **Problems.** A `ref`, `source` or column that is not there is marked, and says what there is. In YAML, so is a model that
  is not there, or a column that the model does not give.
- **Rename** (Rename Symbol…) of a model, seed, source, macro, doc block, CTE or column, everywhere in the project's SQL, YAML and Python.
  A model's file is renamed with it. A preview shows every change first. Renaming a column keeps the name that a model
  gives to those who read it (`o.settled as paid`), so nothing further down breaks. What cannot be renamed safely says why.
- **Lineage.** **dbt: What It Needs** and **dbt: What Uses It** (under Go To in the context menu, and in Find Action) show a tree
  whose levels open one by one. The macros that a model calls count as part of it. **dbt: What This Column Is Made Of** and
  **dbt: What Is Made of This Column** show the same for one column, model by model.
- **Python models**: `dbt.ref(…)` and `dbt.source(…)` have the same, and such a model is run like any other.

In the project's YAML the same works on `ref(…)`, `source(…)`, `doc(…)`, and the names of models and columns; everything else there is the YAML language server's.
Unsaved changes in open files count.

SQL with Jinja in it is not SQL until dbt has compiled it. So beyond those names no SQL problems are reported in such a file, **Format Document**
refuses it with the reason, and Format on Save saves it as typed. With a [SQL dialect](#sql-dialect) chosen, completion of the
query's own names reads around the tags.

<a id="dbt-columns"></a>
**What Lenz can know of columns.** It reads the SQL around the Jinja and runs no macro. Where a macro writes columns
(`dbt_utils.star`), a source's YAML does not list them all, or the SQL cannot be read, a model may have more columns than Lenz
sees. Lenz then marks nothing as wrong there. The same holds until the project's packages are installed (`dbt deps`).
Lenz does not check types. A rename does not see names that a macro makes, and says so.

**dbt 2's own language server** adds what only dbt knows: SQL that it cannot read and, where the project sets
`static_analysis: strict` for a model and all above it, wrong types and functions. Lenz starts it by itself when the project's
Python environment (or the `PATH`) has a dbt 2, in a folder you trust. It checks a file when it is saved. It writes to the project's
`target` and `logs` folders, as running dbt does. dbt 1 has no such server, and needs none for the rest of this section.

#### Running dbt

The run control beside a model, seed, snapshot, singular test, or a name or test in the project's YAML opens **dbt Actions…**
(also Ctrl+Shift+F10, the context menu and Find Action). Every choice that runs says first **on which target**, with its kind of warehouse, and the
command: `dev (redshift) · dbt build --select orders --target dev`. Nothing runs until one is chosen. They are:

- **Build** it, with what uses it (`orders+`) or what it needs (`+orders`), or from scratch (`--full-refresh`); **Run** it
  without its tests; **Test** it. Results show in the [Run window](testing.md#dbt) and beside the names.
- **Show Rows**: the first 500 rows as a table in the other pane, through `dbt show`. Of a model with unsaved changes it shows
  the rows of what is typed, and with some SQL selected the rows of that alone. Of a test it shows the rows that fail it.
- **Show Compiled SQL** in the other pane.
- **Compare Compiled SQL**: Lenz Diff with the SQL that dbt makes of the model now and of the last commit. For local changes or
  the whole branch it compares every model whose own SQL changed, also through a macro. It shows what a change of a macro
  really does, which the diff of the macro does not. Only the SQL is compared, not the rows.
- **Build local changes** or **branch changes, and what uses them**: what git says changed, without a manifest of an earlier
  run. A changed macro counts for each model that calls it, also through other macros. For a change in YAML only what it is
  about is built. A change of `dbt_project.yml` is pointed out, as only a full build shows all that it does.
- **Build the whole project**, or type any selection: `tag:nightly`, `test stg_orders+`.
- **Use target …**: the next runs from these choices are on that target, until Lenz closes.

dbt is the one in the project's Python environment, else on the `PATH`. Its connection is that of your `profiles.yml`, found as
dbt finds it; Lenz reads only the targets' names and kinds from it. dbt runs only in a [folder you trust](providers.md#project-tools-and-folder-trust),
and a run is refused while a file of the project is unsaved. Rows, compiled SQL and comparisons run
behind the editor, one at a time, and keep their files out of the project (dbt 2 itself adds `dbt_internal_packages/` to a
`.gitignore` there, whatever it is asked). **dbt: Stop**, or closing Lenz, interrupts dbt, which
cancels its query. Rows are kept in a private folder that only you can read (`lenz-tests-…` in the temporary folder). It goes when Lenz closes, but stays if Lenz is killed. Compiling may ask the warehouse too, where a macro runs a query.

Checked with dbt 1.12 on DuckDB and Postgres and dbt 2.0 on DuckDB, on Linux. Redshift, other warehouses and native macOS are
unverified. dbt 2 has no Postgres adapter yet.

A project is read up to 20,000
files of 2 MiB each; a message says when that left something out.

### Environment files

Lenz treats dotenv-style key/value files as data. A file is one when its name is `.env`, starts with `.env.`
(`.env.local`, `.env.example`, `.env.production.local`), ends in `.env` (`app.env`, `docker.env`) or is `.flaskenv`;
an extension that names another language wins (`.env.sh` is Bash, `.env.json` JSON, `.env.d.ts` TypeScript), which is
how to choose another language for such a file, as for every file type (the name decides first, then a shebang).
A direnv `.envrc` is a shell script direnv runs, so it is not one (and stays plain text). There is no per-file
language command for any language yet.

Both adapters highlight it with one lexer in `lenz-content`: a line whose first non-blank character is `#` is a
comment; an entry is an optional `export`, a key, `=` and a value (a key alone is an entry too); a double-quoted value
runs to the next unescaped `"`, across lines, and paints each backslash escape; a single-quoted value runs to the next
`'` with no escapes; an unquoted value runs to a `#` after a blank or the line's end; a quote never closed in the rest
of the file paints only its own line. `$VAR`, `${VAR}`, `$(…)` and backticks are value text, painted like any other.
Other lines are left unpainted. Runs of comment lines and multi-line values fold, and Expand Selection grows from a
quoted value's inside to the value and the whole entry. Comments, quote pairing and literal typing are described in
the [terminal editor guide](tui.md); Paste, Undo and Save keep every byte (Unicode, CRLF, LF, a missing final newline),
and the project's format-on-save never formats an environment file.

Nothing in an environment file is expanded, substituted or run, and its text goes to no language server, checker
or formatter (no provider lists the language), stays out of the saved declaration index, and is never written to
settings, the workspace checkpoint, or the bookmarks and recent places file: those keep only line numbers for it, so
after an outside change a bookmark stays on its line number instead of finding its text again (edits in Lenz still
move it with its line). Language Server Status and Server Details say so without showing any text, and the language
actions give the same reason in both adapters. The one copy outside the project is an unsaved draft's recovery
record (the draft and the last saved text, as for any file), kept in Lenz Code's recovery folder (0700) as a 0600 file
until it is saved or discarded. Project text search and Find read the file within the session like any other.

Enter in code (Rust, C, C++, Go, Zig, Java, Kotlin, C#, Python, Ruby, PHP, Lua, Blood, Rattle, shell, JavaScript, TypeScript, CSS,
JSON and SQL) indents the new line as its block calls for: one step deeper after a line that opens a block (an opening
bracket last; Python's `:`; Ruby's `def`, `class`, `module`, `if`, `else`, `when`, `rescue`, `do |x|`, `{ |x|`; Lua's
and shell's `then` and `do`), one step out after Python's `return`, `pass`, `break`, `continue` and `raise`, and between
a bracket and its closer (`{|}`) the closer moves to its own line at the opener's indentation with the caret on an
indented line between. On an empty line the nearest line with text above stands in, so a blank line inside a body
continues the body. The step is the file's (EditorConfig, the project's choice, the language default: two spaces for
Ruby, YAML, Haml and SQL, a tab for Go and Makefiles, four spaces otherwise), written as
spaces after spaces and a tab after tabs. Other files keep the line's leading tabs and spaces. Comments and quoted
brackets open nothing; `end` and closing brackets are not outdented as they are typed. YAML, XML, Markdown and Haml
retain their structural indentation rules; pasted text keeps its own whitespace.

After that indentation, a language server that formats on Enter (`textDocument/onTypeFormatting` with `\n`) is asked
for its edits, which go in as their own Undo step with the caret left on the new line; Ctrl+Z takes them back and keeps
the line break. Only Ruby LSP is asked (servers opt in per provider: VS Code leaves format-on-type off, and some servers
reformat the previous line on Enter). Ruby LSP closes the block just opened with `end` (after `def`, `class`, `module`,
`if`, `unless`, `while`, `until`, `for`, `case` and `do`), closes a heredoc and continues a `#` comment line. It adds
`end` only while the file does not parse; because an unrelated error elsewhere also makes it offer one, Lenz drops an
`end` when the block already has its own (the first line below at the opener's indentation or less is `end` at the
opener's indentation). An answer that arrives after more typing, a caret move or for several carets is dropped.

The GUI source caret blinks every half second, starts visible after typing or movement, and stays steady
while a dialog or another control/window has focus. The terminal source caret stays steady.

### XML

XML files have built-in tag, attribute, entity, comment and CDATA highlighting, well-formedness errors and
multiline folds. XML names are case-sensitive; HTML void-tag rules do not apply. Enter between an opening and
closing tag creates an indented line, and attribute quotes pair in tag context. Commenting uses `<!-- … -->`
and refuses content that would make an illegal XML comment. The validator runs locally without resolving external
entities. Documents declaring internal entities keep highlighting and folding but show an informational validation
limit; they are not passed to the parser's unbounded entity expander or marked malformed. Save preserves the
original encoding. This pass provides no schema completion or XML language server;
[Format Document](#formatting-json-and-xml) re-indents element-only content and leaves mixed-content whitespace
under the author's control.

### CSV tables

CSV opens as source. Use the switch at the file's top-right (source | table; **Table / Source** in the
terminal) or **CSV: Table / Source** in Find Action to show a table. Each pane keeps its own filter, sort and
viewport. The first record supplies column headings;
**CSV: Toggle Header Row** includes it as data instead.

Click a cell and press Enter (or double-click in the GUI) to edit it. Enter commits one undoable draft edit;
Escape cancels. Finish the field before Save, Save As or closing. Arrow keys move between cells. **Filter Selected
Column…** (`/`, or Ctrl+F in the GUI) uses a literal substring. **Sort Selected Column** cycles ascending text,
descending text and original row order. Filters and sorting change the view only, so Save never writes a sorted
or filtered subset.

**Move Column Left / Right** and **Drop Selected Column** change the draft, including its header, and normal
Save writes them. Undo restores them. Those whole-column operations require equally wide records; Source remains
available for irregular rows. Cell edits support quoted commas, quotes and multiline values; unrelated raw fields,
line endings and the source row order are preserved. Malformed CSV falls back to Source with its reason.
Tables are bounded at 32 MiB, 200,000 records and 2,000,000 cells; the cell editor accepts up to 64 KiB.

### Markdown

Source colors distinguish headings, bold/emphasized spans, links, inline code and fenced code. The preview
adds tinted inline code backgrounds; terminal prose wraps at word boundaries while preserving source mapping.


Markdown is edited as source; the rendered preview itself stays read-only. It is a page for reading, alike in both
adapters:

- **Colours.** Prose is neutral in every theme (shades of the theme's page and text), body text at 7:1 contrast or
  better and every other text colour at 4.5:1 or better. The one hue in running text is the link's, and every link
  is underlined. Inline code and tags sit on a neutral chip; a callout is a neutral panel whose icon and title (or
  its kind) carry the kind's colour. Code blocks keep the theme's syntax colours.
- **Type (GUI).** IBM Plex Sans, embedded, three pixels larger than the code font (16 px by default) on a centred
  column of about 72 characters (680 px by default; a narrower pane less a small margin). `[gui] reading_font`
  chooses another family: `"Literata"`, the embedded serif, or any installed one. The terminal uses its own font and
  wraps prose at 100 columns at most.
- **Title and front matter.** Simple front matter is one line under the title: `status` and `tags` as chips, other
  keys beside their values, the reading time (200 words a minute) at its right. With no title it leads the page; when
  it has more than six keys or does not fit a line it is a Properties table.
- **Code blocks** sit in a box (a band in the terminal) with a header: the language, and **Copy**, which copies the
  block's code. **Copy Code Block** in the preview's context menu and the command menus copies the block last
  clicked. Long lines wrap.
- **Tables** are ruled rather than boxed and as wide as the text at most: their cells wrap within columns sized to
  their contents rather than being cut (the terminal keeps column separators). Only a table of five or more columns
  may be wider than the text, by about ten ems a column (twenty cells in the terminal), never wider than the pane.
- **Tasks.** A task's checkbox takes its bullet's place, and a heading shows how far its section's tasks have come
  ("1 of 3").
- **Quotations** are italic (larger and set in, in the GUI; behind a bar in the terminal); an image's description is
  its caption.
- **Outline.** A GUI pane wide enough for it beside the whole column shows the document's headings at its right:
  the section being read is marked, a bar runs beside the sections in view, and a click goes to one. When the
  headings do not fit, the rail has its own scrollbar: the wheel over the rail scrolls its headings (not the page)
  and its thumb drags them; once the reading moves to another section the rail keeps that one in view again. In the
  terminal, and in a narrower pane, **File Outline** (Ctrl+Shift+O) lists the same headings and Enter goes to one;
  it works in the GUI too.

Everything below is Lenz's own help, with
no language server, and works the same in the GUI and the terminal.

- **Open Markdown Preview to the Side** (View menu, the Markdown source's context menu, Find Action) splits the file
  panel side by side if needed and shows the active file's preview in the other pane, keeping the caret in the
  source. The preview follows the draft as it is typed, undone or redone, unsaved: each edited version is rendered
  off the UI thread, the last preview stays on screen until the new one is ready (it never blanks or shows
  "Preparing" while typing), and a render of a version that has since been edited again is dropped, never shown
  over newer text. Images already decoded are reused rather than read again while editing; scrolling of the two
  panes is not linked.
- **Show in Source** (the preview's context menu, Navigate menu) puts the caret at the position last clicked in the
  preview (the reading line when none was), in the pane beside showing that source (focusing it) or by switching
  the pane to its source. Positions follow the current draft, also while the preview is a version behind the
  typing. Generated glyphs and normalized text (entities, escapes) go to the start of what was written.
- **Follow Link** (and Ctrl+click on a link): `#heading` goes to that heading of the current draft, unsaved headings
  included; a relative path opens the project file in Lenz, at its `#heading` when one is named (an open draft's
  headings are used); a link without an extension also tries `.md` (Obsidian-style notes). Web links (`https:`,
  `mailto:`, `//host`) are never opened, and say so; a missing target or heading says so too.
- **Enter** after a list item's text continues the list with the same indentation, blockquote and bullet, the next
  number (`9.` → `10.`, the same `.` or `)`) or an open task box (`- [ ] `); text after the caret moves into the new
  item. A new number moves the same list's following items up by one while they count on (a list numbered `1.`
  throughout stays so; the renumbering stops at a gap, another delimiter or the list's end). Enter on an item with
  no text yet removes its marker and indentation, ending the list (a blockquote's `>` stays). Each is one Undo step.
  Enter is a plain newline before an item's text, with a selection, in a fenced code block (looked for up to 5,000
  lines above), and in other languages. With several carets each continues its own item, without renumbering.
- **Completion** in a link destination: typing `](` (or Ctrl+Space inside one) lists the folder's files and folders
  (in the explorer's order); a chosen folder goes on into it, `/` lists the folder typed, `../` and a leading `/` (the project
  root) work, and names are escaped (`my%20notes.md`). `#` lists the headings of the file named before it, or of
  the current draft (with its unsaved headings) when none is named, as GitHub anchors (`## Set up it` →
  `set-up-it`, a repeat numbered `-1`); they are read off the UI thread, and an answer for a caret or version that
  has moved on, or for a popup dismissed with Escape, is dropped. Enter or Tab accepts (one Undo step), Escape
  dismisses, and typing filters. Files are suggested inside an open folder only; outside a link Ctrl+Space says what
  is suggested. **Completion While Typing** off leaves only Ctrl+Space.

Limits: anchors follow GitHub's rule on the heading as written (its `` ` ``, `*`, `~` and link destinations dropped),
so headings with HTML, `_emphasis_` or entities may differ from GitHub's; headings inside lists, quotes and HTML are
not offered; reference-style links and `[[wiki links]]` are not completed; a file's headings are offered up to
4 MiB; Enter does not outdent a nested empty item (Shift+Tab does); link completion reads the caret's line on each
keystroke typed in a Markdown file. Native macOS and Wayland, and physical terminals, are unverified.

**Search Everywhere** follows [IntelliJ's name-navigation pattern](https://www.jetbrains.com/help/idea/searching-everywhere.html):
one popup with **All / Files / Symbols / Actions** tabs, a query, fuzzy matches and secondary paths/details. The All
tab keeps matches at word starts (`nsr` finds `NewSearchResult`, not `inspector`); a single tab matches any letters in order.
With **Search Everywhere: Letters in File Names** on (Find Action; off by default, remembered), the All tab also lists
files whose name holds the query's letters in order (`i_summary` finds `invoice_summary.csv`).
With **Search Everywhere: Rank by Open and Recent Files** on (Find Action; off by default, remembered), Search
Everywhere and Find File also weigh where you work: files sharing folders with the active, open and recently opened
files (up to three folders deep, the more recent the more) and those files themselves rank above a slightly better match
elsewhere, while a file named exactly as the query (`foo_bar` or `foo_bar.rb`) comes first wherever it is. On
100,000 matching files it adds about 4 ms per query with ten recent files in different folders, nothing when off.
Double-tap bare **Shift** in the GUI, or press **Ctrl+K**, to search all three categories. Direct shortcuts are:

| Search | Shortcut |
|---|---|
| Files by name or path | Ctrl+P or Ctrl+Shift+N (VS Code: Ctrl+P) |
| Symbols by name | Ctrl+Alt+Shift+N (VS Code: Ctrl+Shift+O) |
| Actions by name | Ctrl+Shift+A or Ctrl+Shift+P (VS Code: Ctrl+Shift+P) |

Tab / Shift+Tab cycles categories while keeping the query. Left/Right move the query's caret, Ctrl+Left/Right or
Alt+Left/Right (macOS's Option) by word and Cmd+Left/Right (GUI) to its ends; typing goes in at the caret, and Backspace /
Delete take a character, with Ctrl, Alt or Cmd a word. Up/Down, Page keys and Home/End select a
result; the wheel scrolls the popup without changing selection. Enter opens/runs the selected result and Esc returns to reading. Tabs and rows are clickable. File results distinguish
identical basenames by path and accept `name:line[:column]`. A pasted path to an existing file, absolute or from `~/`
(quotes and a `:line[:column]` allowed), is the first row and opens that file, outside the project too. Empty queries prefer open/recent files; search
keeps at most the best 100 results. Action rows show shortcuts, setting values and current disabled reasons.
Long Unicode queries keep the typed tail visible. Search opens candidates only when selected.

Symbols come from the existing bounded project declaration index, including types, methods, functions and
constants supported by its syntax grammars. They work without a language server; indexing, syntax errors and
coverage limits remain visible. Open a folder to index project symbols. Language-server workspace symbols
remain separately available as **Find Symbol (language server)…**, including that provider's own coverage.

F2 and the Language Servers command group offer **Reuse Saved Declaration Index** (On by default),
**Exclude Ruby Tooling Gems for This Project** (On unless overridden), and **Rebuild Project Index**.
Both optimizations can be turned off. Rebuild clears saved local declarations, refreshes open documents and
restarts the project's language servers without changing source files or settings. See
[index settings and rebuilding](providers.md#saved-declarations-and-rebuilding).

Ctrl+Shift+N now finds files; **New Window** remains in the app/command menus. These workflows are also in the
[terminal editor](tui.md), with a portable shortcut when bare Shift cannot be reported.

Following a definition into a dependency or standard library reveals it under **Libraries** in the explorer,
including dependencies excluded by the project's ignore rules. Expand its folders and open sibling files as
usual. This also works when reading a single file without an open project. Libraries are discovered as you
visit them; only expanded folders are listed, in background jobs. Adding a library does not add files to the
local project declaration index. The browsing root stays unchanged.

In Ruby, Go to Definition (Ctrl/Cmd+click, F12) also lists declarations Ruby LSP's index misses, as RubyMine's
Choose Declaration does: methods a gem or the project declares with ActiveSupport's `cattr_accessor`,
`mattr_accessor`, `class_attribute` or `delegate`, or with `alias_method`, `define_method` and the `attr_*` macros
(`perform_deliveries`, ActionMailer's `cattr_accessor` and Mail's `attr_accessor`). They are found by name in the
bundle's gems (their `lib` and `app` folders, as Ruby LSP lists them) and the project's Ruby files, and added when
Ruby LSP found nothing (then project `def`s too) or only declarations outside the project. Several are listed in the
results panel by gem and version; one opens read-only. This is a match by name, not a resolution: every macro
declaring the name is a candidate, including ones the receiver does not have, and a macro whose names continue on
the next line is not read past its first line.

Collapse and expand a library folder to refresh its listing after a dependency update or branch checkout.
Listings are limited to 2,000 entries per directory and 20,000 overall, with a status message when truncated;
the definition you followed remains visible. At the overall limit, following another definition releases old
listings. Up to 128 library roots and 128 retrieved sources are kept for the current project session. Changing
projects clears them. Unrecognized dependency layouts use the nearest package manifest or containing folder.
Filenames that cannot be represented as Unicode are omitted with a partial-listing message.
Sources retrieved from a server, such as Java class sources, appear under that server's name; only visited
sources are listed, since the protocol does not provide a directory listing. Reopening one asks its original
server session for the text; after that session ends, follow the definition again.

The usual actions in the menus have an icon in the desktop app. Holding Ctrl over a name underlines it and shows a hand pointer: a click there follows it. A right-click in the text
opens a menu with the usual navigation, clipboard and blame actions, and submenus for the rest: **Go To** (type definition,
implementation, super, call and type hierarchy), **Copy As** (path, path with line, reference), **Folding**, **Open or
Compare** (Explorer, another editor, the default app, comparisons) and **Split**. Right or Enter opens a submenu, Left or
Escape goes back. The call hierarchy lists callers (Tab:
callees) in the results panel, a level loading as it unfolds (Right/Left). Type Hierarchy (Ctrl+H) lists the subtypes of the type at
the caret the same way (Tab: supertypes). It comes from the server's own type hierarchy where it has one (JDT LS,
ruby-lsp), except Ruby subtypes: ruby-lsp answers none, so a Ruby class's subclasses and a module's includers come from
the project's symbol index (unfolding level by level; `Admin::Base` matches only a type in `Admin`, a plain `Base` every
`Base`; a file not indexed yet says so). Without a server type hierarchy, it comes from the server's usages read against the syntax of the files they are in: Rust `impl … for` and
supertraits, Python bases, TypeScript/JavaScript/Java `extends` and `implements`, Kotlin `:`, Ruby `<` and `include`.
So a Rust struct's supertypes are the traits it has an impl for; names are matched by their last segment, and types
made by macros or reached through renamed imports are not followed; a Rust trait is labelled "trait". A level built
from usages reads at most 200 of them and says so when it stops there, or when the server was still indexing. On a
plain Java source tree (no Maven, Gradle or Eclipse project) JDT LS is told the file that started it and imports the
folder as a project of its own, kept outside the folder; nothing is written into it. A level takes about as
long as the server's usages plus reading its files (a warm rust-analyzer: 0.1 s for `Default` across this
repository; its first query of a session takes seconds); launch and memory are unchanged.

**Go to Super** (Ctrl+U in the IntelliJ keymap, macOS Cmd+U; Navigate menu and the right-click menu in both keymaps) goes
from a method to the method it overrides, and from a type to its supertypes, in Rust, Python, TypeScript/JavaScript,
Java, Kotlin and Ruby files of the open folder. One target opens with its name selected; several (a Ruby class's
superclass and its mixins, in the order written) list in the results panel as **Supers**. A method's super is the
method of that name in the nearest supertypes that define it; in Ruby, the one its `super` calls (the modules a class
includes, the last included first, before its superclass); in a Rust `impl Trait for Type`, the trait's method
(its signature too). A supertype's written name is looked up as the language does, through the namespaces around
it: in `module Api; module V1; class Users < Base`, `Base` is `Api::V1::Base`, else `Api::Base`, else a top-level
`Base`, so a same-named class in another module (a test's `Base`, an `Admin::Base`) is not taken; a mixin is first
looked up inside the class itself, and a name no enclosing namespace holds is matched as written (by its last
segments) as before. Subtypes and hierarchy markers resolve the same way. Targets come from the project's
symbol index, so code outside the folder (an installed gem, a
crate in the registry) is not followed: a type whose supertypes are not indexed asks the server's type hierarchy for
them where it has one (ruby-lsp, JDT LS), and a method that overrides one outside the folder says so. The index reads
saved files: at a caret in a file it has not read yet, or whose unsaved edits it has not seen, Go to Super says so, and
a target that unsaved edits in its tab have moved is left out with a notice, instead of selecting the wrong text.
**Hierarchy markers** in the gutter, left of the test controls, show the same relations at a glance: `↑` beside a type
or method that extends or overrides something in the folder (a click is Go to Super), `↓` beside one that something in
the folder extends or overrides (a click lists the subtypes or overriding methods; one opens directly). Their tooltips
name what they lead to ("Overrides `speak` in Animal", "Is subclassed by Dog, Puppy"). They come from the symbol index
too, so a gem's or registry crate's classes add none; unsaved edits move them with their lines until the file is saved
and reindexed. **View → Hierarchy Markers** turns them off, remembered. Resting the pointer on a name shows its
documentation in a popup (Documentation on Hover in the command menu turns that off), and the other occurrences of the
name at the caret are tinted. While editing, typing a name opens the server's completion popup (Ctrl+Space or
**Code Completion** asks; **Completion While Typing** turns the automatic popup off): Tab or Enter accepts, Escape
dismisses, punctuation just types ([limits](../research/code-completion.md)).
Automatic suggestions stay closed after Enter and on empty or indentation-only lines; Ctrl+Space still asks there.
A snippet suggestion expands with the file's indentation and Tab then visits its placeholders until Escape, a caret move, another tab or Undo ends it
([snippets](../research/code-snippets.md)). Definitions come from installed language servers (see [provider compatibility](providers.md)); explicit
provider settings live in `$XDG_CONFIG_HOME/lenz-code/providers.json`.
Until you trust an opened folder, Lenz Code is in **Restricted** mode there and runs no code from it: language servers
that run a project's code (its build scripts, its Bundler setup, its TypeScript plugins) and the project's own
formatters stay off, while highlighting, search, Markdown, Git views and the other servers keep working. The first time
one would start, one dialog asks whether you trust the folder's authors (Stay Restricted is the default; Tab moves the
focus to Trust and Enter takes it); the answer is remembered, every open window follows it, and the status bar's
**Restricted** item opens the dialog again. Trusted, a folder's own programs are found only inside it, but Cargo and
RuboCop still read configuration from the folders above it ([folder trust](providers.md#project-tools-and-folder-trust)).
Completion rows show their kinds, separate adjacent kind groups and emphasize matching text while preserving
the server's ranking. Their documentation renders Markdown and syntax-highlighted code, with scrolling instead
of a short truncated excerpt. Wheel over the documentation, or use Alt+PageUp/PageDown/Home/End, to read it;
changing the selected suggestion starts its documentation at the top.
The top bar holds the app menu, Back and Forward, the project, the branch selector and, in the middle, the field that opens
Search Everywhere on its actions (Ctrl+Shift+P); an action that cannot run now is listed after the others until you type.
Split Right and the shown tab's menu are at the end of the tabs. Find and comparison actions live in their menus and shortcuts.
The status bar starts with switches for the Explorer, Terminal, Results and Problems panels, then has the current message,
language-server status, the cursor position, the language and the encoding. Each keeps the same width while its text changes, so
nothing moves as you scroll or type; a very narrow window takes that room back. Only a cell that
shows something is a control (the position opens Go to Line). Long messages end with an ellipsis; click the message,
**Details** at the right (in windows wide enough for it) or use **Status details…** (Shift+F2) for a wrapped,
scrollable snapshot: what needs attention first, then **File**,
**Project** and **Language server**, one labelled line each (the home folder shown as `~`). Ctrl+C copies the
complete snapshot; a Copy button says "Copied" when it has. Routine server-memory
samples stay in details so they do not continually change the footer.

Click the LSP footer status or press F2
for Restart/Enable actions and **Server Details…**, a scrollable diagnostic popup with Copy and Close buttons. Java and Pyright also offer in-app runtime selection. Ruby projects offer an opt-in **Exclude Ruby Tooling Gems for This Project** action; **Reset LSP Settings for This Project** restores inherited settings. See [project settings](providers.md#project-language-server-settings) for scope and navigation limits, and [status and recovery](providers.md#status-and-recovery).

**Problems…** opens a navigable list across known files, combining built-in syntax recovery and available
language-server reports. Tabs show `!N` errors, with `?` while a previous check is pending; explorer entries with
known errors use red names and a separate `•`, including containing directories, without changing their names.
The most serious problem starting on a line appears after its text, with `(+N)` for additional problems on that
line. Long annotations clip to the available space; Problems and the caret's status retain the full message.
Annotations are presentation only: selection, Copy and Save use source text. Underlines and inline messages
always describe the exact draft checked. The parser works without a server, but
does not replace compilation or semantic validation. Unopened files are not scanned automatically; servers may
publish workspace problems. Closed-file reports say “last reported” until rechecked. The list reports its coverage;
use **Rerun Search** to refresh it. Parser recovery is capped at 256 errors per file, and retained reports at 1,024
files per server and for parser locations.

**Check Project Syntax** explicitly checks unopened files from the project's current inventory as well as captured
open drafts. It respects the inventory's exclusions, starts no language servers and writes no files. Results show
errors across files with progress and coverage; **Status details…** shows the full summary in narrow windows.
**Cancel Project Syntax Check** or closing the results stops it; **Rerun Search** starts a fresh check. Checks use
one bounded background file at a time, skip files over 5 MiB or 100,000 lines, and stop listing at 10,000 findings.
Unsupported languages, unreadable/changed files, validation limits and inventory skips are counted explicitly.
SQL keeps its configured dialect's existing checker. Syntax checking does not replace a compiler, schema or
semantic project validation.

The language servers also add inlay hints and semantic colours to the text panes (sticky lines included). Type and
parameter-name hints are drawn inline and dim (cut at 30 characters); semantic tokens recolour names over the syntax
colours, underline mutable ones and strike deprecated ones through. While a draft is being rechecked, unchanged
tokens keep their previous semantic colour; changed tokens wait for the current result. Semantic modifiers and
navigation always require current results. Hints are display only: the caret steps over
them, a click on one lands at its place, and selection, copy, find and links use the source text. Search snippets,
the peek list, large files, images, Markdown previews and sources a server returned get none. The command menu's
"Inlay Hints: Types", "Inlay Hints: Parameter Names" and "Semantic Highlighting" (on by default, remembered in
`settings.json`) turn them off; turning one on says when the file's server offers none. A server is asked per file
version, again when it asks for a refresh, and once more when it finishes loading (rust-analyzer answers empty while
it loads). Measured on Linux (Xvfb, 2026-10-15, against `main` 1cf0893): launch unchanged (145 ms median to
readable); with all three off, scrolling CPU and memory as before; with them on, 10 s of scrolling costs about 5% more
reader CPU (+0.1 ms per frame) and the reader holds +5 MiB with `session.rs` and +19 MiB with a 10,000-line file
(rust-analyzer sends about 6.5 MB of hints for it, decoded straight from the bytes); 100 rounds of toggling and tab
switching settle at the same memory.

Drafts that were not saved before the reader stopped are offered again at the next start: **Recover Unsaved
Draft…** in the File menu, or the dialog that opens by itself, names the file or New File document, says whether
the file on disk still matches the last confirmed save, and offers **Restore Draft** (`r`), **Discard Draft**
(`d`) or **Later** (Esc). Restored tabs are marked `⟲`; recovery copies stay private, outside the project. See the
[terminal editor's recovery notes](tui.md) for where they live and their limits.

Code folds like IntelliJ's: a gutter mark (▾ open, ▸ collapsed) on every block, comment run and import run spanning
lines; a collapsed one shows a boxed `…` and its closing brace, and a click on either opens it. Each pane folds on its
own; a jump into a collapsed block opens it, and a reload keeps the folds that still match. Folds come from the same
background parse as the syntax colours, so large files and files without a grammar have none. Ctrl+W grows the
selection through the syntax around it (word, string or block inside, expression, statement, block, … whole file;
without a grammar word, line, paragraph, file) and Ctrl+Shift+W walks back. A double click selects the word (or
the run of spaces or punctuation) under the pointer, a triple click Ctrl+W's next step from that word, and a fourth
starts over; Ctrl+W then goes on from there. Copy with no selection copies the caret's
line; a selection over collapsed code copies the hidden source too; on Linux every selection is also the primary
selection (middle-click paste). In a Markdown preview, drag, double-click, Shift-click and Ctrl+A select the rendered
text and Ctrl+C copies it.

Choose **Change theme** from ☰ (or Find Action). The chooser works like Diff: arrows and Page/Home/End preview a theme, Enter or a click selects it, and Escape or an outside click restores the current theme. Scrolling moves the list without changing the highlighted theme.

**About Lenz Code**, in ☰ (or Find Action), shows the version, platform, licence and project page shared with Lenz Diff's About, with the Lenz logo when the dialog has room (a half-block logo in the terminal). Copy copies the text; Escape, Enter or an outside click closes it. The logo is decoded only while About is open.

**File Icons** in the View menu shows or hides file-type icons beside file names in the explorer, tabs and results; the choice is remembered and shared with the terminal editor, where the icons are Nerd Font glyphs.

**Animations**, beside it while AI Features are on, says whether a canvas moves when it switches between
[Now and After](../tui.md#ai-features). It is on at first and remembered; the terminal editor has no animations.

Text edits stay in drafts until Save; explicit file operations and Git checkout can change files on disk. Lenz Code shares Diff's theme choice in
`$XDG_CONFIG_HOME/lenz/appearance.json`, user themes in `lenz/themes`, and font preferences
(`[gui] font_family`, `font_size`, `ui_font_size`, `reading_font`) in `lenz/settings.toml`.
`LENZ_THEME` overrides `LENZ_APPEARANCE`, followed by `LENZ_CODE_THEME` and `LENZ_CODE_APPEARANCE`,
then the compatibility variables `LENZ_READER_THEME` and `LENZ_READER_APPEARANCE`. Lenz Code's old
appearance files and user themes (in `lenz-code`, then `lenz-reader`) remain read-only fallbacks when the
canonical files are absent; invalid canonical files produce a notice.
Saved appearance and font changes reach other processes on their next launch; Omarchy following remains live.
See [Themes](../themes.md) for the full precedence and format. Lenz Code's other settings remain independent.
Files over 5 MiB or 100,000 lines open in large-file mode: read in full, without syntax highlighting.

The explorer is its own panel left of the files panel (the tabs sit over the text). The status bar's first switch, or
Ctrl+B, shows and hides it; Ctrl+Shift+E focuses it. Its target button selects the opened file, opening the folders
above it. With **Explorer: Always Select Opened File** on (the command menu or Find Action; off by default, remembered)
it does so by itself whenever the active file changes: opening a file, switching tabs, Back/Forward or a definition;
a hidden explorer stays hidden and shows that file selected when it opens. Opening a folder whose only entry is a folder opens that one too, down to a folder with more. Folders list
before files; the command menu's "Explorer: All by Name" switches to plain name order ("Explorer: Folders First" back) (bytewise:
capitals first), saved in `$XDG_CONFIG_HOME/lenz-code/settings.json`. Explorer rows and tabs show the Git status
letter (M, A, D, R, U, C) apart from the `●` unsaved mark, as in the [terminal editor](tui.md). In a Git repository the
explorer also colours names as IntelliJ's Project view does: untracked files (and those inside an untracked folder) in
the theme's red, ignored ones in a dull olive, hidden ones dim; a file with problems stays red. Ignored files are not
changes and get no letter; Git is asked for them without reading into ignored folders.
The explorer, the file finder (Shift Shift) and Find in Files share one inventory of the project's files. Folders the
ignore rules exclude (`target/`, `node_modules/`, `.venv/`; `.gitignore`, `.ignore` and `.git/info/exclude`, also outside
Git) are not entered, but every file in a folder that is entered is listed, ignored or not: `.env`, `.env.local` and
other hidden or ignored files show beside `.env.example`.

A single click selects a directory. Click its arrow or double-click its name to expand or collapse it;
keyboard Left/Right and Enter remain available in both frontends. Left on a file or a closed folder closes the folder
enclosing it and selects that folder; Right on a file does nothing. Arrow keys in the explorer never move the text's caret;
Enter on a file opens it and, like a click, leaves the keys in the explorer, as IntelliJ's Project view does; Escape
gives them to the opened text. A window too narrow to show the explorer beside the text (the desktop below 320 px,
the terminal below 36 columns) gives them to the text at once, and an archive member always takes them.

**New File** (Ctrl+N) asks for a name inside Lenz and creates in the highlighted explorer folder when a project
is open. Without a project it starts an untitled document; the first Save asks for its path inside Lenz.
**Save As…** also uses an in-app path prompt, followed by a separate Replace decision for an existing file.
Escape cancels without writing.

**New Scratch File…** and **Scratch Files…** in the File menu create and reopen durable personal files outside
projects. New Scratch File lists the kinds of file, as IntelliJ does: Plain text, JSON, Ruby and PostgreSQL first, then
every language Lenz reads by name (Bash to Zig, ERB and HAML templates, CSV, Dockerfile, environment files); typing
filters by name or extension and Enter creates the next free `scratch_N.<extension>` (`scratch_1.rb`, `scratch_2.sql`…),
opened in that language, a PostgreSQL or DuckDB one with that SQL dialect. Each kind shows its file-type icon, as the
explorer and the tabs do, while **File Icons** is on (a Nerd Font glyph in the terminal editor). On macOS Cmd+Shift+N opens it, as in
IntelliJ's macOS keymap. They use ordinary Save and draft recovery, remain available
across projects and restarts, and live in `$XDG_STATE_HOME/lenz-code/scratch-files` (default
`~/.local/state/lenz-code/scratch-files`). Closing a tab keeps its file; there are no scratch run/debug controls.
Right-click a tab for **Close All Tabs**, **Close Other Tabs**, **Close Tabs to Left** and **Close Tabs to Right**
(the File menu uses the active tab). The group follows that pane's visible order and approves every affected
draft before closing any tab. Cancel or a failed Save keeps the group, and split views retain shared drafts.
When a comparison side is the anchor, Other/Left/Right keep both sides and the ordinary source owner they need.

**New File in Explorer…** and **New Folder in Explorer…** (an explorer row's right-click menu, or the command menu
and palette) create inside the highlighted folder; a highlighted file creates beside it, and with nothing highlighted
they go in the project root. A name is one path segment, and Lenz refuses — before anything is created — a name
another entry already takes, a folder that has gone, a path outside the project and a folder whose permissions allow
no new entries. Creating makes only the one entry, never part of a tree. A new file is an empty UTF-8 file that opens
as that file with its own draft, history and `●` unsaved mark, so Save, Undo and Reload behave as for any file, and
the explorer reveals and selects it. A new folder shows open in the explorer and is the next create's folder without a
refresh. Escape cancels either dialog.

Several entries can be selected at once: Shift+click, or Shift with the arrows, Home or End, selects a range;
Ctrl+click (Cmd+click on macOS) or Space adds an entry or takes it out. Selected entries show a ✓. Escape, a plain
click, or a right-click on another entry ends the selection. **Move…**, **Delete**, **Copy File / Folder** and Paste,
the **Copy … Path** commands (one path per line), **Ask Agent About This File or Folder** and **Paste File Path
to Terminal…** then act on all of them; Rename takes one. An entry inside a selected folder goes with the folder. Move,
Delete and Paste check every entry first and change nothing when one is refused (a name that is taken, two entries
with the same name, unsaved changes). **Restore Last Deleted Entry** brings back everything deleted together. Paste
of several entries keeps their names and does not ask for one.

The explorer’s right-click menu also offers **Copy File Name**, **Copy Full Path** and
**Copy Project-Relative Path**, all for the highlighted entry rather than the active editor. **Copy File / Folder**
and **Paste File / Folder…** (Ctrl+C / Ctrl+V while the explorer has focus) copy saved disk contents. Paste asks
for a name in the highlighted folder, or beside the highlighted file; Ctrl+A replaces the suggested name in the
GUI and clears it in the terminal. Existing entries are never overwritten. Unsaved drafts stay unchanged;
save first to include them in a copy. Copies run in the background, with **Cancel File Copy** available, and
publish only after the complete copy succeeds. Symbolic links, special files and more than 256 nested folders
are refused; ordinary file and folder permissions are preserved.

On Linux, Copy also puts a file URI on the desktop clipboard, for pasting into a file manager. It needs
`wl-copy` on Wayland (`wl-clipboard`) or `xclip` on X11; a missing helper is reported and tree Paste still works.
A terminal must share that local desktop environment for desktop copying; OSC 52 only carries text, so it cannot
publish files. Desktop file clipboard support on other platforms is not implemented. Tree Paste uses this window’s
last explorer Copy, rather than importing arbitrary files from another app’s clipboard.

**Show File / Folder Git History** opens Lenz Diff’s history for the highlighted entry: files follow renames,
folders constrain the history and comparisons to that folder. Clearing a typed history filter retains this scope.
Rename, Move, trash/delete and Restore remain in the same menu, with their existing confirmations and draft protection.

Ctrl+\ splits the file panel side by side, Ctrl+Shift+\ one above the other (also "Split Right", "Split Down"
and "Close Split" in the command menu's View group and the text's right-click menu). Each pane has its own tabs and shows its own place, also in the same file;
Ctrl+1 / Ctrl+2, a click or the wheel focus a pane, and its shown tab is marked. Closing a pane's last tab, or dragging
it into the other pane, closes the split. Tabs drag within a bar to reorder or
into the other pane. The explorer's edge, the results panel's top, the line between the results list and the preview beside it, the
terminal panel's top and the split's divider drag (each remembered); with the explorer
focused, Ctrl+Shift+Left/Right narrow and widen it, and with the results focused Ctrl+Shift+Up/Down make them taller
and shorter (IntelliJ's Stretch keys). **Widen / Narrow Explorer**, **Make Results Taller / Shorter**, **Make Terminal
Taller / Shorter** and **Enlarge
Left / Top Pane** / **Enlarge Right / Bottom Pane** do the same from the View menu. The sizes and the
split are remembered in `settings.json` (a remembered split starts with an empty second pane).

**Open in Editor** (File menu, right-click) opens the active file in your editor at the caret, as Lenz Diff's `o`
does: `LENZ_EDITOR`, else `$VISUAL`, else `$EDITOR`, else `[tools] editor` in `$XDG_CONFIG_HOME/lenz/settings.toml`
(for a Lenz Code started from the Dock or a desktop menu, which rarely has the shell's variables). A terminal editor
opens in a new terminal window. With no editor, and for images, the file goes to the system's default app with a
message; **Open with Default App** always does. **Compare With…** compares the active file, or the explorer's
highlighted file or folder when the explorer has focus, with a file or folder you pick (the system dialog in the GUI,
a typed path in the terminal), in Lenz Diff: its window from the GUI; from the terminal, Lenz Diff's terminal app
takes over the terminal until you quit it. Lenz Diff must sit beside Lenz Code, as release packages install it; run from a Cargo target folder, Lenz Code takes
its build names there (`target/release/lenz`, `lenz-tui`) and otherwise names the package to build.
**Compare Selected** (Ctrl+D, Cmd+D on macOS) compares two explorer entries, as in IntelliJ: Ctrl+click (Cmd+click)
the second one, or press Space on each.

**Git Branches…** (Git menu, Ctrl+\`, or a click on the branch in the top bar) lists **New Branch…**,
**Checkout Tag or Revision…**, then separate **Recent branches**, **Local branches**, **Remote branches**, **Tags**
and (with more than one) **Worktrees** sections, each heading with its size; typing filters, and shows every match.
Each row is one line: a mark (`●` the current branch or worktree, `★` a favorite, `⎇` a branch, `◆` a tag, `⧉` a
worktree), the name — cut in the middle when it is too long, and shown in full at the foot while highlighted — and, on
the right, a local branch's distance from its upstream and the upstream (`↑2 ↓1  origin/main`, or `gone`), a remote
branch's remote, or a worktree's folder and changes. The distances are read after the lists, so they appear a moment
later, and they compare with the remote branches as of your last `git fetch`: Lenz Code never fetches by itself.
The current branch comes first in Local branches, then your favorites (**Add to Favorites** in a row's actions; they
are kept per repository, so every worktree shows them, and starred remote branches lead Remote branches). Branches
sharing a folder (`feature/login`, `feature/search`) gather under a **▸ feature/** row: Enter or → opens it, ← closes
it, and it stays open for the rest of the session; typing lists every match by its whole name. A long section shows
its first rows and **Show N more…**, which lists the rest. The last inventory appears immediately on reopening
while metadata refreshes in the background. Choosing a branch does not scan every worktree's changed files.
Enter checks out the highlighted branch (a remote one as a local branch tracking it,
a tag or revision on a detached HEAD) or opens the highlighted worktree as the folder; → or a right-click lists a row's
other actions (New Branch from Here…, Open in New Window). Your uncommitted changes go along when git allows. When they
would be overwritten, a dialog lists the files: **Smart Checkout** stashes them, checks out and puts them back (a
conflict keeps the stash, and **Resolve Conflicts in Lenz Diff** opens Lenz Diff on it); **Force Checkout** first lists
every uncommitted change it discards, then discards them on a second confirmation; untracked files in the way must be
moved or deleted first. After a checkout the open files reload (removed ones show as unavailable), the explorer and
index refresh and annotations blame again. The top bar shows the branch (or the detached commit) and follows a
switch made elsewhere within a few seconds. Checkouts run git as your terminal would, with the repository's hooks and
filters; everything else Lenz Code asks git keeps them off.

On macOS, Command-Q and the application menu's Quit request closure of all Code
windows through the shared Save/Discard/Cancel protocol. The red window button
closes its own window, dismissing transient pickers and presenting any file or
running-terminal question immediately; an active decision remains available.

The Git menu also compares the working tree as it is (uncommitted and untracked files included) in Lenz Diff:
**Show Local Changes** against the last commit (what the next commit would hold); **Compare with Branch, Tag or
Revision…** against one picked from a list of branches and tags, or any revision typed; **Compare with Base Branch**
against the base branch as it is now (your local `main` or `master`, else the remote's default branch, else
`origin/main` or `origin/master`; Lenz never fetches); **Show Branch Changes** (Alt+Shift+B) opens Lenz Diff's branch view (`lenz diff branch`): what the current branch changed
since it split from that base, working tree included, not the base's later updates; **Compare with Worktree…** lists the other worktrees and compares the two folders. A row's actions in Git
Branches… add **Compare with Working Tree** (branches, tags and worktrees) and, for branches, **Show Branch Changes** (that
branch's committed changes since its base), **Compare with Branch…** (the list again; Enter compares the two tips) and
**Compare with Current** (its tip against the current branch's). A base chosen with Lenz Diff's **Change Base…** is used
here too, by Compare with Base Branch and Run Tests for Branch Changes; on the base branch itself, Show Branch Changes and
Run Tests for Branch Changes say so and start nothing. Folder comparisons inside a repository skip what the folders' `.gitignore` files or your own global
excludes ignore (`target/`, `node_modules/`); submodules and nested repositories are compared by their own `.gitignore` files. A
compared folder's `.git/info/exclude` and repository-local `core.excludesFile` hide nothing, since they are never compared, and a
`.gitignore` that ignores itself is still listed.

The gutter also marks the draft's own changes. Left of the line numbers, a line the draft modifies shows **M** in the
modified-file blue and a line it adds shows **A** in the added-file green; a second cell shows **D** where the draft
deleted lines just above, with their count in **Status details…**. The letters are the identification, so a terminal
without colour, or `NO_COLOR`, loses nothing. The baseline is named and never guessed: tracked files are compared
against **HEAD**'s version of the file (`vs HEAD (main · a1b2c3c)`, in Status details), and files outside Git against
the last confirmed save. A file Git has no version of (untracked, added to the index but not committed, or ignored) is
new as a whole, as in IntelliJ: no line is marked, and Status details names it `new file (untracked)`,
`new file (added to Git)` or `not in Git (ignored or untracked)`. Unsaved edits count, so saving a tracked file leaves its
repository markers and only a new HEAD clears them; outside Git, Save becomes the new baseline. The caret's line names
its change in the status line (`Modified from HEAD (main · a1b2c3c)`), except while blame annotates that line, whose
commit it names instead. The comparison runs in the background once the
draft rests, a fraction of a second after the last keystroke, and only for the files on screen; while it catches up
the last result stays drawn and Status details says `updating…`. Added lines are recognised within a replaced block
only where the diff pairs the block's lines by place, so a rewritten run shows as **M** even where a line or two
arrive; the block's letter is what the diff can defend. Pinned (sticky) lines carry their letters too. Large files
(over 5 MiB or 100,000 lines) keep the markers.

Click a change letter, or place the caret on a changed line and use **Inspect Marked Change**
(Alt+Shift+C, also in the Git command menu). The inspector names HEAD's commit, the last save or the
new-file baseline and shows prior content. **Show Diff** (`D`) opens that captured baseline read-only
beside the existing editable draft; edits and Undo share the original history. Close Saved Comparison
returns to the original view. The captured baseline stays fixed while that comparison is open.

**Revert This Change** (`R`) restores just the inspected block as one undoable draft edit. It leaves the
file and Git index alone; **Save** writes the draft. Edits, file/baseline changes and repository refreshes
invalidate old inspection coordinates. Revert also rechecks HEAD in the background before applying a
repository change. A deletion at EOF is reachable on the last visible line. Prior previews stop at
64 KiB; reverting a block with over 4 MiB of prior text is refused with a reason, and Show Diff remains
available. Markers follow the existing line comparison: line-ending-only and final-newline-only changes
can be inspected through Compare with Last Saved Version and its line-ending notice rather than a gutter block.

Drag the boundary between annotations and line numbers to resize the gutter in either frontend. The width is
remembered across tabs and restarts; a wider gutter reveals more of the author name. **Narrow Annotation Gutter**
and **Widen Annotation Gutter** in View provide the same adjustment without a mouse. Very narrow panes hide the
annotations to keep text usable.

**Annotate with Git Blame** (View menu, right-click, Alt+B) shows, left of the line numbers, the date and author of
the commit that last changed each line, tinted by age (newest strongest); lines not committed yet say so. It is per
tab, streams in as git reports it, and runs again when the file changes on disk; after a commit, amend or checkout
that leaves the file's bytes as they are, press F5. Hovering over an annotation (GUI) shows its commit and highlights
that commit's other lines; in the terminal the status line shows the caret line's commit. A click on an annotation, or
**Show Commit…**, opens the commit (message, author, date, changed files) with **Show Diff**, which opens the whole
commit in Lenz Diff against its first parent, and **Copy Revision**; both are also in the right-click menu. Annotating
an earlier revision, choosing what the column shows and a commit log are not available.

**Inline Blame** (View menu, or Find Action) shows the caret line's last commit faintly after the line's end, as
`Author, YYYY-MM-DD • summary` (“Not committed yet” for a changed line), without the annotation column. It is off by
default and remembered; it follows the caret in the active tab, hides over a selection and gives way to a problem shown
on that line. While it is on, the shown tabs are blamed as for annotations, again after each change.

Find (Ctrl+F) opens a box over the pane's text, seeded from a one-line selection or else the word at the caret and
selected so typing replaces it: matches are tinted as you type and the counter reads "3 of 19" or "No results" (at most
10,000 are listed). The query row holds the replace row's chevron, the query with its Aa, ab and .* toggles, the
counter and the ↑ previous, ↓ next, ≡ Find in Selection and × close buttons; each button's tooltip names its action and
its keys in the active keymap, and a disabled one says why. Enter / Shift+Enter or F3 / Shift+F3 step, Up / Down in the
query walk the last 50 searches (kept while Lenz Code runs), Escape closes. F6 (Back to Editor, named in the ×
button's tooltip) or a click in the text gives the text the keys and keeps the box and its matches; F3 / Shift+F3 still
step them, and Escape in the text then closes the find. Alt+C, Alt+W and Alt+R match case, whole
words or a regular expression; the options are shared with project search while the reader runs. Find in Selection
(Alt+L) keeps only the matches inside the selection the find opened from. Alt+Enter lists every match in the results
panel in the IntelliJ keymap; in the VS Code keymap it is **Select All Matches** and Alt+M lists them. Select All
Matches (also Ctrl+Alt+Shift+J in the IntelliJ keymap) turns the matches into selections, one cursor each. A match never spans lines. Go to
Line (Ctrl+G) takes `line`, `line:column` or `line,column`, and the file finder opens `name:line[:column]` there.

The box's **Replace** row is the replacement text: the chevron, Tab or Ctrl+Alt+R (Ctrl+H in the VS Code keymap) shows it
and gives it the keys, and the same key there hides it again; Shift-Tab goes back to the query. Enter or the Replace
button replaces the current match and selects the next one, and Alt+A (also Ctrl+Alt+Enter in the VS Code keymap) or
Replace All replaces every listed match at once. **AB** (Preserve Case) gives each replacement its match's UPPER, lower
or Capitalized shape. **Replace** and **Replace All**
are also in the Find menu and the command list. The replacement is literal (a regular expression's `$1` groups are not
expanded) and an empty one deletes the match; a match never spans lines, so its line ending stays. Each replace is one
undo step and changes only the current draft: nothing is written until Save. Replace waits for a settled search for the
text on screen; an invalid expression, a read-only file or a preview says why instead of changing anything. Replace All
refuses a search capped at 10,000 matches, where it cannot know the rest; Replace still changes the current one.

Soft Wrap (Alt+Z, remembered) wraps long lines at the pane's width; continuation rows are indented like their line and
carry no number. Large files, images and previews do not wrap.

Sticky Scroll pins the first lines of the declarations around the top line over each pane's text (at most five, the
innermost kept; Rust `impl` blocks and Markdown sections count); a click goes there. A jump (a definition, Go to Line,
Back/Forward) lands with its line below them, also deep in nested modules and once a newly opened file's declarations
arrive. A breadcrumb bar under each pane's
tabs shows the file's path in the project, then the declarations holding the caret: a folder or file shows in the
explorer, a declaration gets the caret, and the `›` after a crumb lists a folder's entries, the files beside a file,
or the declarations beside a declaration (type to filter, Enter goes there). Ctrl+Shift+. gives the bar the keys (Left /
Right, Enter, Escape). Both come from the syntax tree, for the languages the outline covers; both are on by default
and turn off in the command menu (Sticky Scroll, Breadcrumbs; remembered in `settings.json`).

Each pane showing text, a Markdown preview or a CSV table has a scrollbar at its right edge, as in IntelliJ: 12 px wide
at the default font size in the window, one column in the terminal app. The track is always drawn; the thumb shows the
visible share and appears once there is something to scroll. Drag the thumb to scroll, click the track to page one
screen toward the click, and the wheel over the scrollbar scrolls the pane. Coloured marks along the track show where
the file's problems and changes are, one per track cell, the most important winning: errors (the error colour),
warnings (the accent), find matches (the match colour, the current one stronger), the gutter's changes against HEAD
(added, modified and deleted in their gutter colours), bookmarks (the accent) and a thin line for the caret's line.
Clicking a mark places the caret on its line and reveals it, as Go to Line does (Back returns); the caret's line is
drawn but never a target. Soft wrap and folds count a shown line (a collapsed fold is one), so the thumb is
approximate in heavily wrapped text. A Markdown preview and a CSV table get a thumb and track over their own rows
without marks; images have none. A pane too narrow for its text drops the scrollbar first.

Bookmarks work as in IntelliJ: F11 adds one on the caret's line (or removes the one there), Ctrl+F11 asks for a key
(0–9, A–Z; the line's own key removes it, a key used elsewhere moves here), Ctrl+Shift+digit sets a numbered one and
Alt+digit goes to it. On an AZERTY keyboard Alt takes the digit row's key without Shift (Alt+&, Alt+é, …); there
Ctrl+Shift+digit cannot be told from Ctrl+digit (the toolkit reports no physical key), and Ctrl with a symbol of the
digit row sets the bookmark that symbol numbers on a US keyboard (Ctrl+& sets 7), so set a numbered bookmark with
Ctrl+F11, then the digit. A bookmarked line shows its key (or a dot) at the gutter's left edge, sticky lines included. Each
bookmark keeps its line's text and finds it again when the file changes (the nearest copy wins; when none is left it
keeps its line number and lists as "moved?"). Shift+F11 lists them; Next / Previous Bookmark are in the command menu.
Recent Files (Ctrl+E) lists files by when they were left, the file before this one first, so Ctrl+E, Enter switches
back. It shares Find Files' icons, secondary paths and fuzzy name/path matching, with a dedicated Recent Files
heading. Recent Locations (Ctrl+Alt+E) lists where navigation went from and to, and where a file was left (a place
within five lines of a listed one replaces it). In each list, typing filters, Enter or a click goes there (a history step), Delete
removes the entry, and files that no longer exist show "missing". The reader keeps 50 recent files and 30 recent
locations per folder and every bookmark, in the private (0700) `$XDG_STATE_HOME/lenz-code/projects/` (one 0600
file per folder, at most 4 MiB, saved a second after the last change and at exit); without a folder they last until
the reader closes. Two windows
on one folder merge their places when either saves; a window shows the other's changes after its own next save. A
places file from another reader version is left as it is, and places are then not saved. An unreadable file is kept
beside it as `.json.unreadable`.


Reopening a folder restores its last reading workspace in both GUI and TUI: up to 200 file tabs in order,
the active file and focused split pane, caret/selection and scroll positions, source/preview choices, soft wrap,
panel sizes, expanded folders, and explorer visibility/selection/scroll. Switching folders saves the old workspace
and replaces its tabs with the destination's workspace. An explicit file opened before the first folder takes
precedence over saved tabs. Missing files are skipped, positions are clamped to current UTF-8 content, and only
the shown files load immediately; other tabs load when activated. Search queries/results and language-server
virtual sources are not restored.

Workspace metadata shares the folder's places file above. It is checkpointed when switching folders, closing a
window/view or quitting; forced termination can lose changes made since the last checkpoint. The last window
to save determines the workspace for the next opening; existing windows keep their own live state. Bookmarks
continue to merge independently. Workspace metadata exceeding the places-file size limit is omitted so it
cannot make bookmarks unreadable.

Project search (Ctrl+Shift+F) opens a centered dialog that takes the same options (literal and case-insensitive by
default); a click on a field focuses it and a click on an option toggles it, and an invalid regular expression is
shown there and not searched. It reopens with the last query selected, so typing replaces it; Ctrl+A selects a
field, Backspace or Delete clears a selection, and Left/Right leave it at its start or end. Each field edits at its
caret as Search Everywhere's query does: Left/Right by character, Ctrl+Left/Right or Alt+Left/Right (macOS's Option) by
word, Home/End (and Cmd+Left/Right in the GUI) to its ends; typing and a paste go in at the caret (the GUI's Ctrl+V
takes the clipboard's first line), and Backspace / Delete take a character, with Ctrl, Alt or Cmd a word (Ctrl+W or Ctrl+H in a terminal too).
Tab moves to its files field, its caret at the end:
comma-separated
globs, any case, `!` to exclude (`*.rs, src/, !*.test.ts`); a name without `/` matches at any depth, a path with `/`
from the root, and a folder means everything in it. Matches list as a tree in the explorer's order (folders before
files while the explorer lists them so): folders
nest with their counts, a chain of folders that only leads on shares one row (`src/ui/`), and each file lists its
lines by number, without their indentation, coloured by the file's language with every match on the line emphasized
(several matches on one line share its row); a line too long for the panel starts shortly before its match, after
`…`. A click or Left/Right folds a file or folder, and Left on a folded one moves to the folder holding it. A line's colours come from
that line alone, so one inside a multi-line comment or string may read differently than in the file.

Usages, definitions, implementations and type definitions list the same way, sorted by folder, file and line, with
paths relative to the project. The panel's heading names what was asked (**Usages of `name`**, the query and its options),
then how many were found in how many files and by which language server, the keys, and its buttons: **Stop** while a
project search runs, **Rerun**, **Collapse** (every folder and file; **Expand** once all are folded; also **Collapse /
Expand All Results**) and **×**, which hides the panel and keeps its results (**Close Results** in the command menu lets
them go); a heading too long for its row ends in `…` before them. The preview names its file and line; in a window at least 900 px
wide it sits beside the list, else below it (the terminal editor puts it beside the list from 64 columns).

**Next Result** (F4) and **Previous Result** (Shift+F4) open the following or preceding result in the text from
anywhere, wrapping at the list's ends, while the panel shows or hides. A new search or lookup keeps the list it
replaces: **Previous Results** and **Next Results** (Alt+Left / Alt+Right in the panel, or its **‹** **›** buttons)
go back and forth through the last eight lists with their selections. Asking the same again, or typing further in a
live search, replaces the list; a search still running when replaced is kept as stopped. Opening another folder
forgets them.

**Show / Hide Results** (Ctrl+J; the IntelliJ keymap also Ctrl+Shift+F12) hides the panel and keeps its results,
selection and folds; the same command shows it again with the keys in it. Escape in the panel first stops a project
search that is still running (**Stop Search**, keeping what it found so far), then hides the panel. While it
is hidden the status bar shows **Results (N)**; a click there shows it again. A new search or usages list shows
itself, and **Close Results** discards the results.

Markdown files open as their source. A two-icon switch floats at the top-right of each file pane, as in
IntelliJ: source on the left, preview on the right, the shown one highlighted and each named on hover (in the
terminal, a **Preview / Source** button in the same corner). It controls that pane's document, including in split
views, and sits under the find box while that is open. Ctrl+Shift+V and the command menu remain available when
the pane is too small for it. Switching preserves the reading line, and a file switched to its
preview opens that way again. The preview shows local raster images only: inside the
browsing root, or beside the Markdown file when it is outside the root, resolved through symlinks, at most 64 per
document and 64 MiB each. Remote, missing and outside images say why in place. Folded callouts are shown open. A
click in the preview tells **Show in Source** and **Follow Link** where to act, and Ctrl+click (Cmd+click on macOS)
goes there at once; web links are never opened (see [Markdown](#markdown)).

Lenz Code uses the local `lenz-content` and `lenz-gpui` crates from this workspace.

The [terminal editor](tui.md) presents the same core session and commands, with terminal-specific controls and display limits.


### Application menus

The top bar holds the menu, explorer toggle, Back/Forward and the current Git branch selector.
Find File, Search in Project and comparisons are available through their shortcuts and menus.
The menu uses task submenus shared by GUI and TUI:

- **File:** New, Tabs, Compare, Explorer, File Location and Save Recovery; Open and Save remain directly accessible.
- **Edit:** ordinary editing, Selections and Cursors, Lines and Indentation, Editing Preferences.
- **View:** Layout, Editor Appearance, Folding, Code Hints and CSV Table.
- **Navigate:** Code Navigation, Bookmarks and Problems.
- **Find:** searches and replacements, with Find Options together.
- **Git:** Branches, Compare Revisions, Marked Changes and Annotations.
- **Language Servers:** status/recovery and Setup and Indexing.
- **SQL:** Dialect and Metadata Connection.

Below **All commands…** and a line, the menu itself holds the application's commands: **Change theme**, **About Lenz
Code**, **Keyboard Shortcuts ›**, **Close Window** and **Quit All Windows**. The arrow keys pass over the line.

Right or Enter opens a submenu; Left or Escape returns to its parent. Enter runs a command.
All Commands and Find Action search every command directly. Disabled commands retain their reasons.

### Dialogs and popups

File operations use labelled forms with an explicit action and Cancel. Validation appears below the field;
Enter submits and Escape cancels. Delete confirmations describe the affected entry and distinguish the destructive
button. Clicking a field, including Go to Line, keeps its dialog open.

The branch picker keeps its filter above the results. Details keep their heading and action buttons visible while
the body scrolls; Copy retains the complete snapshot. Narrow windows stack the buttons. Server controls separate
recovery actions, setup and indexing, and command menus align shortcuts separately from action labels.

### Activity Log

**Logs (N)** in the bottom bar opens a pane for session notices, warnings and SQL metadata connection
progress/failures. It starts collapsed; **View → Layout → Show / Hide Activity Log** also toggles it.
Use the wheel or Up/Down, Page Up/Down, Home/End while the pane has focus. **Copy** (Ctrl+C) copies
its retained text, **Clear** removes it, and **×** or Escape collapses the pane. Tab returns keyboard
input to the editor. The latest 256 entries are kept in memory, up to 8 KiB each, with UTC timestamps;
they survive file switches but are not saved between sessions. New entries follow the bottom when
scrolled there. This is application activity, not an unrestricted capture of every child process's output.


Search and popup fields support selection, copy/cut/paste, character/word movement, Home/End and Shift-selection in both interfaces. See [text input controls and terminal clipboard behavior](../tui.md#text-in-searches-and-dialogs). Reader branch-row actions use Alt+Enter while a filter is nonempty; F6 forgets a recent item/bookmark or resets a keybinding.

### Project replacement and symbol rename

Run **Search in Project…** with the desired query, file filter and match options, then
choose **Replace…** above the results or **Replace in Project…** from Commands. Enter the replacement and press Enter
for a preview. Replacement text is literal, including `$1`; an empty value deletes matches.
The search must be complete and current before a replacement can be prepared.

**Rename Symbol…** asks the active file's language server to rename the symbol at the
caret. Enter the new name to preview its proposed changes. Availability depends on the
server's rename support and readiness. Rename accepts text edits to project files;
file creation/moves/deletion, annotated edits and projected template sources are refused.

In either preview, **Previous/Next** (`P`/`N`) selects a file, **Include/exclude** (Space)
changes whether it will be applied, **Apply** (`A`) edits the selected drafts, and Escape
cancels, including while the preview is being prepared. Excluding files from a symbol rename may leave references inconsistent.
The preview supports at most 100 files, 10,000 edits, 4 MiB per file and 32 MiB of source
and replacement text. The selected file appears first; very long preview text is truncated
with a notice, so narrow the search to inspect a smaller change set. A changed draft, project or disk file refuses application; prepare
another preview to review current contents. Apply edits drafts; normal Save, Save As and an enabled
**Save When Leaving a File** control when those drafts reach disk. Undo in an affected file
reverts that file's replacement in one step.
